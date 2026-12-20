//! Win32 主浮窗与独立 `680×510` 偏好设置窗生命周期、DWM 立体阴影、焦点守卫自动隐藏、系统托盘、全局热键与后台异步管线。

use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    mem::size_of,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{BOOL, COLORREF, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{
                DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_BORDER_COLOR,
                DWMWA_CLOAK, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
                DWMWCP_ROUND, DWM_WINDOW_CORNER_PREFERENCE,
            },
            Gdi::{
                BeginPaint, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush,
                DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, GetDC, GetMonitorInfoW,
                InvalidateRect, MonitorFromPoint, ReleaseDC, ScreenToClient, SelectObject,
                SetBkColor, SetBkMode, SetTextColor, UpdateWindow, ValidateRect, BACKGROUND_MODE,
                BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DT_END_ELLIPSIS, DT_LEFT,
                DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HBITMAP, HBRUSH, HDC, HFONT, HGDIOBJ,
                MONITORINFO, MONITOR_DEFAULTTONEAREST, OPAQUE, PAINTSTRUCT, TRANSPARENT,
            },
        },
        System::{
            Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED},
            LibraryLoader::GetModuleHandleW,
            Threading::{AttachThreadInput, GetCurrentThreadId},
        },
        UI::{
            Controls::{MARGINS, WM_MOUSELEAVE},
            HiDpi::{
                GetDpiForMonitor, GetDpiForWindow, SetProcessDpiAwarenessContext,
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
            },
            Input::{
                Ime::{ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext, GCS_COMPSTR},
                KeyboardAndMouse::{
                    GetKeyState, RegisterHotKey, ReleaseCapture, SetCapture, SetFocus,
                    TrackMouseEvent, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL,
                    MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, TME_LEAVE, TRACKMOUSEEVENT,
                },
            },
            Shell::{
                DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass, ShellExecuteW,
                Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
                NOTIFYICONDATAW,
            },
            WindowsAndMessaging::{
                AllowSetForegroundWindow, AppendMenuW, BringWindowToTop, CreatePopupMenu,
                CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, DispatchMessageW,
                FindWindowW, GetClassNameW, GetClientRect, GetCursorPos, GetForegroundWindow,
                GetMessageW, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW,
                GetWindowTextW, GetWindowThreadProcessId, IsChild, IsIconic, IsWindow, KillTimer,
                LoadCursorW, LoadIconW, LoadImageW, MoveWindow, PostMessageW, PostQuitMessage,
                RegisterClassExW, RegisterWindowMessageW, SendMessageW, SetCursor,
                SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW,
                ShowWindow, TrackPopupMenu, TranslateMessage, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW,
                GWLP_USERDATA, HICON, HMENU, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION,
                HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_TOPMOST, IDC_ARROW,
                IDC_HAND, IDC_IBEAM, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED,
                MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MINMAXINFO, MSG,
                SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
                SW_HIDE, SW_SHOW, SW_SHOWNORMAL, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
                WA_INACTIVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE, WM_APP, WM_CAPTURECHANGED,
                WM_CHAR, WM_CLIPBOARDUPDATE, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_DESTROY,
                WM_DPICHANGED, WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_GETFONT, WM_GETMINMAXINFO,
                WM_HOTKEY, WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION, WM_KEYDOWN,
                WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
                WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST,
                WM_NCPAINT, WM_PAINT, WM_RBUTTONUP,
                WM_SETCURSOR, WM_SETFOCUS, WM_SETFONT, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_CHILD,
                WS_CLIPCHILDREN, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_THICKFRAME,
                WS_VISIBLE,
            },
        },
    },
};

use crate::{
    autostart, clipboard,
    config::{AppConfig, AppPaths, ThemeMode},
    db::{self, HistoryDb},
    image_cache::{self, PixelLruCache},
    model::{
        now_local_string, parse_files_json, stable_hash64, CategoryTab, ClipItem, ClipType,
        ImagePixels, ListFilter,
    },
    ocr,
    theme::ThemePalette,
    ui::{
        layout::{
            compute_modal_layout, RectF, LIST_RIGHT_RESIZE_BORDER_DIP, RESIZE_BORDER_DIP,
            TOP_RESIZE_BORDER_DIP,
        },
        lightbox::LightboxState,
        renderer::{D2dRenderer, PrefRenderer},
        settings_ui::{PrefAction, PrefPage, PrefState, PREF_WIN_H, PREF_WIN_W},
        CursorKind, NoteEditorState, UiCommand, UiState,
    },
};

const MAIN_CLASS_NAME: PCWSTR = w!("EcoRustMainWindowClass");
const MAIN_WINDOW_TITLE: PCWSTR = w!("EcoRust 极速原生剪贴板");
const PREF_CLASS_NAME: PCWSTR = w!("EcoRustPrefWindowClass");
const PREF_WINDOW_TITLE: PCWSTR = w!("EcoRust 偏好设置");

const HOTKEY_ID: i32 = 1;
const TRAY_ICON_ID: u32 = 1;
const ID_SEARCH_EDIT: usize = 101;
const ID_NOTE_EDIT: usize = 102;
const SUBCLASS_SEARCH_ID: usize = 1;
const SUBCLASS_NOTE_ID: usize = 2;

const WM_USER_TRAY: u32 = WM_APP + 1;
const WM_USER_SHOW: u32 = WM_APP + 2;
const WM_USER_THUMB_READY: u32 = WM_APP + 3;
const WM_USER_LIGHTBOX_READY: u32 = WM_APP + 4;
const WM_USER_OCR_DONE: u32 = WM_APP + 5;
const WM_USER_EDIT_KEY: u32 = WM_APP + 6;
const WM_USER_EDIT_FOCUS: u32 = WM_APP + 7;
const WM_USER_NOTE_KEY: u32 = WM_APP + 8;
const WM_USER_EDIT_HOVER: u32 = WM_APP + 9;

const TIMER_IDLE_RECLAIM: usize = 1;
const TIMER_TOAST: usize = 2;
const TIMER_SCREENSHOT: usize = 3;
const TIMER_SEARCH_DEBOUNCE: usize = 4;
const TIMER_FOCUS_GUARD: usize = 5;

const TRAY_CMD_OPEN: u32 = 1001;
const TRAY_CMD_SETTINGS: u32 = 1002;
const TRAY_CMD_AUTOSTART: u32 = 1003;
const TRAY_CMD_EXIT: u32 = 1004;

const ES_AUTOHSCROLL_RAW: u32 = 0x0080;
const EN_CHANGE_RAW: u16 = 0x0300;
const EM_SETSEL_RAW: u32 = 0x00B1;
const VK_PROCESSKEY_RAW: u32 = 0xE5;

const INITIAL_PAGE_SIZE: usize = 150;
const PAGE_STEP: usize = 120;
const PIXEL_CACHE_MAX_ENTRIES: usize = 48;
const PIXEL_CACHE_MAX_BYTES: usize = 24 * 1024 * 1024;
const SELF_WRITE_GUARD_MS: u64 = 600;

const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;

#[link(name = "user32")]
extern "system" {
    fn PrintWindow(hwnd: HWND, hdc_blt: HDC, n_flags: u32) -> BOOL;
}

/// 应用启动运行参数（供 `main.rs` 传入命令行开关）。
pub struct RunOptions {
    pub show_on_start: bool,
    pub screenshot_out: Option<PathBuf>,
    pub initial_tab: Option<String>,
    pub open_settings_on_start: bool,
}

struct ComGuard {
    active: bool,
}

impl ComGuard {
    fn init_sta() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self { active: hr.is_ok() }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.active {
            unsafe { CoUninitialize() };
        }
    }
}

struct GdiResources {
    search_bg_brush: HBRUSH,
    modal_bg_brush: HBRUSH,
    edit_font: HFONT,
}

impl GdiResources {
    fn new(palette: &ThemePalette, dpi: u32, font_scale: f32) -> Self {
        unsafe {
            Self {
                search_bg_brush: CreateSolidBrush(palette.edit_bg_colorref),
                modal_bg_brush: CreateSolidBrush(palette.modal_edit_bg_colorref),
                edit_font: create_ui_font(dpi, font_scale),
            }
        }
    }

    fn rebuild_brushes(&mut self, palette: &ThemePalette) {
        unsafe {
            if !self.search_bg_brush.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.search_bg_brush.0));
            }
            if !self.modal_bg_brush.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.modal_bg_brush.0));
            }
            self.search_bg_brush = CreateSolidBrush(palette.edit_bg_colorref);
            self.modal_bg_brush = CreateSolidBrush(palette.modal_edit_bg_colorref);
        }
    }

    fn replace_font(&mut self, dpi: u32, font_scale: f32) -> HFONT {
        let new_font = unsafe { create_ui_font(dpi, font_scale) };
        std::mem::replace(&mut self.edit_font, new_font)
    }
}

impl Drop for GdiResources {
    fn drop(&mut self) {
        unsafe {
            if !self.search_bg_brush.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.search_bg_brush.0));
            }
            if !self.modal_bg_brush.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.modal_bg_brush.0));
            }
            if !self.edit_font.0.is_null() {
                let _ = DeleteObject(HGDIOBJ(self.edit_font.0));
            }
        }
    }
}

unsafe fn create_ui_font(dpi: u32, font_scale: f32) -> HFONT {
    let px = -((12.5 * font_scale.clamp(0.85, 1.35) * (dpi as f32) / 96.0).round() as i32);
    CreateFontW(
        px,
        0,
        0,
        0,
        400, // FW_NORMAL
        0,
        0,
        0,
        1, // DEFAULT_CHARSET
        0,
        0,
        5, // CLEARTYPE_QUALITY
        0,
        w!("Microsoft YaHei UI"),
    )
}

enum ThumbRequest {
    CardThumb {
        id: String,
        generation: u64,
        image_path: PathBuf,
        thumbs_dir: PathBuf,
        max_w: u32,
        max_h: u32,
        long_screenshot: bool,
    },
    LightboxFull {
        id: String,
        image_path: PathBuf,
        max_w: u32,
        max_h: u32,
    },
}

enum ThumbResult {
    CardThumb {
        id: String,
        generation: u64,
        pixels: Option<ImagePixels>,
    },
    LightboxFull {
        id: String,
        result: Result<ImagePixels, String>,
    },
}

struct OcrRequest {
    id: String,
    image_path: PathBuf,
    manual: bool,
}

struct OcrResult {
    id: String,
    text: Result<String, String>,
    manual: bool,
}

struct AppState {
    hwnd: HWND,
    paths: AppPaths,
    cfg: AppConfig,
    palette: ThemePalette,
    db: HistoryDb,
    renderer: D2dRenderer,
    pixel_cache: PixelLruCache,
    gdi: GdiResources,
    tray_icon_handle: HICON,
    tray_added: bool,
    dpi: u32,
    pixel_w: u32,
    pixel_h: u32,
    visible: bool,
    dirty_data: bool,
    tracking_mouse: bool,
    cursor_kind: CursorKind,
    last_self_seq: u32,
    last_self_write: Option<(ClipType, i64, Instant)>,
    prev_foreground: Option<HWND>,
    suppress_deactivate_until: Option<Instant>,
    screenshot_out: Option<PathBuf>,
    start_instant: Instant,
    state: UiState,
    thumb_generation: u64,
    in_flight_thumbs: HashSet<String>,
    thumb_tx: Sender<ThumbRequest>,
    thumb_rx: Receiver<ThumbResult>,
    ocr_tx: Sender<OcrRequest>,
    ocr_rx: Receiver<OcrResult>,
}

/// 独立 `680×510` 偏好设置窗口运行时（打开时创建，关闭即销毁，零常驻 GPU/RAM）。
struct PrefWindowRuntime {
    hwnd: HWND,
    dpi: u32,
    pixel_w: u32,
    pixel_h: u32,
    tracking_mouse: bool,
    cursor_kind: CursorKind,
    ui: PrefState,
    renderer: PrefRenderer,
}

/// 不可变外层窗口壳：`GWLP_USERDATA` 仅持 `*const AppWindow`，彻底消除重入 aliasing UB。
struct AppWindow {
    hinst: HINSTANCE,
    hwnd: HWND,
    search_edit: HWND,
    note_edit: HWND,
    pref_hwnd: Cell<HWND>,
    pref_runtime: RefCell<Option<PrefWindowRuntime>>,
    taskbar_created_msg: u32,
    screenshot_mode: bool,
    in_tray_menu: Cell<bool>,
    suppress_edit_change: Cell<bool>,
    search_ime_composing: Cell<bool>,
    note_ime_composing: Cell<bool>,
    search_edit_tracking: Cell<bool>,
    placeholder_colorref: Cell<COLORREF>,
    cleaned_up: Cell<bool>,
    screenshot_error: RefCell<Option<String>>,
    state: RefCell<AppState>,
}

/// 启动 EcoRust 原生 GUI 主循环。
pub fn run(paths: AppPaths, mut cfg: AppConfig, opts: RunOptions) -> Result<(), String> {
    cfg.clamp();
    let screenshot_mode = opts.screenshot_out.is_some();

    // 单实例锁：二次启动授权前台权限后直接唤醒已运行实例
    let _instance_guard = if !screenshot_mode {
        match autostart::acquire_single_instance()? {
            Some(guard) => Some(guard),
            None => {
                unsafe {
                    if let Ok(existing) = FindWindowW(MAIN_CLASS_NAME, PCWSTR::null()) {
                        let mut pid = 0u32;
                        GetWindowThreadProcessId(existing, Some(&mut pid));
                        if pid != 0 {
                            let _ = AllowSetForegroundWindow(pid);
                        }
                        let _ = PostMessageW(existing, WM_USER_SHOW, WPARAM(0), LPARAM(0));
                    }
                }
                return Ok(());
            }
        }
    } else {
        None
    };

    // PerMonitorV2 HiDPI 感知
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // COM 必须在所有 D2D/DWrite 对象之前声明，保证析构时最后释放
    let _com_guard = ComGuard::init_sta();

    let db = HistoryDb::open(&paths.db_path)?;
    cfg.auto_start = autostart::is_autostart_enabled();

    let system_dark = autostart::system_prefers_dark();
    let palette = ThemePalette::resolve(cfg.theme, cfg.ui_style, system_dark);
    let renderer = D2dRenderer::new(cfg.font_scale)?;

    let hmod = unsafe { GetModuleHandleW(PCWSTR::null()) }
        .map_err(|e| format!("GetModuleHandleW 失败: {e}"))?;
    let hinst = HINSTANCE(hmod.0);

    let icon_handle = load_app_icon(hinst);
    let arrow_cursor = unsafe { LoadCursorW(HINSTANCE::default(), IDC_ARROW) }.unwrap_or_default();

    // 注册主浮窗类
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(main_wnd_proc),
        hInstance: hinst,
        hIcon: icon_handle,
        hIconSm: icon_handle,
        hCursor: arrow_cursor,
        hbrBackground: HBRUSH::default(),
        lpszClassName: MAIN_CLASS_NAME,
        ..Default::default()
    };
    unsafe {
        if RegisterClassExW(&wc) == 0 {
            return Err("RegisterClassExW 注册主窗口类失败".to_string());
        }
    }

    // 注册独立 680×510 偏好设置窗口类
    let pref_wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(pref_wnd_proc),
        hInstance: hinst,
        hIcon: icon_handle,
        hIconSm: icon_handle,
        hCursor: arrow_cursor,
        hbrBackground: HBRUSH::default(),
        lpszClassName: PREF_CLASS_NAME,
        ..Default::default()
    };
    unsafe {
        if RegisterClassExW(&pref_wc) == 0 {
            return Err("RegisterClassExW 注册偏好设置窗口类失败".to_string());
        }
    }

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            MAIN_CLASS_NAME,
            MAIN_WINDOW_TITLE,
            WS_POPUP | WS_THICKFRAME | WS_CLIPCHILDREN,
            0,
            0,
            cfg.window_width,
            cfg.window_height,
            HWND::default(),
            HMENU::default(),
            hinst,
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW 失败: {e}"))?;

    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let init_px_w = dip_to_px(cfg.window_width as f32, dpi);
    let init_px_h = dip_to_px(cfg.window_height as f32, dpi);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            init_px_w,
            init_px_h,
            SWP_NOMOVE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }

    apply_dwm_attributes(hwnd, palette.is_dark);

    let gdi = GdiResources::new(&palette, dpi, cfg.font_scale);
    let search_edit = create_child_edit(hwnd, hinst, ID_SEARCH_EDIT, gdi.edit_font, true)?;
    let note_edit = create_child_edit(hwnd, hinst, ID_NOTE_EDIT, gdi.edit_font, false)?;

    let (thumb_tx, thumb_rx) = spawn_thumb_worker(hwnd);
    let (ocr_tx, ocr_rx) = spawn_ocr_worker(hwnd);
    let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };

    let mut rc = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut rc);
    }
    let px_w = (rc.right - rc.left).max(1) as u32;
    let px_h = (rc.bottom - rc.top).max(1) as u32;
    let dip_w = px_to_dip(px_w as i32, dpi);
    let dip_h = px_to_dip(px_h as i32, dpi);

    let open_settings_on_start = opts.open_settings_on_start
        || opts
            .initial_tab
            .as_deref()
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("settings"));
    let initial_pref_page = opts
        .initial_tab
        .as_deref()
        .and_then(PrefPage::from_cli_str)
        .unwrap_or(PrefPage::Clipboard);

    let mut ui_state = UiState::new(dip_w, dip_h);
    ui_state.font_scale = cfg.font_scale;
    ui_state.ui_style = cfg.ui_style;
    ui_state.dpi_scale = (dpi.max(96) as f32) / 96.0;
    if !open_settings_on_start {
        if let Some(tab_str) = opts.initial_tab.as_deref() {
            match tab_str.trim().to_ascii_lowercase().as_str() {
                "text" => ui_state.tab = CategoryTab::Text,
                "image" => ui_state.tab = CategoryTab::Image,
                "files" | "file" => ui_state.tab = CategoryTab::Files,
                "favorite" | "fav" => ui_state.tab = CategoryTab::Favorite,
                _ => ui_state.tab = CategoryTab::All,
            }
        }
    }

    let placeholder_colorref = palette.text_muted_colorref;
    let app_win = Box::new(AppWindow {
        hinst,
        hwnd,
        search_edit,
        note_edit,
        pref_hwnd: Cell::new(HWND::default()),
        pref_runtime: RefCell::new(None),
        taskbar_created_msg,
        screenshot_mode,
        in_tray_menu: Cell::new(false),
        suppress_edit_change: Cell::new(false),
        search_ime_composing: Cell::new(false),
        note_ime_composing: Cell::new(false),
        search_edit_tracking: Cell::new(false),
        placeholder_colorref: Cell::new(placeholder_colorref),
        cleaned_up: Cell::new(false),
        screenshot_error: RefCell::new(None),
        state: RefCell::new(AppState {
            hwnd,
            paths,
            cfg,
            palette,
            db,
            renderer,
            pixel_cache: PixelLruCache::new(PIXEL_CACHE_MAX_ENTRIES, PIXEL_CACHE_MAX_BYTES),
            gdi,
            tray_icon_handle: icon_handle,
            tray_added: false,
            dpi,
            pixel_w: px_w,
            pixel_h: px_h,
            visible: false,
            dirty_data: true,
            tracking_mouse: false,
            cursor_kind: CursorKind::Arrow,
            last_self_seq: 0,
            last_self_write: None,
            prev_foreground: None,
            suppress_deactivate_until: None,
            screenshot_out: opts.screenshot_out,
            start_instant: Instant::now(),
            state: ui_state,
            thumb_generation: 1,
            in_flight_thumbs: HashSet::new(),
            thumb_tx,
            thumb_rx,
            ocr_tx,
            ocr_rx,
        }),
    });

    let win_ptr: *const AppWindow = &*app_win;
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, win_ptr as isize);
        let _ = SetWindowSubclass(
            search_edit,
            Some(search_edit_subclass_proc),
            SUBCLASS_SEARCH_ID,
            win_ptr as usize,
        );
        let _ = SetWindowSubclass(
            note_edit,
            Some(note_edit_subclass_proc),
            SUBCLASS_NOTE_ID,
            win_ptr as usize,
        );
    }

    if !screenshot_mode {
        app_win.add_tray_icon();
        let _ = app_win.register_global_hotkey();
        let _ = clipboard::register_listener(hwnd);
    }

    if screenshot_mode && open_settings_on_start {
        // `--screenshot <out.png> --settings` 模式：直接打开并截取独立 680×510 偏好设置窗
        app_win.open_settings_window(Some(initial_pref_page));
        unsafe {
            SetTimer(hwnd, TIMER_SCREENSHOT, 120, None);
        }
    } else if opts.show_on_start || screenshot_mode {
        app_win.sync_child_edits();
        app_win.show_window(screenshot_mode);
        if open_settings_on_start {
            app_win.open_settings_window(Some(initial_pref_page));
        }
        if screenshot_mode {
            let no_pending_thumbs = app_win
                .state
                .try_borrow()
                .map(|a| a.in_flight_thumbs.is_empty())
                .unwrap_or(true);
            let timeout_ms = if no_pending_thumbs { 80 } else { 2500 };
            unsafe {
                SetTimer(hwnd, TIMER_SCREENSHOT, timeout_ms, None);
            }
        }
    } else if open_settings_on_start {
        app_win.open_settings_window(Some(initial_pref_page));
    } else {
        clipboard::trim_working_set();
    }

    let mut msg = MSG::default();
    unsafe {
        loop {
            let ret = GetMessageW(&mut msg, HWND::default(), 0, 0).0;
            if ret <= 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    let screenshot_err = app_win.screenshot_error.borrow_mut().take();
    app_win.cleanup_on_destroy();
    drop(app_win);

    if let Some(err) = screenshot_err {
        return Err(err);
    }
    Ok(())
}

impl AppState {
    fn now_ms(&self) -> u64 {
        self.start_instant.elapsed().as_millis() as u64
    }

    fn compute_show_rect(&self, center_primary: bool) -> (i32, i32, i32, i32) {
        let saved_pos = match (self.cfg.window_x, self.cfg.window_y) {
            (Some(x), Some(y)) => Some((x, y)),
            _ => None,
        };

        let anchor_pt = if center_primary {
            POINT { x: 0, y: 0 }
        } else if let Some((sx, sy)) = saved_pos {
            let est_w = dip_to_px(self.cfg.window_width as f32, self.dpi);
            let est_h = dip_to_px(self.cfg.window_height as f32, self.dpi);
            POINT {
                x: sx + est_w / 2,
                y: sy + est_h / 2,
            }
        } else {
            let mut cur = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut cur);
            }
            cur
        };

        let (work, target_dpi) = monitor_work_area_and_dpi(anchor_pt, self.dpi);
        let w = dip_to_px(self.cfg.window_width as f32, target_dpi);
        let h = dip_to_px(self.cfg.window_height as f32, target_dpi);
        let work_w = (work.right - work.left).max(400);
        let work_h = (work.bottom - work.top).max(480);
        let clamped_w = w.min(work_w - 24);
        let clamped_h = h.min(work_h - 24);

        let (raw_x, raw_y) = if center_primary {
            (
                work.left + (work_w - clamped_w) / 2,
                work.top + (work_h - clamped_h) / 2,
            )
        } else if let Some((sx, sy)) = saved_pos {
            (sx, sy)
        } else {
            (anchor_pt.x - clamped_w / 2, anchor_pt.y - 36)
        };

        let x = raw_x.clamp(work.left + 8, (work.right - clamped_w - 8).max(work.left + 8));
        let y = raw_y.clamp(work.top + 8, (work.bottom - clamped_h - 8).max(work.top + 8));
        (x, y, clamped_w, clamped_h)
    }

    fn persist_window_bounds(&mut self) {
        if self.screenshot_out.is_some() {
            return;
        }
        let mut wr = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut wr) }.is_ok() {
            let w_px = (wr.right - wr.left).max(1);
            let h_px = (wr.bottom - wr.top).max(1);
            self.cfg.window_x = Some(wr.left);
            self.cfg.window_y = Some(wr.top);
            self.cfg.window_width = px_to_dip(w_px, self.dpi).round() as i32;
            self.cfg.window_height = px_to_dip(h_px, self.dpi).round() as i32;
            self.cfg.clamp();
            let _ = self.cfg.save(&self.paths.config_path);
        }
    }

    fn reload_list(&mut self, reset_scroll: bool, refresh_counts: bool) {
        self.dirty_data = false;
        self.state.loading_more = false;
        let limit = if reset_scroll {
            INITIAL_PAGE_SIZE
        } else {
            self.state.items.len().max(INITIAL_PAGE_SIZE)
        };
        let filter = ListFilter {
            tab: self.state.tab,
            query: self.state.query.clone(),
            limit: limit + 1,
            offset: 0,
        };
        if let Ok(mut items) = self.db.query_list(&filter) {
            let has_more = items.len() > limit;
            if has_more {
                items.truncate(limit);
            }
            self.state.total_filtered = if has_more {
                items.len() + 1
            } else {
                items.len()
            };
            self.state.items = items;
        }
        if refresh_counts {
            if let Ok(counts) = self.db.group_counts() {
                self.state.counts = counts;
            }
        }
        if reset_scroll {
            self.state.scroll_y = 0.0;
        }
        if self.state.items.is_empty() {
            self.state.selected_index = None;
        } else {
            let cur = self.state.selected_index.unwrap_or(0);
            self.state.selected_index = Some(cur.min(self.state.items.len() - 1));
        }
        if self.visible {
            self.request_visible_thumbs();
        }
    }

    fn load_more_items(&mut self) {
        if self.state.loading_more || self.state.items.len() >= self.state.total_filtered {
            return;
        }
        self.state.loading_more = true;
        let filter = ListFilter {
            tab: self.state.tab,
            query: self.state.query.clone(),
            limit: PAGE_STEP + 1,
            offset: self.state.items.len(),
        };
        if let Ok(mut more) = self.db.query_list(&filter) {
            let has_more = more.len() > PAGE_STEP;
            if has_more {
                more.truncate(PAGE_STEP);
            }
            self.state.items.extend(more);
            self.state.total_filtered = if has_more {
                self.state.items.len() + 1
            } else {
                self.state.items.len()
            };
        }
        self.state.loading_more = false;
        if self.visible {
            self.request_visible_thumbs();
        }
    }

    fn request_visible_thumbs(&mut self) {
        if !self.visible {
            return;
        }
        let targets = self.state.visible_image_targets(&self.cfg);
        let body_w_dip = (self.state.viewport_w - 44.0).max(200.0);
        let body_h_dip = (self.cfg.card_thumb_height as f32).clamp(96.0, 220.0);
        let max_w = (dip_to_px(body_w_dip, self.dpi) as u32).clamp(240, 1280);
        let max_h = (dip_to_px(body_h_dip, self.dpi) as u32).clamp(96, 720);
        let generation = self.thumb_generation;

        for (id, value, orig_w, orig_h) in targets {
            if self.pixel_cache.get(&id).is_some() || self.in_flight_thumbs.contains(&id) {
                continue;
            }
            let Some(image_path) = db::resolve_safe_image_path(&self.paths.images_dir, &value) else {
                continue;
            };
            let long_screenshot =
                orig_w > 0 && orig_h > 0 && (orig_h as f32) / (orig_w as f32) > 2.2;
            let req_max_h = if long_screenshot {
                (max_w.saturating_mul(4)).clamp(960, 2880)
            } else {
                max_h
            };
            self.in_flight_thumbs.insert(id.clone());
            let _ = self.thumb_tx.send(ThumbRequest::CardThumb {
                id,
                generation,
                image_path,
                thumbs_dir: self.paths.thumbs_dir.clone(),
                max_w,
                max_h: req_max_h,
                long_screenshot,
            });
        }
    }

    fn paint_now(&mut self) -> bool {
        let now_ms = self.now_ms();
        self.renderer
            .render(
                self.hwnd,
                self.pixel_w,
                self.pixel_h,
                self.dpi,
                &mut self.state,
                &self.cfg,
                &self.palette,
                &mut self.pixel_cache,
                now_ms,
            )
            .unwrap_or(false)
    }
}

impl AppWindow {
    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn invalidate_pref(&self) {
        let ph = self.pref_hwnd.get();
        if !ph.0.is_null() {
            unsafe {
                let _ = InvalidateRect(ph, None, false);
            }
        }
    }

    fn is_visible(&self) -> bool {
        self.state.try_borrow().map(|a| a.visible).unwrap_or(false)
    }

    fn add_tray_icon(&self) {
        let icon_handle = {
            let Ok(app) = self.state.try_borrow() else {
                return;
            };
            app.tray_icon_handle
        };
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_USER_TRAY,
            hIcon: icon_handle,
            ..Default::default()
        };
        copy_wide_fixed("EcoRust 极速原生剪贴板", &mut nid.szTip);
        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
        if let Ok(mut app) = self.state.try_borrow_mut() {
            app.tray_added = added;
        }
    }

    fn remove_tray_icon(&self) {
        let was_added = {
            let Ok(mut app) = self.state.try_borrow_mut() else {
                return;
            };
            let prev = app.tray_added;
            app.tray_added = false;
            prev
        };
        if !was_added {
            return;
        }
        let nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ICON_ID,
            ..Default::default()
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }

    fn register_global_hotkey(&self) -> bool {
        let spec = {
            let Ok(app) = self.state.try_borrow() else {
                return false;
            };
            app.cfg.hotkey.clone()
        };
        let (mods, vk) = parse_hotkey(&spec);
        let ok = unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_ID);
            RegisterHotKey(self.hwnd, HOTKEY_ID, mods, vk).is_ok()
        };
        if let Ok(mut app) = self.state.try_borrow_mut() {
            app.state.hotkey_registered = ok;
        }
        ok
    }

    /// 幂等清理窗口级系统资源（含独立偏好设置窗口与焦点守卫定时器）。
    fn cleanup_on_destroy(&self) {
        if self.cleaned_up.replace(true) {
            return;
        }
        self.close_settings_window();
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_FOCUS_GUARD);
            let _ = KillTimer(self.hwnd, TIMER_IDLE_RECLAIM);
            let _ = KillTimer(self.hwnd, TIMER_TOAST);
            let _ = KillTimer(self.hwnd, TIMER_SCREENSHOT);
            let _ = KillTimer(self.hwnd, TIMER_SEARCH_DEBOUNCE);
        }
        if !self.screenshot_mode {
            self.remove_tray_icon();
            unsafe {
                let _ = UnregisterHotKey(self.hwnd, HOTKEY_ID);
            }
            clipboard::unregister_listener(self.hwnd);
        }
        unsafe {
            let _ = RemoveWindowSubclass(
                self.search_edit,
                Some(search_edit_subclass_proc),
                SUBCLASS_SEARCH_ID,
            );
            let _ = RemoveWindowSubclass(
                self.note_edit,
                Some(note_edit_subclass_proc),
                SUBCLASS_NOTE_ID,
            );
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
        }
    }

    fn apply_theme_resources(&self) {
        let is_dark = {
            let Ok(mut app) = self.state.try_borrow_mut() else {
                return;
            };
            let pal = app.palette;
            app.gdi.rebuild_brushes(&pal);
            self.placeholder_colorref.set(pal.text_muted_colorref);
            pal.is_dark
        };
        apply_dwm_attributes(self.hwnd, is_dark);
        let ph = self.pref_hwnd.get();
        if !ph.0.is_null() {
            apply_dwm_attributes(ph, is_dark);
        }
        unsafe {
            let _ = InvalidateRect(self.search_edit, None, true);
            let _ = InvalidateRect(self.note_edit, None, true);
        }
    }

    fn rebuild_and_apply_edit_font(&self) {
        let (new_font, old_font) = {
            let Ok(mut app) = self.state.try_borrow_mut() else {
                return;
            };
            let dpi = app.dpi;
            let fs = app.cfg.font_scale;
            let old = app.gdi.replace_font(dpi, fs);
            (app.gdi.edit_font, old)
        };
        unsafe {
            SendMessageW(
                self.search_edit,
                WM_SETFONT,
                WPARAM(new_font.0 as usize),
                LPARAM(1),
            );
            SendMessageW(
                self.note_edit,
                WM_SETFONT,
                WPARAM(new_font.0 as usize),
                LPARAM(1),
            );
            if !old_font.0.is_null() && old_font != new_font {
                let _ = DeleteObject(HGDIOBJ(old_font.0));
            }
        }
    }

    fn sync_child_edits(&self) {
        let plan = {
            let Ok(app) = self.state.try_borrow() else {
                return;
            };
            let dpi = app.dpi;
            if app.state.note_editor.is_some() {
                let m = compute_modal_layout(
                    app.state.viewport_w,
                    app.state.viewport_h,
                    true,
                    app.cfg.font_scale,
                );
                (false, Some(m.note_edit_rect), false, dpi)
            } else if app.state.has_blocking_overlay() {
                (false, None, app.visible, dpi)
            } else {
                let m = app.state.metrics();
                (true, Some(m.search_edit_rect), false, dpi)
            }
        };

        let (show_search, edit_rect, focus_main, dpi) = plan;
        unsafe {
            if show_search {
                let _ = ShowWindow(self.note_edit, SW_HIDE);
                if let Some(r) = edit_rect {
                    move_child_dip(self.search_edit, r, dpi);
                }
                let _ = ShowWindow(self.search_edit, SW_SHOW);
            } else if let Some(r) = edit_rect {
                let _ = ShowWindow(self.search_edit, SW_HIDE);
                self.search_edit_tracking.set(false);
                move_child_dip(self.note_edit, r, dpi);
                let _ = ShowWindow(self.note_edit, SW_SHOW);
            } else {
                let _ = ShowWindow(self.search_edit, SW_HIDE);
                self.search_edit_tracking.set(false);
                let _ = ShowWindow(self.note_edit, SW_HIDE);
                if focus_main {
                    let _ = SetFocus(self.hwnd);
                }
            }
        }
    }

    fn show_toast(&self, msg: impl Into<String>) {
        let text = msg.into();
        {
            let Ok(mut app) = self.state.try_borrow_mut() else {
                return;
            };
            let now = app.now_ms();
            app.state.set_toast(text, now);
        }
        unsafe {
            SetTimer(self.hwnd, TIMER_TOAST, 250, None);
        }
        self.invalidate();
    }

    // ==================== 独立 680×510 偏好设置窗口管理 ====================

    fn open_settings_window(&self, initial_page: Option<PrefPage>) {
        unsafe {
            let _ = ReleaseCapture();
        }
        // 确保历史统计为最新真实数据（即使直接从托盘打开设置）
        if let Ok(mut app) = self.state.try_borrow_mut() {
            if app.dirty_data || app.state.counts.all == 0 {
                if let Ok(counts) = app.db.group_counts() {
                    app.state.counts = counts;
                }
            }
        }

        let existing = self.pref_hwnd.get();
        if !existing.0.is_null() && unsafe { IsWindow(existing).as_bool() } {
            if let Some(pg) = initial_page {
                if let Ok(mut guard) = self.pref_runtime.try_borrow_mut() {
                    if let Some(rt) = guard.as_mut() {
                        rt.ui.page = pg;
                        rt.ui.scroll_y = 0.0;
                    }
                }
            }
            unsafe {
                let _ = ShowWindow(existing, SW_SHOW);
            }
            force_foreground_window(existing);
            self.invalidate_pref();
            return;
        }

        let (is_dark, font_scale, fallback_dpi) = {
            let Ok(app) = self.state.try_borrow() else {
                return;
            };
            (app.palette.is_dark, app.cfg.font_scale, app.dpi)
        };

        let anchor = if self.screenshot_mode {
            POINT { x: 0, y: 0 }
        } else {
            let mut cur = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut cur);
            }
            cur
        };
        let (work, mon_dpi) = monitor_work_area_and_dpi(anchor, fallback_dpi);
        let init_w = dip_to_px(PREF_WIN_W, mon_dpi);
        let init_h = dip_to_px(PREF_WIN_H, mon_dpi);
        let work_w = (work.right - work.left).max(init_w);
        let work_h = (work.bottom - work.top).max(init_h);
        let x = work.left + (work_w - init_w) / 2;
        let y = work.top + (work_h - init_h) / 2;

        let Ok(pref_hwnd) = (unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST,
                PREF_CLASS_NAME,
                PREF_WINDOW_TITLE,
                WS_POPUP | WS_THICKFRAME | WS_CLIPCHILDREN,
                x,
                y,
                init_w,
                init_h,
                HWND::default(),
                HMENU::default(),
                self.hinst,
                None,
            )
        }) else {
            return;
        };

        let actual_dpi = unsafe { GetDpiForWindow(pref_hwnd) }.max(96);
        let exact_w = dip_to_px(PREF_WIN_W, actual_dpi);
        let exact_h = dip_to_px(PREF_WIN_H, actual_dpi);
        let exact_x = work.left + (work_w - exact_w) / 2;
        let exact_y = work.top + (work_h - exact_h) / 2;
        unsafe {
            let _ = SetWindowPos(
                pref_hwnd,
                HWND_TOPMOST,
                exact_x,
                exact_y,
                exact_w,
                exact_h,
                SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }

        // Win11 真·立体桌面阴影 + 圆角 + 深浅主题同步
        apply_dwm_attributes(pref_hwnd, is_dark);

        let renderer_res = self
            .state
            .try_borrow()
            .map_err(|_| "获取主渲染器工厂失败".to_string())
            .and_then(|app| app.renderer.create_pref_renderer(font_scale));
        let Ok(renderer) = renderer_res else {
            unsafe {
                let _ = DestroyWindow(pref_hwnd);
            }
            return;
        };

        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(pref_hwnd, &mut rc);
        }
        let pw = (rc.right - rc.left).max(1) as u32;
        let ph = (rc.bottom - rc.top).max(1) as u32;
        let dip_w = px_to_dip(pw as i32, actual_dpi);
        let dip_h = px_to_dip(ph as i32, actual_dpi);

        let runtime = PrefWindowRuntime {
            hwnd: pref_hwnd,
            dpi: actual_dpi,
            pixel_w: pw,
            pixel_h: ph,
            tracking_mouse: false,
            cursor_kind: CursorKind::Arrow,
            ui: PrefState::new(dip_w, dip_h, initial_page.unwrap_or(PrefPage::Clipboard)),
            renderer,
        };

        *self.pref_runtime.borrow_mut() = Some(runtime);
        self.pref_hwnd.set(pref_hwnd);

        let win_ptr: *const AppWindow = self;
        set_window_cloaked(pref_hwnd, true);
        unsafe {
            SetWindowLongPtrW(pref_hwnd, GWLP_USERDATA, win_ptr as isize);
            let _ = ShowWindow(pref_hwnd, SW_SHOW);
        }
        // 在隐身（Cloak）态下先同步绘完首帧再显影，彻底消除弹出瞬间的白屏闪烁
        self.paint_pref_window();
        unsafe {
            let _ = ValidateRect(pref_hwnd, None);
        }
        set_window_cloaked(pref_hwnd, false);
        force_foreground_window(pref_hwnd);
        unsafe {
            let _ = SetFocus(pref_hwnd);
        }
    }

    fn close_settings_window(&self) {
        let ph = self.pref_hwnd.get();
        if !ph.0.is_null() {
            unsafe {
                let _ = DestroyWindow(ph);
            }
        }
    }

    fn paint_pref_window(&self) {
        let Ok(mut pref_guard) = self.pref_runtime.try_borrow_mut() else {
            return;
        };
        let Some(rt) = pref_guard.as_mut() else {
            return;
        };
        let Ok(app) = self.state.try_borrow() else {
            return;
        };
        let _ = rt.renderer.render(
            rt.hwnd,
            rt.pixel_w,
            rt.pixel_h,
            rt.dpi,
            &rt.ui,
            &app.cfg,
            &app.palette,
            app.state.counts,
            app.state.hotkey_registered,
            &app.paths.data_dir,
        );
    }

    fn apply_pref_action(&self, action: PrefAction) {
        match action {
            PrefAction::ClosePref => {
                self.close_settings_window();
                return;
            }
            PrefAction::SwitchPage(_) => {
                self.invalidate_pref();
                return;
            }
            PrefAction::OpenDataDir => {
                let dir_str = {
                    let Ok(mut app) = self.state.try_borrow_mut() else {
                        return;
                    };
                    app.suppress_deactivate_until =
                        Some(Instant::now() + Duration::from_millis(800));
                    app.paths.data_dir.to_string_lossy().into_owned()
                };
                let wide = to_wide(&dir_str);
                unsafe {
                    ShellExecuteW(
                        self.hwnd,
                        w!("open"),
                        PCWSTR(wide.as_ptr()),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        SW_SHOWNORMAL,
                    );
                }
                return;
            }
            _ => {}
        }

        let mut theme_or_style_changed = false;
        let mut font_scale_changed = false;
        let mut thumb_height_changed = false;
        let mut hotkey_changed = false;
        let mut autostart_changed: Option<bool> = None;

        if let Ok(mut guard) = self.state.try_borrow_mut() {
            let app = &mut *guard;
            match action {
                PrefAction::SetPasteTrigger(t) => app.cfg.paste_trigger = t,
                PrefAction::SetMaxPreviewLines(lines) => {
                    app.cfg.max_preview_lines = lines.clamp(2, 5);
                }
                PrefAction::SetThumbHeight(h) => {
                    if app.cfg.card_thumb_height != h {
                        app.cfg.card_thumb_height = h;
                        thumb_height_changed = true;
                    }
                }
                PrefAction::ToggleBackTopOnShow => {
                    app.cfg.back_top_on_show = !app.cfg.back_top_on_show;
                }
                PrefAction::ToggleAutoFocusSearch => {
                    app.cfg.auto_focus_search = !app.cfg.auto_focus_search;
                }
                PrefAction::ToggleDeleteConfirm => {
                    app.cfg.delete_confirm = !app.cfg.delete_confirm;
                }
                PrefAction::ToggleAutoSort => {
                    app.cfg.auto_sort = !app.cfg.auto_sort;
                }
                PrefAction::ToggleOcrEnabled => {
                    app.cfg.ocr_enabled = !app.cfg.ocr_enabled;
                }
                PrefAction::ToggleClearSearchOnShow => {
                    app.cfg.clear_search_on_show = !app.cfg.clear_search_on_show;
                }
                PrefAction::SetUiStyle(style) => {
                    if app.cfg.ui_style != style {
                        app.cfg.ui_style = style;
                        app.state.ui_style = style;
                        theme_or_style_changed = true;
                    }
                }
                PrefAction::SetTheme(mode) => {
                    if app.cfg.theme != mode {
                        app.cfg.theme = mode;
                        theme_or_style_changed = true;
                    }
                }
                PrefAction::SetFontScalePct(pct) => {
                    let next = ((pct as f32) / 100.0).clamp(0.85, 1.35);
                    if (app.cfg.font_scale - next).abs() > 0.005 {
                        app.cfg.font_scale = next;
                        app.state.font_scale = next;
                        font_scale_changed = true;
                    }
                }
                PrefAction::ToggleAutoStart => {
                    app.cfg.auto_start = !app.cfg.auto_start;
                    autostart_changed = Some(app.cfg.auto_start);
                }
                PrefAction::SetHotkey(hk) => {
                    if !app.cfg.hotkey.eq_ignore_ascii_case(hk) || !app.state.hotkey_registered {
                        app.cfg.hotkey = hk.to_string();
                        hotkey_changed = true;
                    }
                }
                PrefAction::ClosePref | PrefAction::SwitchPage(_) | PrefAction::OpenDataDir => {}
            }
            app.cfg.clamp();
            if theme_or_style_changed {
                app.palette = ThemePalette::resolve(
                    app.cfg.theme,
                    app.cfg.ui_style,
                    autostart::system_prefers_dark(),
                );
            }
            let _ = app.cfg.save(&app.paths.config_path);
        }

        if let Some(enabled) = autostart_changed {
            if autostart::set_autostart(enabled).is_err() {
                if let Ok(mut app) = self.state.try_borrow_mut() {
                    app.cfg.auto_start = autostart::is_autostart_enabled();
                    let _ = app.cfg.save(&app.paths.config_path);
                }
            }
        }

        if theme_or_style_changed {
            self.apply_theme_resources();
            self.sync_child_edits();
        }

        if font_scale_changed {
            self.rebuild_and_apply_edit_font();
            self.sync_child_edits();
        }

        if hotkey_changed {
            let _ = self.register_global_hotkey();
        }

        if thumb_height_changed {
            if let Ok(mut guard) = self.state.try_borrow_mut() {
                let app = &mut *guard;
                app.renderer.clear_gpu_bitmaps();
                app.pixel_cache.clear();
                app.in_flight_thumbs.clear();
                app.thumb_generation = app.thumb_generation.wrapping_add(1);
                if app.visible {
                    app.request_visible_thumbs();
                }
            }
        }

        self.invalidate_pref();
        if self.is_visible() {
            self.invalidate();
        }
    }

    fn handle_pref_message(
        &self,
        pref_hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<LRESULT> {
        match msg {
            WM_GETMINMAXINFO => {
                let dpi = self
                    .pref_runtime
                    .try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|r| r.dpi))
                    .unwrap_or(96);
                let pw = dip_to_px(PREF_WIN_W, dpi);
                let ph = dip_to_px(PREF_WIN_H, dpi);
                unsafe {
                    let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                    mmi.ptMinTrackSize.x = pw;
                    mmi.ptMinTrackSize.y = ph;
                    mmi.ptMaxTrackSize.x = pw;
                    mmi.ptMaxTrackSize.y = ph;
                }
                Some(LRESULT(0))
            }
            WM_NCHITTEST => {
                let mut pt = POINT {
                    x: get_x_lparam(lparam),
                    y: get_y_lparam(lparam),
                };
                unsafe {
                    let _ = ScreenToClient(pref_hwnd, &mut pt);
                }
                let drag = {
                    let Ok(pref_guard) = self.pref_runtime.try_borrow() else {
                        return Some(LRESULT(HTCLIENT as isize));
                    };
                    let Some(rt) = pref_guard.as_ref() else {
                        return Some(LRESULT(HTCLIENT as isize));
                    };
                    let Ok(app) = self.state.try_borrow() else {
                        return Some(LRESULT(HTCLIENT as isize));
                    };
                    let x = px_to_dip(pt.x, rt.dpi);
                    let y = px_to_dip(pt.y, rt.dpi);
                    rt.ui
                        .layout(&app.cfg, app.state.hotkey_registered)
                        .is_in_drag_area(x, y)
                };
                Some(LRESULT(if drag {
                    HTCAPTION as isize
                } else {
                    HTCLIENT as isize
                }))
            }
            WM_SIZE => {
                let pw = ((lparam.0 & 0xFFFF) as u32).max(1);
                let ph = (((lparam.0 >> 16) & 0xFFFF) as u32).max(1);
                if let Ok(mut guard) = self.pref_runtime.try_borrow_mut() {
                    if let Some(rt) = guard.as_mut() {
                        rt.pixel_w = pw;
                        rt.pixel_h = ph;
                        rt.ui.viewport_w = px_to_dip(pw as i32, rt.dpi);
                        rt.ui.viewport_h = px_to_dip(ph as i32, rt.dpi);
                        rt.renderer.resize(pw, ph, rt.dpi);
                    }
                }
                self.invalidate_pref();
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                let new_dpi = ((wparam.0 & 0xFFFF) as u32).max(96);
                let suggested = unsafe { *(lparam.0 as *const RECT) };
                if let Ok(mut guard) = self.pref_runtime.try_borrow_mut() {
                    if let Some(rt) = guard.as_mut() {
                        rt.dpi = new_dpi;
                    }
                }
                unsafe {
                    let _ = SetWindowPos(
                        pref_hwnd,
                        HWND_TOPMOST,
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                self.invalidate_pref();
                Some(LRESULT(0))
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                unsafe {
                    let _hdc = BeginPaint(pref_hwnd, &mut ps);
                }
                self.paint_pref_window();
                unsafe {
                    let _ = EndPaint(pref_hwnd, &ps);
                    let _ = ValidateRect(pref_hwnd, None);
                }
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                let hit_code = (lparam.0 & 0xFFFF) as u32;
                if hit_code == HTCLIENT {
                    let kind = self
                        .pref_runtime
                        .try_borrow()
                        .ok()
                        .and_then(|g| g.as_ref().map(|r| r.cursor_kind))
                        .unwrap_or(CursorKind::Arrow);
                    apply_cursor(kind);
                    return Some(LRESULT(1));
                }
                None
            }
            WM_MOUSEMOVE => {
                let (redraw, new_cursor) = {
                    let Ok(mut guard) = self.pref_runtime.try_borrow_mut() else {
                        return Some(LRESULT(0));
                    };
                    let Some(rt) = guard.as_mut() else {
                        return Some(LRESULT(0));
                    };
                    if !rt.tracking_mouse {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: pref_hwnd,
                            dwHoverTime: 0,
                        };
                        unsafe {
                            let _ = TrackMouseEvent(&mut tme);
                        }
                        rt.tracking_mouse = true;
                    }
                    let Ok(app) = self.state.try_borrow() else {
                        return Some(LRESULT(0));
                    };
                    let x = px_to_dip(get_x_lparam(lparam), rt.dpi);
                    let y = px_to_dip(get_y_lparam(lparam), rt.dpi);
                    let (changed, cursor) =
                        rt.ui
                            .on_mouse_move(x, y, &app.cfg, app.state.hotkey_registered);
                    let c_changed = if cursor != rt.cursor_kind {
                        rt.cursor_kind = cursor;
                        Some(cursor)
                    } else {
                        None
                    };
                    (changed, c_changed)
                };
                if let Some(c) = new_cursor {
                    apply_cursor(c);
                }
                if redraw {
                    self.invalidate_pref();
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                let changed = if let Ok(mut guard) = self.pref_runtime.try_borrow_mut() {
                    if let Some(rt) = guard.as_mut() {
                        rt.tracking_mouse = false;
                        rt.cursor_kind = CursorKind::Arrow;
                        rt.ui.on_mouse_leave()
                    } else {
                        false
                    }
                } else {
                    false
                };
                if changed {
                    self.invalidate_pref();
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                unsafe {
                    SetCapture(pref_hwnd);
                }
                let action = {
                    let Ok(mut guard) = self.pref_runtime.try_borrow_mut() else {
                        return Some(LRESULT(0));
                    };
                    let Some(rt) = guard.as_mut() else {
                        return Some(LRESULT(0));
                    };
                    let Ok(app) = self.state.try_borrow() else {
                        return Some(LRESULT(0));
                    };
                    let x = px_to_dip(get_x_lparam(lparam), rt.dpi);
                    let y = px_to_dip(get_y_lparam(lparam), rt.dpi);
                    rt.ui
                        .on_left_down(x, y, &app.cfg, app.state.hotkey_registered)
                };
                if let Some(act) = action {
                    self.apply_pref_action(act);
                } else {
                    self.invalidate_pref();
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let changed = if let Ok(mut guard) = self.pref_runtime.try_borrow_mut() {
                    guard.as_mut().is_some_and(|rt| rt.ui.on_left_up())
                } else {
                    false
                };
                if changed {
                    self.invalidate_pref();
                }
                Some(LRESULT(0))
            }
            WM_CAPTURECHANGED => {
                let changed = if let Ok(mut guard) = self.pref_runtime.try_borrow_mut() {
                    guard.as_mut().is_some_and(|rt| rt.ui.on_left_up())
                } else {
                    false
                };
                if changed {
                    self.invalidate_pref();
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) as u16) as i16 as i32;
                let changed = {
                    let Ok(mut guard) = self.pref_runtime.try_borrow_mut() else {
                        return Some(LRESULT(0));
                    };
                    let Some(rt) = guard.as_mut() else {
                        return Some(LRESULT(0));
                    };
                    let Ok(app) = self.state.try_borrow() else {
                        return Some(LRESULT(0));
                    };
                    rt.ui
                        .on_mouse_wheel(delta, &app.cfg, app.state.hotkey_registered)
                };
                if changed {
                    self.invalidate_pref();
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                if wparam.0 as u32 == 0x1B {
                    self.close_settings_window();
                }
                Some(LRESULT(0))
            }
            WM_CLOSE => {
                unsafe {
                    let _ = DestroyWindow(pref_hwnd);
                }
                Some(LRESULT(0))
            }
            WM_DESTROY => {
                unsafe {
                    SetWindowLongPtrW(pref_hwnd, GWLP_USERDATA, 0);
                }
                if self.pref_hwnd.get() == pref_hwnd {
                    self.pref_hwnd.set(HWND::default());
                }
                // 立刻销毁 PrefRenderer 与全部显存（关闭即零常驻内存）
                *self.pref_runtime.borrow_mut() = None;
                if !self.screenshot_mode {
                    if self.is_visible() {
                        force_foreground_window(self.hwnd);
                    } else {
                        unsafe {
                            SetTimer(self.hwnd, TIMER_IDLE_RECLAIM, 1000, None);
                        }
                    }
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    // ==================== 主浮窗显示 / 隐藏 / 焦点守卫 ====================

    fn show_window(&self, center_primary: bool) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_IDLE_RECLAIM);
        }
        let fg = unsafe { GetForegroundWindow() };
        let valid_fg = is_valid_paste_target(fg, self.hwnd);

        let (theme_switched, show_cmds) = {
            let Ok(mut app) = self.state.try_borrow_mut() else {
                return;
            };
            if valid_fg {
                app.prev_foreground = Some(fg);
            }
            let mut switched = false;
            if app.cfg.theme == ThemeMode::Auto {
                let next_pal = ThemePalette::resolve(
                    ThemeMode::Auto,
                    app.cfg.ui_style,
                    autostart::system_prefers_dark(),
                );
                if next_pal.is_dark != app.palette.is_dark {
                    app.palette = next_pal;
                    switched = true;
                }
            }
            let app_mut = &mut *app;
            let cmds = app_mut.state.on_before_show(&app_mut.cfg);
            (switched, cmds)
        };

        if theme_switched {
            self.apply_theme_resources();
        }
        if !show_cmds.is_empty() {
            self.execute_commands(show_cmds);
        }

        let (x, y, w, h, focus_search) = {
            let Ok(mut app) = self.state.try_borrow_mut() else {
                return;
            };
            app.visible = true;
            if app.dirty_data {
                let back_top = app.cfg.back_top_on_show;
                app.reload_list(back_top, true);
            } else {
                app.request_visible_thumbs();
            }
            let (x, y, w, h) = app.compute_show_rect(center_primary);
            let focus_search = app.cfg.auto_focus_search && !app.state.has_blocking_overlay();
            (x, y, w, h, focus_search)
        };

        // 零闪白显影：先在 DWM Cloak 隐身态定位、显示并同步绘完完整首帧，再一次性取消隐身
        set_window_cloaked(self.hwnd, true);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOW);
        }

        self.sync_child_edits();
        let needs_thumbs = if let Ok(mut app) = self.state.try_borrow_mut() {
            app.paint_now()
        } else {
            false
        };
        if needs_thumbs {
            if let Ok(mut app) = self.state.try_borrow_mut() {
                if app.visible {
                    app.request_visible_thumbs();
                }
            }
        }
        unsafe {
            let _ = ValidateRect(self.hwnd, None);
            let _ = UpdateWindow(self.search_edit);
        }
        set_window_cloaked(self.hwnd, false);

        // 确保无论热键、托盘还是 --show 唤醒，主浮窗 100% 获得真实前台激活态
        force_foreground_window(self.hwnd);
        unsafe {
            if focus_search {
                let _ = SetFocus(self.search_edit);
            } else {
                let _ = SetFocus(self.hwnd);
            }
            if !self.screenshot_mode {
                SetTimer(self.hwnd, TIMER_FOCUS_GUARD, 120, None);
            }
        }
    }

    fn hide_window(&self) {
        let was_visible = {
            let Ok(mut app) = self.state.try_borrow_mut() else {
                return;
            };
            if !app.visible {
                return;
            }
            app.visible = false;
            app.state.on_hide();
            app.renderer.clear_lightbox_bitmap();
            true
        };
        if !was_visible {
            return;
        }
        self.search_edit_tracking.set(false);
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_FOCUS_GUARD);
            let _ = ReleaseCapture();
        }
        self.sync_child_edits();
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_TOAST);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            SetTimer(self.hwnd, TIMER_IDLE_RECLAIM, 30_000, None);
        }
    }

    fn toggle_window(&self) {
        if self.is_visible() {
            self.hide_window();
        } else {
            self.show_window(false);
        }
    }

    fn drain_thumb_results(&self) {
        let (any, screenshot_ready) = {
            let Ok(mut app) = self.state.try_borrow_mut() else {
                return;
            };
            let mut any = false;
            while let Ok(res) = app.thumb_rx.try_recv() {
                match res {
                    ThumbResult::CardThumb {
                        id,
                        generation,
                        pixels,
                    } => {
                        if generation != app.thumb_generation {
                            continue;
                        }
                        app.in_flight_thumbs.remove(&id);
                        if !app.visible {
                            continue;
                        }
                        if let Some(px) = pixels {
                            app.pixel_cache.insert(id, px);
                            any = true;
                        }
                    }
                    ThumbResult::LightboxFull { id, result } => {
                        if !app.visible {
                            continue;
                        }
                        if let Some(lb) = &mut app.state.lightbox {
                            match result {
                                Ok(px) => lb.set_image_pixels(&id, px),
                                Err(e) => lb.set_image_error(&id, e),
                            }
                            any = true;
                        }
                    }
                }
            }
            let ready = self.screenshot_mode
                && app.visible
                && app.screenshot_out.is_some()
                && self.pref_hwnd.get().0.is_null()
                && app.in_flight_thumbs.is_empty();
            (any, ready)
        };

        if any {
            self.invalidate();
        }
        if screenshot_ready {
            self.finish_screenshot();
        }
    }

    fn drain_ocr_results(&self) {
        let (any, toast, need_idle_reclaim) = {
            let Ok(mut app) = self.state.try_borrow_mut() else {
                return;
            };
            let mut any = false;
            let mut processed = false;
            let mut toast: Option<&'static str> = None;
            while let Ok(res) = app.ocr_rx.try_recv() {
                processed = true;
                match res.text {
                    Ok(text) => {
                        let clean = text.trim().to_string();
                        if !clean.is_empty() {
                            if app.db.update_search_text(&res.id, &clean).is_ok() {
                                for item in &mut app.state.items {
                                    if item.id == res.id {
                                        item.search = clean.clone();
                                    }
                                }
                                if let Some(lb) = &mut app.state.lightbox {
                                    if lb.item.id == res.id {
                                        lb.item.search = clean;
                                    }
                                }
                                if res.manual && app.visible {
                                    toast = Some("OCR 识图完成，已写入可搜索索引");
                                }
                                any = true;
                            } else if res.manual && app.visible {
                                toast = Some("OCR 索引写入失败");
                            }
                        } else if res.manual && app.visible {
                            toast = Some("未在图片中识别到文字");
                        }
                    }
                    Err(_) => {
                        if res.manual && app.visible {
                            toast = Some("OCR 识图暂不可用");
                        }
                    }
                }
            }
            let reclaim = processed && !app.visible;
            (any && app.visible, toast, reclaim)
        };

        if let Some(msg) = toast {
            self.show_toast(msg);
        } else if any {
            self.invalidate();
        }
        if need_idle_reclaim {
            unsafe {
                SetTimer(self.hwnd, TIMER_IDLE_RECLAIM, 3000, None);
            }
        }
    }

    fn execute_commands(&self, cmds: Vec<UiCommand>) {
        let mut need_redraw = false;
        let mut need_sync_edits = false;

        for cmd in cmds {
            match cmd {
                UiCommand::Redraw => {
                    need_redraw = true;
                    need_sync_edits = true;
                }
                UiCommand::QueryReload { reset_scroll } => {
                    if let Ok(mut app) = self.state.try_borrow_mut() {
                        app.reload_list(reset_scroll, false);
                    }
                    need_sync_edits = true;
                    need_redraw = true;
                }
                UiCommand::LoadMoreIfNeeded => {
                    if let Ok(mut app) = self.state.try_borrow_mut() {
                        app.load_more_items();
                    }
                    need_redraw = true;
                }
                UiCommand::ClearSearchInput => {
                    self.suppress_edit_change.set(true);
                    unsafe {
                        let _ = SetWindowTextW(self.search_edit, w!(""));
                    }
                    self.suppress_edit_change.set(false);
                    need_redraw = true;
                }
                UiCommand::FocusSearchInput => {
                    let can_focus = self
                        .state
                        .try_borrow()
                        .map(|a| !a.state.has_blocking_overlay())
                        .unwrap_or(false);
                    if can_focus {
                        unsafe {
                            let _ = SetFocus(self.search_edit);
                            SendMessageW(
                                self.search_edit,
                                EM_SETSEL_RAW,
                                WPARAM(0),
                                LPARAM(-1isize),
                            );
                        }
                    }
                }
                UiCommand::HideWindow => {
                    self.hide_window();
                }
                UiCommand::PasteItem { id, plain_only } => {
                    self.perform_paste_or_copy(&id, plain_only, true);
                }
                UiCommand::CopyItemOnly { id, plain_only } => {
                    self.perform_paste_or_copy(&id, plain_only, false);
                    need_redraw = true;
                }
                UiCommand::ToggleFavorite(id) => {
                    let fav_res = {
                        let Ok(mut app) = self.state.try_borrow_mut() else {
                            continue;
                        };
                        if let Ok(new_fav) = app.db.toggle_favorite(&id) {
                            for it in &mut app.state.items {
                                if it.id == id {
                                    it.favorite = new_fav;
                                }
                            }
                            if let Ok(counts) = app.db.group_counts() {
                                app.state.counts = counts;
                            }
                            if app.state.tab == CategoryTab::Favorite && !new_fav {
                                app.reload_list(false, false);
                            }
                            Some(new_fav)
                        } else {
                            None
                        }
                    };
                    if let Some(new_fav) = fav_res {
                        self.show_toast(if new_fav { "已加入收藏" } else { "已取消收藏" });
                        self.invalidate_pref();
                        need_redraw = true;
                    }
                }
                UiCommand::ExecuteDelete(id) => {
                    let deleted = {
                        let Ok(mut app) = self.state.try_borrow_mut() else {
                            continue;
                        };
                        if let Ok(deleted_img) = app.db.delete_item(&id) {
                            if let Some(img_val) = deleted_img {
                                delete_image_and_thumb(
                                    &app.paths.images_dir,
                                    &app.paths.thumbs_dir,
                                    &img_val,
                                );
                            }
                            app.pixel_cache.remove(&id);
                            app.renderer.remove_gpu_thumb(&id);
                            app.reload_list(false, true);
                            true
                        } else {
                            false
                        }
                    };
                    if deleted {
                        self.show_toast("已删除记录");
                        self.invalidate_pref();
                        need_sync_edits = true;
                        need_redraw = true;
                    }
                }
                UiCommand::OpenPreview(id) => {
                    if let Ok(mut app) = self.state.try_borrow_mut() {
                        if let Ok(Some(full_item)) = app.db.get_full_item(&id) {
                            if full_item.clip_type == ClipType::Image {
                                let img_path_opt = db::resolve_safe_image_path(
                                    &app.paths.images_dir,
                                    &full_item.value,
                                );
                                let mut lb = LightboxState::open_image(full_item);
                                if let Some(img_path) = img_path_opt {
                                    let _ = app.thumb_tx.send(ThumbRequest::LightboxFull {
                                        id,
                                        image_path: img_path,
                                        max_w: 3840,
                                        max_h: 4096,
                                    });
                                } else {
                                    lb.set_image_error(
                                        &id,
                                        "图片路径无效或文件已移除".to_string(),
                                    );
                                }
                                app.state.lightbox = Some(lb);
                            } else {
                                app.state.lightbox = Some(LightboxState::open_text(full_item));
                            }
                            need_sync_edits = true;
                            need_redraw = true;
                        }
                    }
                }
                UiCommand::ClosePreview => {
                    if let Ok(mut app) = self.state.try_borrow_mut() {
                        app.state.lightbox = None;
                        app.renderer.clear_lightbox_bitmap();
                    }
                    need_sync_edits = true;
                    need_redraw = true;
                }
                UiCommand::RunOcr(id) => {
                    let ocr_status = {
                        let Ok(app) = self.state.try_borrow() else {
                            continue;
                        };
                        if let Ok(Some(item)) = app.db.get_full_item(&id) {
                            if item.clip_type == ClipType::Image {
                                if let Some(img_path) =
                                    db::resolve_safe_image_path(&app.paths.images_dir, &item.value)
                                {
                                    let _ = app.ocr_tx.send(OcrRequest {
                                        id,
                                        image_path: img_path,
                                        manual: true,
                                    });
                                    Some("正在识别图片文字...")
                                } else {
                                    Some("图片文件不存在")
                                }
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    };
                    if let Some(msg) = ocr_status {
                        self.show_toast(msg);
                    }
                }
                UiCommand::OpenNoteEditor { id, current_note } => {
                    if let Ok(mut app) = self.state.try_borrow_mut() {
                        app.state.note_editor = Some(NoteEditorState {
                            item_id: id,
                            initial_note: current_note.clone(),
                        });
                    }
                    self.sync_child_edits();
                    let wide = to_wide(&current_note);
                    unsafe {
                        let _ = SetWindowTextW(self.note_edit, PCWSTR(wide.as_ptr()));
                        let _ = SetFocus(self.note_edit);
                        SendMessageW(
                            self.note_edit,
                            EM_SETSEL_RAW,
                            WPARAM(0),
                            LPARAM(-1isize),
                        );
                    }
                    need_redraw = true;
                }
                UiCommand::ConfirmNoteEditor => {
                    let note = read_window_text(self.note_edit).trim().to_string();
                    let saved_msg = {
                        let Ok(mut app) = self.state.try_borrow_mut() else {
                            continue;
                        };
                        if let Some(ed) = app.state.note_editor.take() {
                            if app.db.update_note(&ed.item_id, &note).is_ok() {
                                for it in &mut app.state.items {
                                    if it.id == ed.item_id {
                                        it.note = note.clone();
                                    }
                                }
                                Some(if note.is_empty() {
                                    "已清除备注"
                                } else {
                                    "备注已保存"
                                })
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    };
                    if let Some(msg) = saved_msg {
                        self.show_toast(msg);
                    }
                    need_sync_edits = true;
                    need_redraw = true;
                }
                UiCommand::CloseNoteEditor => {
                    if let Ok(mut app) = self.state.try_borrow_mut() {
                        app.state.note_editor = None;
                    }
                    need_sync_edits = true;
                    need_redraw = true;
                }
                UiCommand::RevealItemFile(id) => {
                    let target = {
                        let Ok(app) = self.state.try_borrow() else {
                            continue;
                        };
                        app.db.get_full_item(&id).ok().flatten().and_then(|item| {
                            match item.clip_type {
                                ClipType::Image => {
                                    db::resolve_safe_image_path(&app.paths.images_dir, &item.value)
                                }
                                ClipType::Files => parse_files_json(&item.value)
                                    .first()
                                    .map(PathBuf::from),
                                _ if item.subtype == "path" => {
                                    let p = item.value.trim();
                                    if p.is_empty() {
                                        None
                                    } else {
                                        Some(PathBuf::from(p))
                                    }
                                }
                                _ => None,
                            }
                        })
                    };
                    if let Some(path) = target {
                        clipboard::reveal_in_explorer(&path);
                    }
                }
                UiCommand::OpenUrl(url) => {
                    let trimmed = url.trim();
                    let lower = trimmed.to_ascii_lowercase();
                    if lower.starts_with("http://") || lower.starts_with("https://") {
                        let wide = to_wide(trimmed);
                        unsafe {
                            ShellExecuteW(
                                self.hwnd,
                                w!("open"),
                                PCWSTR(wide.as_ptr()),
                                PCWSTR::null(),
                                PCWSTR::null(),
                                SW_SHOWNORMAL,
                            );
                        }
                    }
                }
                UiCommand::TogglePinned => {
                    let pinned = {
                        let Ok(mut guard) = self.state.try_borrow_mut() else {
                            continue;
                        };
                        let app = &mut *guard;
                        app.cfg.pinned = !app.cfg.pinned;
                        let _ = app.cfg.save(&app.paths.config_path);
                        app.cfg.pinned
                    };
                    self.show_toast(if pinned {
                        "窗口已置顶固定"
                    } else {
                        "已取消置顶（点窗外自动隐藏）"
                    });
                    need_redraw = true;
                }
                UiCommand::OpenSettingsWindow => {
                    self.open_settings_window(None);
                }
            }
        }

        if need_sync_edits {
            self.sync_child_edits();
        }
        if need_redraw {
            if let Ok(mut app) = self.state.try_borrow_mut() {
                app.request_visible_thumbs();
            }
            self.invalidate();
        }
    }

    fn perform_paste_or_copy(&self, id: &str, plain_only: bool, auto_paste: bool) {
        let prep = {
            let Ok(app) = self.state.try_borrow() else {
                return;
            };
            let Ok(Some(item)) = app.db.get_full_item(id) else {
                return;
            };
            (
                item,
                app.paths.images_dir.clone(),
                app.cfg.auto_sort,
                app.cfg.pinned,
                app.prev_foreground,
            )
        };
        let (item, images_dir, auto_sort, pinned, prev_fg) = prep;

        let outcome =
            clipboard::write_item_to_clipboard(self.hwnd, &item, &images_dir, plain_only);

        if let Ok(mut guard) = self.state.try_borrow_mut() {
            let app = &mut *guard;
            if let Some(seq) = outcome.seq_after {
                app.last_self_seq = app.last_self_seq.max(seq);
            }
            let (fp_ty, fp_hash) = clip_fingerprint_for_item(&item, plain_only);
            app.last_self_write = Some((fp_ty, fp_hash, Instant::now()));
        }

        if outcome.result.is_err() {
            self.show_toast("写入剪贴板失败，请重试");
            return;
        }

        if auto_sort {
            if let Ok(mut app) = self.state.try_borrow_mut() {
                let _ = app.db.touch_create_time(id, &now_local_string());
                app.dirty_data = true;
            }
        }

        if auto_paste {
            let valid_target = prev_fg.filter(|&prev| {
                is_valid_paste_target(prev, self.hwnd) && unsafe { !IsIconic(prev).as_bool() }
            });

            let mut pasted = false;
            if let Some(prev) = valid_target {
                let fg_called = unsafe { SetForegroundWindow(prev).as_bool() };
                if fg_called {
                    if !pinned {
                        self.hide_window();
                    }
                    let wait_start = Instant::now();
                    while wait_start.elapsed() < Duration::from_millis(150) {
                        if unsafe { GetForegroundWindow() } == prev {
                            pasted = true;
                            break;
                        }
                        thread::sleep(Duration::from_millis(10));
                    }
                    if pasted {
                        clipboard::send_ctrl_v();
                    }
                }
            }

            if pinned {
                let need_reload = self
                    .state
                    .try_borrow()
                    .map(|a| a.dirty_data)
                    .unwrap_or(false);
                if need_reload {
                    if let Ok(mut app) = self.state.try_borrow_mut() {
                        app.reload_list(false, false);
                    }
                    self.invalidate();
                }
                if pasted {
                    self.show_toast(if plain_only { "已纯文本粘贴" } else { "已粘贴" });
                } else {
                    self.show_toast("已复制到剪贴板，请手动 Ctrl+V");
                }
            } else if !pasted && self.is_visible() {
                self.show_toast("已复制到剪贴板，请手动 Ctrl+V");
            }
        } else {
            // 单击复制时保持当前列表位置稳定（不打断紧随其后的双击粘贴），下次打开或筛选时按新时间戳排序
            self.show_toast(if plain_only {
                "已复制纯文本"
            } else {
                "已复制到剪贴板，可直接 Ctrl+V"
            });
        }
    }

    fn handle_clipboard_update(&self) {
        if clipboard::is_clipboard_owned_by(self.hwnd) {
            return;
        }
        let seq = clipboard::sequence_number();
        let (images_dir, should_skip) = {
            let Ok(app) = self.state.try_borrow() else {
                return;
            };
            let skip = seq != 0 && app.last_self_seq != 0 && seq <= app.last_self_seq;
            (app.paths.images_dir.clone(), skip)
        };
        if should_skip {
            return;
        }

        let Ok(Some(clip)) = clipboard::capture_clipboard(&images_dir) else {
            return;
        };

        let need_invalidate = {
            let Ok(mut app) = self.state.try_borrow_mut() else {
                return;
            };
            let fp_hash = stable_hash64(clip.value.as_bytes());
            if let Some((self_ty, self_hash, self_at)) = app.last_self_write {
                if self_at.elapsed() < Duration::from_millis(SELF_WRITE_GUARD_MS)
                    && self_ty == clip.clip_type
                    && self_hash == fp_hash
                {
                    return;
                }
            }

            let is_img = clip.clip_type == ClipType::Image;
            let img_val = clip.value.clone();
            let auto_sort = app.cfg.auto_sort;
            if let Ok((id, was_duplicate)) = app.db.upsert_clip(&clip, auto_sort) {
                if is_img && app.cfg.ocr_enabled && !was_duplicate && !img_val.trim().is_empty() {
                    if let Some(image_path) =
                        db::resolve_safe_image_path(&app.paths.images_dir, &img_val)
                    {
                        let _ = app.ocr_tx.send(OcrRequest {
                            id,
                            image_path,
                            manual: false,
                        });
                    }
                }
                if app.cfg.max_count > 0 || app.cfg.retention_days > 0 {
                    let max_count = app.cfg.max_count;
                    let retention_days = app.cfg.retention_days;
                    if let Ok(pruned) = app.db.prune_retention(max_count, retention_days) {
                        for fname in pruned {
                            delete_image_and_thumb(
                                &app.paths.images_dir,
                                &app.paths.thumbs_dir,
                                &fname,
                            );
                        }
                    }
                }
                if app.visible {
                    app.reload_list(false, true);
                    true
                } else {
                    app.dirty_data = true;
                    false
                }
            } else {
                false
            }
        };

        if need_invalidate {
            self.invalidate();
        }
        if !self.pref_hwnd.get().0.is_null() {
            if let Ok(mut app) = self.state.try_borrow_mut() {
                if let Ok(counts) = app.db.group_counts() {
                    app.state.counts = counts;
                }
            }
            self.invalidate_pref();
        }
    }

    fn show_tray_menu(&self) {
        let hotkey = {
            let Ok(app) = self.state.try_borrow() else {
                return;
            };
            app.cfg.hotkey.clone()
        };

        self.in_tray_menu.set(true);
        let cmd = unsafe {
            let Ok(hmenu) = CreatePopupMenu() else {
                self.in_tray_menu.set(false);
                return;
            };
            let open_lbl = to_wide(&format!("打开 EcoRust ({hotkey})"));
            let settings_lbl = to_wide("偏好设置");
            let autostart_lbl = to_wide("开机自启动");
            let exit_lbl = to_wide("退出");

            let _ = AppendMenuW(
                hmenu,
                MF_STRING,
                TRAY_CMD_OPEN as usize,
                PCWSTR(open_lbl.as_ptr()),
            );
            let _ = AppendMenuW(
                hmenu,
                MF_STRING,
                TRAY_CMD_SETTINGS as usize,
                PCWSTR(settings_lbl.as_ptr()),
            );
            let auto_flag = if autostart::is_autostart_enabled() {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING | MF_UNCHECKED
            };
            let _ = AppendMenuW(
                hmenu,
                auto_flag,
                TRAY_CMD_AUTOSTART as usize,
                PCWSTR(autostart_lbl.as_ptr()),
            );
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                hmenu,
                MF_STRING,
                TRAY_CMD_EXIT as usize,
                PCWSTR(exit_lbl.as_ptr()),
            );

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let chosen = TrackPopupMenu(
                hmenu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            )
            .0 as u32;
            let _ = DestroyMenu(hmenu);
            chosen
        };
        self.in_tray_menu.set(false);

        match cmd {
            TRAY_CMD_OPEN => self.show_window(false),
            TRAY_CMD_SETTINGS => self.open_settings_window(None),
            TRAY_CMD_AUTOSTART => {
                let target = !autostart::is_autostart_enabled();
                if autostart::set_autostart(target).is_ok() {
                    if let Ok(mut guard) = self.state.try_borrow_mut() {
                        let app = &mut *guard;
                        app.cfg.auto_start = target;
                        let _ = app.cfg.save(&app.paths.config_path);
                    }
                    self.invalidate_pref();
                }
            }
            TRAY_CMD_EXIT => unsafe {
                let _ = DestroyWindow(self.hwnd);
            },
            _ => {}
        }
    }

    fn finish_screenshot(&self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_SCREENSHOT);
        }
        let out_path = {
            let Ok(mut app) = self.state.try_borrow_mut() else {
                return;
            };
            let Some(out) = app.screenshot_out.take() else {
                return;
            };
            out
        };

        let pref_hwnd = self.pref_hwnd.get();
        if !pref_hwnd.0.is_null() {
            self.paint_pref_window();
            if let Err(e) = capture_window_screenshot(pref_hwnd, &out_path) {
                *self.screenshot_error.borrow_mut() = Some(e);
            }
            self.close_settings_window();
        } else {
            if let Ok(mut app) = self.state.try_borrow_mut() {
                let _ = app.paint_now();
            }
            unsafe {
                let _ = UpdateWindow(self.search_edit);
            }
            if let Err(e) = capture_window_screenshot(self.hwnd, &out_path) {
                *self.screenshot_error.borrow_mut() = Some(e);
            }
        }
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    fn handle_message(&self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        if self.taskbar_created_msg != 0 && msg == self.taskbar_created_msg {
            self.add_tray_icon();
            return Some(LRESULT(0));
        }

        match msg {
            WM_GETMINMAXINFO => {
                let dpi = self.state.try_borrow().map(|a| a.dpi).unwrap_or(96);
                unsafe {
                    let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                    mmi.ptMinTrackSize.x = dip_to_px(360.0, dpi);
                    mmi.ptMinTrackSize.y = dip_to_px(460.0, dpi);
                    mmi.ptMaxTrackSize.x = dip_to_px(1280.0, dpi);
                    mmi.ptMaxTrackSize.y = dip_to_px(1400.0, dpi);
                }
                Some(LRESULT(0))
            }
            WM_NCHITTEST => {
                let mut pt = POINT {
                    x: get_x_lparam(lparam),
                    y: get_y_lparam(lparam),
                };
                unsafe {
                    let _ = ScreenToClient(self.hwnd, &mut pt);
                }
                let Ok(app) = self.state.try_borrow() else {
                    return Some(LRESULT(HTCLIENT as isize));
                };
                let x = px_to_dip(pt.x, app.dpi);
                let y = px_to_dip(pt.y, app.dpi);
                let w = app.state.viewport_w;
                let h = app.state.viewport_h;
                let b = RESIZE_BORDER_DIP;
                let metrics = app.state.metrics();
                let right_b = if y >= metrics.list_rect.top && y <= metrics.list_rect.bottom {
                    LIST_RIGHT_RESIZE_BORDER_DIP
                } else {
                    b
                };

                let on_l = x < b;
                let on_r = x > w - right_b;
                let on_t = y < TOP_RESIZE_BORDER_DIP;
                let on_b = y > h - b;

                let hit = match (on_l, on_r, on_t, on_b) {
                    (true, _, true, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, _, _, _) => HTLEFT,
                    (_, true, _, _) => HTRIGHT,
                    (_, _, true, _) => HTTOP,
                    (_, _, _, true) => HTBOTTOM,
                    _ => {
                        if !app.state.has_blocking_overlay() && metrics.is_in_drag_area(x, y) {
                            HTCAPTION
                        } else {
                            HTCLIENT
                        }
                    }
                };
                Some(LRESULT(hit as isize))
            }
            WM_SIZE => {
                let pw = ((lparam.0 & 0xFFFF) as u32).max(1);
                let ph = (((lparam.0 >> 16) & 0xFFFF) as u32).max(1);
                if let Ok(mut app) = self.state.try_borrow_mut() {
                    let dpi = app.dpi;
                    app.pixel_w = pw;
                    app.pixel_h = ph;
                    app.state.viewport_w = px_to_dip(pw as i32, dpi);
                    app.state.viewport_h = px_to_dip(ph as i32, dpi);
                    app.renderer.resize(pw, ph, dpi);
                    if app.visible {
                        app.request_visible_thumbs();
                    }
                }
                self.sync_child_edits();
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                let new_dpi = ((wparam.0 & 0xFFFF) as u32).max(96);
                let suggested = unsafe { *(lparam.0 as *const RECT) };
                if let Ok(mut guard) = self.state.try_borrow_mut() {
                    let app = &mut *guard;
                    app.dpi = new_dpi;
                    app.state.dpi_scale = (new_dpi as f32) / 96.0;
                    app.renderer.clear_gpu_bitmaps();
                    app.pixel_cache.clear();
                    app.in_flight_thumbs.clear();
                    app.thumb_generation = app.thumb_generation.wrapping_add(1);
                }
                self.rebuild_and_apply_edit_font();
                unsafe {
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                if let Ok(mut app) = self.state.try_borrow_mut() {
                    if app.visible {
                        app.request_visible_thumbs();
                    }
                }
                self.sync_child_edits();
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_EXITSIZEMOVE => {
                if let Ok(mut app) = self.state.try_borrow_mut() {
                    app.persist_window_bounds();
                }
                Some(LRESULT(0))
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                unsafe {
                    let _hdc = BeginPaint(self.hwnd, &mut ps);
                }
                let needs_thumbs = if let Ok(mut app) = self.state.try_borrow_mut() {
                    app.paint_now()
                } else {
                    false
                };
                unsafe {
                    let _ = EndPaint(self.hwnd, &ps);
                    let _ = ValidateRect(self.hwnd, None);
                }
                if needs_thumbs {
                    if let Ok(mut app) = self.state.try_borrow_mut() {
                        if app.visible {
                            app.request_visible_thumbs();
                        }
                    }
                }
                Some(LRESULT(0))
            }
            WM_CTLCOLOREDIT => {
                let hdc = HDC(wparam.0 as *mut core::ffi::c_void);
                let ctrl = HWND(lparam.0 as *mut core::ffi::c_void);
                let Ok(app) = self.state.try_borrow() else {
                    return None;
                };
                unsafe {
                    SetBkMode(hdc, OPAQUE);
                    SetTextColor(hdc, app.palette.edit_text_colorref);
                    if ctrl == self.note_edit {
                        SetBkColor(hdc, app.palette.modal_edit_bg_colorref);
                        return Some(LRESULT(app.gdi.modal_bg_brush.0 as isize));
                    }
                    SetBkColor(hdc, app.palette.edit_bg_colorref);
                    Some(LRESULT(app.gdi.search_bg_brush.0 as isize))
                }
            }
            WM_COMMAND => {
                let ctrl_id = (wparam.0 & 0xFFFF) as usize;
                let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
                if ctrl_id == ID_SEARCH_EDIT
                    && code == EN_CHANGE_RAW
                    && !self.suppress_edit_change.get()
                {
                    let q = read_window_text(self.search_edit);
                    let changed = if let Ok(mut app) = self.state.try_borrow_mut() {
                        if q != app.state.query {
                            app.state.query = q;
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if changed {
                        unsafe {
                            SetTimer(self.hwnd, TIMER_SEARCH_DEBOUNCE, 35, None);
                        }
                        self.invalidate();
                    }
                    return Some(LRESULT(0));
                }
                None
            }
            WM_SETCURSOR => {
                let hit_code = (lparam.0 & 0xFFFF) as u32;
                if hit_code == HTCLIENT {
                    let kind = self
                        .state
                        .try_borrow()
                        .map(|a| a.cursor_kind)
                        .unwrap_or(CursorKind::Arrow);
                    apply_cursor(kind);
                    return Some(LRESULT(1));
                }
                None
            }
            WM_MOUSEMOVE => {
                let (redraw, new_cursor, cmds) = {
                    let Ok(mut app) = self.state.try_borrow_mut() else {
                        return Some(LRESULT(0));
                    };
                    if !app.tracking_mouse {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: self.hwnd,
                            dwHoverTime: 0,
                        };
                        unsafe {
                            let _ = TrackMouseEvent(&mut tme);
                        }
                        app.tracking_mouse = true;
                    }
                    let x = px_to_dip(get_x_lparam(lparam), app.dpi);
                    let y = px_to_dip(get_y_lparam(lparam), app.dpi);
                    let app_mut = &mut *app;
                    let (redraw, cursor, cmds) = app_mut.state.on_mouse_move(x, y, &app_mut.cfg);
                    let cursor_changed = if cursor != app_mut.cursor_kind {
                        app_mut.cursor_kind = cursor;
                        Some(cursor)
                    } else {
                        None
                    };
                    (redraw, cursor_changed, cmds)
                };
                if let Some(c) = new_cursor {
                    apply_cursor(c);
                }
                if !cmds.is_empty() {
                    self.execute_commands(cmds);
                }
                if redraw {
                    if let Ok(mut app) = self.state.try_borrow_mut() {
                        app.request_visible_thumbs();
                    }
                    self.invalidate();
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                let need_redraw = if let Ok(mut app) = self.state.try_borrow_mut() {
                    app.tracking_mouse = false;
                    app.cursor_kind = CursorKind::Arrow;
                    app.state.on_mouse_leave()
                } else {
                    false
                };
                if need_redraw {
                    self.invalidate();
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                unsafe {
                    SetCapture(self.hwnd);
                }
                let (cmds, focus_main) = {
                    let Ok(mut app) = self.state.try_borrow_mut() else {
                        return Some(LRESULT(0));
                    };
                    let x = px_to_dip(get_x_lparam(lparam), app.dpi);
                    let y = px_to_dip(get_y_lparam(lparam), app.dpi);
                    let AppState { state, cfg, .. } = &mut *app;
                    let cmds = state.on_left_down(x, y, cfg);
                    let keeps_child_focus = cmds.iter().any(|c| {
                        matches!(
                            c,
                            UiCommand::FocusSearchInput
                                | UiCommand::OpenNoteEditor { .. }
                                | UiCommand::OpenSettingsWindow
                        )
                    });
                    let focus_main = !keeps_child_focus && state.note_editor.is_none();
                    (cmds, focus_main)
                };
                if focus_main {
                    unsafe {
                        let _ = SetFocus(self.hwnd);
                    }
                }
                self.execute_commands(cmds);
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let changed = if let Ok(mut app) = self.state.try_borrow_mut() {
                    app.state.on_left_up()
                } else {
                    false
                };
                if changed {
                    self.invalidate();
                }
                Some(LRESULT(0))
            }
            WM_CAPTURECHANGED => {
                let changed = if let Ok(mut app) = self.state.try_borrow_mut() {
                    app.state.on_left_up()
                } else {
                    false
                };
                if changed {
                    self.invalidate();
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDBLCLK => {
                let cmds = {
                    let Ok(mut app) = self.state.try_borrow_mut() else {
                        return Some(LRESULT(0));
                    };
                    let x = px_to_dip(get_x_lparam(lparam), app.dpi);
                    let y = px_to_dip(get_y_lparam(lparam), app.dpi);
                    let AppState { state, cfg, .. } = &mut *app;
                    state.on_left_double_click(x, y, cfg)
                };
                self.execute_commands(cmds);
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                let cmds = {
                    let Ok(mut app) = self.state.try_borrow_mut() else {
                        return Some(LRESULT(0));
                    };
                    let x = px_to_dip(get_x_lparam(lparam), app.dpi);
                    let y = px_to_dip(get_y_lparam(lparam), app.dpi);
                    let AppState { state, cfg, .. } = &mut *app;
                    state.on_right_up(x, y, cfg)
                };
                self.execute_commands(cmds);
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) as u16) as i16 as i32;
                let cmds = {
                    let Ok(mut app) = self.state.try_borrow_mut() else {
                        return Some(LRESULT(0));
                    };
                    let AppState { state, cfg, .. } = &mut *app;
                    state.on_mouse_wheel(delta, cfg)
                };
                self.execute_commands(cmds);
                Some(LRESULT(0))
            }
            WM_KEYDOWN | WM_USER_EDIT_KEY => {
                let vk = wparam.0 as u32;
                if msg == WM_USER_EDIT_KEY && matches!(vk, 0x0D | 0x26 | 0x28) {
                    unsafe {
                        let _ = SetFocus(self.hwnd);
                    }
                }
                let ctrl = unsafe { (GetKeyState(0x11) as u16 & 0x8000) != 0 };
                let shift = unsafe { (GetKeyState(0x10) as u16 & 0x8000) != 0 };
                let cmds = {
                    let Ok(mut app) = self.state.try_borrow_mut() else {
                        return Some(LRESULT(0));
                    };
                    let AppState { state, cfg, .. } = &mut *app;
                    state.on_key_down(vk, ctrl, shift, cfg)
                };
                self.execute_commands(cmds);
                Some(LRESULT(0))
            }
            WM_USER_NOTE_KEY => {
                let vk = wparam.0 as u32;
                if vk == 0x0D {
                    self.execute_commands(vec![UiCommand::ConfirmNoteEditor]);
                } else if vk == 0x1B {
                    self.execute_commands(vec![UiCommand::CloseNoteEditor]);
                }
                Some(LRESULT(0))
            }
            WM_USER_EDIT_FOCUS => {
                if let Ok(mut app) = self.state.try_borrow_mut() {
                    app.state.search_focused = wparam.0 != 0;
                }
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_USER_EDIT_HOVER => {
                let next = wparam.0 != 0;
                let changed = if let Ok(mut app) = self.state.try_borrow_mut() {
                    if app.state.search_edit_hovered != next {
                        app.state.search_edit_hovered = next;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if changed {
                    self.invalidate();
                }
                Some(LRESULT(0))
            }
            WM_HOTKEY => {
                if wparam.0 as i32 == HOTKEY_ID {
                    self.toggle_window();
                }
                Some(LRESULT(0))
            }
            WM_USER_SHOW => {
                self.show_window(false);
                Some(LRESULT(0))
            }
            WM_USER_TRAY => {
                let event = (lparam.0 & 0xFFFF) as u32;
                if event == WM_LBUTTONUP {
                    self.toggle_window();
                } else if event == WM_RBUTTONUP {
                    self.show_tray_menu();
                }
                Some(LRESULT(0))
            }
            WM_CLIPBOARDUPDATE => {
                self.handle_clipboard_update();
                Some(LRESULT(0))
            }
            WM_USER_THUMB_READY | WM_USER_LIGHTBOX_READY => {
                self.drain_thumb_results();
                Some(LRESULT(0))
            }
            WM_USER_OCR_DONE => {
                self.drain_ocr_results();
                Some(LRESULT(0))
            }
            WM_ACTIVATE => {
                let active_state = (wparam.0 & 0xFFFF) as u32;
                if active_state != WA_INACTIVE {
                    if lparam.0 != 0 {
                        let prev = HWND(lparam.0 as *mut core::ffi::c_void);
                        if is_valid_paste_target(prev, self.hwnd) && prev != self.pref_hwnd.get() {
                            if let Ok(mut app) = self.state.try_borrow_mut() {
                                app.prev_foreground = Some(prev);
                            }
                        }
                    }
                } else if !self.screenshot_mode && !self.in_tray_menu.get() {
                    let should_hide = if let Ok(app) = self.state.try_borrow() {
                        let suppress_active = app
                            .suppress_deactivate_until
                            .is_some_and(|until| Instant::now() < until);
                        !app.cfg.pinned
                            && app.state.note_editor.is_none()
                            && !suppress_active
                            && self.pref_hwnd.get().0.is_null()
                    } else {
                        false
                    };
                    if should_hide {
                        self.hide_window();
                    }
                }
                Some(LRESULT(0))
            }
            WM_TIMER => {
                match wparam.0 {
                    TIMER_IDLE_RECLAIM => {
                        unsafe {
                            let _ = KillTimer(self.hwnd, TIMER_IDLE_RECLAIM);
                        }
                        if let Ok(mut guard) = self.state.try_borrow_mut() {
                            let app = &mut *guard;
                            if !app.visible {
                                // 保留轻量 ~1MB 软件 D2D 目标、150 条截断首屏列表与至多 6 张热缩略图（<=4MB），
                                // 既保证 Alt+V 秒开零闪白，又回收大块滚动图片与 SQLite 页缓存并压缩工作集。
                                app.renderer.clear_lightbox_bitmap();
                                app.pixel_cache.trim_to(6, 4 * 1024 * 1024);
                                app.in_flight_thumbs.clear();
                                app.thumb_generation = app.thumb_generation.wrapping_add(1);
                                app.db.checkpoint_passive();
                                clipboard::trim_working_set();
                            }
                        }
                    }
                    TIMER_TOAST => {
                        let expired = if let Ok(mut app) = self.state.try_borrow_mut() {
                            let now = app.now_ms();
                            app.state.prune_expired_toast(now)
                        } else {
                            false
                        };
                        if expired {
                            unsafe {
                                let _ = KillTimer(self.hwnd, TIMER_TOAST);
                            }
                            self.invalidate();
                        }
                    }
                    TIMER_SEARCH_DEBOUNCE => {
                        unsafe {
                            let _ = KillTimer(self.hwnd, TIMER_SEARCH_DEBOUNCE);
                        }
                        if let Ok(mut app) = self.state.try_borrow_mut() {
                            app.reload_list(true, false);
                        }
                        self.invalidate();
                    }
                    TIMER_FOCUS_GUARD => {
                        if !self.screenshot_mode && !self.in_tray_menu.get() {
                            let should_check = if let Ok(app) = self.state.try_borrow() {
                                let suppress_active = app
                                    .suppress_deactivate_until
                                    .is_some_and(|until| Instant::now() < until);
                                app.visible
                                    && !app.cfg.pinned
                                    && app.state.note_editor.is_none()
                                    && !suppress_active
                                    && self.pref_hwnd.get().0.is_null()
                            } else {
                                false
                            };
                            if should_check {
                                let fg = unsafe { GetForegroundWindow() };
                                let still_ours = fg == self.hwnd
                                    || (!fg.0.is_null()
                                        && unsafe { IsChild(self.hwnd, fg).as_bool() });
                                if !still_ours {
                                    self.hide_window();
                                }
                            }
                        }
                    }
                    TIMER_SCREENSHOT => {
                        self.finish_screenshot();
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_CLOSE => {
                if self.screenshot_mode {
                    unsafe {
                        let _ = DestroyWindow(self.hwnd);
                    }
                } else {
                    self.hide_window();
                }
                Some(LRESULT(0))
            }
            WM_DESTROY => {
                self.cleanup_on_destroy();
                unsafe {
                    PostQuitMessage(0);
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCALCSIZE && wparam.0 != 0 {
        return LRESULT(0);
    }
    if msg == WM_NCACTIVATE {
        // 拦截 WS_THICKFRAME 激活时的经典灰色非客户区外框重绘
        return LRESULT(1);
    }
    if msg == WM_NCPAINT {
        return LRESULT(0);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const AppWindow;
    if !ptr.is_null() {
        let win = &*ptr;
        if let Some(res) = win.handle_message(msg, wparam, lparam) {
            return res;
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn pref_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCALCSIZE && wparam.0 != 0 {
        return LRESULT(0);
    }
    if msg == WM_NCACTIVATE {
        return LRESULT(1);
    }
    if msg == WM_NCPAINT {
        return LRESULT(0);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const AppWindow;
    if !ptr.is_null() {
        let win = &*ptr;
        if let Some(res) = win.handle_pref_message(hwnd, msg, wparam, lparam) {
            return res;
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn is_ime_composing(hwnd: HWND, flag: &Cell<bool>) -> bool {
    if flag.get() {
        return true;
    }
    let himc = ImmGetContext(hwnd);
    if !himc.is_invalid() {
        let comp_len = ImmGetCompositionStringW(himc, GCS_COMPSTR, None, 0);
        let _ = ImmReleaseContext(hwnd, himc);
        if comp_len > 0 {
            return true;
        }
    }
    false
}

unsafe extern "system" fn search_edit_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    uid_subclass: usize,
    ref_data: usize,
) -> LRESULT {
    let win_ptr = ref_data as *const AppWindow;
    if win_ptr.is_null() {
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(search_edit_subclass_proc), uid_subclass);
        }
        return DefSubclassProc(hwnd, msg, wparam, lparam);
    }
    let win = &*win_ptr;

    match msg {
        WM_IME_STARTCOMPOSITION => {
            win.search_ime_composing.set(true);
            let _ = InvalidateRect(hwnd, None, false);
        }
        WM_IME_ENDCOMPOSITION => {
            win.search_ime_composing.set(false);
            let _ = InvalidateRect(hwnd, None, false);
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            if vk == VK_PROCESSKEY_RAW || is_ime_composing(hwnd, &win.search_ime_composing) {
                return DefSubclassProc(hwnd, msg, wparam, lparam);
            }
            let ctrl = (GetKeyState(0x11) as u16 & 0x8000) != 0;
            if ctrl && vk == 0x46 {
                SendMessageW(hwnd, EM_SETSEL_RAW, WPARAM(0), LPARAM(-1isize));
                return LRESULT(0);
            }
            if matches!(vk, 0x09 | 0x0D | 0x1B | 0x26 | 0x28) {
                let _ = PostMessageW(win.hwnd, WM_USER_EDIT_KEY, wparam, lparam);
                return LRESULT(0);
            }
            if vk == 0x20 && GetWindowTextLengthW(hwnd) == 0 {
                let _ = PostMessageW(win.hwnd, WM_USER_EDIT_KEY, wparam, lparam);
                return LRESULT(0);
            }
        }
        WM_CHAR => {
            if is_ime_composing(hwnd, &win.search_ime_composing) {
                return DefSubclassProc(hwnd, msg, wparam, lparam);
            }
            let ch = wparam.0 as u32;
            if ch == 0x0D || ch == 0x1B || ch == 0x09 {
                return LRESULT(0);
            }
            if ch == 0x20 && GetWindowTextLengthW(hwnd) == 0 {
                return LRESULT(0);
            }
        }
        WM_ERASEBKGND => {
            let hdc = HDC(wparam.0 as *mut core::ffi::c_void);
            if !hdc.0.is_null() {
                if let Ok(app) = win.state.try_borrow() {
                    let mut rc = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rc);
                    let _ = FillRect(hdc, &rc, app.gdi.search_bg_brush);
                    return LRESULT(1);
                }
            }
        }
        0x0318 => {
            let hdc = HDC(wparam.0 as *mut core::ffi::c_void);
            if !hdc.0.is_null() {
                if let Ok(app) = win.state.try_borrow() {
                    let mut rc = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rc);
                    let _ = FillRect(hdc, &rc, app.gdi.search_bg_brush);
                }
            }
            let res = DefSubclassProc(hwnd, msg, wparam, lparam);
            if !hdc.0.is_null()
                && GetWindowTextLengthW(hwnd) == 0
                && !is_ime_composing(hwnd, &win.search_ime_composing)
            {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                rc.left += 2;
                let font_raw = SendMessageW(hwnd, WM_GETFONT, WPARAM(0), LPARAM(0)).0;
                let old_font = if font_raw != 0 {
                    SelectObject(hdc, HGDIOBJ(font_raw as *mut core::ffi::c_void))
                } else {
                    HGDIOBJ::default()
                };
                let old_bk = SetBkMode(hdc, TRANSPARENT);
                let old_color = SetTextColor(hdc, win.placeholder_colorref.get());
                let mut placeholder: Vec<u16> = "搜索".encode_utf16().collect();
                let _ = DrawTextW(
                    hdc,
                    &mut placeholder,
                    &mut rc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                let _ = SetTextColor(hdc, old_color);
                if old_bk != 0 {
                    let _ = SetBkMode(hdc, BACKGROUND_MODE(old_bk as u32));
                }
                if !old_font.0.is_null() {
                    let _ = SelectObject(hdc, old_font);
                }
            }
            return res;
        }
        WM_PAINT => {
            let res = DefSubclassProc(hwnd, msg, wparam, lparam);
            if GetWindowTextLengthW(hwnd) == 0 && !is_ime_composing(hwnd, &win.search_ime_composing)
            {
                let hdc = GetDC(hwnd);
                if !hdc.0.is_null() {
                    let mut rc = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rc);
                    if let Ok(app) = win.state.try_borrow() {
                        let _ = FillRect(hdc, &rc, app.gdi.search_bg_brush);
                    }
                    rc.left += 2;
                    let font_raw = SendMessageW(hwnd, WM_GETFONT, WPARAM(0), LPARAM(0)).0;
                    let old_font = if font_raw != 0 {
                        SelectObject(hdc, HGDIOBJ(font_raw as *mut core::ffi::c_void))
                    } else {
                        HGDIOBJ::default()
                    };
                    let old_bk = SetBkMode(hdc, TRANSPARENT);
                    let old_color = SetTextColor(hdc, win.placeholder_colorref.get());
                    let mut placeholder: Vec<u16> = "搜索".encode_utf16().collect();
                    let _ = DrawTextW(
                        hdc,
                        &mut placeholder,
                        &mut rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                    let _ = SetTextColor(hdc, old_color);
                    if old_bk != 0 {
                        let _ = SetBkMode(hdc, BACKGROUND_MODE(old_bk as u32));
                    }
                    if !old_font.0.is_null() {
                        let _ = SelectObject(hdc, old_font);
                    }
                    let _ = ReleaseDC(hwnd, hdc);
                }
            }
            return res;
        }
        WM_MOUSEMOVE => {
            if !win.search_edit_tracking.get() {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                win.search_edit_tracking.set(true);
                let _ = PostMessageW(win.hwnd, WM_USER_EDIT_HOVER, WPARAM(1), LPARAM(0));
            }
        }
        WM_MOUSELEAVE => {
            win.search_edit_tracking.set(false);
            let _ = PostMessageW(win.hwnd, WM_USER_EDIT_HOVER, WPARAM(0), LPARAM(0));
        }
        WM_SETFOCUS => {
            let _ = PostMessageW(win.hwnd, WM_USER_EDIT_FOCUS, WPARAM(1), LPARAM(0));
            let _ = InvalidateRect(hwnd, None, false);
        }
        WM_KILLFOCUS => {
            let _ = PostMessageW(win.hwnd, WM_USER_EDIT_FOCUS, WPARAM(0), LPARAM(0));
            let _ = InvalidateRect(hwnd, None, false);
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(search_edit_subclass_proc), uid_subclass);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn note_edit_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    uid_subclass: usize,
    ref_data: usize,
) -> LRESULT {
    let win_ptr = ref_data as *const AppWindow;
    if win_ptr.is_null() {
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(note_edit_subclass_proc), uid_subclass);
        }
        return DefSubclassProc(hwnd, msg, wparam, lparam);
    }
    let win = &*win_ptr;

    match msg {
        WM_IME_STARTCOMPOSITION => {
            win.note_ime_composing.set(true);
        }
        WM_IME_ENDCOMPOSITION => {
            win.note_ime_composing.set(false);
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            if vk == VK_PROCESSKEY_RAW || is_ime_composing(hwnd, &win.note_ime_composing) {
                return DefSubclassProc(hwnd, msg, wparam, lparam);
            }
            if vk == 0x0D || vk == 0x1B {
                let _ = PostMessageW(win.hwnd, WM_USER_NOTE_KEY, wparam, lparam);
                return LRESULT(0);
            }
        }
        WM_CHAR => {
            if is_ime_composing(hwnd, &win.note_ime_composing) {
                return DefSubclassProc(hwnd, msg, wparam, lparam);
            }
            let ch = wparam.0 as u32;
            if ch == 0x0D || ch == 0x1B {
                return LRESULT(0);
            }
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(note_edit_subclass_proc), uid_subclass);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

/// 强制将窗口提升到真实前台激活态（解决热键/托盘/二次启动未拿前台导致失焦不自动隐藏的问题）。
fn force_foreground_window(hwnd: HWND) {
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() == hwnd {
            return;
        }
        let fg = GetForegroundWindow();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let cur_tid = GetCurrentThreadId();
        if fg_tid != 0 && fg_tid != cur_tid {
            let attached = AttachThreadInput(cur_tid, fg_tid, true).as_bool();
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            if attached {
                let _ = AttachThreadInput(cur_tid, fg_tid, false);
            }
        } else {
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

fn is_valid_paste_target(hwnd: HWND, self_hwnd: HWND) -> bool {
    if hwnd.0.is_null() || hwnd == self_hwnd {
        return false;
    }
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return false;
        }
        let mut buf = [0u16; 128];
        let len = GetClassNameW(hwnd, &mut buf);
        if len > 0 {
            let cls = String::from_utf16_lossy(&buf[..len as usize]);
            if matches!(
                cls.as_str(),
                "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "NotifyIconOverflowWindow"
                    | "Progman"
                    | "WorkerW"
            ) {
                return false;
            }
        }
    }
    true
}

fn clip_fingerprint_for_item(item: &ClipItem, plain_only: bool) -> (ClipType, i64) {
    if plain_only {
        match item.clip_type {
            ClipType::Html | ClipType::Rtf => {
                let text = if !item.search.trim().is_empty() {
                    item.search.as_str()
                } else {
                    item.value.as_str()
                };
                return (ClipType::Text, stable_hash64(text.as_bytes()));
            }
            ClipType::Image => {
                return (ClipType::Text, stable_hash64(item.search.as_bytes()));
            }
            ClipType::Files => {
                let files = parse_files_json(&item.value);
                let joined = if !files.is_empty() {
                    files.join("\r\n")
                } else {
                    item.search.clone()
                };
                return (ClipType::Text, stable_hash64(joined.as_bytes()));
            }
            ClipType::Text => {}
        }
    }
    (item.clip_type, stable_hash64(item.value.as_bytes()))
}

fn delete_image_and_thumb(images_dir: &Path, thumbs_dir: &Path, img_val: &str) {
    if img_val.trim().is_empty() {
        return;
    }
    if let Some(img_path) = db::resolve_safe_image_path(images_dir, img_val) {
        let _ = std::fs::remove_file(&img_path);
        if let Some(fname) = img_path.file_name().and_then(|s| s.to_str()) {
            let _ = std::fs::remove_file(thumbs_dir.join(image_cache::thumb_cache_filename(fname)));
        }
        if let Some(stem) = img_path.file_stem().and_then(|s| s.to_str()) {
            let _ = std::fs::remove_file(thumbs_dir.join(format!("{stem}_t480.png")));
            let _ = std::fs::remove_file(thumbs_dir.join(format!("{stem}.png")));
        }
    }
}

fn spawn_thumb_worker(hwnd: HWND) -> (Sender<ThumbRequest>, Receiver<ThumbResult>) {
    let (req_tx, req_rx) = mpsc::channel::<ThumbRequest>();
    let (res_tx, res_rx) = mpsc::channel::<ThumbResult>();
    let hwnd_raw = hwnd.0 as isize;

    let _ = thread::Builder::new()
        .name("ecorust-thumbs".to_string())
        .spawn(move || {
            let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            while let Ok(job) = req_rx.recv() {
                let target_hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
                match job {
                    ThumbRequest::CardThumb {
                        id,
                        generation,
                        image_path,
                        thumbs_dir,
                        max_w,
                        max_h,
                        long_screenshot,
                    } => {
                        let pixels = if long_screenshot {
                            image_cache::decode_scaled_bgra(&image_path, max_w, max_h).ok()
                        } else {
                            image_cache::load_or_create_thumbnail(
                                &image_path,
                                &thumbs_dir,
                                max_w,
                                max_h,
                            )
                            .ok()
                        };
                        let _ = res_tx.send(ThumbResult::CardThumb {
                            id,
                            generation,
                            pixels,
                        });
                        unsafe {
                            let _ =
                                PostMessageW(target_hwnd, WM_USER_THUMB_READY, WPARAM(0), LPARAM(0));
                        }
                    }
                    ThumbRequest::LightboxFull {
                        id,
                        image_path,
                        max_w,
                        max_h,
                    } => {
                        let result = image_cache::decode_scaled_bgra(&image_path, max_w, max_h);
                        let _ = res_tx.send(ThumbResult::LightboxFull { id, result });
                        unsafe {
                            let _ = PostMessageW(
                                target_hwnd,
                                WM_USER_LIGHTBOX_READY,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                }
            }
            if com_ok {
                unsafe { CoUninitialize() };
            }
        });

    (req_tx, res_rx)
}

fn spawn_ocr_worker(hwnd: HWND) -> (Sender<OcrRequest>, Receiver<OcrResult>) {
    let (req_tx, req_rx) = mpsc::channel::<OcrRequest>();
    let (res_tx, res_rx) = mpsc::channel::<OcrResult>();
    let hwnd_raw = hwnd.0 as isize;

    let _ = thread::Builder::new()
        .name("ecorust-ocr".to_string())
        .spawn(move || {
            let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            while let Ok(job) = req_rx.recv() {
                let text = ocr::recognize_image_file(&job.image_path);
                let _ = res_tx.send(OcrResult {
                    id: job.id,
                    text,
                    manual: job.manual,
                });
                let target_hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
                unsafe {
                    let _ = PostMessageW(target_hwnd, WM_USER_OCR_DONE, WPARAM(0), LPARAM(0));
                }
            }
            if com_ok {
                unsafe { CoUninitialize() };
            }
        });

    (req_tx, res_rx)
}

fn create_child_edit(
    parent: HWND,
    hinst: HINSTANCE,
    id: usize,
    font: HFONT,
    visible: bool,
) -> Result<HWND, String> {
    let mut style = WS_CHILD.0 | ES_AUTOHSCROLL_RAW;
    if visible {
        style |= WS_VISIBLE.0;
    }
    let edit = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WINDOW_STYLE(style),
            0,
            0,
            100,
            20,
            parent,
            HMENU(id as *mut core::ffi::c_void),
            hinst,
            None,
        )
    }
    .map_err(|e| format!("创建子 EDIT 控件失败: {e}"))?;
    unsafe {
        SendMessageW(edit, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(0));
    }
    Ok(edit)
}

fn apply_cursor(kind: CursorKind) {
    let res_id = match kind {
        CursorKind::Arrow => IDC_ARROW,
        CursorKind::Hand => IDC_HAND,
        CursorKind::IBeam => IDC_IBEAM,
    };
    unsafe {
        if let Ok(cur) = LoadCursorW(HINSTANCE::default(), res_id) {
            SetCursor(cur);
        }
    }
}

fn load_app_icon(hinst: HINSTANCE) -> HICON {
    unsafe {
        if let Ok(h) = LoadImageW(
            hinst,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        ) {
            return HICON(h.0);
        }
        LoadIconW(HINSTANCE::default(), IDI_APPLICATION).unwrap_or_default()
    }
}

/// 启用 Win11 圆角 + 深浅沉浸模式 + 禁用系统灰色外框（保留柔和 DWM 四周立体阴影）。
fn apply_dwm_attributes(hwnd: HWND, is_dark: bool) {
    const DWMWA_COLOR_NONE_RAW: u32 = 0xFFFF_FFFE;
    unsafe {
        let pref: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&pref as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
        let dark_val: i32 = if is_dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark_val as *const i32).cast(),
            size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&DWMWA_COLOR_NONE_RAW as *const u32).cast(),
            size_of::<u32>() as u32,
        );
        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 0,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

/// 切换 DWM 窗口隐身（Cloak），用于在窗口绘制完完整首帧之前防止桌面合成器露出白屏。
fn set_window_cloaked(hwnd: HWND, cloaked: bool) {
    let val: u32 = if cloaked { 1 } else { 0 };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            (&val as *const u32).cast(),
            size_of::<u32>() as u32,
        );
    }
}

fn capture_window_screenshot(hwnd: HWND, out_path: &Path) -> Result<(), String> {
    unsafe {
        let mut wr = RECT::default();
        GetWindowRect(hwnd, &mut wr).map_err(|e| format!("GetWindowRect 失败: {e}"))?;
        let w = (wr.right - wr.left).max(1);
        let h = (wr.bottom - wr.top).max(1);

        let screen_dc = GetDC(HWND::default());
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.0.is_null() {
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return Err("CreateCompatibleDC 失败".to_string());
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut core::ffi::c_void = core::ptr::null_mut();
        let hbmp: HBITMAP = match CreateDIBSection(
            mem_dc,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            HANDLE::default(),
            0,
        ) {
            Ok(b) => b,
            Err(e) => {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(HWND::default(), screen_dc);
                return Err(format!("CreateDIBSection 失败: {e}"));
            }
        };

        let old_obj = SelectObject(mem_dc, HGDIOBJ(hbmp.0));
        let ok = PrintWindow(hwnd, mem_dc, PW_RENDERFULLCONTENT).as_bool();

        let byte_len = (w as usize) * (h as usize) * 4;
        let mut bgra = vec![0u8; byte_len];
        if ok && !bits_ptr.is_null() {
            core::ptr::copy_nonoverlapping(bits_ptr as *const u8, bgra.as_mut_ptr(), byte_len);
            for px in bgra.chunks_exact_mut(4) {
                px[3] = 255;
            }
        }

        let _ = SelectObject(mem_dc, old_obj);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(HWND::default(), screen_dc);

        if !ok {
            return Err("PrintWindow 截图失败".to_string());
        }

        if let Some(parent) = out_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let pixels = ImagePixels {
            width: w as u32,
            height: h as u32,
            bgra,
            has_alpha: false,
        };
        image_cache::save_bgra_as_png(&pixels, out_path)
    }
}

fn monitor_work_area_and_dpi(pt: POINT, fallback_dpi: u32) -> (RECT, u32) {
    unsafe {
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut dpi_x: u32 = 0;
        let mut dpi_y: u32 = 0;
        let dpi = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x >= 96
        {
            dpi_x
        } else {
            fallback_dpi.max(96)
        };
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return (mi.rcWork, dpi);
        }
        (
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            },
            dpi,
        )
    }
}

fn parse_hotkey(spec: &str) -> (HOT_KEY_MODIFIERS, u32) {
    let mut mods = MOD_NOREPEAT;
    let mut vk: u32 = b'V' as u32;
    let mut has_mod = false;

    for raw in spec.split('+') {
        let token = raw.trim().to_ascii_uppercase();
        if token.is_empty() {
            continue;
        }
        match token.as_str() {
            "ALT" => {
                mods |= MOD_ALT;
                has_mod = true;
            }
            "CTRL" | "CONTROL" => {
                mods |= MOD_CONTROL;
                has_mod = true;
            }
            "SHIFT" => {
                mods |= MOD_SHIFT;
                has_mod = true;
            }
            "WIN" | "SUPER" | "META" => {
                mods |= MOD_WIN;
                has_mod = true;
            }
            "SPACE" => vk = 0x20,
            "INSERT" | "INS" => vk = 0x2D,
            s if s.len() == 1 => {
                let b = s.as_bytes()[0];
                if b.is_ascii_alphanumeric() {
                    vk = b as u32;
                }
            }
            s if s.starts_with('F') => {
                if let Ok(n) = s[1..].parse::<u32>() {
                    if (1..=12).contains(&n) {
                        vk = 0x6F + n;
                    }
                }
            }
            _ => {}
        }
    }

    if !has_mod {
        mods |= MOD_ALT;
    }
    (mods, vk)
}

fn read_window_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let written = GetWindowTextW(hwnd, &mut buf);
        if written <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..written as usize])
    }
}

unsafe fn move_child_dip(hwnd: HWND, rect: RectF, dpi: u32) {
    let x = dip_to_px(rect.left, dpi);
    let y = dip_to_px(rect.top, dpi);
    let w = dip_to_px(rect.width(), dpi).max(20);
    let h = dip_to_px(rect.height(), dpi).max(16);
    let _ = MoveWindow(hwnd, x, y, w, h, true);
}

#[inline]
fn dip_to_px(dip: f32, dpi: u32) -> i32 {
    (dip * (dpi as f32) / 96.0).round() as i32
}

#[inline]
fn px_to_dip(px: i32, dpi: u32) -> f32 {
    (px as f32) * 96.0 / (dpi.max(96) as f32)
}

#[inline]
fn get_x_lparam(lp: LPARAM) -> i32 {
    (lp.0 & 0xFFFF) as i16 as i32
}

#[inline]
fn get_y_lparam(lp: LPARAM) -> i32 {
    ((lp.0 >> 16) & 0xFFFF) as i16 as i32
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_wide_fixed<const N: usize>(s: &str, dst: &mut [u16; N]) {
    dst.fill(0);
    for (slot, unit) in dst.iter_mut().take(N.saturating_sub(1)).zip(s.encode_utf16()) {
        *slot = unit;
    }
}
