#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

use ecorust::{
    config::{AppConfig, AppPaths},
    db::HistoryDb,
    importer::{import_ecopaste_dir, ImportOptions},
    model::now_local_string,
};

struct CliArgs {
    data_dir: Option<PathBuf>,
    import_ecopaste: Option<PathBuf>,
    import_ratio: f64,
    show_on_start: bool,
    screenshot_out: Option<PathBuf>,
    screenshot_tab: Option<String>,
    screenshot_settings: bool,
    theme_override: Option<ecorust::config::ThemeMode>,
    style_override: Option<ecorust::config::UiStyle>,
}

fn parse_cli() -> CliArgs {
    let mut args = std::env::args().skip(1);
    let mut out = CliArgs {
        data_dir: None,
        import_ecopaste: None,
        import_ratio: 0.30,
        show_on_start: false,
        screenshot_out: None,
        screenshot_tab: None,
        screenshot_settings: false,
        theme_override: None,
        style_override: None,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => {
                if let Some(v) = args.next() {
                    out.data_dir = Some(PathBuf::from(v));
                }
            }
            "--import-ecopaste" => {
                if let Some(v) = args.next() {
                    out.import_ecopaste = Some(PathBuf::from(v));
                }
            }
            "--ratio" => {
                if let Some(v) = args.next() {
                    if let Ok(r) = v.parse::<f64>() {
                        out.import_ratio = r.clamp(0.01, 1.0);
                    }
                }
            }
            "--show" => {
                out.show_on_start = true;
            }
            "--screenshot" => {
                if let Some(v) = args.next() {
                    out.screenshot_out = Some(PathBuf::from(v));
                    out.show_on_start = true;
                }
            }
            "--tab" => {
                if let Some(v) = args.next() {
                    out.screenshot_tab = Some(v);
                }
            }
            "--settings" => {
                out.screenshot_settings = true;
            }
            "--theme" => {
                if let Some(v) = args.next() {
                    out.theme_override = match v.to_ascii_lowercase().as_str() {
                        "light" => Some(ecorust::config::ThemeMode::Light),
                        "dark" => Some(ecorust::config::ThemeMode::Dark),
                        _ => None,
                    };
                }
            }
            "--style" => {
                if let Some(v) = args.next() {
                    out.style_override = match v.to_ascii_lowercase().as_str() {
                        "ecopaste" => Some(ecorust::config::UiStyle::EcoPaste),
                        "fluent" => Some(ecorust::config::UiStyle::Fluent),
                        _ => None,
                    };
                }
            }
            _ => {}
        }
    }
    out
}

fn append_error_log(log_path: &Path, message: &str) {
    if let Some(parent) = log_path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log_path) {
        let ts = now_local_string();
        let _ = writeln!(file, "[{ts}] [ERROR] {message}");
    }
}

fn main() {
    let cli = parse_cli();
    #[cfg(windows)]
    let custom_data_dir = cli.data_dir.is_some();
    let paths = AppPaths::resolve(cli.data_dir);
    if let Err(e) = paths.ensure_dirs() {
        let msg = format!("EcoRust 初始化目录失败: {e}");
        eprintln!("{msg}");
        append_error_log(&paths.log_path, &msg);
        std::process::exit(1);
    }

    // 独立 CLI 导入模式（不启动 GUI 窗口，用于批量迁入 EcoPaste 历史）
    if let Some(src_dir) = cli.import_ecopaste {
        // 写入默认数据目录时先获取单实例互斥锁，防止与运行中的 EcoRust GUI 并发大事务触发 SQLITE_BUSY
        #[cfg(windows)]
        let _import_guard = if !custom_data_dir {
            match ecorust::autostart::acquire_single_instance() {
                Ok(Some(guard)) => Some(guard),
                Ok(None) => {
                    eprintln!(
                        "检测到已有 EcoRust 实例正在运行，请先退出运行中的 EcoRust 后再执行导入，或通过 --data-dir 指定独立数据目录。"
                    );
                    std::process::exit(1);
                }
                Err(e) => {
                    eprintln!("获取 EcoRust 单实例互斥锁失败: {e}");
                    std::process::exit(1);
                }
            }
        } else {
            None
        };

        let db = match HistoryDb::open(&paths.db_path) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("打开目标数据库失败: {e}");
                std::process::exit(1);
            }
        };
        let opts = ImportOptions {
            ratio: cli.import_ratio,
            copy_images: true,
        };
        match import_ecopaste_dir(&src_dir, &db, &paths.images_dir, &opts) {
            Ok(stats) => {
                println!(
                    "IMPORT_OK total={} selected={} imported={} dup={} missing_img={} imgs_copied={} img_mb={:.1}",
                    stats.total_source,
                    stats.selected,
                    stats.imported,
                    stats.skipped_duplicate,
                    stats.skipped_missing_image,
                    stats.images_copied,
                    stats.image_bytes as f64 / (1024.0 * 1024.0)
                );
                return;
            }
            Err(e) => {
                eprintln!("导入失败: {e}");
                std::process::exit(1);
            }
        }
    }

    #[cfg(windows)]
    {
        let log_path = paths.log_path.clone();
        let mut cfg = AppConfig::load(&paths.config_path);
        if let Some(mode) = cli.theme_override {
            cfg.theme = mode;
        }
        if let Some(style) = cli.style_override {
            cfg.ui_style = style;
        }
        let opts = ecorust::app::RunOptions {
            show_on_start: cli.show_on_start,
            screenshot_out: cli.screenshot_out,
            initial_tab: cli.screenshot_tab,
            open_settings_on_start: cli.screenshot_settings,
        };
        if let Err(e) = ecorust::app::run(paths, cfg, opts) {
            let msg = format!("EcoRust 运行异常: {e}");
            eprintln!("{msg}");
            append_error_log(&log_path, &msg);
            std::process::exit(1);
        }
    }
}
