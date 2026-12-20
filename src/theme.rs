//! 定稿版双视觉风格（方案 A 原版 EcoPaste 蓝白精修 / 方案 B 微景深浮雕）与浅/深色主题令牌。

use windows::Win32::{
    Foundation::COLORREF,
    Graphics::Direct2D::Common::D2D1_COLOR_F,
};

use crate::config::{ThemeMode, UiStyle};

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

/// 统一视觉主题令牌（主浮窗、自适应气泡、悬浮微胶囊操作条、独立左右分栏偏好设置窗、灯箱与弹窗）。
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub is_fluent: bool,

    // 外框与主背景画布
    pub window_bg: D2D1_COLOR_F,
    pub window_border: D2D1_COLOR_F,
    pub divider: D2D1_COLOR_F,

    // 卡片表面、微阴影与边框层级
    pub card_bg: D2D1_COLOR_F,
    pub card_hover: D2D1_COLOR_F,
    pub card_border: D2D1_COLOR_F,
    pub card_hover_border: D2D1_COLOR_F,
    pub card_selected_border: D2D1_COLOR_F,
    pub card_selected_bg: D2D1_COLOR_F,
    pub card_shadow_near: D2D1_COLOR_F,
    pub card_shadow_far: D2D1_COLOR_F,
    pub focus_ring: D2D1_COLOR_F,

    // 主点缀蓝
    pub accent: D2D1_COLOR_F,
    pub accent_hover: D2D1_COLOR_F,
    pub accent_pressed: D2D1_COLOR_F,
    pub accent_soft_bg: D2D1_COLOR_F,
    pub accent_soft_border: D2D1_COLOR_F,
    pub accent_text_on_fill: D2D1_COLOR_F,

    // 语义状态色
    pub favorite: D2D1_COLOR_F,
    pub favorite_soft_bg: D2D1_COLOR_F,
    pub danger: D2D1_COLOR_F,
    pub danger_hover: D2D1_COLOR_F,
    pub danger_pressed: D2D1_COLOR_F,
    pub danger_soft_bg: D2D1_COLOR_F,

    // 文本层级
    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub text_muted: D2D1_COLOR_F,

    // 搜索栏
    pub search_bg: D2D1_COLOR_F,
    pub search_border: D2D1_COLOR_F,
    pub search_focus_border: D2D1_COLOR_F,

    // 页签分段槽（方案 A 透明底 + 蓝块；方案 B 软灰槽 + 纯白浮雕滑块）
    pub segment_track_bg: D2D1_COLOR_F,
    pub segment_thumb_bg: D2D1_COLOR_F,
    pub segment_thumb_border: D2D1_COLOR_F,
    pub segment_thumb_text: D2D1_COLOR_F,

    // 统一按钮与卡片悬浮微胶囊操作条
    pub btn_bg: D2D1_COLOR_F,
    pub btn_border: D2D1_COLOR_F,
    pub btn_hover_bg: D2D1_COLOR_F,
    pub btn_pressed_bg: D2D1_COLOR_F,
    pub action_bar_bg: D2D1_COLOR_F,
    pub action_bar_border: D2D1_COLOR_F,
    pub pill_hover_bg: D2D1_COLOR_F,
    pub pill_subtle_bg: D2D1_COLOR_F,
    pub badge_bg: D2D1_COLOR_F,

    // 透明轨道细滚动条
    pub scrollbar_thumb: D2D1_COLOR_F,
    pub scrollbar_thumb_hover: D2D1_COLOR_F,

    // 图片托底、代码块托底、棋盘格与描边
    pub image_stage_bg: D2D1_COLOR_F,
    pub code_bg: D2D1_COLOR_F,
    pub checker_a: D2D1_COLOR_F,
    pub checker_b: D2D1_COLOR_F,
    pub image_border: D2D1_COLOR_F,

    // 独立偏好设置左右分栏背景 + 浮层/弹窗/Toast
    pub pref_sidebar_bg: D2D1_COLOR_F,
    pub pref_content_bg: D2D1_COLOR_F,
    pub overlay_scrim: D2D1_COLOR_F,
    pub surface_elevated: D2D1_COLOR_F,
    pub surface_section: D2D1_COLOR_F,
    pub toast_bg: D2D1_COLOR_F,
    pub toast_text: D2D1_COLOR_F,

    // 自定义开关控件
    pub toggle_track_off: D2D1_COLOR_F,
    pub toggle_track_off_hover: D2D1_COLOR_F,
    pub toggle_knob: D2D1_COLOR_F,

    // 原生 Win32 子 EDIT 控件颜色
    pub edit_bg_colorref: COLORREF,
    pub edit_text_colorref: COLORREF,
    pub text_muted_colorref: COLORREF,
    pub modal_edit_bg_colorref: COLORREF,
    pub window_bg_colorref: COLORREF,
}

impl ThemePalette {
    /// 方案 A 浅色：原版 EcoPaste 舒适蓝白精修（纯白画布 + 细蓝选框 + 微阴影悬浮操作胶囊）。
    pub const fn ecopaste_light() -> Self {
        Self {
            is_dark: false,
            is_fluent: false,
            window_bg: rgb(0xFF, 0xFF, 0xFF),
            window_border: rgba(0x0F, 0x17, 0x2A, 0.10),
            divider: rgb(0xF0, 0xF0, 0xF0),

            card_bg: rgb(0xFF, 0xFF, 0xFF),
            card_hover: rgb(0xFF, 0xFF, 0xFF),
            card_border: rgb(0xEB, 0xEB, 0xEB),
            card_hover_border: rgb(0x40, 0x96, 0xFF),
            card_selected_border: rgb(0x16, 0x77, 0xFF),
            card_selected_bg: rgb(0xFF, 0xFF, 0xFF),
            card_shadow_near: rgba(0x0F, 0x17, 0x2A, 0.045),
            card_shadow_far: rgba(0x0F, 0x17, 0x2A, 0.020),
            focus_ring: rgba(0x05, 0x91, 0xFF, 0.13),

            accent: rgb(0x16, 0x77, 0xFF),
            accent_hover: rgb(0x40, 0x96, 0xFF),
            accent_pressed: rgb(0x09, 0x58, 0xD9),
            accent_soft_bg: rgba(0x16, 0x77, 0xFF, 0.10),
            accent_soft_border: rgba(0x16, 0x77, 0xFF, 0.24),
            accent_text_on_fill: rgb(0xFF, 0xFF, 0xFF),

            favorite: rgb(0xFA, 0xAD, 0x14),
            favorite_soft_bg: rgba(0xFA, 0xAD, 0x14, 0.14),
            danger: rgb(0xFF, 0x4D, 0x4F),
            danger_hover: rgb(0xFF, 0x78, 0x75),
            danger_pressed: rgb(0xD9, 0x36, 0x3E),
            danger_soft_bg: rgba(0xFF, 0x4D, 0x4F, 0.10),

            text_primary: rgba(0x00, 0x00, 0x00, 0.88),
            text_secondary: rgba(0x00, 0x00, 0x00, 0.54),
            text_muted: rgba(0x00, 0x00, 0x00, 0.38),

            search_bg: rgb(0xFF, 0xFF, 0xFF),
            search_border: rgb(0xD9, 0xD9, 0xD9),
            search_focus_border: rgb(0x16, 0x77, 0xFF),

            segment_track_bg: rgba(0x00, 0x00, 0x00, 0.0),
            segment_thumb_bg: rgb(0x16, 0x77, 0xFF),
            segment_thumb_border: rgba(0x16, 0x77, 0xFF, 0.0),
            segment_thumb_text: rgb(0xFF, 0xFF, 0xFF),

            btn_bg: rgb(0xFF, 0xFF, 0xFF),
            btn_border: rgb(0xD9, 0xD9, 0xD9),
            btn_hover_bg: rgba(0x00, 0x00, 0x00, 0.05),
            btn_pressed_bg: rgba(0x00, 0x00, 0x00, 0.09),
            action_bar_bg: rgba(0xFF, 0xFF, 0xFF, 0.97),
            action_bar_border: rgba(0x0F, 0x17, 0x2A, 0.08),
            pill_hover_bg: rgba(0x00, 0x00, 0x00, 0.05),
            pill_subtle_bg: rgb(0xF3, 0xF4, 0xF6),
            badge_bg: rgb(0xF5, 0xF5, 0xF7),

            scrollbar_thumb: rgba(0x00, 0x00, 0x00, 0.20),
            scrollbar_thumb_hover: rgba(0x00, 0x00, 0x00, 0.38),

            image_stage_bg: rgb(0xF6, 0xF7, 0xF9),
            code_bg: rgb(0xF6, 0xF8, 0xFA),
            checker_a: rgb(0xF5, 0xF5, 0xF5),
            checker_b: rgb(0xE8, 0xE8, 0xE8),
            image_border: rgba(0x00, 0x00, 0x00, 0.08),

            pref_sidebar_bg: rgb(0xFF, 0xFF, 0xFF),
            pref_content_bg: rgb(0xF5, 0xF5, 0xF7),
            overlay_scrim: rgba(0x0F, 0x17, 0x2A, 0.42),
            surface_elevated: rgb(0xFF, 0xFF, 0xFF),
            surface_section: rgb(0xFF, 0xFF, 0xFF),
            toast_bg: rgba(0x14, 0x18, 0x1F, 0.90),
            toast_text: rgb(0xFF, 0xFF, 0xFF),

            toggle_track_off: rgb(0xBF, 0xBF, 0xBF),
            toggle_track_off_hover: rgb(0xA6, 0xA6, 0xA6),
            toggle_knob: rgb(0xFF, 0xFF, 0xFF),

            edit_bg_colorref: colorref(0xFF, 0xFF, 0xFF),
            edit_text_colorref: colorref(0x1F, 0x1F, 0x1F),
            text_muted_colorref: colorref(0x99, 0x99, 0x99),
            modal_edit_bg_colorref: colorref(0xFF, 0xFF, 0xFF),
            window_bg_colorref: colorref(0xFF, 0xFF, 0xFF),
        }
    }

    /// 方案 A 深色：原版深炭精修。
    pub const fn ecopaste_dark() -> Self {
        Self {
            is_dark: true,
            is_fluent: false,
            window_bg: rgb(0x17, 0x19, 0x1E),
            window_border: rgba(0xFF, 0xFF, 0xFF, 0.11),
            divider: rgba(0xFF, 0xFF, 0xFF, 0.08),

            card_bg: rgb(0x1F, 0x22, 0x29),
            card_hover: rgb(0x24, 0x28, 0x30),
            card_border: rgba(0xFF, 0xFF, 0xFF, 0.08),
            card_hover_border: rgb(0x3C, 0x89, 0xE8),
            card_selected_border: rgb(0x16, 0x68, 0xDC),
            card_selected_bg: rgb(0x1F, 0x25, 0x33),
            card_shadow_near: rgba(0x00, 0x00, 0x00, 0.30),
            card_shadow_far: rgba(0x00, 0x00, 0x00, 0.15),
            focus_ring: rgba(0x16, 0x68, 0xDC, 0.24),

            accent: rgb(0x16, 0x68, 0xDC),
            accent_hover: rgb(0x3C, 0x89, 0xE8),
            accent_pressed: rgb(0x15, 0x54, 0xAD),
            accent_soft_bg: rgba(0x3B, 0x82, 0xF6, 0.18),
            accent_soft_border: rgba(0x60, 0xA5, 0xFA, 0.30),
            accent_text_on_fill: rgb(0xFF, 0xFF, 0xFF),

            favorite: rgb(0xF0, 0xB4, 0x29),
            favorite_soft_bg: rgba(0xF0, 0xB4, 0x29, 0.16),
            danger: rgb(0xF8, 0x71, 0x71),
            danger_hover: rgb(0xEF, 0x44, 0x44),
            danger_pressed: rgb(0xDC, 0x26, 0x26),
            danger_soft_bg: rgba(0xF8, 0x71, 0x71, 0.16),

            text_primary: rgba(0xFF, 0xFF, 0xFF, 0.88),
            text_secondary: rgba(0xFF, 0xFF, 0xFF, 0.58),
            text_muted: rgba(0xFF, 0xFF, 0xFF, 0.40),

            search_bg: rgb(0x1C, 0x1F, 0x26),
            search_border: rgba(0xFF, 0xFF, 0xFF, 0.12),
            search_focus_border: rgb(0x3B, 0x82, 0xF6),

            segment_track_bg: rgba(0x00, 0x00, 0x00, 0.0),
            segment_thumb_bg: rgb(0x16, 0x68, 0xDC),
            segment_thumb_border: rgba(0x00, 0x00, 0x00, 0.0),
            segment_thumb_text: rgb(0xFF, 0xFF, 0xFF),

            btn_bg: rgb(0x25, 0x29, 0x32),
            btn_border: rgba(0xFF, 0xFF, 0xFF, 0.12),
            btn_hover_bg: rgba(0xFF, 0xFF, 0xFF, 0.08),
            btn_pressed_bg: rgba(0xFF, 0xFF, 0xFF, 0.14),
            action_bar_bg: rgba(0x22, 0x26, 0x2E, 0.97),
            action_bar_border: rgba(0xFF, 0xFF, 0xFF, 0.10),
            pill_hover_bg: rgba(0xFF, 0xFF, 0xFF, 0.08),
            pill_subtle_bg: rgb(0x23, 0x27, 0x31),
            badge_bg: rgb(0x24, 0x29, 0x34),

            scrollbar_thumb: rgba(0xFF, 0xFF, 0xFF, 0.22),
            scrollbar_thumb_hover: rgba(0xFF, 0xFF, 0xFF, 0.42),

            image_stage_bg: rgb(0x14, 0x16, 0x1B),
            code_bg: rgb(0x16, 0x19, 0x20),
            checker_a: rgb(0x24, 0x28, 0x31),
            checker_b: rgb(0x1A, 0x1D, 0x24),
            image_border: rgba(0xFF, 0xFF, 0xFF, 0.10),

            pref_sidebar_bg: rgb(0x1B, 0x1E, 0x24),
            pref_content_bg: rgb(0x14, 0x16, 0x1B),
            overlay_scrim: rgba(0x06, 0x08, 0x0C, 0.60),
            surface_elevated: rgb(0x1F, 0x22, 0x29),
            surface_section: rgb(0x1F, 0x22, 0x29),
            toast_bg: rgba(0x2A, 0x2F, 0x3A, 0.95),
            toast_text: rgb(0xF3, 0xF5, 0xF8),

            toggle_track_off: rgb(0x3F, 0x45, 0x52),
            toggle_track_off_hover: rgb(0x52, 0x5A, 0x6B),
            toggle_knob: rgb(0xF5, 0xF7, 0xFA),

            edit_bg_colorref: colorref(0x1C, 0x1F, 0x26),
            edit_text_colorref: colorref(0xE6, 0xE8, 0xEC),
            text_muted_colorref: colorref(0x70, 0x76, 0x84),
            modal_edit_bg_colorref: colorref(0x1C, 0x1F, 0x26),
            window_bg_colorref: colorref(0x17, 0x19, 0x1E),
        }
    }

    /// 方案 B 浅色：微景深浮雕按钮（冷灰画布 + 纯白浮卡 + 软槽白滑块 + 左侧蓝竖条）。
    pub const fn fluent_light() -> Self {
        let mut base = Self::ecopaste_light();
        base.is_fluent = true;
        base.window_bg = rgb(0xF4, 0xF5, 0xF8);
        base.card_border = rgba(0x0F, 0x17, 0x2A, 0.07);
        base.card_hover_border = rgba(0x0F, 0x17, 0x2A, 0.15);
        base.card_selected_bg = rgb(0xF8, 0xFB, 0xFF);
        base.card_selected_border = rgba(0x25, 0x63, 0xEB, 0.36);
        base.card_shadow_near = rgba(0x0F, 0x17, 0x2A, 0.055);
        base.card_shadow_far = rgba(0x0F, 0x17, 0x2A, 0.025);
        base.accent = rgb(0x25, 0x63, 0xEB);
        base.accent_hover = rgb(0x1D, 0x4E, 0xD8);
        base.accent_pressed = rgb(0x1E, 0x40, 0xAF);
        base.accent_soft_bg = rgba(0x25, 0x63, 0xEB, 0.10);
        base.accent_soft_border = rgba(0x25, 0x63, 0xEB, 0.24);
        base.segment_track_bg = rgb(0xE8, 0xEC, 0xF2);
        base.segment_thumb_bg = rgb(0xFF, 0xFF, 0xFF);
        base.segment_thumb_border = rgba(0x0F, 0x17, 0x2A, 0.07);
        base.segment_thumb_text = rgb(0x11, 0x18, 0x27);
        base.btn_border = rgba(0x0F, 0x17, 0x2A, 0.09);
        base.window_bg_colorref = colorref(0xF4, 0xF5, 0xF8);
        base
    }

    /// 方案 B 深色：石墨微景深浮雕。
    pub const fn fluent_dark() -> Self {
        let mut base = Self::ecopaste_dark();
        base.is_fluent = true;
        base.window_bg = rgb(0x14, 0x16, 0x1B);
        base.accent = rgb(0x3B, 0x82, 0xF6);
        base.accent_hover = rgb(0x60, 0xA5, 0xFA);
        base.accent_pressed = rgb(0x25, 0x63, 0xEB);
        base.card_selected_border = rgba(0x60, 0xA5, 0xFA, 0.42);
        base.segment_track_bg = rgb(0x1B, 0x1E, 0x25);
        base.segment_thumb_bg = rgb(0x2C, 0x32, 0x40);
        base.segment_thumb_border = rgba(0xFF, 0xFF, 0xFF, 0.10);
        base.segment_thumb_text = rgb(0xF3, 0xF4, 0xF6);
        base.btn_bg = rgb(0x22, 0x26, 0x2F);
        base.btn_border = rgba(0xFF, 0xFF, 0xFF, 0.09);
        base.window_bg_colorref = colorref(0x14, 0x16, 0x1B);
        base
    }

    /// 根据主题模式、界面风格与系统暗黑偏好解析最终生效的调色板。
    pub fn resolve(mode: ThemeMode, style: UiStyle, system_dark: bool) -> Self {
        let dark = match mode {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::Auto => system_dark,
        };
        match (style, dark) {
            (UiStyle::EcoPaste, false) => Self::ecopaste_light(),
            (UiStyle::EcoPaste, true) => Self::ecopaste_dark(),
            (UiStyle::Fluent, false) => Self::fluent_light(),
            (UiStyle::Fluent, true) => Self::fluent_dark(),
        }
    }
}
