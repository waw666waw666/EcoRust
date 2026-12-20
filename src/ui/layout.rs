//! 定稿版悬浮窗几何布局、真·自适应气泡高度、动态虚拟滚动与命中测试（全部采用 DIP 逻辑像素，无 COM 依赖）。

use windows::Win32::Graphics::Direct2D::{
    Common::{D2D_POINT_2F, D2D_RECT_F},
    D2D1_ROUNDED_RECT,
};

use crate::{
    config::{AppConfig, UiStyle},
    model::{card_preview_text, parse_files_json, CategoryTab, ClipItem, ClipType},
};

use super::{lightbox::LightboxAction, ContextMenuAction};

pub const OUTER_PAD_X: f32 = 12.0;
pub const SEARCH_Y: f32 = 24.0;
pub const SEARCH_H_ECOPASTE: f32 = 32.0;
pub const SEARCH_H_FLUENT: f32 = 34.0;
pub const SEARCH_RADIUS_ECOPASTE: f32 = 7.0;
pub const SEARCH_RADIUS_FLUENT: f32 = 9.0;
pub const TAB_ROW_H: f32 = 26.0;
pub const STATUS_H: f32 = 0.0;
pub const SCROLLBAR_W: f32 = 5.5;
pub const SCROLLBAR_RIGHT_OFFSET: f32 = 3.0;
pub const CARD_RADIUS_ECOPASTE: f32 = 7.0;
pub const CARD_RADIUS_FLUENT: f32 = 10.0;
pub const CARD_GAP: f32 = 8.0;
pub const CARD_PAD_X: f32 = 10.0;
pub const CARD_PAD_TOP: f32 = 8.0;
pub const CARD_PAD_BOTTOM: f32 = 9.0;
pub const CARD_HEADER_H: f32 = 20.0;
pub const NOTE_ROW_H: f32 = 20.0;
pub const RESIZE_BORDER_DIP: f32 = 6.0;
pub const TOP_RESIZE_BORDER_DIP: f32 = 4.0;
pub const LIST_RIGHT_RESIZE_BORDER_DIP: f32 = 3.0;

/// 轻量 DIP 矩形。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectF {
    #[inline]
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    #[inline]
    pub const fn from_xywh(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }

    #[inline]
    pub fn width(self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    #[inline]
    pub fn height(self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }

    #[inline]
    pub fn center_x(self) -> f32 {
        (self.left + self.right) * 0.5
    }

    #[inline]
    pub fn center_y(self) -> f32 {
        (self.top + self.bottom) * 0.5
    }

    #[inline]
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }

    #[inline]
    pub fn inset(self, dx: f32, dy: f32) -> Self {
        Self::new(
            self.left + dx,
            self.top + dy,
            (self.right - dx).max(self.left + dx),
            (self.bottom - dy).max(self.top + dy),
        )
    }

    #[inline]
    pub fn expand(self, dx: f32, dy: f32) -> Self {
        Self::new(
            self.left - dx,
            self.top - dy,
            self.right + dx,
            self.bottom + dy,
        )
    }

    #[inline]
    pub fn offset(self, dx: f32, dy: f32) -> Self {
        Self::new(
            self.left + dx,
            self.top + dy,
            self.right + dx,
            self.bottom + dy,
        )
    }

    #[inline]
    pub fn to_d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }

    #[inline]
    pub fn to_rounded(self, radius: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: self.to_d2d(),
            radiusX: radius,
            radiusY: radius,
        }
    }
}

#[inline]
pub const fn pt(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

/// 将逻辑 DIP 坐标对齐到最近的物理像素边界，杜绝 HiDPI 亚像素发糊。
#[inline]
pub fn snap_px(dip: f32, dpi_scale: f32) -> f32 {
    let s = dpi_scale.max(1.0);
    (dip * s).round() / s
}

/// 将逻辑 DIP 矩形四边对齐到物理像素网格。
#[inline]
pub fn snap_rect_px(r: RectF, dpi_scale: f32) -> RectF {
    let s = dpi_scale.max(1.0);
    let min_step = 1.0 / s;
    let left = snap_px(r.left, s);
    let top = snap_px(r.top, s);
    let right = snap_px(r.right, s).max(left + min_step);
    let bottom = snap_px(r.bottom, s).max(top + min_step);
    RectF::new(left, top, right, bottom)
}

/// 按当前风格返回搜索框圆角半径。
#[inline]
pub const fn search_radius(style: UiStyle) -> f32 {
    match style {
        UiStyle::EcoPaste => SEARCH_RADIUS_ECOPASTE,
        UiStyle::Fluent => SEARCH_RADIUS_FLUENT,
    }
}

/// 按当前风格返回卡片圆角半径。
#[inline]
pub const fn card_radius(style: UiStyle) -> f32 {
    match style {
        UiStyle::EcoPaste => CARD_RADIUS_ECOPASTE,
        UiStyle::Fluent => CARD_RADIUS_FLUENT,
    }
}

/// 交互区命中枚举（驱动 Hover / Pressed 态反馈、光标形状与点击分发）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitZone {
    None,
    SearchBox,
    SearchClear,
    Tab(CategoryTab),
    PinButton,
    SettingsButton,
    Card(usize),
    CardCopy(usize),
    CardPreview(usize),
    CardFavorite(usize),
    CardDelete(usize),
    ScrollbarTrack,
    ScrollbarThumb,
    ContextMenuItem(ContextMenuAction),
    ContextMenuBackdrop,
    ModalConfirm,
    ModalCancel,
    ModalBackdrop,
    LightboxAction(LightboxAction),
    LightboxCanvas,
    LightboxScrollbarTrack,
    LightboxScrollbarThumb,
    LightboxBackdrop,
}

/// 顶层窗口主框架几何（清爽搜索栏 + 5 枚分类页签 + 右上角 2 枚 `28×28` 精工按钮，无底栏）。
#[derive(Debug, Clone)]
pub struct LayoutMetrics {
    pub width: f32,
    pub height: f32,
    pub style: UiStyle,
    pub search_radius: f32,
    pub card_radius: f32,
    pub tab_row_y: f32,
    pub search_rect: RectF,
    pub search_icon_rect: RectF,
    pub search_edit_rect: RectF,
    pub search_clear_rect: RectF,
    pub segment_track_rect: RectF,
    pub tab_rects: [(CategoryTab, RectF); 5],
    pub pin_btn_rect: RectF,
    pub settings_btn_rect: RectF,
    pub list_rect: RectF,
    pub card_area_right: f32,
    pub scrollbar_track_rect: RectF,
}

impl LayoutMetrics {
    pub fn compute(width: f32, height: f32, font_scale: f32, style: UiStyle) -> Self {
        let w = width.max(360.0);
        let h = height.max(400.0);
        let fs = if font_scale.is_finite() {
            font_scale.clamp(0.85, 1.35)
        } else {
            1.0
        };

        let base_search_h = match style {
            UiStyle::EcoPaste => SEARCH_H_ECOPASTE,
            UiStyle::Fluent => SEARCH_H_FLUENT,
        };
        let search_h = base_search_h + ((fs - 1.0).max(0.0) * 14.0).round();
        let s_radius = search_radius(style);
        let c_radius = card_radius(style);

        let search_rect = RectF::from_xywh(OUTER_PAD_X, SEARCH_Y, w - OUTER_PAD_X * 2.0, search_h);
        let search_icon_rect = RectF::from_xywh(
            search_rect.left + 10.0,
            search_rect.center_y() - 7.0,
            14.0,
            14.0,
        );
        let search_clear_rect = RectF::from_xywh(
            search_rect.right - 7.0 - 18.0,
            search_rect.center_y() - 9.0,
            18.0,
            18.0,
        );
        let edit_h = (18.5 * fs.max(1.0)).ceil().min(search_h - 6.0);
        let edit_top = search_rect.top + ((search_h - edit_h) * 0.5).round();
        let search_edit_rect = RectF::new(
            search_rect.left + 30.0,
            edit_top,
            search_clear_rect.left - 5.0,
            edit_top + edit_h,
        );

        // 顶栏分类行：左侧 5 页签 + 右侧严格 2 枚 28×28 精工圆角按钮（Pin + Settings）
        let tab_row_y = search_rect.bottom + 10.0;
        let btn_size = 28.0_f32;
        let btn_gap = 4.0_f32;
        let btn_y = tab_row_y + (TAB_ROW_H - btn_size) * 0.5;
        let right_edge = w - OUTER_PAD_X;

        let settings_btn_rect = RectF::from_xywh(right_edge - btn_size, btn_y, btn_size, btn_size);
        let pin_btn_rect = RectF::from_xywh(
            settings_btn_rect.left - btn_gap - btn_size,
            btn_y,
            btn_size,
            btn_size,
        );

        let avail_tab_right = (pin_btn_rect.left - 8.0).max(OUTER_PAD_X + 180.0);
        let mut tab_rects = [(CategoryTab::All, RectF::default()); 5];
        let segment_track_rect = match style {
            UiStyle::EcoPaste => {
                // 方案 A：紧凑蓝胶囊选中态（高 24 DIP，宽 44 DIP，间距 4 DIP）
                let gap = 4.0_f32;
                let max_each = ((avail_tab_right - OUTER_PAD_X - gap * 4.0) / 5.0).max(34.0);
                let pill_w = max_each.min(44.0);
                let pill_h = 24.0_f32;
                let pill_y = tab_row_y + (TAB_ROW_H - pill_h) * 0.5;
                let mut cur_x = OUTER_PAD_X;
                for (i, tab) in CategoryTab::ALL_TABS.iter().copied().enumerate() {
                    let r = RectF::from_xywh(cur_x, pill_y, pill_w, pill_h);
                    tab_rects[i] = (tab, r);
                    cur_x += pill_w + gap;
                }
                RectF::new(
                    OUTER_PAD_X,
                    tab_row_y,
                    tab_rects[4].1.right,
                    tab_row_y + TAB_ROW_H,
                )
            }
            UiStyle::Fluent => {
                // 方案 B：软灰槽内 5 等分 + 纯白浮雕滑块
                let track = RectF::new(OUTER_PAD_X, tab_row_y, avail_tab_right, tab_row_y + TAB_ROW_H);
                let inner = track.inset(2.5, 2.0);
                let gap = 2.0_f32;
                let seg_w = ((inner.width() - gap * 4.0) / 5.0).max(28.0);
                let mut cur_x = inner.left;
                for (i, tab) in CategoryTab::ALL_TABS.iter().copied().enumerate() {
                    let right = if i == 4 { inner.right } else { cur_x + seg_w };
                    tab_rects[i] = (tab, RectF::new(cur_x, inner.top, right, inner.bottom));
                    cur_x = right + gap;
                }
                track
            }
        };

        // 列表通透铺到底部留白 12 DIP（清爽无底栏，STATUS_H = 0）
        let list_top = tab_row_y + TAB_ROW_H + 10.0;
        let list_bottom = (h - OUTER_PAD_X - STATUS_H).max(list_top + 40.0);
        let scrollbar_track_rect = RectF::new(
            w - SCROLLBAR_RIGHT_OFFSET - SCROLLBAR_W,
            list_top,
            w - SCROLLBAR_RIGHT_OFFSET,
            list_bottom,
        );
        let card_area_right = w - OUTER_PAD_X;
        let list_rect = RectF::new(OUTER_PAD_X, list_top, card_area_right, list_bottom);

        Self {
            width: w,
            height: h,
            style,
            search_radius: s_radius,
            card_radius: c_radius,
            tab_row_y,
            search_rect,
            search_icon_rect,
            search_edit_rect,
            search_clear_rect,
            segment_track_rect,
            tab_rects,
            pin_btn_rect,
            settings_btn_rect,
            list_rect,
            card_area_right,
            scrollbar_track_rect,
        }
    }

    /// 判断坐标是否落在可拖拽移动窗口的顶部空白区域（避开搜索框、页签与 2 枚工具按钮）。
    pub fn is_in_drag_area(&self, x: f32, y: f32) -> bool {
        if y < TOP_RESIZE_BORDER_DIP
            || x < RESIZE_BORDER_DIP
            || x > self.width - RESIZE_BORDER_DIP
        {
            return false;
        }
        if y < SEARCH_Y {
            return true;
        }
        if y > self.search_rect.bottom && y < self.tab_row_y {
            return true;
        }
        if y >= self.tab_row_y && y < self.list_rect.top {
            if y > self.tab_row_y + TAB_ROW_H {
                return true;
            }
            if x > self.segment_track_rect.right + 1.0 && x < self.pin_btn_rect.left - 1.0 {
                return true;
            }
        }
        if y < self.list_rect.top && (x < OUTER_PAD_X || x > self.width - OUTER_PAD_X) {
            return true;
        }
        false
    }
}

/// 单张卡片在视口坐标系（DIP）中的布局几何（绝对定位 0px 零跳动悬浮微胶囊操作条）。
#[derive(Debug, Clone)]
pub struct CardGeometry {
    pub index: usize,
    pub rect: RectF,
    pub header_rect: RectF,
    pub note_rect: Option<RectF>,
    pub body_rect: RectF,
    pub fav_indicator_rect: RectF,
    pub action_bar_rect: RectF,
    pub btn_copy: RectF,
    pub btn_preview: Option<RectF>,
    pub btn_favorite: RectF,
    pub btn_delete: RectF,
}

/// 虚拟滚动列表几何快照。
#[derive(Debug, Clone, Default)]
pub struct VirtualListLayout {
    pub prefix_y: Vec<f32>,
    pub heights: Vec<f32>,
    pub total_height: f32,
    pub max_scroll: f32,
    pub clamped_scroll: f32,
    pub visible_cards: Vec<CardGeometry>,
    pub scrollbar_thumb: Option<RectF>,
}

/// 根据正文宽度与字号估算文本折行数（遍历前 300 字符，遇 `\n` 强制换行，ASCII 宽 `0.56 * fs`，宽字符/CJK 宽 `1.0 * fs`）。
pub fn estimate_text_lines(text: &str, body_width: f32, font_size: f32, max_lines: usize) -> usize {
    let cap = max_lines.max(1);
    let max_w = body_width.max(40.0);
    let fs = font_size.max(8.0);
    let trimmed = text.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return 1;
    }

    let mut lines = 1usize;
    let mut cur_w = 0.0_f32;
    for ch in trimmed.chars().take(300) {
        if ch == '\r' {
            continue;
        }
        if ch == '\n' {
            lines += 1;
            cur_w = 0.0;
            if lines >= cap {
                return cap;
            }
            continue;
        }
        let cw = if ch.is_ascii() { 0.56 * fs } else { fs };
        if cur_w > 0.0 && cur_w + cw > max_w {
            lines += 1;
            cur_w = cw;
            if lines >= cap {
                return cap;
            }
        } else {
            cur_w += cw;
        }
    }
    lines.clamp(1, cap)
}

/// 判断该卡片在悬浮微胶囊中是否应展示「眼睛预览」按钮（图片、多文件、或长文本/被截断文本）。
pub fn should_show_preview_button(item: &ClipItem, body_width: f32, cfg: &AppConfig) -> bool {
    match item.clip_type {
        ClipType::Image => true,
        ClipType::Files => parse_files_json(&item.value).len() > 3,
        ClipType::Text | ClipType::Html | ClipType::Rtf => {
            if item.is_truncated {
                return true;
            }
            let preview = card_preview_text(item);
            if preview.chars().count() > 90 {
                return true;
            }
            let fs = 13.5 * cfg.font_scale.clamp(0.85, 1.35);
            let max_lines = (cfg.max_preview_lines as usize).clamp(2, 5);
            estimate_text_lines(&preview, body_width, fs, max_lines + 1) > max_lines
        }
    }
}

/// 真·自适应气泡高度：极短 1 行约 63 DIP、2 行约 84 DIP、3 行约 105 DIP；小图紧凑、大图限高；带备注固定多 20 DIP（悬停 0px 跳动）。
pub fn card_height(item: &ClipItem, body_width: f32, cfg: &AppConfig, dpi_scale: f32) -> f32 {
    let fs_scale = if cfg.font_scale.is_finite() {
        cfg.font_scale.clamp(0.85, 1.35)
    } else {
        1.0
    };
    let note_h = if !item.note.trim().is_empty() {
        NOTE_ROW_H
    } else {
        0.0
    };

    match item.clip_type {
        ClipType::Image => {
            let fluent_extra = if cfg.ui_style == UiStyle::Fluent {
                12.0
            } else {
                0.0
            };
            let img_h = if item.width > 0 && item.height > 0 {
                let ratio = (item.height as f32) / (item.width as f32);
                if ratio > 2.2 {
                    (cfg.card_thumb_height as f32).clamp(110.0, 180.0)
                } else {
                    let s = dpi_scale.max(1.0);
                    let iw = ((item.width as f32) / s).max(1.0);
                    let ih = ((item.height as f32) / s).max(1.0);
                    let max_img_h = (cfg.card_thumb_height as f32).clamp(96.0, 220.0);
                    let avail_w = (body_width - fluent_extra).max(40.0);
                    let scale = (avail_w / iw).min(max_img_h / ih).min(1.0);
                    (ih * scale).clamp(38.0, max_img_h)
                }
            } else {
                110.0
            };
            CARD_PAD_TOP + CARD_HEADER_H + 5.0 + note_h + img_h + fluent_extra + CARD_PAD_BOTTOM
        }
        ClipType::Files => {
            let count = parse_files_json(&item.value).len().clamp(1, 3);
            let row_h = (21.0 * fs_scale.max(1.0)).ceil();
            CARD_PAD_TOP
                + CARD_HEADER_H
                + 5.0
                + note_h
                + (count as f32) * row_h
                + CARD_PAD_BOTTOM
        }
        ClipType::Text | ClipType::Html | ClipType::Rtf => {
            let font_size = 13.5 * fs_scale;
            let line_h = (font_size * 1.54).ceil();
            let lines = if item.subtype == "color" {
                1
            } else {
                let max_lines = (cfg.max_preview_lines as usize).clamp(2, 5);
                let preview = card_preview_text(item);
                estimate_text_lines(&preview, body_width, font_size, max_lines)
            };
            CARD_PAD_TOP
                + CARD_HEADER_H
                + 5.0
                + note_h
                + (lines as f32) * line_h
                + CARD_PAD_BOTTOM
        }
    }
}

/// 计算动态高度虚拟滚动列表的可见卡片与透明细滚动条滑块（严格基于 `prefix_y[i] + heights[i]` 精确二分）。
pub fn compute_virtual_list(
    items: &[ClipItem],
    list_rect: RectF,
    scrollbar_track: RectF,
    scroll_y: f32,
    cfg: &AppConfig,
    dpi_scale: f32,
) -> VirtualListLayout {
    let n = items.len();
    let body_width = (list_rect.width() - CARD_PAD_X * 2.0).max(60.0);
    let mut prefix_y = Vec::with_capacity(n);
    let mut heights = Vec::with_capacity(n);
    let mut cursor = 0.0_f32;
    for (i, item) in items.iter().enumerate() {
        prefix_y.push(cursor);
        let ch = card_height(item, body_width, cfg, dpi_scale);
        heights.push(ch);
        cursor += ch;
        if i + 1 < n {
            cursor += CARD_GAP;
        }
    }

    let total_height = cursor;
    let viewport_h = list_rect.height().max(1.0);
    let max_scroll = (total_height - viewport_h).max(0.0);
    let clamped_scroll = scroll_y.clamp(0.0, max_scroll);

    // 严格按单调递增底边 `prefix_y[i] + heights[i]` 二分定位首个进入视口的卡片（兼容任意小气泡与大气泡）
    let mut lo = 0usize;
    let mut hi = n;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if prefix_y[mid] + heights[mid] < clamped_scroll - 2.0 {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let start = lo;

    let mut visible_cards = Vec::with_capacity(20);
    for idx in start..n {
        let top_in_content = prefix_y[idx];
        let h = heights[idx];
        let bottom_in_content = top_in_content + h;
        if bottom_in_content < clamped_scroll - 2.0 {
            continue;
        }
        if top_in_content > clamped_scroll + viewport_h + 2.0 {
            break;
        }

        let item = &items[idx];
        let card_top = list_rect.top + (top_in_content - clamped_scroll);
        let rect = RectF::new(list_rect.left, card_top, list_rect.right, card_top + h);

        // 顶栏右侧固定留出 26.0 DIP 安全边距，防止非悬停时收藏星标挤断相对时间
        let header_rect = RectF::new(
            rect.left + CARD_PAD_X,
            rect.top + CARD_PAD_TOP,
            (rect.right - CARD_PAD_X - 26.0).max(rect.left + CARD_PAD_X + 40.0),
            rect.top + CARD_PAD_TOP + CARD_HEADER_H,
        );

        let fav_indicator_rect = RectF::from_xywh(rect.right - 10.0 - 15.0, rect.top + 9.0, 15.0, 15.0);

        // 绝对定位悬浮微胶囊操作条：固定 top = rect.top + 5.0, right = rect.right - 7.0, height = 26.0（0px 零跳动）
        let show_preview = should_show_preview_button(item, body_width, cfg);
        let bar_h = 26.0_f32;
        let bar_pad = 2.0_f32;
        let act_size = 22.0_f32;
        let act_gap = 2.0_f32;
        let btn_count = if show_preview { 4.0 } else { 3.0 };
        let bar_w = bar_pad * 2.0 + act_size * btn_count + act_gap * (btn_count - 1.0);
        let bar_right = rect.right - 7.0;
        let bar_top = rect.top + 5.0;
        let action_bar_rect = RectF::from_xywh(bar_right - bar_w, bar_top, bar_w, bar_h);

        let btn_y = action_bar_rect.top + bar_pad;
        let btn_copy = RectF::from_xywh(action_bar_rect.left + bar_pad, btn_y, act_size, act_size);
        let (btn_preview, next_x) = if show_preview {
            let pr = RectF::from_xywh(btn_copy.right + act_gap, btn_y, act_size, act_size);
            (Some(pr), pr.right + act_gap)
        } else {
            (None, btn_copy.right + act_gap)
        };
        let btn_favorite = RectF::from_xywh(next_x, btn_y, act_size, act_size);
        let btn_delete = RectF::from_xywh(btn_favorite.right + act_gap, btn_y, act_size, act_size);

        let (note_rect, body_top) = if !item.note.trim().is_empty() {
            let nr = RectF::new(
                rect.left + CARD_PAD_X,
                header_rect.bottom + 4.0,
                rect.right - CARD_PAD_X,
                header_rect.bottom + 4.0 + 18.0,
            );
            (Some(nr), header_rect.bottom + 5.0 + NOTE_ROW_H)
        } else {
            (None, header_rect.bottom + 5.0)
        };

        let body_rect = RectF::new(
            rect.left + CARD_PAD_X,
            body_top,
            rect.right - CARD_PAD_X,
            (rect.bottom - CARD_PAD_BOTTOM).max(body_top + 10.0),
        );

        visible_cards.push(CardGeometry {
            index: idx,
            rect,
            header_rect,
            note_rect,
            body_rect,
            fav_indicator_rect,
            action_bar_rect,
            btn_copy,
            btn_preview,
            btn_favorite,
            btn_delete,
        });
    }

    let scrollbar_thumb = if max_scroll > 0.5 && total_height > viewport_h {
        let track_h = scrollbar_track.height().max(24.0);
        let thumb_h = ((viewport_h / total_height) * track_h).clamp(28.0, track_h);
        let travel = (track_h - thumb_h).max(0.0);
        let ratio = clamped_scroll / max_scroll;
        let thumb_y = scrollbar_track.top + travel * ratio;
        Some(RectF::new(
            scrollbar_track.left,
            thumb_y,
            scrollbar_track.right,
            thumb_y + thumb_h,
        ))
    } else {
        None
    };

    VirtualListLayout {
        prefix_y,
        heights,
        total_height,
        max_scroll,
        clamped_scroll,
        visible_cards,
        scrollbar_thumb,
    }
}

/// 键盘上下移动时将选中卡片平滑滚动入视口。
pub fn ensure_index_visible(
    prefix_y: &[f32],
    heights: &[f32],
    index: usize,
    scroll_y: f32,
    viewport_h: f32,
) -> f32 {
    let Some(&top) = prefix_y.get(index) else {
        return scroll_y;
    };
    let h = heights.get(index).copied().unwrap_or(84.0);
    let bottom = top + h;
    if top < scroll_y {
        top
    } else if bottom > scroll_y + viewport_h {
        (bottom - viewport_h).max(0.0)
    } else {
        scroll_y
    }
}

/// 按原宽高比与显示器物理 DPI 精确等比映射图片至区域内（水平垂直居中，1:1 物理像素绝不反向放大发糊）。
pub fn fit_image_rect(bounds: RectF, img_px_w: u32, img_px_h: u32, dpi_scale: f32) -> RectF {
    let bw = bounds.width().max(1.0);
    let bh = bounds.height().max(1.0);
    if img_px_w == 0 || img_px_h == 0 {
        return bounds;
    }
    let s = dpi_scale.max(1.0);
    let iw_dip = (img_px_w as f32) / s;
    let ih_dip = (img_px_h as f32) / s;
    let scale = (bw / iw_dip).min(bh / ih_dip).min(1.0);
    let draw_w = (iw_dip * scale).max(1.0);
    let draw_h = (ih_dip * scale).max(1.0);
    let x = bounds.left + (bw - draw_w) * 0.5;
    let y = bounds.top + (bh - draw_h) * 0.5;
    snap_rect_px(RectF::from_xywh(x, y, draw_w, draw_h), s)
}

/// 按原宽高比与显示器物理 DPI 精确等比映射图片至区域内（左对齐、垂直居中，供方案 A 清爽贴边排版使用）。
pub fn fit_image_rect_left(bounds: RectF, img_px_w: u32, img_px_h: u32, dpi_scale: f32) -> RectF {
    let bw = bounds.width().max(1.0);
    let bh = bounds.height().max(1.0);
    if img_px_w == 0 || img_px_h == 0 {
        return bounds;
    }
    let s = dpi_scale.max(1.0);
    let iw_dip = (img_px_w as f32) / s;
    let ih_dip = (img_px_h as f32) / s;
    let scale = (bw / iw_dip).min(bh / ih_dip).min(1.0);
    let draw_w = (iw_dip * scale).max(1.0);
    let draw_h = (ih_dip * scale).max(1.0);
    let x = bounds.left;
    let y = bounds.top + (bh - draw_h) * 0.5;
    snap_rect_px(RectF::from_xywh(x, y, draw_w, draw_h), s)
}

/// 主界面命中测试（非弹窗状态下）。
pub fn hit_test_main(
    metrics: &LayoutMetrics,
    vlist: &VirtualListLayout,
    has_query: bool,
    x: f32,
    y: f32,
) -> HitZone {
    if has_query && metrics.search_clear_rect.expand(2.5, 2.5).contains(x, y) {
        return HitZone::SearchClear;
    }
    if metrics.search_rect.contains(x, y) {
        return HitZone::SearchBox;
    }

    for (tab, rect) in metrics.tab_rects {
        if rect.contains(x, y) {
            return HitZone::Tab(tab);
        }
    }
    if metrics.pin_btn_rect.contains(x, y) {
        return HitZone::PinButton;
    }
    if metrics.settings_btn_rect.contains(x, y) {
        return HitZone::SettingsButton;
    }

    if let Some(thumb) = vlist.scrollbar_thumb {
        let thumb_hit = RectF::new(thumb.left - 3.0, thumb.top, thumb.right + 1.5, thumb.bottom);
        if thumb_hit.contains(x, y) {
            return HitZone::ScrollbarThumb;
        }
        let track_hit = RectF::new(
            metrics.scrollbar_track_rect.left - 3.0,
            metrics.scrollbar_track_rect.top,
            metrics.scrollbar_track_rect.right + 1.5,
            metrics.scrollbar_track_rect.bottom,
        );
        if track_hit.contains(x, y) {
            return HitZone::ScrollbarTrack;
        }
    }

    if metrics.list_rect.contains(x, y) {
        for card in &vlist.visible_cards {
            if card.rect.contains(x, y) {
                if card.btn_delete.expand(1.0, 2.0).contains(x, y) {
                    return HitZone::CardDelete(card.index);
                }
                if card.btn_favorite.expand(1.0, 2.0).contains(x, y) {
                    return HitZone::CardFavorite(card.index);
                }
                if let Some(preview_r) = card.btn_preview {
                    if preview_r.expand(1.0, 2.0).contains(x, y) {
                        return HitZone::CardPreview(card.index);
                    }
                }
                if card.btn_copy.expand(1.0, 2.0).contains(x, y) {
                    return HitZone::CardCopy(card.index);
                }
                return HitZone::Card(card.index);
            }
        }
    }

    HitZone::None
}

/// 右键上下文菜单几何（带删除前分割线）。
#[derive(Debug, Clone)]
pub struct ContextMenuLayout {
    pub menu_rect: RectF,
    pub item_rects: Vec<(ContextMenuAction, RectF)>,
    pub separator_y: Option<f32>,
}

pub fn compute_context_menu_layout(
    anchor_x: f32,
    anchor_y: f32,
    entries: &[(ContextMenuAction, &'static str, bool)],
    client_w: f32,
    client_h: f32,
) -> ContextMenuLayout {
    let menu_w = 196.0_f32;
    let item_h = 30.0_f32;
    let pad = 5.0_f32;
    let sep_gap = 7.0_f32;
    let danger_idx = entries.iter().position(|&(_, _, is_danger)| is_danger);
    let has_sep = danger_idx.is_some_and(|idx| idx > 0);
    let menu_h = pad * 2.0 + (entries.len() as f32) * item_h + if has_sep { sep_gap } else { 0.0 };

    let x = if anchor_x + menu_w + 8.0 > client_w {
        (client_w - menu_w - 8.0).max(8.0)
    } else {
        anchor_x.max(8.0)
    };
    let y = if anchor_y + menu_h + 8.0 > client_h {
        (client_h - menu_h - 8.0).max(8.0)
    } else {
        anchor_y.max(8.0)
    };

    let menu_rect = RectF::from_xywh(x, y, menu_w, menu_h);
    let mut item_rects = Vec::with_capacity(entries.len());
    let mut cur_y = y + pad;
    let mut separator_y = None;
    for (i, &(action, _, _)) in entries.iter().enumerate() {
        if has_sep && Some(i) == danger_idx {
            separator_y = Some(cur_y + sep_gap * 0.5);
            cur_y += sep_gap;
        }
        let r = RectF::from_xywh(x + 5.0, cur_y, menu_w - 10.0, item_h);
        item_rects.push((action, r));
        cur_y += item_h;
    }
    ContextMenuLayout {
        menu_rect,
        item_rects,
        separator_y,
    }
}

/// 居中确认弹窗 / 备注编辑弹窗几何（适配 `384×650` 默认窗与 `360×460` 最小窗）。
#[derive(Debug, Clone, Copy)]
pub struct ModalDialogLayout {
    pub card_rect: RectF,
    pub input_rect: RectF,
    pub note_edit_rect: RectF,
    pub cancel_rect: RectF,
    pub confirm_rect: RectF,
}

pub fn compute_modal_layout(
    client_w: f32,
    client_h: f32,
    with_input: bool,
    font_scale: f32,
) -> ModalDialogLayout {
    let fs = if font_scale.is_finite() {
        font_scale.clamp(0.85, 1.35)
    } else {
        1.0
    };
    let extra_h = ((fs - 1.0).max(0.0) * 18.0).round();
    let card_w = (client_w - 40.0).clamp(280.0, 344.0);
    let card_h = if with_input { 164.0 + extra_h } else { 148.0 };
    let left = (client_w - card_w) * 0.5;
    let top = (client_h - card_h) * 0.44;
    let card_rect = RectF::from_xywh(left, top, card_w, card_h);
    let input_h = 34.0 + extra_h;
    let input_rect = RectF::new(
        card_rect.left + 18.0,
        card_rect.top + 52.0,
        card_rect.right - 18.0,
        card_rect.top + 52.0 + input_h,
    );
    let edit_h = (19.0 * fs.max(1.0)).ceil().min(input_h - 6.0);
    let edit_top = input_rect.top + ((input_h - edit_h) * 0.5).round();
    let note_edit_rect = RectF::new(
        input_rect.left + 10.0,
        edit_top,
        input_rect.right - 10.0,
        edit_top + edit_h,
    );
    let btn_h = 30.0;
    let confirm_w = 80.0;
    let cancel_w = 68.0;
    let btn_y = card_rect.bottom - 16.0 - btn_h;
    let confirm_rect = RectF::from_xywh(card_rect.right - 18.0 - confirm_w, btn_y, confirm_w, btn_h);
    let cancel_rect = RectF::from_xywh(confirm_rect.left - 8.0 - cancel_w, btn_y, cancel_w, btn_h);

    ModalDialogLayout {
        card_rect,
        input_rect,
        note_edit_rect,
        cancel_rect,
        confirm_rect,
    }
}

/// 格式化带千分位分隔的整数（如 `14,152`）。
pub fn format_count_commas(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    let len = s.len();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_text(id: &str, text: &str, note: &str) -> ClipItem {
        ClipItem {
            id: id.to_string(),
            clip_type: ClipType::Text,
            group: ClipType::Text.default_group(),
            value: text.to_string(),
            search: text.to_string(),
            count: text.chars().count() as i64,
            width: 0,
            height: 0,
            favorite: false,
            create_time: "2026-12-20 12:00:00".to_string(),
            note: note.to_string(),
            subtype: String::new(),
            is_truncated: false,
        }
    }

    fn sample_image(id: &str, w: i32, h: i32) -> ClipItem {
        ClipItem {
            id: id.to_string(),
            clip_type: ClipType::Image,
            group: ClipType::Image.default_group(),
            value: format!("{id}.png"),
            search: String::new(),
            count: 10240,
            width: w,
            height: h,
            favorite: false,
            create_time: "2026-12-20 12:00:00".to_string(),
            note: String::new(),
            subtype: String::new(),
            is_truncated: false,
        }
    }

    #[test]
    fn adaptive_bubble_heights_scale_with_content_and_zero_jump() {
        let mut cfg = AppConfig::default();
        let body_w = 340.0;

        let short_1 = sample_text("1", "ojc", "");
        let med_2 = sample_text(
            "2",
            "创建一个 HTML，内容是 SVG 绘制一个流畅的 2D 交互界面，支持浅色与深色切换。",
            "",
        );
        let long_3 = sample_text(
            "3",
            "查清了整体排查结论：第一，之前 CPU 与内存瞬间飙升的主犯是并行编译触发大量测试生成调试符号；第二，原版剪贴板常驻占用 1.5 GB 内存；第三，纯 Rust 原生 Direct2D 重写后待机压到 1 MB 以内。",
            "",
        );
        let noted_1 = sample_text("4", "ojc", "固定备注行");

        let h1 = card_height(&short_1, body_w, &cfg, 1.0);
        let h2 = card_height(&med_2, body_w, &cfg, 1.0);
        let h3 = card_height(&long_3, body_w, &cfg, 1.0);
        let hn = card_height(&noted_1, body_w, &cfg, 1.0);

        assert!(h1 >= 60.0 && h1 <= 66.0, "1-line bubble h1={h1}");
        assert!(h1 < h2 && h2 < h3, "h1={h1}, h2={h2}, h3={h3}");
        assert!((hn - (h1 + NOTE_ROW_H)).abs() < 0.01);

        // 提高 max_preview_lines 到 4 行时，超长文本气泡增高 1 行
        cfg.max_preview_lines = 4;
        let h4 = card_height(&long_3, body_w, &cfg, 1.0);
        assert!(h4 > h3, "4-line h4={h4} should exceed 3-line h3={h3}");

        // 小图 243x40 紧凑小气泡 (~82 DIP) < 1920x1080 大图
        let small_img = sample_image("s", 243, 40);
        let big_img = sample_image("b", 1920, 1080);
        let hs = card_height(&small_img, body_w, &cfg, 1.0);
        let hb = card_height(&big_img, body_w, &cfg, 1.0);
        assert!(hs >= 78.0 && hs <= 86.0, "small img bubble hs={hs}");
        assert!(hs < hb, "small img hs={hs} should be smaller than big img hb={hb}");

        // Fluent 模式图片气泡额外加 12 DIP 画廊留白
        cfg.ui_style = UiStyle::Fluent;
        let hs_fluent = card_height(&small_img, body_w, &cfg, 1.0);
        assert!((hs_fluent - (hs + 12.0)).abs() < 0.01);
    }

    #[test]
    fn layout_384x650_two_buttons_and_floating_capsule_zero_shift() {
        let cfg = AppConfig::default();
        let m_eco = LayoutMetrics::compute(384.0, 650.0, 1.0, UiStyle::EcoPaste);
        assert!((STATUS_H - 0.0).abs() < 0.01);
        assert!((m_eco.search_rect.height() - 32.0).abs() < 0.01);
        assert!((m_eco.search_radius - 7.0).abs() < 0.01);
        assert!((m_eco.tab_row_y - 66.0).abs() < 0.01);
        assert!((m_eco.list_rect.top - 102.0).abs() < 0.01);
        assert!(!m_eco.is_in_drag_area(192.0, 2.0));
        assert!(m_eco.is_in_drag_area(192.0, 6.0));
        assert!(m_eco.is_in_drag_area(192.0, 22.0));
        assert!(!m_eco.is_in_drag_area(192.0, m_eco.search_rect.center_y()));
        assert!((m_eco.pin_btn_rect.width() - 28.0).abs() < 0.01);
        assert!((m_eco.settings_btn_rect.width() - 28.0).abs() < 0.01);
        assert!(m_eco.segment_track_rect.right < m_eco.pin_btn_rect.left);

        let m_flu = LayoutMetrics::compute(384.0, 650.0, 1.0, UiStyle::Fluent);
        assert!((m_flu.search_rect.height() - 34.0).abs() < 0.01);
        assert!((m_flu.search_radius - 9.0).abs() < 0.01);
        assert!((m_flu.card_radius - 10.0).abs() < 0.01);

        let items = vec![
            sample_text("short", "ojc", ""),
            sample_text(
                "long",
                "这是一段超过一百个字符的完整长文本样例，用于验证四行以上折行估算、眼睛预览按钮自动出现以及前 N 行省略截断行为，同时确认右上角绝对定位悬浮微胶囊包含复制、预览、收藏、删除四个按钮且完全不会撑高顶栏或引起任何高度跳动。",
                "备注测试",
            ),
            sample_image("img", 1920, 1080),
        ];
        let vlist = compute_virtual_list(
            &items,
            m_eco.list_rect,
            m_eco.scrollbar_track_rect,
            0.0,
            &cfg,
            1.0,
        );

        let c_short = &vlist.visible_cards[0];
        let c_long = &vlist.visible_cards[1];
        let c_img = &vlist.visible_cards[2];

        // 绝对定位悬浮胶囊：固定 top = rect.top + 5, right = rect.right - 7, height = 26，不撑高顶栏
        assert!((c_short.action_bar_rect.top - (c_short.rect.top + 5.0)).abs() < 0.01);
        assert!((c_short.action_bar_rect.right - (c_short.rect.right - 7.0)).abs() < 0.01);
        assert!((c_short.action_bar_rect.height() - 26.0).abs() < 0.01);
        assert!((c_short.header_rect.height() - CARD_HEADER_H).abs() < 0.01);
        assert!((c_short.rect.right - CARD_PAD_X - c_short.header_rect.right - 26.0).abs() < 0.01);

        // 短文本 3 按钮（无预览眼），长文本与图片 4 按钮（含预览眼）
        assert!(c_short.btn_preview.is_none());
        assert!(c_long.btn_preview.is_some());
        assert!(c_img.btn_preview.is_some());
        assert!(c_long.note_rect.is_some());

        // 命中测试覆盖 2 枚顶栏按钮与卡片悬浮胶囊 4 按钮
        assert_eq!(
            hit_test_main(
                &m_eco,
                &vlist,
                false,
                m_eco.pin_btn_rect.center_x(),
                m_eco.pin_btn_rect.center_y()
            ),
            HitZone::PinButton
        );
        assert_eq!(
            hit_test_main(
                &m_eco,
                &vlist,
                false,
                m_eco.settings_btn_rect.center_x(),
                m_eco.settings_btn_rect.center_y()
            ),
            HitZone::SettingsButton
        );
        let pr = c_long.btn_preview.unwrap();
        assert_eq!(
            hit_test_main(&m_eco, &vlist, false, pr.center_x(), pr.center_y()),
            HitZone::CardPreview(1)
        );
        assert_eq!(
            hit_test_main(
                &m_eco,
                &vlist,
                false,
                c_short.btn_copy.center_x(),
                c_short.btn_copy.center_y()
            ),
            HitZone::CardCopy(0)
        );
        assert_eq!(
            hit_test_main(
                &m_eco,
                &vlist,
                false,
                c_short.btn_favorite.center_x(),
                c_short.btn_favorite.center_y()
            ),
            HitZone::CardFavorite(0)
        );
        assert_eq!(
            hit_test_main(
                &m_eco,
                &vlist,
                false,
                c_short.btn_delete.center_x(),
                c_short.btn_delete.center_y()
            ),
            HitZone::CardDelete(0)
        );
    }

    #[test]
    fn dynamic_virtual_list_binary_search_handles_mixed_bubbles() {
        let cfg = AppConfig::default();
        let m = LayoutMetrics::compute(384.0, 650.0, 1.0, UiStyle::EcoPaste);
        let items: Vec<ClipItem> = (0..40)
            .map(|i| {
                if i % 5 == 0 {
                    sample_image(&format!("img-{i}"), 1920, 1080)
                } else if i % 2 == 0 {
                    sample_text(&format!("s-{i}"), "ojc", "")
                } else {
                    sample_text(&format!("m-{i}"), "这是一段中等长度的两行到三行文本内容测试气泡高度。", "")
                }
            })
            .collect();

        let v_top = compute_virtual_list(&items, m.list_rect, m.scrollbar_track_rect, 0.0, &cfg, 1.0);
        assert_eq!(v_top.visible_cards.first().unwrap().index, 0);
        assert!(v_top.scrollbar_thumb.is_some());

        let v_mid = compute_virtual_list(
            &items,
            m.list_rect,
            m.scrollbar_track_rect,
            v_top.max_scroll * 0.5,
            &cfg,
            1.0,
        );
        assert!(!v_mid.visible_cards.is_empty());

        let v_end = compute_virtual_list(
            &items,
            m.list_rect,
            m.scrollbar_track_rect,
            999_999.0,
            &cfg,
            1.0,
        );
        assert!((v_end.clamped_scroll - v_end.max_scroll).abs() < 0.01);
        assert_eq!(v_end.visible_cards.last().unwrap().index, 39);
    }

    #[test]
    fn fit_image_centers_and_left_aligns_without_upscaling() {
        let bounds = RectF::from_xywh(22.0, 120.0, 340.0, 156.0);
        let tiny_c = fit_image_rect(bounds, 243, 40, 1.0);
        assert!((tiny_c.width() - 243.0).abs() < 0.01);
        assert!((tiny_c.height() - 40.0).abs() < 0.01);
        assert!((tiny_c.center_x() - bounds.center_x()).abs() < 1.0);

        let tiny_l = fit_image_rect_left(bounds, 243, 40, 1.0);
        assert!((tiny_l.left - bounds.left).abs() < 1.0);
        assert!((tiny_l.width() - 243.0).abs() < 0.01);
        assert!((tiny_l.height() - 40.0).abs() < 0.01);

        let hidpi = fit_image_rect(bounds, 96, 72, 1.5);
        assert!((hidpi.width() - 64.0).abs() < 0.01);
        assert!((hidpi.height() - 48.0).abs() < 0.01);
    }
}
