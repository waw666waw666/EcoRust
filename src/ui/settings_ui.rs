//! 独立 `680×510` 左右分栏偏好设置窗口状态、几何布局与命中测试（6 分页：剪贴板/历史记录/通用设置/快捷键/数据目录/关于）。

use crate::config::{AppConfig, PasteTrigger, ThemeMode, UiStyle};

use super::{
    layout::{RectF, SCROLLBAR_W},
    CursorKind,
};

pub const PREF_WIN_W: f32 = 680.0;
pub const PREF_WIN_H: f32 = 510.0;
pub const PREF_TITLEBAR_H: f32 = 38.0;
pub const PREF_SIDEBAR_W: f32 = 172.0;

/// 内置可选呼出热键预设（配置写入与系统注册均使用完整按键名）。
pub const HOTKEY_PRESETS: [&str; 4] = ["Alt+V", "Ctrl+Shift+V", "Alt+C", "Ctrl+Alt+V"];

/// 独立偏好设置窗口左侧 6 个分页。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PrefPage {
    Clipboard,
    History,
    General,
    Shortcut,
    Data,
    About,
}

impl PrefPage {
    pub const ALL: [PrefPage; 6] = [
        PrefPage::Clipboard,
        PrefPage::History,
        PrefPage::General,
        PrefPage::Shortcut,
        PrefPage::Data,
        PrefPage::About,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Clipboard => "剪贴板",
            Self::History => "历史记录",
            Self::General => "通用设置",
            Self::Shortcut => "快捷键",
            Self::Data => "数据目录",
            Self::About => "关于",
        }
    }

    pub fn from_cli_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "clipboard" => Some(Self::Clipboard),
            "history" => Some(Self::History),
            "general" => Some(Self::General),
            "shortcut" | "shortcuts" => Some(Self::Shortcut),
            "data" => Some(Self::Data),
            "about" => Some(Self::About),
            _ => None,
        }
    }
}

/// 独立偏好设置窗口所有可执行动作（即时持久化到 `config.toml` 并实时热刷新主浮窗）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrefAction {
    ClosePref,
    SwitchPage(PrefPage),
    SetPasteTrigger(PasteTrigger),
    SetMaxPreviewLines(u8),
    SetThumbHeight(i32),
    ToggleBackTopOnShow,
    ToggleAutoFocusSearch,
    ToggleDeleteConfirm,
    ToggleAutoSort,
    ToggleOcrEnabled,
    ToggleClearSearchOnShow,
    SetUiStyle(UiStyle),
    SetTheme(ThemeMode),
    SetFontScalePct(u16),
    ToggleAutoStart,
    SetHotkey(&'static str),
    OpenDataDir,
}

/// 独立偏好设置窗口命中枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrefHitZone {
    None,
    CloseButton,
    NavTab(PrefPage),
    Control(PrefAction),
    ScrollbarThumb,
    ScrollbarTrack,
}

/// 分段选项按钮描述。
#[derive(Debug, Clone)]
pub struct PrefSegmentItem {
    pub action: PrefAction,
    pub label: &'static str,
    pub rect: RectF,
    pub active: bool,
}

/// 单行设置控件形态。
#[derive(Debug, Clone)]
pub enum PrefRowKind {
    Segmented {
        track_rect: RectF,
        segments: Vec<PrefSegmentItem>,
    },
    Toggle {
        action: PrefAction,
        switch_rect: RectF,
        checked: bool,
    },
    ActionButton {
        action: PrefAction,
        button_rect: RectF,
        button_label: &'static str,
        primary: bool,
        show_data_dir_sub: bool,
    },
    KbdPill {
        pill_rect: RectF,
        pill_text: &'static str,
    },
    HistoryStatsBadge {
        badge_rect: RectF,
    },
}

/// 单行设置项几何与主副标题文案。
#[derive(Debug, Clone)]
pub struct PrefRow {
    pub title: &'static str,
    pub subtitle: &'static str,
    pub badge_danger: Option<&'static str>,
    pub row_rect: RectF,
    pub kind: PrefRowKind,
}

/// 分组白色圆角卡片几何。
#[derive(Debug, Clone)]
pub struct PrefSection {
    pub title: &'static str,
    pub title_rect: RectF,
    pub card_rect: RectF,
    pub rows: Vec<PrefRow>,
}

/// 独立 `680×510` 偏好设置窗口完整几何快照。
#[derive(Debug, Clone)]
pub struct PrefLayout {
    pub width: f32,
    pub height: f32,
    pub titlebar_rect: RectF,
    pub logo_rect: RectF,
    pub title_text_rect: RectF,
    pub close_btn_rect: RectF,
    pub sidebar_rect: RectF,
    pub nav_rects: [(PrefPage, RectF); 6],
    pub body_viewport: RectF,
    pub sections: Vec<PrefSection>,
    pub content_height: f32,
    pub max_scroll: f32,
    pub scrollbar_track: RectF,
    pub scrollbar_thumb: Option<RectF>,
}

impl PrefLayout {
    pub fn compute(
        client_w: f32,
        client_h: f32,
        page: PrefPage,
        cfg: &AppConfig,
        scroll_y: f32,
        hotkey_registered: bool,
    ) -> Self {
        let w = client_w.max(560.0);
        let h = client_h.max(400.0);

        let titlebar_rect = RectF::new(0.0, 0.0, w, PREF_TITLEBAR_H);
        let logo_rect = RectF::from_xywh(12.0, (PREF_TITLEBAR_H - 18.0) * 0.5, 18.0, 18.0);
        let close_btn_rect = RectF::from_xywh(w - 8.0 - 34.0, (PREF_TITLEBAR_H - 26.0) * 0.5, 34.0, 26.0);
        let title_text_rect = RectF::new(
            logo_rect.right + 8.0,
            0.0,
            close_btn_rect.left - 8.0,
            PREF_TITLEBAR_H,
        );

        let sidebar_rect = RectF::new(0.0, PREF_TITLEBAR_H, PREF_SIDEBAR_W, h);
        let mut nav_rects = [(PrefPage::Clipboard, RectF::default()); 6];
        let nav_x = 10.0_f32;
        let nav_w = PREF_SIDEBAR_W - 20.0;
        let nav_h = 38.0_f32;
        let nav_gap = 4.0_f32;
        let mut nav_y = PREF_TITLEBAR_H + 12.0;
        for (i, p) in PrefPage::ALL.iter().copied().enumerate() {
            nav_rects[i] = (p, RectF::from_xywh(nav_x, nav_y, nav_w, nav_h));
            nav_y += nav_h + nav_gap;
        }

        let body_viewport = RectF::new(PREF_SIDEBAR_W, PREF_TITLEBAR_H, w, h);
        let pad_x = 20.0_f32;
        let top_pad = 14.0_f32;
        let bottom_pad = 16.0_f32;
        let sec_title_h = 22.0_f32;
        let sec_gap = 12.0_f32;

        // 先测量内容总高度，确保滚动条和偏移精确
        let content_height = measure_page_height(page, top_pad, bottom_pad, sec_title_h, sec_gap);
        let vp_h = body_viewport.height().max(1.0);
        let max_scroll = (content_height - vp_h).max(0.0);
        let clamped_scroll = scroll_y.clamp(0.0, max_scroll);

        let card_l = body_viewport.left + pad_x;
        let card_r = (body_viewport.right - pad_x).max(card_l + 300.0);
        let inner_l = card_l + 14.0;
        let inner_r = card_r - 14.0;

        let sections = build_page_sections(
            page,
            cfg,
            hotkey_registered,
            card_l,
            card_r,
            inner_l,
            inner_r,
            body_viewport.top + top_pad - clamped_scroll,
            sec_title_h,
            sec_gap,
        );

        let scrollbar_track = RectF::new(
            body_viewport.right - 9.0,
            body_viewport.top + 8.0,
            body_viewport.right - 9.0 + SCROLLBAR_W,
            body_viewport.bottom - 8.0,
        );
        let scrollbar_thumb = if max_scroll > 0.5 {
            let track_h = scrollbar_track.height().max(24.0);
            let thumb_h = ((vp_h / content_height) * track_h).clamp(28.0, track_h);
            let travel = (track_h - thumb_h).max(0.0);
            let ty = scrollbar_track.top + travel * (clamped_scroll / max_scroll);
            Some(RectF::new(
                scrollbar_track.left,
                ty,
                scrollbar_track.right,
                ty + thumb_h,
            ))
        } else {
            None
        };

        Self {
            width: w,
            height: h,
            titlebar_rect,
            logo_rect,
            title_text_rect,
            close_btn_rect,
            sidebar_rect,
            nav_rects,
            body_viewport,
            sections,
            content_height,
            max_scroll,
            scrollbar_track,
            scrollbar_thumb,
        }
    }

    pub fn is_in_drag_area(&self, x: f32, y: f32) -> bool {
        self.titlebar_rect.contains(x, y) && !self.close_btn_rect.contains(x, y)
    }

    pub fn hit_test(&self, x: f32, y: f32) -> PrefHitZone {
        if self.close_btn_rect.contains(x, y) {
            return PrefHitZone::CloseButton;
        }
        for (page, rect) in self.nav_rects {
            if rect.contains(x, y) {
                return PrefHitZone::NavTab(page);
            }
        }
        if let Some(thumb) = self.scrollbar_thumb {
            let thumb_hit = RectF::new(thumb.left - 3.0, thumb.top, thumb.right + 3.0, thumb.bottom);
            if thumb_hit.contains(x, y) {
                return PrefHitZone::ScrollbarThumb;
            }
            let track_hit = RectF::new(
                self.scrollbar_track.left - 3.0,
                self.scrollbar_track.top,
                self.scrollbar_track.right + 3.0,
                self.scrollbar_track.bottom,
            );
            if track_hit.contains(x, y) {
                return PrefHitZone::ScrollbarTrack;
            }
        }
        if self.body_viewport.contains(x, y) {
            for sec in &self.sections {
                for row in &sec.rows {
                    match &row.kind {
                        PrefRowKind::Segmented { segments, .. } => {
                            for seg in segments {
                                if seg.rect.contains(x, y) {
                                    return PrefHitZone::Control(seg.action);
                                }
                            }
                        }
                        PrefRowKind::Toggle {
                            action,
                            switch_rect,
                            ..
                        } => {
                            if switch_rect.contains(x, y) || row.row_rect.contains(x, y) {
                                return PrefHitZone::Control(*action);
                            }
                        }
                        PrefRowKind::ActionButton {
                            action,
                            button_rect,
                            ..
                        } => {
                            if button_rect.contains(x, y) {
                                return PrefHitZone::Control(*action);
                            }
                        }
                        PrefRowKind::KbdPill { .. } | PrefRowKind::HistoryStatsBadge { .. } => {}
                    }
                }
            }
        }
        PrefHitZone::None
    }
}

/// 独立偏好设置窗口交互状态机。
#[derive(Debug, Clone)]
pub struct PrefState {
    pub page: PrefPage,
    pub viewport_w: f32,
    pub viewport_h: f32,
    pub scroll_y: f32,
    pub hovered: PrefHitZone,
    pub pressed: PrefHitZone,
    pub dragging_scrollbar: bool,
    pub scrollbar_drag_offset: f32,
}

impl PrefState {
    pub fn new(viewport_w: f32, viewport_h: f32, initial_page: PrefPage) -> Self {
        Self {
            page: initial_page,
            viewport_w,
            viewport_h,
            scroll_y: 0.0,
            hovered: PrefHitZone::None,
            pressed: PrefHitZone::None,
            dragging_scrollbar: false,
            scrollbar_drag_offset: 0.0,
        }
    }

    pub fn layout(&self, cfg: &AppConfig, hotkey_registered: bool) -> PrefLayout {
        PrefLayout::compute(
            self.viewport_w,
            self.viewport_h,
            self.page,
            cfg,
            self.scroll_y,
            hotkey_registered,
        )
    }

    pub fn cursor_for_hit(hit: PrefHitZone) -> CursorKind {
        match hit {
            PrefHitZone::None => CursorKind::Arrow,
            PrefHitZone::CloseButton
            | PrefHitZone::NavTab(_)
            | PrefHitZone::Control(_)
            | PrefHitZone::ScrollbarThumb
            | PrefHitZone::ScrollbarTrack => CursorKind::Hand,
        }
    }

    pub fn on_mouse_move(
        &mut self,
        x: f32,
        y: f32,
        cfg: &AppConfig,
        hotkey_registered: bool,
    ) -> (bool, CursorKind) {
        let layout = self.layout(cfg, hotkey_registered);
        if self.dragging_scrollbar {
            if let Some(thumb) = layout.scrollbar_thumb {
                if layout.max_scroll > 0.5 {
                    let travel = (layout.scrollbar_track.height() - thumb.height()).max(1.0);
                    let new_top = (y - self.scrollbar_drag_offset)
                        .clamp(layout.scrollbar_track.top, layout.scrollbar_track.top + travel);
                    let ratio = (new_top - layout.scrollbar_track.top) / travel;
                    self.scroll_y = (ratio * layout.max_scroll).clamp(0.0, layout.max_scroll);
                    return (true, CursorKind::Hand);
                }
            }
        }
        let hit = layout.hit_test(x, y);
        let changed = hit != self.hovered;
        self.hovered = hit;
        (changed, Self::cursor_for_hit(hit))
    }

    pub fn on_mouse_leave(&mut self) -> bool {
        let mut changed = false;
        if self.hovered != PrefHitZone::None {
            self.hovered = PrefHitZone::None;
            changed = true;
        }
        if self.pressed != PrefHitZone::None {
            self.pressed = PrefHitZone::None;
            changed = true;
        }
        changed
    }

    pub fn on_left_down(
        &mut self,
        x: f32,
        y: f32,
        cfg: &AppConfig,
        hotkey_registered: bool,
    ) -> Option<PrefAction> {
        let layout = self.layout(cfg, hotkey_registered);
        let hit = layout.hit_test(x, y);
        self.hovered = hit;
        self.pressed = if hit == PrefHitZone::None {
            PrefHitZone::None
        } else {
            hit
        };

        match hit {
            PrefHitZone::CloseButton => Some(PrefAction::ClosePref),
            PrefHitZone::NavTab(p) => {
                if self.page != p {
                    self.page = p;
                    self.scroll_y = 0.0;
                    self.dragging_scrollbar = false;
                }
                Some(PrefAction::SwitchPage(p))
            }
            PrefHitZone::Control(action) => Some(action),
            PrefHitZone::ScrollbarThumb => {
                if let Some(thumb) = layout.scrollbar_thumb {
                    self.dragging_scrollbar = true;
                    self.scrollbar_drag_offset = y - thumb.top;
                }
                None
            }
            PrefHitZone::ScrollbarTrack => {
                if let Some(thumb) = layout.scrollbar_thumb {
                    if layout.max_scroll > 0.5 {
                        let travel = (layout.scrollbar_track.height() - thumb.height()).max(1.0);
                        let target_top = (y - thumb.height() * 0.5).clamp(
                            layout.scrollbar_track.top,
                            layout.scrollbar_track.top + travel,
                        );
                        let ratio = (target_top - layout.scrollbar_track.top) / travel;
                        self.scroll_y = (ratio * layout.max_scroll).clamp(0.0, layout.max_scroll);
                    }
                }
                None
            }
            PrefHitZone::None => None,
        }
    }

    pub fn on_left_up(&mut self) -> bool {
        let mut changed = false;
        if self.pressed != PrefHitZone::None {
            self.pressed = PrefHitZone::None;
            changed = true;
        }
        if self.dragging_scrollbar {
            self.dragging_scrollbar = false;
            changed = true;
        }
        changed
    }

    pub fn on_mouse_wheel(
        &mut self,
        delta: i32,
        cfg: &AppConfig,
        hotkey_registered: bool,
    ) -> bool {
        let layout = self.layout(cfg, hotkey_registered);
        if layout.max_scroll <= 0.5 {
            return false;
        }
        let step = -(delta as f32 / 120.0) * 44.0;
        let next = (self.scroll_y + step).clamp(0.0, layout.max_scroll);
        if (next - self.scroll_y).abs() > 0.01 {
            self.scroll_y = next;
            true
        } else {
            false
        }
    }
}

fn measure_page_height(
    page: PrefPage,
    top_pad: f32,
    bottom_pad: f32,
    sec_title_h: f32,
    sec_gap: f32,
) -> f32 {
    match page {
        PrefPage::Clipboard => {
            // Card 1: 3 rows * 50 = 150; Card 2: 4 rows * 50 = 200 -> total 424 <= 472
            top_pad + (sec_title_h + 150.0) + sec_gap + (sec_title_h + 200.0) + bottom_pad
        }
        PrefPage::History => {
            // Card 1: 4 rows * 54 = 216
            top_pad + (sec_title_h + 216.0) + bottom_pad
        }
        PrefPage::General => {
            // Card 1: 3 rows * 52 = 156; Card 2: 2 rows * 52 = 104
            top_pad + (sec_title_h + 156.0) + sec_gap + (sec_title_h + 104.0) + bottom_pad
        }
        PrefPage::Shortcut => {
            // Card 1: 1 row * 58 = 58; Card 2: 4 rows * 46 = 184
            top_pad + (sec_title_h + 58.0) + sec_gap + (sec_title_h + 184.0) + bottom_pad
        }
        PrefPage::Data => {
            // Card 1: 3 rows * 56 = 168
            top_pad + (sec_title_h + 168.0) + bottom_pad
        }
        PrefPage::About => {
            // Card 1: 3 rows * 56 = 168
            top_pad + (sec_title_h + 168.0) + bottom_pad
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_page_sections(
    page: PrefPage,
    cfg: &AppConfig,
    hotkey_registered: bool,
    card_l: f32,
    card_r: f32,
    inner_l: f32,
    inner_r: f32,
    start_y: f32,
    sec_title_h: f32,
    sec_gap: f32,
) -> Vec<PrefSection> {
    let mut sections = Vec::with_capacity(2);
    let mut y = start_y;

    match page {
        PrefPage::Clipboard => {
            let row_h = 50.0_f32;
            // 分组 1：气泡与显示
            let t1 = RectF::new(card_l + 2.0, y, card_r, y + sec_title_h);
            let c1_top = t1.bottom;
            let c1 = RectF::new(card_l, c1_top, card_r, c1_top + row_h * 3.0);
            let mut ry = c1_top;
            let r1 = make_segmented_row(
                "点击气泡动作",
                "单击或双击剪贴板气泡时的默认行为",
                None,
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                216.0,
                &[
                    (
                        PrefAction::SetPasteTrigger(PasteTrigger::SingleCopyDoublePaste),
                        "单击复制",
                        cfg.paste_trigger == PasteTrigger::SingleCopyDoublePaste,
                        1.0,
                    ),
                    (
                        PrefAction::SetPasteTrigger(PasteTrigger::SingleClick),
                        "单击粘贴",
                        cfg.paste_trigger == PasteTrigger::SingleClick,
                        1.0,
                    ),
                    (
                        PrefAction::SetPasteTrigger(PasteTrigger::DoubleClick),
                        "仅双击",
                        cfg.paste_trigger == PasteTrigger::DoubleClick,
                        0.85,
                    ),
                ],
            );
            ry += row_h;
            let max_lines = cfg.max_preview_lines.clamp(2, 5);
            let r2 = make_segmented_row(
                "长文本最多行数",
                "超长文本超过设定行数后自动以省略号收起",
                None,
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                188.0,
                &[
                    (PrefAction::SetMaxPreviewLines(2), "2行", max_lines == 2, 1.0),
                    (PrefAction::SetMaxPreviewLines(3), "3行", max_lines == 3, 1.0),
                    (PrefAction::SetMaxPreviewLines(4), "4行", max_lines == 4, 1.0),
                    (PrefAction::SetMaxPreviewLines(5), "5行", max_lines == 5, 1.0),
                ],
            );
            ry += row_h;
            let r3 = make_segmented_row(
                "大图最大高度",
                "小图保持原尺寸紧凑展示，大图不超过此高度",
                None,
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                168.0,
                &[
                    (
                        PrefAction::SetThumbHeight(120),
                        "120",
                        cfg.card_thumb_height <= 138,
                        1.0,
                    ),
                    (
                        PrefAction::SetThumbHeight(156),
                        "156",
                        cfg.card_thumb_height > 138 && cfg.card_thumb_height < 176,
                        1.0,
                    ),
                    (
                        PrefAction::SetThumbHeight(196),
                        "196",
                        cfg.card_thumb_height >= 176,
                        1.0,
                    ),
                ],
            );
            sections.push(PrefSection {
                title: "气泡与显示",
                title_rect: t1,
                card_rect: c1,
                rows: vec![r1, r2, r3],
            });

            // 分组 2：窗口与行为
            y = c1.bottom + sec_gap;
            let t2 = RectF::new(card_l + 2.0, y, card_r, y + sec_title_h);
            let c2_top = t2.bottom;
            let c2 = RectF::new(card_l, c2_top, card_r, c2_top + row_h * 4.0);
            let mut ry = c2_top;
            let toggles = [
                (
                    "激活时回到顶部",
                    "呼出主浮窗时自动滚动至顶部并选中首条",
                    PrefAction::ToggleBackTopOnShow,
                    cfg.back_top_on_show,
                ),
                (
                    "激活时聚焦搜索框",
                    "呼出主浮窗时自动进入顶部搜索输入态",
                    PrefAction::ToggleAutoFocusSearch,
                    cfg.auto_focus_search,
                ),
                (
                    "删除确认",
                    "点击删除按钮前弹出确认提示防止误删",
                    PrefAction::ToggleDeleteConfirm,
                    cfg.delete_confirm,
                ),
                (
                    "复制自动置顶",
                    "复制已有历史记录时自动刷新到最顶部",
                    PrefAction::ToggleAutoSort,
                    cfg.auto_sort,
                ),
            ];
            let mut rows2 = Vec::with_capacity(4);
            for (title, sub, action, checked) in toggles {
                rows2.push(make_toggle_row(
                    title,
                    sub,
                    RectF::new(inner_l, ry, inner_r, ry + row_h),
                    action,
                    checked,
                ));
                ry += row_h;
            }
            sections.push(PrefSection {
                title: "窗口与行为",
                title_rect: t2,
                card_rect: c2,
                rows: rows2,
            });
        }
        PrefPage::History => {
            let row_h = 54.0_f32;
            let t1 = RectF::new(card_l + 2.0, y, card_r, y + sec_title_h);
            let c1_top = t1.bottom;
            let c1 = RectF::new(card_l, c1_top, card_r, c1_top + row_h * 4.0);
            let mut ry = c1_top;
            let r1 = make_kbd_row(
                "历史记录保留策略",
                "当前条数与天数上限均为 0（永久保留，永不自动删除）",
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                78.0,
                "永久保留",
            );
            ry += row_h;
            let stats_row = RectF::new(inner_l, ry, inner_r, ry + row_h);
            let r2 = PrefRow {
                title: "数据库索引统计",
                subtitle: "100% 兼容 EcoPaste.db · 实时统计已收录条目与图片",
                badge_danger: None,
                row_rect: stats_row,
                kind: PrefRowKind::HistoryStatsBadge {
                    badge_rect: RectF::from_xywh(
                        stats_row.right - 168.0,
                        stats_row.center_y() - 13.0,
                        168.0,
                        26.0,
                    ),
                },
            };
            ry += row_h;
            let r3 = make_toggle_row(
                "图片 OCR 自动识图",
                "捕获新截图后调用 Windows 原生离线 OCR 写入可搜索索引",
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                PrefAction::ToggleOcrEnabled,
                cfg.ocr_enabled,
            );
            ry += row_h;
            let r4 = make_action_button_row(
                "本地数据库与原图目录",
                "打开便携 data 文件夹查看 EcoPaste.db 与图片原图",
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                PrefAction::OpenDataDir,
                "打开数据目录",
                104.0,
                false,
                false,
            );
            sections.push(PrefSection {
                title: "历史记录与存储",
                title_rect: t1,
                card_rect: c1,
                rows: vec![r1, r2, r3, r4],
            });
        }
        PrefPage::General => {
            let row_h = 52.0_f32;
            let t1 = RectF::new(card_l + 2.0, y, card_r, y + sec_title_h);
            let c1_top = t1.bottom;
            let c1 = RectF::new(card_l, c1_top, card_r, c1_top + row_h * 3.0);
            let mut ry = c1_top;
            let r1 = make_segmented_row(
                "外观风格",
                "在原版清爽蓝白与微景深浮雕卡片之间实时切换",
                None,
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                188.0,
                &[
                    (
                        PrefAction::SetUiStyle(UiStyle::EcoPaste),
                        "原版蓝白",
                        cfg.ui_style == UiStyle::EcoPaste,
                        1.0,
                    ),
                    (
                        PrefAction::SetUiStyle(UiStyle::Fluent),
                        "微景深浮雕",
                        cfg.ui_style == UiStyle::Fluent,
                        1.1,
                    ),
                ],
            );
            ry += row_h;
            let r2 = make_segmented_row(
                "外观主题",
                "自动跟随 Windows 浅/深色或手动固定主题",
                None,
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                204.0,
                &[
                    (
                        PrefAction::SetTheme(ThemeMode::Auto),
                        "跟随系统",
                        cfg.theme == ThemeMode::Auto,
                        1.35,
                    ),
                    (
                        PrefAction::SetTheme(ThemeMode::Light),
                        "浅色",
                        cfg.theme == ThemeMode::Light,
                        1.0,
                    ),
                    (
                        PrefAction::SetTheme(ThemeMode::Dark),
                        "深色",
                        cfg.theme == ThemeMode::Dark,
                        1.0,
                    ),
                ],
            );
            ry += row_h;
            let scale_pct = (cfg.font_scale * 100.0).round() as u16;
            let r3 = make_segmented_row(
                "界面字号",
                "同步缩放气泡正文、顶栏与搜索输入框文字大小",
                None,
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                168.0,
                &[
                    (PrefAction::SetFontScalePct(90), "90%", scale_pct <= 95, 1.0),
                    (
                        PrefAction::SetFontScalePct(100),
                        "100%",
                        scale_pct > 95 && scale_pct < 108,
                        1.0,
                    ),
                    (PrefAction::SetFontScalePct(115), "115%", scale_pct >= 108, 1.0),
                ],
            );
            sections.push(PrefSection {
                title: "外观与主题",
                title_rect: t1,
                card_rect: c1,
                rows: vec![r1, r2, r3],
            });

            y = c1.bottom + sec_gap;
            let t2 = RectF::new(card_l + 2.0, y, card_r, y + sec_title_h);
            let c2_top = t2.bottom;
            let c2 = RectF::new(card_l, c2_top, card_r, c2_top + row_h * 2.0);
            let mut ry = c2_top;
            let r4 = make_toggle_row(
                "开机自动静默启动",
                "登录 Windows 后直接驻留托盘，待机工作集 < 1 MB",
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                PrefAction::ToggleAutoStart,
                cfg.auto_start,
            );
            ry += row_h;
            let r5 = make_toggle_row(
                "呼出时清空搜索词",
                "每次重新唤醒主浮窗时自动清除上次筛选关键字",
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                PrefAction::ToggleClearSearchOnShow,
                cfg.clear_search_on_show,
            );
            sections.push(PrefSection {
                title: "启动与行为",
                title_rect: t2,
                card_rect: c2,
                rows: vec![r4, r5],
            });
        }
        PrefPage::Shortcut => {
            let t1 = RectF::new(card_l + 2.0, y, card_r, y + sec_title_h);
            let c1_top = t1.bottom;
            let hk_row_h = 58.0_f32;
            let c1 = RectF::new(card_l, c1_top, card_r, c1_top + hk_row_h);
            let hk_danger = if hotkey_registered {
                None
            } else {
                Some("已被占用")
            };
            let r1 = make_segmented_row(
                "全局呼出热键",
                "在任意窗口中快速唤醒或收起剪贴板主浮窗",
                hk_danger,
                RectF::new(inner_l, c1_top, inner_r, c1_top + hk_row_h),
                272.0,
                &[
                    (
                        PrefAction::SetHotkey(HOTKEY_PRESETS[0]),
                        HOTKEY_PRESETS[0],
                        cfg.hotkey.eq_ignore_ascii_case(HOTKEY_PRESETS[0]),
                        1.0,
                    ),
                    (
                        PrefAction::SetHotkey(HOTKEY_PRESETS[1]),
                        HOTKEY_PRESETS[1],
                        cfg.hotkey.eq_ignore_ascii_case(HOTKEY_PRESETS[1]),
                        1.55,
                    ),
                    (
                        PrefAction::SetHotkey(HOTKEY_PRESETS[2]),
                        HOTKEY_PRESETS[2],
                        cfg.hotkey.eq_ignore_ascii_case(HOTKEY_PRESETS[2]),
                        1.0,
                    ),
                    (
                        PrefAction::SetHotkey(HOTKEY_PRESETS[3]),
                        HOTKEY_PRESETS[3],
                        cfg.hotkey.eq_ignore_ascii_case(HOTKEY_PRESETS[3]),
                        1.35,
                    ),
                ],
            );
            sections.push(PrefSection {
                title: "全局快捷键",
                title_rect: t1,
                card_rect: c1,
                rows: vec![r1],
            });

            y = c1.bottom + sec_gap;
            let row_h = 46.0_f32;
            let t2 = RectF::new(card_l + 2.0, y, card_r, y + sec_title_h);
            let c2_top = t2.bottom;
            let c2 = RectF::new(card_l, c2_top, card_r, c2_top + row_h * 4.0);
            let mut ry = c2_top;
            let hints = [
                ("预览完整内容 / 大图", "打开灯箱查看无损原图或超长全文", "Space", 68.0),
                ("快速聚焦搜索框", "立即选中搜索框开始实时全文过滤", "Ctrl + F", 76.0),
                ("收藏 / 取消收藏", "切换当前选中剪贴板条目的收藏星标", "Ctrl + D", 76.0),
                ("关闭浮层 / 隐藏窗口", "依次关闭弹窗、清空搜索或隐藏主浮窗", "Esc", 58.0),
            ];
            let mut rows2 = Vec::with_capacity(4);
            for (title, sub, pill, pill_w) in hints {
                rows2.push(make_kbd_row(
                    title,
                    sub,
                    RectF::new(inner_l, ry, inner_r, ry + row_h),
                    pill_w,
                    pill,
                ));
                ry += row_h;
            }
            sections.push(PrefSection {
                title: "窗内快捷键清单",
                title_rect: t2,
                card_rect: c2,
                rows: rows2,
            });
        }
        PrefPage::Data => {
            let row_h = 56.0_f32;
            let t1 = RectF::new(card_l + 2.0, y, card_r, y + sec_title_h);
            let c1_top = t1.bottom;
            let c1 = RectF::new(card_l, c1_top, card_r, c1_top + row_h * 3.0);
            let mut ry = c1_top;
            let r1 = make_action_button_row(
                "当前便携数据目录",
                "",
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                PrefAction::OpenDataDir,
                "打开数据目录",
                108.0,
                true,
                true,
            );
            ry += row_h;
            let r2 = make_kbd_row(
                "数据库格式",
                "EcoPaste.db（SQLite WAL 模式 + FTS5 trigram 全文检索）",
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                86.0,
                "100% 兼容",
            );
            ry += row_h;
            let r3 = make_kbd_row(
                "隐私剪贴板保护",
                "自动识别并跳过密码管理器标记的排除隐私敏感内容",
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                74.0,
                "已启用",
            );
            sections.push(PrefSection {
                title: "便携数据存储",
                title_rect: t1,
                card_rect: c1,
                rows: vec![r1, r2, r3],
            });
        }
        PrefPage::About => {
            let row_h = 56.0_f32;
            let t1 = RectF::new(card_l + 2.0, y, card_r, y + sec_title_h);
            let c1_top = t1.bottom;
            let c1 = RectF::new(card_l, c1_top, card_r, c1_top + row_h * 3.0);
            let mut ry = c1_top;
            let r1 = make_kbd_row(
                "EcoRust v0.1.0",
                "纯 Rust + Win32 + Direct2D 原生剪贴板管理器（零 WebView2）",
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                74.0,
                "v0.1.0",
            );
            ry += row_h;
            let r2 = make_kbd_row(
                "低内存待机架构",
                "隐藏 3 秒后主动释放交换链、GPU 纹理与页缓存，待机工作集 < 1 MB",
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                78.0,
                "< 1 MB",
            );
            ry += row_h;
            let r3 = make_kbd_row(
                "渲染与检索内核",
                "Direct2D 硬件加速 + 动态自适应虚拟滚动 + Windows 原生离线 OCR",
                RectF::new(inner_l, ry, inner_r, ry + row_h),
                82.0,
                "Direct2D",
            );
            sections.push(PrefSection {
                title: "关于 EcoRust",
                title_rect: t1,
                card_rect: c1,
                rows: vec![r1, r2, r3],
            });
        }
    }

    sections
}

fn make_segmented_row(
    title: &'static str,
    subtitle: &'static str,
    badge_danger: Option<&'static str>,
    row_rect: RectF,
    seg_total_w: f32,
    options: &[(PrefAction, &'static str, bool, f32)],
) -> PrefRow {
    let clamped_w = seg_total_w.min((row_rect.width() - 120.0).max(140.0));
    let track_h = 28.0_f32;
    let track_rect = RectF::from_xywh(
        row_rect.right - clamped_w,
        row_rect.center_y() - track_h * 0.5,
        clamped_w,
        track_h,
    );
    let inner = track_rect.inset(2.5, 2.5);
    let total_weight: f32 = options
        .iter()
        .map(|(_, _, _, w)| (*w).max(0.01))
        .sum::<f32>()
        .max(0.01);
    let mut segments = Vec::with_capacity(options.len());
    let mut cursor_x = inner.left;
    for (i, &(action, opt_label, active, weight)) in options.iter().enumerate() {
        let seg_w = if i + 1 == options.len() {
            (inner.right - cursor_x).max(1.0)
        } else {
            inner.width() * (weight.max(0.01) / total_weight)
        };
        let r = RectF::from_xywh(cursor_x, inner.top, seg_w, inner.height());
        cursor_x += seg_w;
        segments.push(PrefSegmentItem {
            action,
            label: opt_label,
            rect: r,
            active,
        });
    }
    PrefRow {
        title,
        subtitle,
        badge_danger,
        row_rect,
        kind: PrefRowKind::Segmented {
            track_rect,
            segments,
        },
    }
}

fn make_toggle_row(
    title: &'static str,
    subtitle: &'static str,
    row_rect: RectF,
    action: PrefAction,
    checked: bool,
) -> PrefRow {
    let sw = 40.0_f32;
    let sh = 22.0_f32;
    let switch_rect = RectF::from_xywh(
        row_rect.right - sw,
        row_rect.center_y() - sh * 0.5,
        sw,
        sh,
    );
    PrefRow {
        title,
        subtitle,
        badge_danger: None,
        row_rect,
        kind: PrefRowKind::Toggle {
            action,
            switch_rect,
            checked,
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn make_action_button_row(
    title: &'static str,
    subtitle: &'static str,
    row_rect: RectF,
    action: PrefAction,
    button_label: &'static str,
    button_w: f32,
    primary: bool,
    show_data_dir_sub: bool,
) -> PrefRow {
    let btn_h = 30.0_f32;
    let button_rect = RectF::from_xywh(
        row_rect.right - button_w,
        row_rect.center_y() - btn_h * 0.5,
        button_w,
        btn_h,
    );
    PrefRow {
        title,
        subtitle,
        badge_danger: None,
        row_rect,
        kind: PrefRowKind::ActionButton {
            action,
            button_rect,
            button_label,
            primary,
            show_data_dir_sub,
        },
    }
}

fn make_kbd_row(
    title: &'static str,
    subtitle: &'static str,
    row_rect: RectF,
    pill_w: f32,
    pill_text: &'static str,
) -> PrefRow {
    let pill_h = 26.0_f32;
    let pill_rect = RectF::from_xywh(
        row_rect.right - pill_w,
        row_rect.center_y() - pill_h * 0.5,
        pill_w,
        pill_h,
    );
    PrefRow {
        title,
        subtitle,
        badge_danger: None,
        row_rect,
        kind: PrefRowKind::KbdPill {
            pill_rect,
            pill_text,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_six_pages_fit_680x510_without_clipping_and_hit_test_cleanly() {
        let cfg = AppConfig::default();

        for page in PrefPage::ALL {
            let layout = PrefLayout::compute(PREF_WIN_W, PREF_WIN_H, page, &cfg, 0.0, true);
            assert!(
                layout.content_height <= layout.body_viewport.height(),
                "page {:?} content_height={} exceeds viewport={}",
                page,
                layout.content_height,
                layout.body_viewport.height()
            );
            assert!(
                layout.scrollbar_thumb.is_none(),
                "page {:?} should not need scrollbar at 680x510",
                page
            );
            assert!(!layout.sections.is_empty());

            // 关闭按钮与 6 枚导航按钮命中验证
            assert_eq!(
                layout.hit_test(layout.close_btn_rect.center_x(), layout.close_btn_rect.center_y()),
                PrefHitZone::CloseButton
            );
            for (nav_page, nav_r) in layout.nav_rects {
                assert_eq!(
                    layout.hit_test(nav_r.center_x(), nav_r.center_y()),
                    PrefHitZone::NavTab(nav_page)
                );
            }

            // 校验每个分段控件与行内标题不重叠、不越界
            for sec in &layout.sections {
                assert!(sec.card_rect.right <= layout.body_viewport.right);
                for row in &sec.rows {
                    match &row.kind {
                        PrefRowKind::Segmented {
                            track_rect,
                            segments,
                        } => {
                            assert!(track_rect.left >= row.row_rect.left + 120.0);
                            assert!(track_rect.right <= row.row_rect.right + 0.1);
                            for seg in segments {
                                assert!(seg.rect.width() >= 38.0);
                                assert_eq!(
                                    layout.hit_test(seg.rect.center_x(), seg.rect.center_y()),
                                    PrefHitZone::Control(seg.action)
                                );
                            }
                        }
                        PrefRowKind::Toggle {
                            action,
                            switch_rect,
                            ..
                        } => {
                            assert_eq!(
                                layout.hit_test(switch_rect.center_x(), switch_rect.center_y()),
                                PrefHitZone::Control(*action)
                            );
                        }
                        PrefRowKind::ActionButton {
                            action,
                            button_rect,
                            ..
                        } => {
                            assert_eq!(
                                layout.hit_test(button_rect.center_x(), button_rect.center_y()),
                                PrefHitZone::Control(*action)
                            );
                        }
                        PrefRowKind::KbdPill { .. } | PrefRowKind::HistoryStatsBadge { .. } => {}
                    }
                }
            }
        }
    }

    #[test]
    fn shortcut_page_shows_hotkey_conflict_badge_and_state_switches_pages() {
        let cfg = AppConfig::default();
        let layout = PrefLayout::compute(PREF_WIN_W, PREF_WIN_H, PrefPage::Shortcut, &cfg, 0.0, false);
        assert_eq!(layout.sections[0].rows[0].badge_danger, Some("已被占用"));

        let mut st = PrefState::new(PREF_WIN_W, PREF_WIN_H, PrefPage::Clipboard);
        let general_btn = layout.nav_rects[2].1;
        let act = st.on_left_down(general_btn.center_x(), general_btn.center_y(), &cfg, true);
        assert_eq!(act, Some(PrefAction::SwitchPage(PrefPage::General)));
        assert_eq!(st.page, PrefPage::General);
        assert!(st.on_left_up());
    }
}
