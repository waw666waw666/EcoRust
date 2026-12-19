//! EcoRust 共享数据模型、分类标签、格式工具函数（与 EcoPaste.db `history` 表 100% 兼容）。

use serde::{Deserialize, Serialize};

/// 剪贴板条目类型（与 EcoPaste.db `history.type` 完全一致）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipType {
    Text,
    Html,
    Rtf,
    Image,
    Files,
}

impl ClipType {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Html => "html",
            Self::Rtf => "rtf",
            Self::Image => "image",
            Self::Files => "files",
        }
    }

    pub fn from_db_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "html" => Self::Html,
            "rtf" => Self::Rtf,
            "image" => Self::Image,
            "files" | "file" => Self::Files,
            _ => Self::Text,
        }
    }

    pub fn default_group(self) -> ClipGroup {
        match self {
            Self::Text | Self::Html | Self::Rtf => ClipGroup::Text,
            Self::Image => ClipGroup::Image,
            Self::Files => ClipGroup::Files,
        }
    }
}

/// 剪贴板条目分组（与 EcoPaste.db `history.[group]` 完全一致）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipGroup {
    Text,
    Image,
    Files,
}

impl ClipGroup {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Image => "image",
            Self::Files => "files",
        }
    }

    pub fn from_db_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "image" => Self::Image,
            "files" | "file" => Self::Files,
            _ => Self::Text,
        }
    }
}

/// 顶部分类胶囊标签（1:1 对齐 EcoPaste 0.5.0 的 5 个标签）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CategoryTab {
    All,
    Text,
    Image,
    Files,
    Favorite,
}

impl CategoryTab {
    pub const ALL_TABS: [CategoryTab; 5] = [
        CategoryTab::All,
        CategoryTab::Text,
        CategoryTab::Image,
        CategoryTab::Files,
        CategoryTab::Favorite,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Text => "文本",
            Self::Image => "图片",
            Self::Files => "文件",
            Self::Favorite => "收藏",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Text,
            Self::Text => Self::Image,
            Self::Image => Self::Files,
            Self::Files => Self::Favorite,
            Self::Favorite => Self::All,
        }
    }
}

/// 列表与详情共用的剪贴板条目模型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipItem {
    pub id: String,
    pub clip_type: ClipType,
    pub group: ClipGroup,
    /// 列表查询时已按上限截断以控制内存；完整内容按需从 DB 读取。
    pub value: String,
    /// 可检索与展示用的纯文本（文本正文 / HTML 清洗纯文本 / OCR 识图文本 / 文件路径）。
    pub search: String,
    /// 文本为字符数；图片为文件字节数；文件为字节数或文件数。
    pub count: i64,
    pub width: i32,
    pub height: i32,
    pub favorite: bool,
    /// 本地时间字符串 `YYYY-MM-DD HH:MM:SS`（与 EcoPaste.db 完全一致）。
    pub create_time: String,
    pub note: String,
    /// 语义子类型：`"" | "url" | "email" | "color" | "path"`。
    pub subtype: String,
    /// 列表查询是否截断了 `value`。
    pub is_truncated: bool,
}

/// 写入数据库的新剪贴板条目载荷。
#[derive(Debug, Clone)]
pub struct NewClip {
    pub id: Option<String>,
    pub clip_type: ClipType,
    pub group: ClipGroup,
    pub value: String,
    pub search: String,
    pub count: i64,
    pub width: i32,
    pub height: i32,
    pub favorite: bool,
    pub create_time: Option<String>,
    pub note: String,
    pub subtype: String,
}

/// 列表查询过滤与分页条件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListFilter {
    pub tab: CategoryTab,
    pub query: String,
    pub limit: usize,
    pub offset: usize,
}

impl Default for ListFilter {
    fn default() -> Self {
        Self {
            tab: CategoryTab::All,
            query: String::new(),
            limit: 120,
            offset: 0,
        }
    }
}

/// 各分类实时条目数统计。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GroupCounts {
    pub all: usize,
    pub text: usize,
    pub image: usize,
    pub files: usize,
    pub favorite: usize,
}

impl GroupCounts {
    pub fn count_for(self, tab: CategoryTab) -> usize {
        match tab {
            CategoryTab::All => self.all,
            CategoryTab::Text => self.text,
            CategoryTab::Image => self.image,
            CategoryTab::Files => self.files,
            CategoryTab::Favorite => self.favorite,
        }
    }
}

/// EcoPaste 导入结果统计。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportStats {
    pub total_source: usize,
    pub selected: usize,
    pub imported: usize,
    pub skipped_duplicate: usize,
    pub skipped_missing_image: usize,
    pub images_copied: usize,
    pub image_bytes: u64,
}

/// 解码后的 32bpp 预乘 BGRA 位图（可直接上传至 Direct2D `ID2D1Bitmap`）。
#[derive(Debug, Clone)]
pub struct ImagePixels {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    /// 图像是否存在半透明或全透明像素（`alpha < 255`），用于渲染阶段跳过不透明截图的棋盘格绘制。
    pub has_alpha: bool,
}

/// 跨进程确定性 64 位 FNV-1a 哈希（用于数据库去重索引与防自循环指纹）。
pub fn stable_hash64(bytes: &[u8]) -> i64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h as i64
}

/// 跨进程确定性 128 位内容指纹（双盐 FNV-1a + 长度混合，输出 32 位十六进制字符串，用于图片内容寻址去重）。
pub fn stable_hash128_hex(bytes: &[u8]) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4 ^ (bytes.len() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for (idx, &b) in bytes.iter().enumerate() {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x0000_0100_0000_01b3);
        h2 ^= (b as u64).wrapping_add((idx as u64).wrapping_mul(31));
        h2 = h2.wrapping_mul(0x0000_0100_0000_01b3);
        h2 = h2.rotate_left(7);
    }
    format!("{h1:016x}{h2:016x}")
}

/// 返回当前本地时间 `(year, month, day, hour, minute, second)`。
pub fn now_local_parts() -> (i32, u32, u32, u32, u32, u32) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::SystemInformation::GetLocalTime;
        let st = GetLocalTime();
        (
            st.wYear as i32,
            st.wMonth as u32,
            st.wDay as u32,
            st.wHour as u32,
            st.wMinute as u32,
            st.wSecond as u32,
        )
    }
    #[cfg(not(windows))]
    {
        (2026, 1, 1, 0, 0, 0)
    }
}

/// 返回本地时间字符串 `YYYY-MM-DD HH:MM:SS`（对齐 EcoPaste.db）。
pub fn now_local_string() -> String {
    let (y, mo, d, h, mi, s) = now_local_parts();
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}

/// 解析 `YYYY-MM-DD HH:MM:SS`（容错 `T` 分隔或末尾毫秒）。
pub fn parse_local_timestamp(s: &str) -> Option<(i32, u32, u32, u32, u32, u32)> {
    let b = s.trim();
    if b.len() < 19 {
        return None;
    }
    let y = b.get(0..4)?.parse::<i32>().ok()?;
    let mo = b.get(5..7)?.parse::<u32>().ok()?;
    let d = b.get(8..10)?.parse::<u32>().ok()?;
    let h = b.get(11..13)?.parse::<u32>().ok()?;
    let mi = b.get(14..16)?.parse::<u32>().ok()?;
    let sec = b.get(17..19)?.parse::<u32>().ok()?;
    Some((y, mo, d, h, mi, sec))
}

fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = (y as i64) - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let d = d as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn to_epoch_seconds(parts: (i32, u32, u32, u32, u32, u32)) -> i64 {
    let (y, mo, d, h, mi, s) = parts;
    days_from_civil(y, mo, d) * 86400 + (h as i64) * 3600 + (mi as i64) * 60 + (s as i64)
}

/// 友好的中文相对时间展示（如 `刚刚`、`12 分钟前`、`今天 19:33`、`昨天 18:05`、`12-18 14:20`）。
pub fn relative_time_zh(create_time: &str, now: (i32, u32, u32, u32, u32, u32)) -> String {
    let Some(t) = parse_local_timestamp(create_time) else {
        return create_time.to_string();
    };
    let diff = to_epoch_seconds(now) - to_epoch_seconds(t);
    if diff >= 0 && diff < 60 {
        return "刚刚".to_string();
    }
    if diff >= 60 && diff < 3600 {
        return format!("{} 分钟前", diff / 60);
    }
    let now_day = days_from_civil(now.0, now.1, now.2);
    let t_day = days_from_civil(t.0, t.1, t.2);
    if now_day == t_day {
        if diff >= 3600 && diff < 3600 * 6 {
            return format!("{} 小时前", diff / 3600);
        }
        return format!("今天 {:02}:{:02}", t.3, t.4);
    }
    if now_day - t_day == 1 {
        return format!("昨天 {:02}:{:02}", t.3, t.4);
    }
    if now.0 == t.0 {
        return format!("{:02}-{:02} {:02}:{:02}", t.1, t.2, t.3, t.4);
    }
    format!("{:04}-{:02}-{:02}", t.0, t.1, t.2)
}

/// 人类可读字节数格式化。
pub fn format_bytes_zh(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

/// 识别文本语义子类型（与 EcoPaste `subtype` 字段一致）。
pub fn detect_subtype(text: &str) -> String {
    let s = text.trim();
    if s.is_empty() || s.contains('\n') || s.len() > 2048 {
        return String::new();
    }
    if parse_hex_color(s).is_some() {
        return "color".to_string();
    }
    if (s.starts_with("http://") || s.starts_with("https://")) && !s.contains(char::is_whitespace) {
        return "url".to_string();
    }
    if !s.contains(char::is_whitespace) {
        if let Some((local, domain)) = s.split_once('@') {
            if !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.') && !domain.contains('@') {
                return "email".to_string();
            }
        }
    }
    let bytes = s.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/') {
        return "path".to_string();
    }
    String::new()
}

/// 解析 `#RGB` / `#RRGGBB` / `#RRGGBBAA` 十六进制颜色（严格校验 ASCII 十六进制字符，杜绝非 ASCII 切片 panic）。
pub fn parse_hex_color(s: &str) -> Option<(u8, u8, u8)> {
    let hex = s.trim().strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()?;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()?;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()?;
            Some((r * 17, g * 17, b * 17))
        }
        6 | 8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some((r, g, b))
        }
        _ => None,
    }
}

/// 将 HTML 剥离标签/样式脚本并还原常见实体，提取适合列表展示与全文搜索的干净纯文本。
pub fn strip_html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len().min(4096));
    let bytes = html.as_bytes();
    let mut i = 0;
    let mut skip_until_close: Option<&[u8]> = None;

    while i < bytes.len() {
        if let Some(close_tag) = skip_until_close {
            if bytes[i] == b'<' && i + close_tag.len() <= bytes.len() {
                if bytes[i..i + close_tag.len()].eq_ignore_ascii_case(close_tag) {
                    i += close_tag.len();
                    while i < bytes.len() && bytes[i] != b'>' {
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                    skip_until_close = None;
                    continue;
                }
            }
            i += 1;
            continue;
        }

        if bytes[i] == b'<' {
            let rest = &bytes[i..];
            if rest.len() >= 6 && rest[..6].eq_ignore_ascii_case(b"<style") {
                skip_until_close = Some(b"</style");
            } else if rest.len() >= 7 && rest[..7].eq_ignore_ascii_case(b"<script") {
                skip_until_close = Some(b"</script");
            } else if (rest.len() >= 3 && rest[..3].eq_ignore_ascii_case(b"<br"))
                || (rest.len() >= 4 && rest[..4].eq_ignore_ascii_case(b"</p>"))
                || (rest.len() >= 6 && rest[..6].eq_ignore_ascii_case(b"</div>"))
                || (rest.len() >= 5 && rest[..5].eq_ignore_ascii_case(b"</li>"))
            {
                if !out.ends_with('\n') && !out.is_empty() {
                    out.push('\n');
                }
            }
            while i < bytes.len() && bytes[i] != b'>' {
                i += 1;
            }
            if i < bytes.len() {
                i += 1;
            }
            continue;
        }

        // 复制 UTF-8 字符
        let ch = html[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
        if out.len() > 65536 {
            break;
        }
    }

    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");

    // 折叠多余空行和首尾空白
    let mut clean = String::with_capacity(decoded.len());
    let mut prev_blank = false;
    for line in decoded.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !prev_blank && !clean.is_empty() {
                clean.push('\n');
                prev_blank = true;
            }
        } else {
            if !clean.is_empty() && !clean.ends_with('\n') {
                clean.push('\n');
            }
            clean.push_str(trimmed);
            prev_blank = false;
        }
    }
    clean.trim().to_string()
}

/// 解析 EcoPaste 文件记录的 JSON 路径数组（兼容按行分隔回退）。
pub fn parse_files_json(value: &str) -> Vec<String> {
    if let Ok(list) = serde_json::from_str::<Vec<String>>(value) {
        return list.into_iter().filter(|s| !s.trim().is_empty()).collect();
    }
    value
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

/// 卡片顶部左侧的类型标签文案（对齐 EcoPaste 中文风格）。
pub fn display_type_label(item: &ClipItem) -> String {
    match item.subtype.as_str() {
        "url" => return "链接".to_string(),
        "email" => return "邮箱".to_string(),
        "color" => return "颜色".to_string(),
        "path" => return "路径".to_string(),
        _ => {}
    }
    match item.clip_type {
        ClipType::Text => "纯文本".to_string(),
        ClipType::Html => "HTML".to_string(),
        ClipType::Rtf => "富文本".to_string(),
        ClipType::Image => "图片".to_string(),
        ClipType::Files => {
            let n = parse_files_json(&item.value).len().max(1);
            format!("{n}个文件（夹）")
        }
    }
}

/// 卡片顶部元数据摘要（严格对齐原版 EcoPaste 顺序与文案：大小 / 尺寸 / 字符数，用双空格隔开无圆点）。
pub fn display_meta_summary(item: &ClipItem) -> String {
    match item.clip_type {
        ClipType::Image => {
            let mut parts = Vec::new();
            if item.count > 0 {
                parts.push(format_bytes_zh(item.count as u64));
            }
            if item.width > 0 && item.height > 0 {
                parts.push(format!("{}×{}", item.width, item.height));
            }
            parts.join("  ")
        }
        ClipType::Files => {
            if item.count > 0 {
                format_bytes_zh(item.count as u64)
            } else {
                String::new()
            }
        }
        ClipType::Text | ClipType::Html | ClipType::Rtf => {
            let chars = if item.count > 0 {
                item.count as usize
            } else if !item.search.is_empty() {
                item.search.chars().count()
            } else {
                item.value.chars().count()
            };
            format!("{chars}个字符")
        }
    }
}

/// 获取卡片正文可展示文本（优先使用干净纯文本，避免 HTML 源码乱入）。
pub fn card_preview_text(item: &ClipItem) -> String {
    match item.clip_type {
        ClipType::Html | ClipType::Rtf => {
            if !item.search.trim().is_empty() {
                item.search.trim().to_string()
            } else {
                strip_html_to_text(&item.value)
            }
        }
        ClipType::Files => {
            let files = parse_files_json(&item.value);
            if files.is_empty() {
                item.value.clone()
            } else {
                files
                    .iter()
                    .take(4)
                    .map(|p| {
                        std::path::Path::new(p)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(p.as_str())
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        ClipType::Image => {
            if !item.search.trim().is_empty() {
                item.search.trim().to_string()
            } else {
                String::new()
            }
        }
        ClipType::Text => item.value.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_subtypes_accurately() {
        assert_eq!(detect_subtype("https://github.com/rust-lang/rust"), "url");
        assert_eq!(detect_subtype("user@example.com"), "email");
        assert_eq!(detect_subtype("#18866C"), "color");
        assert_eq!(detect_subtype("#abc"), "color");
        assert_eq!(detect_subtype("#18866C80"), "color");
        // 回归测试：含非 ASCII 的 3/6/8 字节 `#` 前缀绝不可 panic
        assert_eq!(detect_subtype("#中"), "");
        assert_eq!(detect_subtype("#你好"), "");
        assert_eq!(detect_subtype("#你好12"), "");
        assert_eq!(parse_hex_color("#前端"), None);
        assert_eq!(detect_subtype(r"D:\Softwares\EcoRust\ecorust.exe"), "path");
        assert_eq!(detect_subtype("普通中文剪贴板内容"), "");
    }

    #[test]
    fn strip_html_removes_style_and_tags() {
        let html = "<html><head><style>body{color:red;}</style></head><body><div>你好&nbsp;<b>Rust</b></div><p>第二行 &amp; 测试</p></body></html>";
        let txt = strip_html_to_text(html);
        assert!(txt.contains("你好 Rust"));
        assert!(txt.contains("第二行 & 测试"));
        assert!(!txt.contains("color:red"));
    }

    #[test]
    fn relative_time_formats_chinese_cleanly() {
        let now = (2026, 12, 19, 21, 10, 30);
        assert_eq!(relative_time_zh("2026-12-19 21:10:05", now), "刚刚");
        assert_eq!(relative_time_zh("2026-12-19 21:05:30", now), "5 分钟前");
        assert_eq!(relative_time_zh("2026-12-19 19:00:00", now), "2 小时前");
        assert_eq!(relative_time_zh("2026-12-18 18:30:00", now), "昨天 18:30");
        assert_eq!(relative_time_zh("2026-12-10 09:15:00", now), "12-10 09:15");
    }
}
