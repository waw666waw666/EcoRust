//! 浅色（清爽纯白）与深色（石墨深炭）主题调色板，严格对齐 EcoPaste 风格与 `wawlove` 审美护栏。

use windows::Win32::{
    Foundation::COLORREF,
    Graphics::Direct2D::Common::D2D1_COLOR_F,
};

use crate::config::ThemeMode;

/// 将 0..=255 sRGB + Alpha 转为 Direct2D `D2D1_COLOR_F`。
#[inline]
pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a,
    }
}

/// 不透明 RGB 转 `D2D1_COLOR_F`。
#[inline]
pub const fn rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    rgba(r, g, b, 1.0)
}

/// GDI `COLORREF` 字节序为 `0x00BBGGRR`。
#[inline]
pub const fn colorref(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}

/// 统一视觉主题令牌（覆盖主窗、卡片、页签、工具按钮、滚动条、弹窗、LightBox 与设置页）。
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub is_dark: bool,

    // 外框与主背景
    pub window_bg: D2D1_COLOR_F,
    pub window_border: D2D1_COLOR_F,
    pub divider: D2D1_COLOR_F,

    // 卡片表面与边框
    pub card_bg: D2D1_COLOR_F,
    pub card_hover: D2D1_COLOR_F,
    pub card_border: D2D1_COLOR_F,
    pub card_selected_border: D2D1_COLOR_F,
    pub card_selected_bg: D2D1_COLOR_F,

    // 克制主点缀色（EcoPaste 翡翠青，禁用霓虹蓝紫）
    pub accent: D2D1_COLOR_F,
    pub accent_hover: D2D1_COLOR_F,
    pub accent_soft_bg: D2D1_COLOR_F,
    pub accent_text_on_fill: D2D1_COLOR_F,

    // 语义状态色
    pub favorite: D2D1_COLOR_F,
    pub danger: D2D1_COLOR_F,
    pub danger_hover: D2D1_COLOR_F,
    pub danger_soft_bg: D2D1_COLOR_F,

    // 文本层级
    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub text_muted: D2D1_COLOR_F,

    // 搜索栏与胶囊按钮
    pub search_bg: D2D1_COLOR_F,
    pub search_border: D2D1_COLOR_F,
    pub search_focus_border: D2D1_COLOR_F,
    pub pill_hover_bg: D2D1_COLOR_F,
    pub pill_subtle_bg: D2D1_COLOR_F,
    pub badge_bg: D2D1_COLOR_F,

    // 透明轨道细滚动条
    pub scrollbar_thumb: D2D1_COLOR_F,
    pub scrollbar_thumb_hover: D2D1_COLOR_F,

    // 透明 PNG 棋盘格与图片内描边
    pub checker_a: D2D1_COLOR_F,
    pub checker_b: D2D1_COLOR_F,
    pub image_border: D2D1_COLOR_F,

    // 浮层、右键菜单、对话框、LightBox、Toast
    pub overlay_scrim: D2D1_COLOR_F,
    pub surface_elevated: D2D1_COLOR_F,
    pub surface_section: D2D1_COLOR_F,
    pub toast_bg: D2D1_COLOR_F,
    pub toast_text: D2D1_COLOR_F,

    // 自定义开关控件
    pub toggle_track_off: D2D1_COLOR_F,
    pub toggle_track_off_hover: D2D1_COLOR_F,
    pub toggle_knob: D2D1_COLOR_F,

    // 原生 Win32 子 EDIT 控件背景、前景与自绘占位提示色
    pub edit_bg_colorref: COLORREF,
    pub edit_text_colorref: COLORREF,
    pub text_muted_colorref: COLORREF,
    pub modal_edit_bg_colorref: COLORREF,
    pub window_bg_colorref: COLORREF,
}

impl ThemePalette {
    /// 浅色主题：清爽纯白纸感 + 柔和冷灰画布 + 翡翠青克制点缀。
    pub const fn light() -> Self {
        Self {
            is_dark: false,
            window_bg: rgb(0xF6, 0xF7, 0xF9),
            window_border: rgb(0xDC, 0xE0, 0xE6),
            divider: rgb(0xE8, 0xEA, 0xEE),

            card_bg: rgb(0xFF, 0xFF, 0xFF),
            card_hover: rgb(0xFB, 0xFD, 0xFF),
            card_border: rgb(0xE6, 0xE8, 0xEC),
            card_selected_border: rgb(0x18, 0x86, 0x6C),
            card_selected_bg: rgb(0xF7, 0xFC, 0xFA),

            accent: rgb(0x18, 0x86, 0x6C),
            accent_hover: rgb(0x13, 0x72, 0x5B),
            accent_soft_bg: rgb(0xE8, 0xF5, 0xF1),
            accent_text_on_fill: rgb(0xFF, 0xFF, 0xFF),

            favorite: rgb(0xE5, 0x94, 0x00),
            danger: rgb(0xD9, 0x48, 0x48),
            danger_hover: rgb(0xC2, 0x39, 0x39),
            danger_soft_bg: rgb(0xFD, 0xEE, 0xEE),

            text_primary: rgb(0x1A, 0x1D, 0x21),
            text_secondary: rgb(0x60, 0x67, 0x70),
            text_muted: rgb(0x7E, 0x86, 0x92),

            search_bg: rgb(0xFF, 0xFF, 0xFF),
            search_border: rgb(0xDD, 0xE1, 0xE7),
            search_focus_border: rgb(0x18, 0x86, 0x6C),
            pill_hover_bg: rgb(0xEA, 0xED, 0xF2),
            pill_subtle_bg: rgb(0xEF, 0xF1, 0xF5),
            badge_bg: rgb(0xF1, 0xF3, 0xF6),

            scrollbar_thumb: rgba(0xC8, 0xCD, 0xD6, 0.88),
            scrollbar_thumb_hover: rgba(0x9A, 0xA3, 0xB2, 0.95),

            checker_a: rgb(0xF3, 0xF4, 0xF6),
            checker_b: rgb(0xE6, 0xE8, 0xEC),
            image_border: rgb(0xE4, 0xE7, 0xEC),

            overlay_scrim: rgba(0x12, 0x16, 0x1C, 0.44),
            surface_elevated: rgb(0xFF, 0xFF, 0xFF),
            surface_section: rgb(0xF8, 0xF9, 0xFB),
            toast_bg: rgba(0x1E, 0x22, 0x29, 0.94),
            toast_text: rgb(0xFF, 0xFF, 0xFF),

            toggle_track_off: rgb(0xCF, 0xD5, 0xDE),
            toggle_track_off_hover: rgb(0xB8, 0xC1, 0xCE),
            toggle_knob: rgb(0xFF, 0xFF, 0xFF),

            edit_bg_colorref: colorref(0xFF, 0xFF, 0xFF),
            edit_text_colorref: colorref(0x1A, 0x1D, 0x21),
            text_muted_colorref: colorref(0x7E, 0x86, 0x92),
            modal_edit_bg_colorref: colorref(0xF8, 0xF9, 0xFB),
            window_bg_colorref: colorref(0xF6, 0xF7, 0xF9),
        }
    }

    /// 深色主题：克制石墨深炭 + 柔化翡翠青点缀（杜绝暗蓝霓虹味）。
    pub const fn dark() -> Self {
        Self {
            is_dark: true,
            window_bg: rgb(0x18, 0x1A, 0x1E),
            window_border: rgb(0x31, 0x36, 0x40),
            divider: rgb(0x2A, 0x2F, 0x38),

            card_bg: rgb(0x21, 0x24, 0x2A),
            card_hover: rgb(0x28, 0x2C, 0x34),
            card_border: rgb(0x2F, 0x34, 0x3D),
            card_selected_border: rgb(0x2C, 0xA5, 0x87),
            card_selected_bg: rgb(0x22, 0x2B, 0x2A),

            accent: rgb(0x2C, 0xA5, 0x87),
            accent_hover: rgb(0x35, 0xB8, 0x97),
            accent_soft_bg: rgb(0x1D, 0x35, 0x2E),
            accent_text_on_fill: rgb(0xFF, 0xFF, 0xFF),

            favorite: rgb(0xF0, 0xB4, 0x29),
            danger: rgb(0xE8, 0x68, 0x68),
            danger_hover: rgb(0xF0, 0x7D, 0x7D),
            danger_soft_bg: rgb(0x3A, 0x22, 0x26),

            text_primary: rgb(0xEA, 0xEC, 0xEF),
            text_secondary: rgb(0xA0, 0xA7, 0xB4),
            text_muted: rgb(0x88, 0x90, 0x9E),

            search_bg: rgb(0x22, 0x25, 0x2C),
            search_border: rgb(0x33, 0x39, 0x44),
            search_focus_border: rgb(0x2C, 0xA5, 0x87),
            pill_hover_bg: rgb(0x2D, 0x32, 0x3C),
            pill_subtle_bg: rgb(0x29, 0x2D, 0x36),
            badge_bg: rgb(0x2A, 0x2E, 0x37),

            scrollbar_thumb: rgba(0x43, 0x4A, 0x57, 0.88),
            scrollbar_thumb_hover: rgba(0x5A, 0x63, 0x73, 0.96),

            checker_a: rgb(0x26, 0x2A, 0x32),
            checker_b: rgb(0x1E, 0x21, 0x27),
            image_border: rgb(0x32, 0x38, 0x42),

            overlay_scrim: rgba(0x09, 0x0B, 0x0E, 0.62),
            surface_elevated: rgb(0x23, 0x27, 0x2E),
            surface_section: rgb(0x1D, 0x20, 0x26),
            toast_bg: rgba(0x30, 0x36, 0x42, 0.96),
            toast_text: rgb(0xF2, 0xF4, 0xF8),

            toggle_track_off: rgb(0x3E, 0x45, 0x52),
            toggle_track_off_hover: rgb(0x4E, 0x57, 0x67),
            toggle_knob: rgb(0xF0, 0xF2, 0xF5),

            edit_bg_colorref: colorref(0x22, 0x25, 0x2C),
            edit_text_colorref: colorref(0xEA, 0xEC, 0xEF),
            text_muted_colorref: colorref(0x88, 0x90, 0x9E),
            modal_edit_bg_colorref: colorref(0x1D, 0x20, 0x26),
            window_bg_colorref: colorref(0x18, 0x1A, 0x1E),
        }
    }

    /// 根据用户设置与系统暗黑偏好解析最终生效的调色板。
    pub fn resolve(mode: ThemeMode, system_dark: bool) -> Self {
        match mode {
            ThemeMode::Light => Self::light(),
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Auto => {
                if system_dark {
                    Self::dark()
                } else {
                    Self::light()
                }
            }
        }
    }
}
