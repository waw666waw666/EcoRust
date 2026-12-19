//! 原版 EcoPaste v0.5.0（Ant Design 5 `defaultAlgorithm` / `darkAlgorithm`）1:1 视觉调色板。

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

    // 卡片表面与边框（严格对齐 EcoPaste `antd-input` / `antd-input-focus`）
    pub card_bg: D2D1_COLOR_F,
    pub card_hover: D2D1_COLOR_F,
    pub card_border: D2D1_COLOR_F,
    pub card_hover_border: D2D1_COLOR_F,
    pub card_selected_border: D2D1_COLOR_F,
    pub card_selected_bg: D2D1_COLOR_F,
    pub focus_ring: D2D1_COLOR_F,

    // Ant Design 5 主蓝色（`--ant-blue` / `--ant-blue-5`）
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
    /// 浅色主题：1:1 复刻原版 EcoPaste v0.5.0（Ant Design 5 defaultAlgorithm 纯白 + `#1677FF` 蓝）。
    pub const fn light() -> Self {
        Self {
            is_dark: false,
            window_bg: rgb(0xFF, 0xFF, 0xFF),
            window_border: rgb(0xD9, 0xD9, 0xD9),
            divider: rgb(0xF0, 0xF0, 0xF0),

            card_bg: rgb(0xFF, 0xFF, 0xFF),
            card_hover: rgb(0xFF, 0xFF, 0xFF),
            card_border: rgb(0xF0, 0xF0, 0xF0),
            card_hover_border: rgb(0x40, 0x96, 0xFF),
            card_selected_border: rgb(0x16, 0x77, 0xFF),
            card_selected_bg: rgb(0xFF, 0xFF, 0xFF),
            focus_ring: rgba(0x05, 0x91, 0xFF, 0.14),

            accent: rgb(0x16, 0x77, 0xFF),
            accent_hover: rgb(0x40, 0x96, 0xFF),
            accent_soft_bg: rgb(0xE6, 0xF4, 0xFF),
            accent_text_on_fill: rgb(0xFF, 0xFF, 0xFF),

            favorite: rgb(0xFA, 0xAD, 0x14),
            danger: rgb(0xFF, 0x4D, 0x4F),
            danger_hover: rgb(0xFF, 0x78, 0x75),
            danger_soft_bg: rgb(0xFF, 0xF2, 0xF0),

            text_primary: rgba(0x00, 0x00, 0x00, 0.88),
            text_secondary: rgba(0x00, 0x00, 0x00, 0.65),
            text_muted: rgba(0x00, 0x00, 0x00, 0.45),

            search_bg: rgb(0xFF, 0xFF, 0xFF),
            search_border: rgb(0xD9, 0xD9, 0xD9),
            search_focus_border: rgb(0x16, 0x77, 0xFF),
            pill_hover_bg: rgba(0x00, 0x00, 0x00, 0.06),
            pill_subtle_bg: rgb(0xF5, 0xF5, 0xF5),
            badge_bg: rgb(0xF5, 0xF5, 0xF5),

            scrollbar_thumb: rgba(0x00, 0x00, 0x00, 0.22),
            scrollbar_thumb_hover: rgba(0x00, 0x00, 0x00, 0.42),

            checker_a: rgb(0xF5, 0xF5, 0xF5),
            checker_b: rgb(0xE8, 0xE8, 0xE8),
            image_border: rgb(0xF0, 0xF0, 0xF0),

            overlay_scrim: rgba(0x00, 0x00, 0x00, 0.45),
            surface_elevated: rgb(0xFF, 0xFF, 0xFF),
            surface_section: rgb(0xFA, 0xFA, 0xFA),
            toast_bg: rgba(0x00, 0x00, 0x00, 0.82),
            toast_text: rgb(0xFF, 0xFF, 0xFF),

            toggle_track_off: rgba(0x00, 0x00, 0x00, 0.25),
            toggle_track_off_hover: rgba(0x00, 0x00, 0x00, 0.45),
            toggle_knob: rgb(0xFF, 0xFF, 0xFF),

            edit_bg_colorref: colorref(0xFF, 0xFF, 0xFF),
            edit_text_colorref: colorref(0x1F, 0x1F, 0x1F),
            text_muted_colorref: colorref(0x8C, 0x8C, 0x8C),
            modal_edit_bg_colorref: colorref(0xFF, 0xFF, 0xFF),
            window_bg_colorref: colorref(0xFF, 0xFF, 0xFF),
        }
    }

    /// 深色主题：1:1 复刻原版 EcoPaste v0.5.0（Ant Design 5 darkAlgorithm `#141414` + `#1668DC`）。
    pub const fn dark() -> Self {
        Self {
            is_dark: true,
            window_bg: rgb(0x14, 0x14, 0x14),
            window_border: rgb(0x42, 0x42, 0x42),
            divider: rgb(0x30, 0x30, 0x30),

            card_bg: rgb(0x14, 0x14, 0x14),
            card_hover: rgb(0x14, 0x14, 0x14),
            card_border: rgb(0x30, 0x30, 0x30),
            card_hover_border: rgb(0x3C, 0x89, 0xE8),
            card_selected_border: rgb(0x16, 0x68, 0xDC),
            card_selected_bg: rgb(0x14, 0x14, 0x14),
            focus_ring: rgba(0x00, 0x3C, 0xB4, 0.28),

            accent: rgb(0x16, 0x68, 0xDC),
            accent_hover: rgb(0x3C, 0x89, 0xE8),
            accent_soft_bg: rgb(0x11, 0x1A, 0x2C),
            accent_text_on_fill: rgb(0xFF, 0xFF, 0xFF),

            favorite: rgb(0xD8, 0x96, 0x14),
            danger: rgb(0xDC, 0x44, 0x46),
            danger_hover: rgb(0xE8, 0x6E, 0x6B),
            danger_soft_bg: rgb(0x2A, 0x12, 0x15),

            text_primary: rgba(0xFF, 0xFF, 0xFF, 0.85),
            text_secondary: rgba(0xFF, 0xFF, 0xFF, 0.65),
            text_muted: rgba(0xFF, 0xFF, 0xFF, 0.45),

            search_bg: rgb(0x14, 0x14, 0x14),
            search_border: rgb(0x42, 0x42, 0x42),
            search_focus_border: rgb(0x16, 0x68, 0xDC),
            pill_hover_bg: rgba(0xFF, 0xFF, 0xFF, 0.08),
            pill_subtle_bg: rgb(0x1F, 0x1F, 0x1F),
            badge_bg: rgb(0x1F, 0x1F, 0x1F),

            scrollbar_thumb: rgba(0xFF, 0xFF, 0xFF, 0.25),
            scrollbar_thumb_hover: rgba(0xFF, 0xFF, 0xFF, 0.45),

            checker_a: rgb(0x26, 0x26, 0x26),
            checker_b: rgb(0x1A, 0x1A, 0x1A),
            image_border: rgb(0x30, 0x30, 0x30),

            overlay_scrim: rgba(0x00, 0x00, 0x00, 0.60),
            surface_elevated: rgb(0x1F, 0x1F, 0x1F),
            surface_section: rgb(0x19, 0x19, 0x19),
            toast_bg: rgba(0x30, 0x30, 0x30, 0.94),
            toast_text: rgb(0xFF, 0xFF, 0xFF),

            toggle_track_off: rgba(0xFF, 0xFF, 0xFF, 0.25),
            toggle_track_off_hover: rgba(0xFF, 0xFF, 0xFF, 0.45),
            toggle_knob: rgb(0xFF, 0xFF, 0xFF),

            edit_bg_colorref: colorref(0x14, 0x14, 0x14),
            edit_text_colorref: colorref(0xD9, 0xD9, 0xD9),
            text_muted_colorref: colorref(0x73, 0x73, 0x73),
            modal_edit_bg_colorref: colorref(0x14, 0x14, 0x14),
            window_bg_colorref: colorref(0x14, 0x14, 0x14),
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
