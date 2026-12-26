//! EcoRust 全链路隔离压测与内存/CPU 剖析工具（不触碰正式库、不弹窗抢焦点）。

use std::{
    fs,
    io::Write,
    mem::size_of,
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use ecorust::{
    clipboard::trim_working_set,
    config::{AppConfig, ThemeMode, UiStyle},
    db::{resolve_safe_image_path, HistoryDb},
    image_cache::{load_or_create_thumbnail, probe_image_dimensions, PixelLruCache},
    model::{CategoryTab, ClipGroup, ClipType, ListFilter, NewClip},
    theme::ThemePalette,
    ui::{
        renderer::D2dRenderer,
        settings_ui::{PrefPage, PrefState},
        UiState,
    },
};

use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{FILETIME, HANDLE, HWND, LPARAM, LRESULT, WPARAM},
        System::{
            Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
            LibraryLoader::GetModuleHandleW,
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
            Threading::{GetCurrentProcess, GetProcessHandleCount, GetProcessTimes},
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, WINDOW_EX_STYLE,
            WNDCLASSEXW, WS_POPUP,
        },
    },
};

const GR_GDIOBJECTS: u32 = 0;
const GR_USEROBJECTS: u32 = 1;

#[link(name = "user32")]
extern "system" {
    fn GetGuiResources(hprocess: HANDLE, uiflags: u32) -> u32;
}

#[derive(Clone, Copy)]
struct ProcMetrics {
    ws_mb: f64,
    priv_mb: f64,
    gdi: u32,
    user: u32,
    handles: u32,
    cpu_ms: f64,
}

fn filetime_to_ms(ft: FILETIME) -> f64 {
    let ticks = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    (ticks as f64) / 10_000.0
}

fn sample_metrics() -> ProcMetrics {
    unsafe {
        let proc_h = GetCurrentProcess();
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX::default();
        pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let _ = GetProcessMemoryInfo(
            proc_h,
            &mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
            pmc.cb,
        );
        let gdi = GetGuiResources(proc_h, GR_GDIOBJECTS);
        let user = GetGuiResources(proc_h, GR_USEROBJECTS);
        let mut handles = 0u32;
        let _ = GetProcessHandleCount(proc_h, &mut handles);

        let (mut cr, mut ex, mut kt, mut ut) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let _ = GetProcessTimes(proc_h, &mut cr, &mut ex, &mut kt, &mut ut);

        ProcMetrics {
            ws_mb: pmc.WorkingSetSize as f64 / 1_048_576.0,
            priv_mb: pmc.PrivateUsage as f64 / 1_048_576.0,
            gdi,
            user,
            handles,
            cpu_ms: filetime_to_ms(kt) + filetime_to_ms(ut),
        }
    }
}

fn print_metrics(tag: &str, m: ProcMetrics) {
    println!(
        "[{tag:<24}] WS={:6.2}MB  Priv={:6.2}MB  GDI={:3}  USER={:3}  Handles={:4}  CPU_Acc={:7.1}ms",
        m.ws_mb, m.priv_mb, m.gdi, m.user, m.handles, m.cpu_ms
    );
}

fn percentile_ms(samples: &mut [f64], p: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    samples.sort_by(|a, b| a.total_cmp(b));
    let idx = ((samples.len() - 1) as f64 * p).round() as usize;
    samples[idx.min(samples.len() - 1)]
}

unsafe extern "system" fn hidden_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn create_hidden_window(class_name: PCWSTR, w: i32, h: i32) -> Result<HWND, String> {
    unsafe {
        let hinst = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW 失败: {e}"))?;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(hidden_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("EcoRustStressHidden"),
            WS_POPUP,
            -3200,
            -3200,
            w,
            h,
            HWND::default(),
            None,
            hinst,
            None,
        )
        .map_err(|e| format!("CreateWindowExW 失败: {e}"))
    }
}

fn run_query_suite(db: &HistoryDb, label: &str) -> Result<(), String> {
    let queries: &[(&str, CategoryTab, &str, usize)] = &[
        ("FTS_EN_gmail", CategoryTab::All, "gmail.com", 0),
        ("FTS_EN_https", CategoryTab::All, "https://", 0),
        ("FTS_ZH_3char", CategoryTab::All, "剪贴板", 0),
        ("FTS_ZH_4char", CategoryTab::All, "邮箱登录", 0),
        ("FTS_MISS_0hit", CategoryTab::All, "zzzz_no_such_token_9981", 0),
        ("LIKE_ZH_2char", CategoryTab::All, "邮箱", 0),
        ("LIKE_1char_a", CategoryTab::All, "a", 0),
        ("TAB_ALL_page1", CategoryTab::All, "", 0),
        ("TAB_IMAGE_p1", CategoryTab::Image, "", 0),
        ("TAB_ALL_off5k", CategoryTab::All, "", 5000),
    ];

    println!("\n--- Query Suite: {label} (20 rounds x 10 patterns = 200 live-UI query_list(151)) ---");
    let m0 = sample_metrics();
    let wall0 = Instant::now();

    for (name, tab, q, offset) in queries {
        let mut lat = Vec::with_capacity(20);
        let mut last_rows = 0usize;
        for _ in 0..20 {
            let t0 = Instant::now();
            let filter = ListFilter {
                tab: *tab,
                query: (*q).to_string(),
                limit: 151,
                offset: *offset,
            };
            let rows = db.query_list(&filter)?;
            lat.push(t0.elapsed().as_secs_f64() * 1000.0);
            last_rows = rows.len().min(150);
        }
        let total = db.count_filtered(*tab, q)?;
        let p50 = percentile_ms(&mut lat, 0.50);
        let p95 = percentile_ms(&mut lat, 0.95);
        let max = *lat.last().unwrap_or(&0.0);
        println!(
            "  {name:<15} hits={:<6} returned={:<3}  P50={:6.2}ms  P95={:6.2}ms  MAX={:6.2}ms",
            total, last_rows, p50, p95, max
        );
    }

    let mut gc_lat = Vec::with_capacity(20);
    for _ in 0..20 {
        let t0 = Instant::now();
        let _ = db.group_counts()?;
        gc_lat.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    println!(
        "  {:<15} P50={:6.2}ms  P95={:6.2}ms  MAX={:6.2}ms",
        "GROUP_COUNTS",
        percentile_ms(&mut gc_lat, 0.50),
        percentile_ms(&mut gc_lat, 0.95),
        gc_lat.last().copied().unwrap_or(0.0)
    );

    let wall_ms = wall0.elapsed().as_secs_f64() * 1000.0;
    let m1 = sample_metrics();
    let cpu_delta = (m1.cpu_ms - m0.cpu_ms).max(0.0);
    println!(
        "  Suite Total: wall={wall_ms:.1}ms  CPU={cpu_delta:.1}ms  avg_CPU_1core={:.1}%",
        (cpu_delta / wall_ms.max(1.0)) * 100.0
    );
    Ok(())
}

struct OwnedTempDir {
    path: PathBuf,
    marker: String,
    cleanup_armed: bool,
}

impl OwnedTempDir {
    fn create() -> Result<Self, String> {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        for attempt in 0..16u32 {
            let path = base.join(format!("ecorust_stress_tmp_{pid}_{nanos}_{attempt}"));
            match fs::create_dir(&path) {
                Ok(()) => {
                    return Ok(Self {
                        path,
                        marker: format!("ecorust_stress_owner_{pid}_{nanos}_{attempt}"),
                        cleanup_armed: false,
                    })
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("创建独立压测临时目录 {} 失败: {e}", path.display())),
            }
        }
        Err("无法创建独立的压测临时目录（路径冲突）".to_string())
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn arm_after_validation(&mut self) -> Result<(), String> {
        let marker_path = self.path.join(".ecorust_stress_owner");
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&marker_path)
            .map_err(|e| format!("写入临时目录归属标记失败: {e}"))?;
        writeln!(file, "{}", self.marker)
            .map_err(|e| format!("写入临时目录归属标记失败: {e}"))?;
        let _ = file.sync_all();
        self.cleanup_armed = true;
        Ok(())
    }
}

impl Drop for OwnedTempDir {
    fn drop(&mut self) {
        if !self.cleanup_armed {
            return;
        }
        let meta = match fs::symlink_metadata(&self.path) {
            Ok(m) => m,
            Err(_) => return,
        };
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return;
        }
        let marker_path = self.path.join(".ecorust_stress_owner");
        match fs::read_to_string(&marker_path) {
            Ok(marker) if marker.trim() == self.marker => {}
            _ => return,
        }
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn copy_real_db_isolated(src_dir: &Path, tmp_dir: &Path) -> Result<PathBuf, String> {
    let meta = fs::symlink_metadata(tmp_dir)
        .map_err(|e| format!("检查压测临时目录 {} 失败: {e}", tmp_dir.display()))?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(format!("压测临时目录 {} 不是本次运行新建的普通目录，拒绝继续", tmp_dir.display()));
    }
    if fs::read_dir(tmp_dir)
        .map_err(|e| format!("读取压测临时目录 {} 失败: {e}", tmp_dir.display()))?
        .next()
        .is_some()
    {
        return Err(format!("压测临时目录 {} 非空或归属不明，拒绝覆盖或删除既有内容", tmp_dir.display()));
    }
    let src_db = src_dir.join("EcoPaste.db");
    let dst_db = tmp_dir.join("EcoPaste.db");
    fs::copy(&src_db, &dst_db)
        .map_err(|e| format!("复制实库 {} -> {} 失败: {e}", src_db.display(), dst_db.display()))?;
    for ext in ["EcoPaste.db-wal", "EcoPaste.db-shm"] {
        let p = src_dir.join(ext);
        if p.is_file() {
            let _ = fs::copy(&p, tmp_dir.join(ext));
        }
    }
    Ok(dst_db)
}

fn main() {
    if let Err(e) = run_all() {
        eprintln!("STRESS_ERROR: {e}");
        std::process::exit(1);
    }
}

fn run_all() -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let res = run_inner();
    unsafe {
        CoUninitialize();
    }
    res
}

fn run_inner() -> Result<(), String> {
    // 指向包含 EcoPaste.db/images 的数据目录；默认使用当前目录下的 data。
    let real_data_dir = std::env::var_os("ECORUST_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("data"));
    let real_images_dir = real_data_dir.join("images");
    let mut owned_tmp = OwnedTempDir::create()?;
    let tmp_dir = owned_tmp.path().to_path_buf();
    let tmp_thumbs_dir = tmp_dir.join("thumbs");

    println!("=========================================================================");
    println!("EcoRust Full-Stack Isolated Stress & Memory/CPU Profiler");
    println!("=========================================================================");

    // ---------------- PHASE 0: MEMORY ATTRIBUTION ----------------
    println!("\n=== PHASE 0: Component Memory Attribution ===");
    print_metrics("T0_PROCESS_START", sample_metrics());

    let stress_db_path = copy_real_db_isolated(&real_data_dir, &tmp_dir)?;
    owned_tmp.arm_after_validation()?;
    let t_open = Instant::now();
    let db = HistoryDb::open(&stress_db_path)?;
    let open_ms = t_open.elapsed().as_secs_f64() * 1000.0;
    let init_counts = db.group_counts()?;
    println!(
        "  Opened isolated real DB copy in {open_ms:.1}ms: all={} text={} image={} files={} fav={}",
        init_counts.all, init_counts.text, init_counts.image, init_counts.files, init_counts.favorite
    );
    print_metrics("T1_DB_OPEN_13.5K", sample_metrics());

    let mut cfg = AppConfig::default();
    cfg.clamp();
    let pal_light = ThemePalette::resolve(ThemeMode::Light, UiStyle::EcoPaste, false);
    let mut renderer = D2dRenderer::new(cfg.font_scale)?;
    print_metrics("T2_D2D_FACTORY_ONLY", sample_metrics());

    let main_hwnd = create_hidden_window(w!("EcoRustStressMainCls"), 384, 650)?;
    let pref_hwnd = create_hidden_window(w!("EcoRustStressPrefCls"), 680, 510)?;

    let mut ui = UiState::new(384.0, 650.0);
    let mut pixel_cache = PixelLruCache::new(48, 24 * 1024 * 1024);
    ui.items = db.query_list(&ListFilter {
        tab: CategoryTab::All,
        query: String::new(),
        limit: 150,
        offset: 0,
    })?;
    ui.counts = init_counts;
    ui.selected_index = Some(0);
    let _ = renderer.render(main_hwnd, 384, 650, 96, &mut ui, &cfg, &pal_light, &mut pixel_cache, 100)?;
    print_metrics("T3_FIRST_D2D_RENDER", sample_metrics());

    renderer.drop_target();
    pixel_cache.clear();
    ui.items.clear();
    ui.items.shrink_to_fit();
    db.checkpoint_passive();
    trim_working_set();
    print_metrics("T4_AFTER_IDLE_RECLAIM", sample_metrics());

    // ---------------- PHASE 1: DB QUERY & WRITE & 50K SCALE ----------------
    println!("\n=== PHASE 1: Real 13.5K DB + Write/Dedup + 50K Scale Stress ===");
    run_query_suite(&db, "13,514 Real Rows")?;

    // 1B: 2,000 fresh writes + 2,000 exact dup writes
    let m_w0 = sample_metrics();
    let tw0 = Instant::now();
    let mut write_lat = Vec::with_capacity(2000);
    for i in 0..2000usize {
        let t0 = Instant::now();
        let val = format!(
            "stress_clip_fresh_{i:05} 剪贴板压测样本 https://example.com/item/{i} user{i}@outlook.com"
        );
        let clip = NewClip {
            id: None,
            clip_type: ClipType::Text,
            group: ClipGroup::Text,
            count: val.chars().count() as i64,
            search: val.clone(),
            value: val,
            width: 0,
            height: 0,
            favorite: i % 50 == 0,
            create_time: None,
            note: if i % 20 == 0 {
                format!("压测备注{i}")
            } else {
                String::new()
            },
            subtype: String::new(),
        };
        let (_, is_dup) = db.upsert_clip(&clip, true)?;
        if is_dup {
            return Err(format!("新鲜写入 {i} 不应命中去重"));
        }
        write_lat.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let fresh_ms = tw0.elapsed().as_secs_f64() * 1000.0;

    let td0 = Instant::now();
    let mut dup_lat = Vec::with_capacity(2000);
    for i in 0..2000usize {
        let t0 = Instant::now();
        let val = format!(
            "stress_clip_fresh_{i:05} 剪贴板压测样本 https://example.com/item/{i} user{i}@outlook.com"
        );
        let clip = NewClip {
            id: None,
            clip_type: ClipType::Text,
            group: ClipGroup::Text,
            count: val.chars().count() as i64,
            search: val.clone(),
            value: val,
            width: 0,
            height: 0,
            favorite: false,
            create_time: None,
            note: String::new(),
            subtype: String::new(),
        };
        let (_, is_dup) = db.upsert_clip(&clip, true)?;
        if !is_dup {
            return Err(format!("重复写入 {i} 未命中去重索引"));
        }
        dup_lat.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let dup_ms = td0.elapsed().as_secs_f64() * 1000.0;
    let m_w1 = sample_metrics();
    println!(
        "\n--- Single-Tx Upsert & O(1) Dedup ---\n  Fresh 2000: total={fresh_ms:.1}ms ({:.0} ops/s) P50={:.2}ms P95={:.2}ms\n  Dedup 2000: total={dup_ms:.1}ms ({:.0} ops/s) P50={:.2}ms P95={:.2}ms\n  CPU_delta={:.1}ms",
        2000.0 / (fresh_ms / 1000.0),
        percentile_ms(&mut write_lat, 0.50),
        percentile_ms(&mut write_lat, 0.95),
        2000.0 / (dup_ms / 1000.0),
        percentile_ms(&mut dup_lat, 0.50),
        percentile_ms(&mut dup_lat, 0.95),
        (m_w1.cpu_ms - m_w0.cpu_ms).max(0.0)
    );

    // 1C: Scale to 50,000 rows via bulk_import_rows
    let cur_all = db.group_counts()?.all;
    let need_add = 50_000usize.saturating_sub(cur_all);
    let tb0 = Instant::now();
    let mut added_total = 0usize;
    while added_total < need_add {
        let batch_n = (need_add - added_total).min(5000);
        let mut batch = Vec::with_capacity(batch_n);
        for j in 0..batch_n {
            let idx = added_total + j;
            let val = match idx % 4 {
                0 => format!("第{idx}条中文剪贴板压测记录，用于评估五万级数据下三元组全文检索与分页排序性能。"),
                1 => format!("https://docs.ecorust.local/api/v2/records/{idx}?token=bulk_scale_test"),
                2 => format!("tester_{idx}@icloud.com"),
                _ => format!("fn bench_{idx}(x: usize) -> usize {{ x.wrapping_mul(31).wrapping_add({idx}) }}"),
            };
            batch.push(NewClip {
                id: None,
                clip_type: ClipType::Text,
                group: ClipGroup::Text,
                count: val.chars().count() as i64,
                search: val.clone(),
                value: val,
                width: 0,
                height: 0,
                favorite: idx % 100 == 0,
                create_time: Some(format!(
                    "2026-06-{:02} {:02}:{:02}:{:02}",
                    (idx % 28) + 1,
                    (idx / 3600) % 24,
                    (idx / 60) % 60,
                    idx % 60
                )),
                note: String::new(),
                subtype: if idx % 4 == 1 {
                    "url".to_string()
                } else if idx % 4 == 2 {
                    "email".to_string()
                } else {
                    String::new()
                },
            });
        }
        let (ins, _) = db.bulk_import_rows(&batch)?;
        added_total += ins;
    }
    let bulk_ms = tb0.elapsed().as_secs_f64() * 1000.0;
    let final_counts = db.group_counts()?;
    let db_bytes = fs::metadata(&stress_db_path).map(|m| m.len()).unwrap_or(0);
    println!(
        "\n--- Scale to 50K Rows ---\n  Bulk imported {added_total} rows in {bulk_ms:.1}ms ({:.0} rows/s) -> total={} rows, DB={:.1}MB",
        added_total as f64 / (bulk_ms / 1000.0).max(0.001),
        final_counts.all,
        db_bytes as f64 / 1_048_576.0
    );
    run_query_suite(&db, "50,000 Scaled Rows")?;
    print_metrics("AFTER_PHASE1_50K_DB", sample_metrics());

    // ---------------- PHASE 2: REAL IMAGE DECODE & 24MB LRU STRESS ----------------
    println!("\n=== PHASE 2: Real Image WIC Decode & 24MB LRU Cache Stress ===");
    let mut png_files: Vec<(u64, PathBuf)> = Vec::new();
    if let Ok(rd) = fs::read_dir(&real_images_dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.extension()
                .and_then(|s| s.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("png"))
            {
                let sz = ent.metadata().map(|m| m.len()).unwrap_or(0);
                png_files.push((sz, p));
            }
        }
    }
    png_files.sort_by(|a, b| b.0.cmp(&a.0));
    let mut test_imgs: Vec<(u64, PathBuf)> = Vec::with_capacity(200);
    test_imgs.extend(png_files.iter().take(120).cloned());
    if png_files.len() > 120 {
        let step = ((png_files.len() - 120) / 80).max(1);
        for item in png_files[120..].iter().step_by(step).take(80) {
            test_imgs.push(item.clone());
        }
    }
    let total_img_src_mb: f64 = test_imgs.iter().map(|(s, _)| *s as f64).sum::<f64>() / 1_048_576.0;
    println!(
        "  Selected {} real PNGs (top 120 largest + 80 mixed), total source size = {:.1}MB",
        test_imgs.len(),
        total_img_src_mb
    );

    let mut lru = PixelLruCache::new(48, 24 * 1024 * 1024);
    let m_img0 = sample_metrics();
    let t_cold0 = Instant::now();
    let mut cold_lat = Vec::with_capacity(test_imgs.len());
    let mut peak_lru_entries = 0usize;
    let mut peak_lru_bytes = 0usize;
    let mut peak_ws_mb = 0.0f64;
    let mut peak_priv_mb = 0.0f64;
    let mut cold_ok = 0usize;
    let mut cold_err = 0usize;

    for (i, (_, path)) in test_imgs.iter().enumerate() {
        let t0 = Instant::now();
        match load_or_create_thumbnail(path, &tmp_thumbs_dir, 960, 640) {
            Ok(px) => {
                lru.insert(format!("img_{i}"), px);
                peak_lru_entries = peak_lru_entries.max(lru.len());
                peak_lru_bytes = peak_lru_bytes.max(lru.total_bytes());
                cold_ok += 1;
            }
            Err(_) => {
                cold_err += 1;
            }
        }
        cold_lat.push(t0.elapsed().as_secs_f64() * 1000.0);
        if i % 20 == 19 {
            let m = sample_metrics();
            peak_ws_mb = peak_ws_mb.max(m.ws_mb);
            peak_priv_mb = peak_priv_mb.max(m.priv_mb);
        }
    }
    let cold_wall_ms = t_cold0.elapsed().as_secs_f64() * 1000.0;
    let m_img1 = sample_metrics();

    // Warm pass reading generated _t960.png
    lru.clear();
    let t_warm0 = Instant::now();
    let mut warm_lat = Vec::with_capacity(test_imgs.len());
    for (i, (_, path)) in test_imgs.iter().enumerate() {
        let t0 = Instant::now();
        if let Ok(px) = load_or_create_thumbnail(path, &tmp_thumbs_dir, 960, 640) {
            lru.insert(format!("img_{i}"), px);
        }
        warm_lat.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let warm_wall_ms = t_warm0.elapsed().as_secs_f64() * 1000.0;
    let m_img2 = sample_metrics();
    println!(
        "  Cold 200 PNGs (decode+Fant+write _t960): ok={cold_ok} err={cold_err} wall={cold_wall_ms:.1}ms CPU={:.1}ms P50={:.2}ms P95={:.2}ms MAX={:.2}ms",
        (m_img1.cpu_ms - m_img0.cpu_ms).max(0.0),
        percentile_ms(&mut cold_lat, 0.50),
        percentile_ms(&mut cold_lat, 0.95),
        cold_lat.last().copied().unwrap_or(0.0)
    );
    println!(
        "  Warm 200 PNGs (read _t960 cache)       : wall={warm_wall_ms:.1}ms CPU={:.1}ms P50={:.2}ms P95={:.2}ms MAX={:.2}ms",
        (m_img2.cpu_ms - m_img1.cpu_ms).max(0.0),
        percentile_ms(&mut warm_lat, 0.50),
        percentile_ms(&mut warm_lat, 0.95),
        warm_lat.last().copied().unwrap_or(0.0)
    );
    println!(
        "  LRU Guard Check: peak_entries={peak_lru_entries}/48  peak_bytes={:.2}MB/24.00MB  peak_WS={peak_ws_mb:.2}MB  peak_Priv={peak_priv_mb:.2}MB",
        peak_lru_bytes as f64 / 1_048_576.0
    );
    if peak_lru_entries > 48 || peak_lru_bytes > 24 * 1024 * 1024 {
        return Err("PixelLruCache 超出 48条 / 24MB 上限！".to_string());
    }
    lru.clear();
    trim_working_set();
    print_metrics("AFTER_PHASE2_IMG_CLEAR", sample_metrics());

    // ---------------- PHASE 3: 50-CYCLE GUI SOAK & LEAK TEST ----------------
    println!("\n=== PHASE 3: 50-Cycle Show/Switch/Scroll/Image/Pref/Reclaim Soak Test ===");
    let img_items_sample = db.query_list(&ListFilter {
        tab: CategoryTab::Image,
        query: String::new(),
        limit: 40,
        offset: 0,
    })?;
    let mut soak_c1_idle = None;
    let mut soak_c50_idle = None;
    let mut soak_c1_active = None;
    let mut soak_c50_active = None;
    let soak_wall0 = Instant::now();
    let soak_m0 = sample_metrics();

    for cycle in 1..=50usize {
        // 1) 模拟唤出：加载 All 150 条并渲染
        ui.tab = CategoryTab::All;
        ui.query.clear();
        ui.scroll_y = 0.0;
        ui.items = db.query_list(&ListFilter {
            tab: CategoryTab::All,
            query: String::new(),
            limit: 150,
            offset: 0,
        })?;
        ui.selected_index = Some(0);
        let _ = renderer.render(
            main_hwnd,
            384,
            650,
            96,
            &mut ui,
            &cfg,
            &pal_light,
            &mut pixel_cache,
            cycle as u64 * 100,
        )?;

        // 2) 切图片页 + 解码 6 张真实图上传 GPU 纹理 + 滚动 5 帧
        ui.tab = CategoryTab::Image;
        ui.items = img_items_sample.clone();
        ui.scroll_y = 0.0;
        let offset_img = (cycle * 3) % img_items_sample.len().max(1);
        for k in 0..6 {
            if let Some(it) = img_items_sample.get((offset_img + k) % img_items_sample.len().max(1)) {
                if let Some(full) = resolve_safe_image_path(&real_images_dir, &it.value) {
                    if let Ok(px) = load_or_create_thumbnail(&full, &tmp_thumbs_dir, 960, 640) {
                        pixel_cache.insert(it.id.clone(), px);
                    }
                }
            }
        }
        for step in 0..5 {
            ui.scroll_y = (step as f32) * 180.0;
            let _ = renderer.render(
                main_hwnd,
                384,
                650,
                96,
                &mut ui,
                &cfg,
                &pal_light,
                &mut pixel_cache,
                cycle as u64 * 100 + step,
            )?;
        }

        // 3) 切文本页 + 搜索 + 滚动 3 帧
        ui.tab = CategoryTab::Text;
        ui.query = "gmail".to_string();
        ui.items = db.query_list(&ListFilter {
            tab: CategoryTab::Text,
            query: "gmail".to_string(),
            limit: 150,
            offset: 0,
        })?;
        for step in 0..3 {
            ui.scroll_y = (step as f32) * 140.0;
            let _ = renderer.render(
                main_hwnd,
                384,
                650,
                96,
                &mut ui,
                &cfg,
                &pal_light,
                &mut pixel_cache,
                cycle as u64 * 100 + 20 + step,
            )?;
        }

        // 4) 复用主渲染器工厂打开并渲染独立 680x510 偏好设置窗全部 6 个分页，再销毁释放
        {
            let mut pref_r = renderer.create_pref_renderer(cfg.font_scale)?;
            let mut pref_s = PrefState::new(680.0, 510.0, PrefPage::Clipboard);
            for pg in PrefPage::ALL {
                pref_s.page = pg;
                pref_r.render(
                    pref_hwnd,
                    680,
                    510,
                    96,
                    &pref_s,
                    &cfg,
                    &pal_light,
                    final_counts,
                    true,
                    &tmp_dir,
                )?;
            }
            pref_r.drop_target();
        }

        let m_active = sample_metrics();
        if cycle == 1 {
            soak_c1_active = Some(m_active);
        }
        if cycle == 50 {
            soak_c50_active = Some(m_active);
        }

        // 5) 隐藏回收
        renderer.drop_target();
        pixel_cache.clear();
        ui.items.clear();
        ui.items.shrink_to_fit();
        db.checkpoint_passive();
        trim_working_set();

        let m_idle = sample_metrics();
        if cycle == 1 {
            soak_c1_idle = Some(m_idle);
        }
        if cycle == 50 {
            soak_c50_idle = Some(m_idle);
        }

        if matches!(cycle, 1 | 5 | 10 | 20 | 30 | 40 | 50) {
            println!(
                "  Cycle {:2} | ACTIVE: WS={:6.2}MB Priv={:6.2}MB GDI={:3} USER={:3} Hnd={:4} | IDLE: WS={:5.2}MB Priv={:6.2}MB GDI={:3} USER={:3} Hnd={:4}",
                cycle,
                m_active.ws_mb, m_active.priv_mb, m_active.gdi, m_active.user, m_active.handles,
                m_idle.ws_mb, m_idle.priv_mb, m_idle.gdi, m_idle.user, m_idle.handles
            );
        }
    }

    let soak_wall_ms = soak_wall0.elapsed().as_secs_f64() * 1000.0;
    let soak_m1 = sample_metrics();
    let soak_cpu_ms = (soak_m1.cpu_ms - soak_m0.cpu_ms).max(0.0);
    if let (Some(a1), Some(a50), Some(i1), Some(i50)) =
        (soak_c1_active, soak_c50_active, soak_c1_idle, soak_c50_idle)
    {
        println!(
            "  50-Cycle Summary: wall={soak_wall_ms:.1}ms ({:.1}ms/cycle) CPU={soak_cpu_ms:.1}ms ({:.1}ms/cycle)",
            soak_wall_ms / 50.0,
            soak_cpu_ms / 50.0
        );
        println!(
            "  Drift (C1 -> C50): Active Priv {:+.2}MB | Idle Priv {:+.2}MB | GDI {:+} | USER {:+} | Handles {:+}",
            a50.priv_mb - a1.priv_mb,
            i50.priv_mb - i1.priv_mb,
            i50.gdi as i64 - i1.gdi as i64,
            i50.user as i64 - i1.user as i64,
            i50.handles as i64 - i1.handles as i64
        );
    }

    // ---------------- PHASE 4: EXTREME EDGE CASES ----------------
    println!("\n=== PHASE 4: Extreme Edge Cases & Fault Tolerance ===");
    // 4A: 1,000,000-char huge text
    let huge_text = format!("MEGA_EDGE_START_{}_MEGA_EDGE_END", "中文测试A1".repeat(166_666));
    let huge_chars = huge_text.chars().count();
    let t_huge = Instant::now();
    let (huge_id, _) = db.upsert_clip(
        &NewClip {
            id: None,
            clip_type: ClipType::Text,
            group: ClipGroup::Text,
            value: huge_text,
            search: "MEGA_EDGE_START 超大百万字剪贴板压测条目".to_string(),
            count: huge_chars as i64,
            width: 0,
            height: 0,
            favorite: false,
            create_time: None,
            note: String::new(),
            subtype: String::new(),
        },
        true,
    )?;
    let huge_ins_ms = t_huge.elapsed().as_secs_f64() * 1000.0;
    let fetched = db.query_list(&ListFilter {
        tab: CategoryTab::All,
        query: "MEGA_EDGE_START".to_string(),
        limit: 10,
        offset: 0,
    })?;
    let first = fetched
        .first()
        .ok_or_else(|| "100万字条目未查回".to_string())?;
    let first_len = first.value.chars().count();
    if !first.is_truncated || first_len > 2048 {
        return Err(format!(
            "100万字条目未按 2048 字符截断: truncated={} len={}",
            first.is_truncated, first_len
        ));
    }
    ui.items = fetched;
    ui.scroll_y = 0.0;
    let t_huge_r = Instant::now();
    let _ = renderer.render(main_hwnd, 384, 650, 96, &mut ui, &cfg, &pal_light, &mut pixel_cache, 9999)?;
    let huge_render_ms = t_huge_r.elapsed().as_secs_f64() * 1000.0;
    let _ = db.delete_item(&huge_id)?;
    println!(
        "  4A Huge 1M-char text ({huge_chars} chars): insert={huge_ins_ms:.2}ms  list_truncated_len={}  render={huge_render_ms:.2}ms  PASS",
        first_len
    );

    // 4B: Corrupt / zero-byte / truncated / missing PNGs
    let corrupt_dir = tmp_dir.join("corrupt");
    fs::create_dir_all(&corrupt_dir).map_err(|e| e.to_string())?;
    let p_zero = corrupt_dir.join("zero.png");
    let p_junk = corrupt_dir.join("junk.png");
    let p_trunc = corrupt_dir.join("trunc.png");
    let p_miss = corrupt_dir.join("does_not_exist.png");
    fs::write(&p_zero, []).map_err(|e| e.to_string())?;
    fs::write(&p_junk, b"NOT_A_PNG_AT_ALL_0123456789abcdef").map_err(|e| e.to_string())?;
    fs::write(
        &p_trunc,
        [0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 1, 0],
    )
    .map_err(|e| e.to_string())?;
    let mut bad_rejected = 0usize;
    for bp in [&p_zero, &p_junk, &p_trunc, &p_miss] {
        let r1 = probe_image_dimensions(bp);
        let r2 = load_or_create_thumbnail(bp, &tmp_thumbs_dir, 960, 640);
        if r1.is_err() && r2.is_err() {
            bad_rejected += 1;
        }
    }
    println!("  4B Corrupt/Missing PNG guard: {bad_rejected}/4 cleanly rejected without panic  PASS");
    if bad_rejected != 4 {
        return Err("损坏图片未全部安全拦截".to_string());
    }

    // 4C: 500x rapid typing churn queries on 50K DB
    let churn_words = [
        "g", "gm", "gma", "gmai", "gmail", "邮", "邮箱", "剪", "剪贴", "剪贴板", "http", "https",
        "icloud", "token", "bench", "不存在的词999",
    ];
    let t_ch0 = Instant::now();
    let m_ch0 = sample_metrics();
    let mut ch_lat = Vec::with_capacity(500);
    for i in 0..500 {
        let q = churn_words[i % churn_words.len()];
        let t0 = Instant::now();
        let _ = db.query_list(&ListFilter {
            tab: CategoryTab::All,
            query: q.to_string(),
            limit: 150,
            offset: 0,
        })?;
        ch_lat.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let ch_wall_ms = t_ch0.elapsed().as_secs_f64() * 1000.0;
    let m_ch1 = sample_metrics();
    println!(
        "  4C Rapid 500x search churn (50K rows): wall={ch_wall_ms:.1}ms CPU={:.1}ms P50={:.2}ms P95={:.2}ms MAX={:.2}ms  PASS",
        (m_ch1.cpu_ms - m_ch0.cpu_ms).max(0.0),
        percentile_ms(&mut ch_lat, 0.50),
        percentile_ms(&mut ch_lat, 0.95),
        ch_lat.last().copied().unwrap_or(0.0)
    );

    // Cleanup hidden windows & temp dir
    renderer.drop_target();
    drop(db);
    unsafe {
        let _ = DestroyWindow(pref_hwnd);
        let _ = DestroyWindow(main_hwnd);
    }
    // 仅在校验成功且归属标记有效时清理临时目录；否则保留，不递归删除。
    print_metrics("FINAL_CLEANUP", sample_metrics());
    println!("\nALL_STRESS_PHASES_PASSED");
    Ok(())
}
