//! 便携路径解析与 TOML 配置持久化（全量落地 D 盘 `data/` 目录，零 C 盘写入）。

use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::Duration,
};

static CONFIG_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    Auto,
    Light,
    Dark,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiStyle {
    /// 方案 A：原版 EcoPaste 舒适蓝白精修（纯白画布 + 细蓝选框 + 悬浮微胶囊操作条）。
    EcoPaste,
    /// 方案 B：微景深浮雕按钮（冷灰画布 + 纯白浮卡 + 软槽白滑块 + 左侧蓝竖条）。
    Fluent,
}

impl Default for UiStyle {
    fn default() -> Self {
        Self::EcoPaste
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasteTrigger {
    /// 单击气泡立刻复制到剪贴板，双击自动切回原窗口粘贴（默认直觉手感）。
    SingleCopyDoublePaste,
    /// 单击气泡直接自动粘贴。
    SingleClick,
    /// 单击仅选中，双击自动粘贴。
    DoubleClick,
}

impl Default for PasteTrigger {
    fn default() -> Self {
        Self::SingleCopyDoublePaste
    }
}

/// 应用核心配置（默认对齐定稿版预览：自适应气泡 + 单击复制双击粘贴 + 永久保留）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub theme: ThemeMode,
    pub ui_style: UiStyle,
    pub hotkey: String,
    pub paste_trigger: PasteTrigger,
    pub auto_focus_search: bool,
    pub clear_search_on_show: bool,
    pub back_top_on_show: bool,
    pub delete_confirm: bool,
    pub auto_sort: bool,
    pub ocr_enabled: bool,
    pub auto_start: bool,
    pub copy_sound: bool,
    pub pinned: bool,
    pub window_x: Option<i32>,
    pub window_y: Option<i32>,
    pub window_width: i32,
    pub window_height: i32,
    /// 图片气泡最大展示高度（DIP）；小图自动按原高紧凑显示，大图不超过此高度。
    pub card_thumb_height: i32,
    /// 长文本气泡最多展示行数（2..=5，默认 3 行，超出以省略号收起）。
    pub max_preview_lines: u8,
    pub font_scale: f32,
    /// 保留条数上限：0 表示永久保留不自动清理。
    pub max_count: usize,
    /// 保留天数上限：0 表示永久保留不自动清理。
    pub retention_days: u32,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Auto,
            ui_style: UiStyle::EcoPaste,
            hotkey: "Alt+V".to_string(),
            paste_trigger: PasteTrigger::SingleCopyDoublePaste,
            auto_focus_search: false,
            clear_search_on_show: false,
            back_top_on_show: false,
            delete_confirm: true,
            auto_sort: true,
            ocr_enabled: true,
            auto_start: false,
            copy_sound: false,
            pinned: false,
            window_x: None,
            window_y: None,
            window_width: 384,
            window_height: 650,
            card_thumb_height: 156,
            max_preview_lines: 3,
            font_scale: 1.0,
            max_count: 0,
            retention_days: 0,
        }
    }
}

impl AppConfig {
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut cfg: Self = toml::from_str(&raw).unwrap_or_default();
        cfg.clamp();
        cfg
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败: {e}"))?;
        }
        let body = toml::to_string_pretty(self).map_err(|e| format!("序列化配置失败: {e}"))?;
        let seq = CONFIG_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_file_name(format!("config.{}.{seq}.tmp", std::process::id()));
        let write_res = (|| -> Result<(), String> {
            let mut file = File::create(&tmp).map_err(|e| format!("创建临时配置失败: {e}"))?;
            file.write_all(body.as_bytes())
                .map_err(|e| format!("写入临时配置失败: {e}"))?;
            file.sync_all()
                .map_err(|e| format!("刷盘临时配置失败: {e}"))?;
            Ok(())
        })();
        if let Err(e) = write_res {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }

        let mut last_err = String::new();
        for attempt in 0..4 {
            match fs::rename(&tmp, path) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    last_err = e.to_string();
                    if attempt + 1 < 4 {
                        thread::sleep(Duration::from_millis(15));
                    }
                }
            }
        }
        let _ = fs::remove_file(&tmp);
        Err(format!("提交配置文件失败: {last_err}"))
    }

    pub fn clamp(&mut self) {
        self.window_width = self.window_width.clamp(360, 1280);
        self.window_height = self.window_height.clamp(460, 1400);
        self.card_thumb_height = self.card_thumb_height.clamp(100, 240);
        self.max_preview_lines = self.max_preview_lines.clamp(2, 5);
        if !self.font_scale.is_finite() {
            self.font_scale = 1.0;
        }
        self.font_scale = self.font_scale.clamp(0.85, 1.35);
        if self.hotkey.trim().is_empty() {
            self.hotkey = "Alt+V".to_string();
        }
    }
}

/// 便携目录布局（默认落在 `<exe所在目录>\data\`，可通过 `--data-dir` 覆盖）。
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub images_dir: PathBuf,
    pub thumbs_dir: PathBuf,
    pub config_path: PathBuf,
    pub log_path: PathBuf,
}

impl AppPaths {
    pub fn resolve(override_dir: Option<PathBuf>) -> Self {
        let data_dir = override_dir.unwrap_or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("data")))
                .unwrap_or_else(|| PathBuf::from("data"))
        });
        Self::from_data_dir(data_dir)
    }

    pub fn from_data_dir(data_dir: PathBuf) -> Self {
        Self {
            db_path: data_dir.join("EcoPaste.db"),
            images_dir: data_dir.join("images"),
            thumbs_dir: data_dir.join("thumbs"),
            config_path: data_dir.join("config.toml"),
            log_path: data_dir.join("ecorust.log"),
            data_dir,
        }
    }

    pub fn ensure_dirs(&self) -> Result<(), String> {
        fs::create_dir_all(&self.data_dir).map_err(|e| format!("创建 data 目录失败: {e}"))?;
        fs::create_dir_all(&self.images_dir).map_err(|e| format!("创建 images 目录失败: {e}"))?;
        fs::create_dir_all(&self.thumbs_dir).map_err(|e| format!("创建 thumbs 目录失败: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_and_clamp() {
        let dir = std::env::temp_dir().join(format!("ecorust_cfg_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let p = dir.join("config.toml");
        let mut cfg = AppConfig::default();
        cfg.window_width = 9999;
        cfg.window_x = Some(-1200);
        cfg.window_y = Some(-40);
        cfg.max_preview_lines = 99;
        cfg.font_scale = f32::NAN;
        cfg.paste_trigger = PasteTrigger::SingleClick;
        cfg.ui_style = UiStyle::Fluent;
        cfg.clamp();
        assert_eq!(cfg.window_width, 1280);
        assert_eq!(cfg.max_preview_lines, 5);
        assert!((cfg.font_scale - 1.0).abs() < 0.001);
        cfg.font_scale = 5.0;
        cfg.clamp();
        assert!((cfg.font_scale - 1.35).abs() < 0.001);
        cfg.save(&p).unwrap();
        let loaded = AppConfig::load(&p);
        assert_eq!(loaded.paste_trigger, PasteTrigger::SingleClick);
        assert_eq!(loaded.ui_style, UiStyle::Fluent);
        assert_eq!(loaded.max_preview_lines, 5);
        assert_eq!(loaded.window_width, 1280);
        assert_eq!(loaded.window_x, Some(-1200));
        assert_eq!(loaded.window_y, Some(-40));
        let _ = fs::remove_dir_all(&dir);
    }
}
