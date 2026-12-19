//! Win32 剪贴板监听、全格式采集与写回、无干扰 Ctrl+V 模拟粘贴及工作集裁剪。

use std::{
    fs,
    os::windows::process::CommandExt,
    path::Path,
    process::Command,
    sync::OnceLock,
    thread,
    time::Duration,
};

use windows::{
    core::w,
    Win32::{
        Foundation::{BOOL, GlobalFree, HANDLE, HGLOBAL, HWND, POINT},
        System::{
            DataExchange::{
                AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
                GetClipboardOwner, GetClipboardSequenceNumber, IsClipboardFormatAvailable,
                OpenClipboard, RegisterClipboardFormatW, RemoveClipboardFormatListener,
                SetClipboardData,
            },
            Memory::{
                GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
            },
            Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT},
            ProcessStatus::EmptyWorkingSet,
            Threading::GetCurrentProcess,
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD,
                KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
                MAPVK_VK_TO_VSC, VIRTUAL_KEY, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN,
                VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_V,
            },
            Shell::{DragQueryFileW, DROPFILES, HDROP},
        },
    },
};

use crate::{
    image_cache,
    model::{
        detect_subtype, parse_files_json, stable_hash128_hex, strip_html_to_text, ClipGroup,
        ClipItem, ClipType, NewClip,
    },
};

const OPEN_CLIPBOARD_RETRIES: usize = 6;
const OPEN_CLIPBOARD_BACKOFF_MS: u64 = 12;
const MAX_SEARCH_CHARS: usize = 32768;
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

static FMT_PNG: OnceLock<u32> = OnceLock::new();
static FMT_HTML: OnceLock<u32> = OnceLock::new();
static FMT_RTF: OnceLock<u32> = OnceLock::new();
static FMT_EXCLUDE_MONITOR: OnceLock<u32> = OnceLock::new();
static FMT_CAN_INCLUDE_HISTORY: OnceLock<u32> = OnceLock::new();
static FMT_VIEWER_IGNORE: OnceLock<u32> = OnceLock::new();

fn format_png() -> u32 {
    *FMT_PNG.get_or_init(|| unsafe { RegisterClipboardFormatW(w!("PNG")) })
}

fn format_html() -> u32 {
    *FMT_HTML.get_or_init(|| unsafe { RegisterClipboardFormatW(w!("HTML Format")) })
}

fn format_rtf() -> u32 {
    *FMT_RTF.get_or_init(|| unsafe { RegisterClipboardFormatW(w!("Rich Text Format")) })
}

fn format_exclude_monitor() -> u32 {
    *FMT_EXCLUDE_MONITOR.get_or_init(|| unsafe {
        RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"))
    })
}

fn format_can_include_history() -> u32 {
    *FMT_CAN_INCLUDE_HISTORY
        .get_or_init(|| unsafe { RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")) })
}

fn format_viewer_ignore() -> u32 {
    *FMT_VIEWER_IGNORE
        .get_or_init(|| unsafe { RegisterClipboardFormatW(w!("Clipboard Viewer Ignore")) })
}

/// 写回系统剪贴板的返回结果：无论后续格式写入是否半途失败，只要执行过 `EmptyClipboard()`，
/// 都会在 `CloseClipboard()` 后回传最新的系统剪贴板序列号，防止主循环自循环重采。
pub struct WriteClipboardOutcome {
    pub result: Result<(), String>,
    pub seq_after: Option<u32>,
}

/// RAII 剪贴板锁：最多重试 6 次（12ms 退避），离开作用域时必定 `CloseClipboard`。
struct ClipboardGuard;

impl ClipboardGuard {
    fn open(owner: HWND) -> Result<Self, String> {
        let mut last_err = String::new();
        for attempt in 0..OPEN_CLIPBOARD_RETRIES {
            match unsafe { OpenClipboard(owner) } {
                Ok(()) => return Ok(Self),
                Err(e) => {
                    last_err = e.to_string();
                    if attempt + 1 < OPEN_CLIPBOARD_RETRIES {
                        thread::sleep(Duration::from_millis(OPEN_CLIPBOARD_BACKOFF_MS));
                    }
                }
            }
        }
        Err(format!("打开系统剪贴板失败（已重试 {OPEN_CLIPBOARD_RETRIES} 次）: {last_err}"))
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// 注册窗口接收 `WM_CLIPBOARDUPDATE` 系统通知。
pub fn register_listener(hwnd: HWND) -> Result<(), String> {
    unsafe { AddClipboardFormatListener(hwnd) }
        .map_err(|e| format!("注册剪贴板监听失败: {e}"))
}

/// 注销窗口剪贴板监听。
pub fn unregister_listener(hwnd: HWND) {
    unsafe {
        let _ = RemoveClipboardFormatListener(hwnd);
    }
}

/// 返回系统剪贴板当前单调递增序列号。
pub fn sequence_number() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

/// 检查系统剪贴板当前所有者是否为指定窗口（用于辅助判断是否为本进程刚写回的内容）。
pub fn is_clipboard_owned_by(hwnd: HWND) -> bool {
    if hwnd.is_invalid() {
        return false;
    }
    matches!(unsafe { GetClipboardOwner() }, Ok(owner) if owner == hwnd)
}

/// 截断过长纯文本索引字段，避免超大文本占用过多内存或索引空间。
fn truncate_chars(s: &str, max_chars: usize) -> String {
    match s.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => s[..byte_idx].to_string(),
        None => s.to_string(),
    }
}

/// 在已持有 `ClipboardGuard` 的前提下读取指定剪贴板格式的原始字节。
fn read_clipboard_bytes(format: u32) -> Option<Vec<u8>> {
    let handle = unsafe { GetClipboardData(format) }.ok()?;
    let hglobal = HGLOBAL(handle.0);
    let size = unsafe { GlobalSize(hglobal) };
    if size == 0 {
        return None;
    }
    let ptr = unsafe { GlobalLock(hglobal) };
    if ptr.is_null() {
        return None;
    }
    let data = unsafe { std::slice::from_raw_parts(ptr as *const u8, size).to_vec() };
    unsafe {
        let _ = GlobalUnlock(hglobal);
    }
    Some(data)
}

/// 在已持有 `ClipboardGuard` 的前提下读取 `CF_UNICODETEXT` 并解码到首个 NUL 终止符。
fn read_clipboard_unicode_text() -> Option<String> {
    let handle = unsafe { GetClipboardData(u32::from(CF_UNICODETEXT.0)) }.ok()?;
    let hglobal = HGLOBAL(handle.0);
    let byte_size = unsafe { GlobalSize(hglobal) };
    if byte_size < 2 {
        return None;
    }
    let ptr = unsafe { GlobalLock(hglobal) };
    if ptr.is_null() {
        return None;
    }
    let u16_len = byte_size / 2;
    let slice = unsafe { std::slice::from_raw_parts(ptr as *const u16, u16_len) };
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    let text = String::from_utf16_lossy(&slice[..end]);
    unsafe {
        let _ = GlobalUnlock(hglobal);
    }
    Some(text)
}

/// 从 Windows `HTML Format` 头部解析指定字段的十进制字节偏移量。
fn parse_html_header_offset(header_text: &str, key: &str) -> Option<usize> {
    for line in header_text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(key) {
            if let Ok(val) = rest.trim().parse::<usize>() {
                return Some(val);
            }
        }
        if trimmed.starts_with('<') {
            break;
        }
    }
    None
}

/// 剥离 Windows `HTML Format` 元数据头（`Version:...StartHTML:...`），提取干净 HTML 片段/正文。
fn extract_html_fragment(raw: &[u8]) -> String {
    let trimmed_bytes = match raw.iter().position(|&b| b == 0) {
        Some(pos) => &raw[..pos],
        None => raw,
    };
    let head_slice = &trimmed_bytes[..trimmed_bytes.len().min(1024)];
    let head_str = String::from_utf8_lossy(head_slice);

    if let (Some(sf), Some(ef)) = (
        parse_html_header_offset(&head_str, "StartFragment:"),
        parse_html_header_offset(&head_str, "EndFragment:"),
    ) {
        if sf < ef && ef <= trimmed_bytes.len() {
            return String::from_utf8_lossy(&trimmed_bytes[sf..ef])
                .trim()
                .to_string();
        }
    }

    if let (Some(sh), Some(eh)) = (
        parse_html_header_offset(&head_str, "StartHTML:"),
        parse_html_header_offset(&head_str, "EndHTML:"),
    ) {
        if sh < eh && eh <= trimmed_bytes.len() {
            return String::from_utf8_lossy(&trimmed_bytes[sh..eh])
                .trim()
                .to_string();
        }
    }

    let full = String::from_utf8_lossy(trimmed_bytes);
    if let Some(idx) = full.find('<') {
        return full[idx..].trim().to_string();
    }
    full.trim().to_string()
}

/// 构造符合 Windows 规范的 `HTML Format` 字节流（UTF-8 + 精确字节偏移量 + NUL 结尾）。
fn build_windows_html_format(html_fragment: &str) -> Vec<u8> {
    const HEADER_TEMPLATE: &str = "Version:0.9\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\n";
    const PREFIX: &str = "<html>\r\n<body>\r\n<!--StartFragment-->";
    const SUFFIX: &str = "<!--EndFragment-->\r\n</body>\r\n</html>";

    let start_html = HEADER_TEMPLATE.len();
    let start_fragment = start_html + PREFIX.len();
    let end_fragment = start_fragment + html_fragment.len();
    let end_html = end_fragment + SUFFIX.len();

    let header = format!(
        "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
    );
    debug_assert_eq!(header.len(), start_html);

    let mut out = Vec::with_capacity(end_html + 1);
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(PREFIX.as_bytes());
    out.extend_from_slice(html_fragment.as_bytes());
    out.extend_from_slice(SUFFIX.as_bytes());
    out.push(0);
    out
}

/// 构造 `CF_HDROP` 所需的 `DROPFILES` 结构头 + UTF-16LE 双 NUL 终止文件路径列表。
fn build_dropfiles_bytes(paths: &[String]) -> Vec<u8> {
    let header_size = std::mem::size_of::<DROPFILES>();
    let df = DROPFILES {
        pFiles: header_size as u32,
        pt: POINT { x: 0, y: 0 },
        fNC: BOOL(0),
        fWide: BOOL(1),
    };

    let mut wide_chars: Vec<u16> = Vec::new();
    for p in paths {
        let trimmed = p.trim();
        if trimmed.is_empty() {
            continue;
        }
        wide_chars.extend(trimmed.encode_utf16());
        wide_chars.push(0);
    }
    wide_chars.push(0);

    let mut buf = Vec::with_capacity(header_size + wide_chars.len() * 2);
    let hdr = unsafe { std::slice::from_raw_parts(&df as *const DROPFILES as *const u8, header_size) };
    buf.extend_from_slice(hdr);
    for ch in wide_chars {
        buf.extend_from_slice(&ch.to_le_bytes());
    }
    buf
}

/// 在已持有 `ClipboardGuard` 且已清空剪贴板的前提下写入一种剪贴板格式。
fn set_clipboard_bytes(format: u32, data: &[u8]) -> Result<(), String> {
    let alloc_len = data.len().max(1);
    let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, alloc_len) }
        .map_err(|e| format!("GlobalAlloc 分配剪贴板内存失败: {e}"))?;

    let ptr = unsafe { GlobalLock(hmem) };
    if ptr.is_null() {
        unsafe {
            let _ = GlobalFree(hmem);
        }
        return Err("GlobalLock 锁定剪贴板内存失败".to_string());
    }

    if !data.is_empty() {
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), ptr as *mut u8, data.len());
        }
    }
    unsafe {
        let _ = GlobalUnlock(hmem);
    }

    if let Err(e) = unsafe { SetClipboardData(format, HANDLE(hmem.0)) } {
        unsafe {
            let _ = GlobalFree(hmem);
        }
        return Err(format!("SetClipboardData(format={format}) 失败: {e}"));
    }
    // 写入成功后由操作系统接管 hmem 所有权，绝不释放
    Ok(())
}

fn set_clipboard_unicode_text(text: &str) -> Result<(), String> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
    set_clipboard_bytes(u32::from(CF_UNICODETEXT.0), bytes)
}

/// 在已持有 `ClipboardGuard` 的前提下检测密码管理器等隐私排除标记。
fn should_ignore_private_clipboard() -> bool {
    let fmt_exclude = format_exclude_monitor();
    if fmt_exclude != 0 && unsafe { IsClipboardFormatAvailable(fmt_exclude) }.is_ok() {
        return true;
    }

    let fmt_viewer_ignore = format_viewer_ignore();
    if fmt_viewer_ignore != 0 && unsafe { IsClipboardFormatAvailable(fmt_viewer_ignore) }.is_ok() {
        return true;
    }

    let fmt_can_history = format_can_include_history();
    if fmt_can_history != 0 && unsafe { IsClipboardFormatAvailable(fmt_can_history) }.is_ok() {
        if let Some(bytes) = read_clipboard_bytes(fmt_can_history) {
            if bytes.len() >= 4
                && u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == 0
            {
                return true;
            }
        }
    }

    false
}

/// 采集当前系统剪贴板内容（按优先级：Files > Image > HTML > RTF > Plain Text）。
/// 遇到密码管理器隐私排除格式、空内容或纯空白文本返回 `Ok(None)`；
/// 高优先级格式延迟渲染返回空载荷时自动顺延尝试低优先级格式（如 `CF_UNICODETEXT`）。
pub fn capture_clipboard(images_dir: &Path) -> Result<Option<NewClip>, String> {
    let cf_hdrop = u32::from(CF_HDROP.0);
    let cf_dib = u32::from(CF_DIB.0);
    let cf_unicode = u32::from(CF_UNICODETEXT.0);
    let fmt_png = format_png();
    let fmt_html = format_html();
    let fmt_rtf = format_rtf();

    // 在持有剪贴板锁的极短临界区内完成内存拷贝，避免在持锁期间做磁盘 I/O 或 WIC 编解码
    enum RawCapture {
        None,
        Files(Vec<String>),
        Image {
            png: Option<Vec<u8>>,
            dib: Option<Vec<u8>>,
        },
        Html {
            raw_html: Vec<u8>,
            plain: Option<String>,
        },
        Rtf {
            raw_rtf: Vec<u8>,
            plain: Option<String>,
        },
        Text(String),
    }

    let raw = {
        let _guard = ClipboardGuard::open(HWND::default())?;

        if should_ignore_private_clipboard() {
            RawCapture::None
        } else {
            let mut captured = RawCapture::None;

            // 1. CF_HDROP 文件列表
            if matches!(captured, RawCapture::None)
                && unsafe { IsClipboardFormatAvailable(cf_hdrop) }.is_ok()
            {
                if let Ok(handle) = unsafe { GetClipboardData(cf_hdrop) } {
                    let hdrop = HDROP(handle.0);
                    let file_count = unsafe { DragQueryFileW(hdrop, 0xFFFF_FFFF, None) };
                    if file_count > 0 {
                        let mut paths = Vec::with_capacity(file_count as usize);
                        for idx in 0..file_count {
                            let len = unsafe { DragQueryFileW(hdrop, idx, None) };
                            if len == 0 {
                                continue;
                            }
                            let mut buf = vec![0u16; (len + 1) as usize];
                            let written = unsafe { DragQueryFileW(hdrop, idx, Some(&mut buf)) };
                            if written > 0 {
                                let valid_len = (written as usize).min(buf.len());
                                let s = String::from_utf16_lossy(&buf[..valid_len]);
                                if !s.is_empty() {
                                    paths.push(s);
                                }
                            }
                        }
                        if !paths.is_empty() {
                            captured = RawCapture::Files(paths);
                        }
                    }
                }
            }

            // 2. 图像（PNG 或 CF_DIB）
            if matches!(captured, RawCapture::None)
                && ((fmt_png != 0 && unsafe { IsClipboardFormatAvailable(fmt_png) }.is_ok())
                    || unsafe { IsClipboardFormatAvailable(cf_dib) }.is_ok())
            {
                let png = if fmt_png != 0 && unsafe { IsClipboardFormatAvailable(fmt_png) }.is_ok()
                {
                    read_clipboard_bytes(fmt_png)
                        .filter(|b| b.len() >= 24 && b.starts_with(&PNG_SIGNATURE))
                } else {
                    None
                };
                let dib = if unsafe { IsClipboardFormatAvailable(cf_dib) }.is_ok() {
                    read_clipboard_bytes(cf_dib).filter(|b| b.len() >= 12)
                } else {
                    None
                };
                if png.is_some() || dib.is_some() {
                    captured = RawCapture::Image { png, dib };
                }
            }

            // 3. HTML Format (+ CF_UNICODETEXT)
            if matches!(captured, RawCapture::None)
                && fmt_html != 0
                && unsafe { IsClipboardFormatAvailable(fmt_html) }.is_ok()
            {
                if let Some(raw_html) = read_clipboard_bytes(fmt_html)
                    .filter(|b| b.iter().any(|&c| c != 0 && !c.is_ascii_whitespace()))
                {
                    let plain = if unsafe { IsClipboardFormatAvailable(cf_unicode) }.is_ok() {
                        read_clipboard_unicode_text()
                    } else {
                        None
                    };
                    captured = RawCapture::Html { raw_html, plain };
                }
            }

            // 4. Rich Text Format (+ CF_UNICODETEXT)
            if matches!(captured, RawCapture::None)
                && fmt_rtf != 0
                && unsafe { IsClipboardFormatAvailable(fmt_rtf) }.is_ok()
            {
                if let Some(raw_rtf) = read_clipboard_bytes(fmt_rtf)
                    .filter(|b| b.iter().any(|&c| c != 0 && !c.is_ascii_whitespace()))
                {
                    let plain = if unsafe { IsClipboardFormatAvailable(cf_unicode) }.is_ok() {
                        read_clipboard_unicode_text()
                    } else {
                        None
                    };
                    captured = RawCapture::Rtf { raw_rtf, plain };
                }
            }

            // 5. 纯文本 CF_UNICODETEXT
            if matches!(captured, RawCapture::None)
                && unsafe { IsClipboardFormatAvailable(cf_unicode) }.is_ok()
            {
                if let Some(text) = read_clipboard_unicode_text() {
                    if !text.trim().is_empty() {
                        captured = RawCapture::Text(text);
                    }
                }
            }

            captured
        }
    };

    match raw {
        RawCapture::None => Ok(None),
        RawCapture::Files(paths) => {
            let total_size: u64 = paths
                .iter()
                .map(|p| {
                    fs::metadata(p)
                        .map(|m| if m.is_file() { m.len() } else { 0 })
                        .unwrap_or(0)
                })
                .fold(0u64, u64::saturating_add);
            let value = serde_json::to_string(&paths)
                .map_err(|e| format!("序列化文件列表失败: {e}"))?;
            let search = truncate_chars(&paths.join("\n"), MAX_SEARCH_CHARS);
            Ok(Some(NewClip {
                id: None,
                clip_type: ClipType::Files,
                group: ClipGroup::Files,
                value,
                search,
                count: total_size.min(i64::MAX as u64) as i64,
                width: 0,
                height: 0,
                favorite: false,
                create_time: None,
                note: String::new(),
                subtype: String::new(),
            }))
        }
        RawCapture::Image { png, dib } => {
            fs::create_dir_all(images_dir).map_err(|e| format!("创建图片目录失败: {e}"))?;
            let valid_png = png
                .as_deref()
                .filter(|b| b.len() >= 24 && b.starts_with(&PNG_SIGNATURE));
            let hash_hex = if let Some(p) = valid_png {
                stable_hash128_hex(p)
            } else if let Some(d) = dib.as_deref() {
                stable_hash128_hex(d)
            } else {
                return Err("剪贴板缺少有效的 PNG 或 CF_DIB 图像数据".to_string());
            };
            let filename = format!("{hash_hex}.png");
            let out_path = images_dir.join(&filename);

            // 内容寻址去重：相同指纹的非空图片已落盘且头信息有效时直接复用，零冗余写盘、零孤儿文件
            let (w, h, file_bytes) = if let Ok(meta) = fs::metadata(&out_path) {
                if meta.is_file() && meta.len() > 0 {
                    match image_cache::probe_image_dimensions(&out_path) {
                        Ok((w, h)) => (w, h, meta.len()),
                        Err(_) => image_cache::save_dib_or_png_to_file(
                            valid_png,
                            dib.as_deref(),
                            &out_path,
                        )?,
                    }
                } else {
                    image_cache::save_dib_or_png_to_file(valid_png, dib.as_deref(), &out_path)?
                }
            } else {
                image_cache::save_dib_or_png_to_file(valid_png, dib.as_deref(), &out_path)?
            };

            Ok(Some(NewClip {
                id: None,
                clip_type: ClipType::Image,
                group: ClipGroup::Image,
                value: filename,
                search: String::new(),
                count: file_bytes.min(i64::MAX as u64) as i64,
                width: w as i32,
                height: h as i32,
                favorite: false,
                create_time: None,
                note: String::new(),
                subtype: String::new(),
            }))
        }
        RawCapture::Html { raw_html, plain } => {
            let html = extract_html_fragment(&raw_html);
            let text = match plain {
                Some(t) if !t.trim().is_empty() => t,
                _ => strip_html_to_text(&html),
            };
            if html.trim().is_empty() && text.trim().is_empty() {
                return Ok(None);
            }
            let count = text.chars().count() as i64;
            let subtype = detect_subtype(&text);
            let search = truncate_chars(&text, MAX_SEARCH_CHARS);
            let (clip_type, value) = if html.trim().is_empty() {
                (ClipType::Text, text)
            } else {
                (ClipType::Html, html)
            };
            Ok(Some(NewClip {
                id: None,
                clip_type,
                group: ClipGroup::Text,
                value,
                search,
                count,
                width: 0,
                height: 0,
                favorite: false,
                create_time: None,
                note: String::new(),
                subtype,
            }))
        }
        RawCapture::Rtf { raw_rtf, plain } => {
            let trimmed = match raw_rtf.iter().position(|&b| b == 0) {
                Some(pos) => &raw_rtf[..pos],
                None => &raw_rtf[..],
            };
            let rtf = String::from_utf8_lossy(trimmed).into_owned();
            let text = plain.unwrap_or_default();
            if rtf.trim().is_empty() && text.trim().is_empty() {
                return Ok(None);
            }
            let count = if !text.is_empty() {
                text.chars().count()
            } else {
                rtf.chars().count()
            } as i64;
            let subtype = detect_subtype(&text);
            let search = truncate_chars(&text, MAX_SEARCH_CHARS);
            Ok(Some(NewClip {
                id: None,
                clip_type: ClipType::Rtf,
                group: ClipGroup::Text,
                value: rtf,
                search,
                count,
                width: 0,
                height: 0,
                favorite: false,
                create_time: None,
                note: String::new(),
                subtype,
            }))
        }
        RawCapture::Text(text) => {
            if text.trim().is_empty() {
                return Ok(None);
            }
            let subtype = detect_subtype(&text);
            let count = text.chars().count() as i64;
            let search = truncate_chars(&text, MAX_SEARCH_CHARS);
            Ok(Some(NewClip {
                id: None,
                clip_type: ClipType::Text,
                group: ClipGroup::Text,
                value: text,
                search,
                count,
                width: 0,
                height: 0,
                favorite: false,
                create_time: None,
                note: String::new(),
                subtype,
            }))
        }
    }
}

/// 将指定历史条目写回系统剪贴板（以 `owner` 作为剪贴板所有者窗口）。
/// 只要执行过 `EmptyClipboard()`，无论后续格式写入是否部分失败，都会在 `CloseClipboard()` 后
/// 返回最新 `seq_after = Some(sequence_number())`，便于主循环可靠识别并忽略自身写回事件。
pub fn write_item_to_clipboard(
    owner: HWND,
    item: &ClipItem,
    images_dir: &Path,
    plain_only: bool,
) -> WriteClipboardOutcome {
    // 若为图片条目，提前在持锁与清空剪贴板之前完成安全路径校验及 WIC -> CF_DIB 解码
    let prepared_image = if item.clip_type == ClipType::Image && !plain_only {
        let Some(img_path) = crate::db::resolve_safe_image_path(images_dir, &item.value) else {
            return WriteClipboardOutcome {
                result: Err(format!("图片路径非法或超出受控目录: {}", item.value)),
                seq_after: None,
            };
        };
        match image_cache::encode_png_to_dib_bytes(&img_path) {
            Ok(pair) => Some(pair),
            Err(e) => {
                return WriteClipboardOutcome {
                    result: Err(e),
                    seq_after: None,
                };
            }
        }
    } else {
        None
    };

    let prepared_image_plain = if item.clip_type == ClipType::Image && plain_only {
        if !item.search.trim().is_empty() {
            Some(item.search.clone())
        } else {
            let Some(img_path) = crate::db::resolve_safe_image_path(images_dir, &item.value) else {
                return WriteClipboardOutcome {
                    result: Err(format!("图片路径非法或超出受控目录: {}", item.value)),
                    seq_after: None,
                };
            };
            Some(img_path.to_string_lossy().into_owned())
        }
    } else {
        None
    };

    let mut emptied = false;
    let result: Result<(), String> = {
        let guard = match ClipboardGuard::open(owner) {
            Ok(g) => g,
            Err(e) => {
                return WriteClipboardOutcome {
                    result: Err(e),
                    seq_after: None,
                };
            }
        };

        let res = (|| -> Result<(), String> {
            unsafe { EmptyClipboard() }.map_err(|e| format!("清空剪贴板失败: {e}"))?;
            emptied = true;

            match item.clip_type {
                ClipType::Text => {
                    set_clipboard_unicode_text(&item.value)?;
                }
                ClipType::Html => {
                    let plain = if !item.search.is_empty() {
                        item.search.clone()
                    } else {
                        strip_html_to_text(&item.value)
                    };
                    set_clipboard_unicode_text(&plain)?;
                    if !plain_only {
                        let fmt_html = format_html();
                        if fmt_html != 0 {
                            let html_bytes = build_windows_html_format(&item.value);
                            set_clipboard_bytes(fmt_html, &html_bytes)?;
                        }
                    }
                }
                ClipType::Rtf => {
                    let plain = if !item.search.is_empty() {
                        item.search.as_str()
                    } else {
                        item.value.as_str()
                    };
                    set_clipboard_unicode_text(plain)?;
                    if !plain_only {
                        let fmt_rtf = format_rtf();
                        if fmt_rtf != 0 {
                            let mut bytes = item.value.as_bytes().to_vec();
                            if !bytes.ends_with(&[0]) {
                                bytes.push(0);
                            }
                            set_clipboard_bytes(fmt_rtf, &bytes)?;
                        }
                    }
                }
                ClipType::Image => {
                    if plain_only {
                        if let Some(text) = prepared_image_plain.as_deref() {
                            set_clipboard_unicode_text(text)?;
                        }
                    } else if let Some((png_bytes, dib_bytes)) = prepared_image {
                        let fmt_png = format_png();
                        if fmt_png != 0 {
                            set_clipboard_bytes(fmt_png, &png_bytes)?;
                        }
                        set_clipboard_bytes(u32::from(CF_DIB.0), &dib_bytes)?;
                    }
                }
                ClipType::Files => {
                    let files = parse_files_json(&item.value);
                    if plain_only || files.is_empty() {
                        let joined = if !files.is_empty() {
                            files.join("\r\n")
                        } else {
                            item.search.clone()
                        };
                        set_clipboard_unicode_text(&joined)?;
                    } else {
                        let drop_bytes = build_dropfiles_bytes(&files);
                        set_clipboard_bytes(u32::from(CF_HDROP.0), &drop_bytes)?;
                    }
                }
            }
            Ok(())
        })();

        drop(guard);
        res
    };

    let seq_after = if emptied {
        Some(sequence_number())
    } else {
        None
    };

    WriteClipboardOutcome { result, seq_after }
}

fn is_key_down(vk: VIRTUAL_KEY) -> bool {
    ((unsafe { GetAsyncKeyState(i32::from(vk.0)) } as u16) & 0x8000) != 0
}

fn is_extended_key(vk: VIRTUAL_KEY) -> bool {
    matches!(vk, VK_RMENU | VK_LWIN | VK_RWIN | VK_RCONTROL)
}

fn keyboard_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
    let scan = unsafe { MapVirtualKeyW(u32::from(vk.0), MAPVK_VK_TO_VSC) } as u16;
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if is_extended_key(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if key_up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// 等待物理 Alt/Win 松开并安全中和残留修饰键后，发送 `Ctrl+V` 模拟粘贴到前台目标窗口。
/// 若等待超时后 Alt/Win 仍处于按下状态，先压入 `VK_LCONTROL` 再抬起 Alt/Win，避免误激活菜单栏或开始菜单。
pub fn send_ctrl_v() {
    const ALT_WIN_KEYS: [VIRTUAL_KEY; 4] = [VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN];
    const SHIFT_KEYS: [VIRTUAL_KEY; 2] = [VK_LSHIFT, VK_RSHIFT];

    // 10ms 步进，最多等待 150ms 让用户物理松开唤起热键残留的 Alt / Win
    for _ in 0..15 {
        if !ALT_WIN_KEYS.iter().any(|&vk| is_key_down(vk)) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }

    let user_held_ctrl = is_key_down(VK_LCONTROL) || is_key_down(VK_RCONTROL);
    let alt_win_down: Vec<VIRTUAL_KEY> = ALT_WIN_KEYS
        .into_iter()
        .filter(|&vk| is_key_down(vk))
        .collect();
    let shift_down: Vec<VIRTUAL_KEY> = SHIFT_KEYS
        .into_iter()
        .filter(|&vk| is_key_down(vk))
        .collect();

    let press_lctrl = !user_held_ctrl;
    let mut inputs: Vec<INPUT> = Vec::with_capacity(alt_win_down.len() + shift_down.len() + 4);

    if !alt_win_down.is_empty() {
        // 先压入 VK_LCONTROL 再抬起 Alt/Win，防止裸抬起 Alt 激活菜单栏、裸抬起 Win 弹开始菜单
        if press_lctrl {
            inputs.push(keyboard_input(VK_LCONTROL, false));
        }
        for vk in alt_win_down {
            inputs.push(keyboard_input(vk, true));
        }
        for vk in shift_down {
            inputs.push(keyboard_input(vk, true));
        }
    } else {
        for vk in shift_down {
            inputs.push(keyboard_input(vk, true));
        }
        if press_lctrl {
            inputs.push(keyboard_input(VK_LCONTROL, false));
        }
    }

    inputs.push(keyboard_input(VK_V, false));
    inputs.push(keyboard_input(VK_V, true));

    if press_lctrl {
        inputs.push(keyboard_input(VK_LCONTROL, true));
    }

    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// 请求操作系统回收当前进程闲置物理内存页（窗口隐藏至托盘时调用以压低常驻内存）。
pub fn trim_working_set() {
    unsafe {
        let _ = EmptyWorkingSet(GetCurrentProcess());
    }
}

/// 构造传给 `explorer.exe` 的安全原始参数：规范化路径分隔符、剥离 `\\?\` 前缀、
/// 区分盘符根目录（如 `C:\`）与普通路径，彻底避免尾部 `\"` 触发命令行引号转义缺陷。
fn format_explorer_arg(path: &Path) -> Option<String> {
    let raw = path.to_string_lossy().replace('"', "");
    let stripped = if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw
    };
    let normalized = stripped.replace('/', r"\");
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2..].iter().all(|&b| b == b'\\')
    {
        // 盘符根目录不可去尾反斜杠且不适合 /select，直接以无引号盘符根打开
        let drive = &normalized[..1];
        return Some(format!(r"{drive}:\"));
    }

    let trimmed = normalized.trim_end_matches('\\');
    if trimmed.is_empty() {
        return None;
    }
    Some(format!("/select,\"{trimmed}\""))
}

/// 在 Windows 资源管理器中打开并高亮定位指定文件或目录（路径不存在时静默忽略）。
pub fn reveal_in_explorer(path: &Path) {
    if !path.exists() {
        return;
    }
    let Some(arg) = format_explorer_arg(path) else {
        return;
    };
    let _ = Command::new("explorer.exe").raw_arg(arg).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_format_roundtrip_offsets_match_bytes() {
        let frag = "<b>你好 Rust &amp; Win32</b>";
        let payload = build_windows_html_format(frag);
        let extracted = extract_html_fragment(&payload);
        assert_eq!(extracted, frag);
    }

    #[test]
    fn dropfiles_structure_encodes_utf16_double_nul() {
        let paths = vec![r"D:\a.txt".to_string(), r"D:\中文\b.png".to_string()];
        let bytes = build_dropfiles_bytes(&paths);
        assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 20);
        // 末尾必须以 UTF-16 双 NUL (4 个 0 字节) 结束
        assert!(bytes.ends_with(&[0, 0, 0, 0]));
    }

    #[test]
    fn explorer_arg_avoids_trailing_backslash_escape_bug() {
        assert_eq!(
            format_explorer_arg(Path::new(r"D:\Softwares\EcoRust\")).as_deref(),
            Some(r#"/select,"D:\Softwares\EcoRust""#)
        );
        assert_eq!(
            format_explorer_arg(Path::new(r"D:\Softwares\EcoRust\ecorust.exe")).as_deref(),
            Some(r#"/select,"D:\Softwares\EcoRust\ecorust.exe""#)
        );
        assert_eq!(
            format_explorer_arg(Path::new(r"\\?\D:\Softwares\EcoRust\")).as_deref(),
            Some(r#"/select,"D:\Softwares\EcoRust""#)
        );
        assert_eq!(
            format_explorer_arg(Path::new(r"C:\")).as_deref(),
            Some(r"C:\")
        );
        assert_eq!(
            format_explorer_arg(Path::new(r"C:\\")).as_deref(),
            Some(r"C:\")
        );
    }
}
