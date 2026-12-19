//! EcoPaste v0.5.0 悬浮窗 1:1 像素级几何布局、虚拟滚动数学计算与命中测试（全部采用 DIP 逻辑像素，无 COM 依赖）。

use windows::Win32::Graphics::Direct2D::{
    Common::{D2D_POINT_2F, D2D_RECT_F},
    D2D1_ROUNDED_RECT,
};

use crate::model::{CategoryTab, ClipItem, ClipType};

use super::{
    lightbox::LightboxAction,
    settings_ui::SettingsAction,
    ContextMenuAction,
};

pub const OUTER_PAD_X: f32 = 12.0;
pub const SEARCH_Y: f32 = 12.0;
pub const SEARCH_H: f32 = 26.0;
pub const SEARCH_RADIUS: f32 = 4.0;
pub const TAB_ROW_Y: f32 = 50.0;
pub const TAB_ROW_H: f32 = 22.0;
pub const LIST_TOP: f32 = 84.0;
pub const STATUS_H: f32 = 0.0;
pub const SCROLLBAR_W: f32 = 5.5;
pub const SCROLLBAR_RIGHT_OFFSET: f32 = 3.0;
pub const CARD_RADIUS: f32 = 6.0;
pub const CARD_GAP: f32 = 12.0;
pub const CARD_PAD: f32 = 6.0;
pub const CARD_HEADER_H: f32 = 18.0;
pub const RESIZE_BORDER_DIP: f32 = 6.0;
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

/// 交互区命中枚举（驱动 Hover 高亮、光标形状与点击分发）。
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
    SettingsControl(SettingsAction),
    SettingsScrollbarTrack,
    SettingsScrollbarThumb,
    SettingsBackdrop,
}

/// 顶层窗口主框架几何（1:1 复刻原版 EcoPaste v0.5.0 `Float` 布局）。
#[derive(Debug, Clone)]
pub struct LayoutMetrics {
    pub width: f32,
    pub height: f32,
    pub tab_row_y: f32,
    pub search_rect: RectF,
    pub search_icon_rect: RectF,
    pub search_edit_rect: RectF,
    pub search_clear_rect: RectF,
    pub tab_rects: [(CategoryTab, RectF); 5],
    pub pin_btn_rect: RectF,
    pub settings_btn_rect: RectF,
    pub list_rect: RectF,
    pub card_area_right: f32,
    pub scrollbar_track_rect: RectF,
}

impl LayoutMetrics {
    pub fn compute(width: f32, height: f32, font_scale: f32) -> Self {
        let w = width.max(320.0);
        let h = height.max(360.0);
        let fs = if font_scale.is_finite() {
            font_scale.clamp(0.85, 1.35)
        } else {
            1.0
        };

        // 顶部 Ant Design `Input size="small"` 搜索框（26 DIP 起，随 font_scale 微增）
        let search_h = SEARCH_H + ((fs - 1.0).max(0.0) * 20.0).round();
        let search_rect = RectF::from_xywh(OUTER_PAD_X, SEARCH_Y, w - OUTER_PAD_X * 2.0, search_h);
        let search_icon_rect = RectF::from_xywh(
            search_rect.left + 8.0,
            search_rect.center_y() - 6.5,
            13.0,
            13.0,
        );
        let search_clear_rect = RectF::from_xywh(
            search_rect.right - 22.0,
            search_rect.center_y() - 10.0,
            20.0,
            20.0,
        );
        let edit_h = (19.0 * fs.max(1.0)).ceil().min(search_h - 4.0);
        let edit_top = search_rect.top + (search_h - edit_h) * 0.5;
        let search_edit_rect = RectF::new(
            search_rect.left + 26.0,
            edit_top,
            search_rect.right - 24.0,
            edit_top + edit_h,
        );

        // 分类标签行（与搜索框间隔 12 DIP，高度 22 DIP）
        let tab_row_y = search_rect.bottom + 12.0;
        let tab_h = TAB_ROW_H;
        let tab_w = 38.0_f32;
        let tab_gap = 6.0_f32;
        let mut tab_rects = [(CategoryTab::All, RectF::default()); 5];
        let mut x = OUTER_PAD_X;
        for (i, tab) in CategoryTab::ALL_TABS.iter().copied().enumerate() {
            tab_rects[i] = (tab, RectF::from_xywh(x, tab_row_y, tab_w, tab_h));
            x += tab_w + tab_gap;
        }

        // 右侧严格只留 2 个极简 18px 图标（Pin 图钉 + Settings 齿轮，gap = 6.0）
        let icon_size = 18.0_f32;
        let icon_gap = 6.0_f32;
        let icon_y = tab_row_y + (tab_h - icon_size) * 0.5;
        let right_edge = w - OUTER_PAD_X;
        let settings_btn_rect =
            RectF::from_xywh(right_edge - icon_size, icon_y, icon_size, icon_size);
        let pin_btn_rect = RectF::from_xywh(
            settings_btn_rect.left - icon_gap - icon_size,
            icon_y,
            icon_size,
            icon_size,
        );

        // 列表通透铺到底部留白 12 DIP（彻底移除底部状态栏，STATUS_H = 0）
        let list_top = tab_row_y + TAB_ROW_H + 12.0;
        let list_bottom = (h - OUTER_PAD_X - STATUS_H).max(list_top + 40.0);
        // 对齐原版 MacScrollbar：width = 5.5, right_offset = 3.0 -> [w - 8.5, w - 3.0]
        let scrollbar_track_rect = RectF::new(
            w - SCROLLBAR_RIGHT_OFFSET - SCROLLBAR_W,
            list_top,
            w - SCROLLBAR_RIGHT_OFFSET,
            list_bottom,
        );
        // 卡片左右对称 mx-12
        let card_area_right = w - OUTER_PAD_X;
        let list_rect = RectF::new(OUTER_PAD_X, list_top, card_area_right, list_bottom);

        Self {
            width: w,
            height: h,
            tab_row_y,
            search_rect,
            search_icon_rect,
            search_edit_rect,
            search_clear_rect,
            tab_rects,
            pin_btn_rect,
            settings_btn_rect,
            list_rect,
            card_area_right,
            scrollbar_track_rect,
        }
    }

    /// 判断坐标是否落在可拖拽移动窗口的顶部空白区域（避开搜索框、页签与按钮）。
    pub fn is_in_drag_area(&self, x: f32, y: f32) -> bool {
        if y < RESIZE_BORDER_DIP || x < RESIZE_BORDER_DIP || x > self.width - RESIZE_BORDER_DIP {
            return false;
        }
        // 搜索栏上方 12px 留白条
        if y < SEARCH_Y {
            return true;
        }
        // 搜索栏和页签行之间的 12px 空白缝隙
        if y > self.search_rect.bottom && y < self.tab_row_y {
            return true;
        }
        // 页签行右侧空白区域（最后一个页签与图钉图标之间）及页签行与列表间的 12px 缝隙
        if y >= self.tab_row_y && y <= self.list_rect.top {
            if y > self.tab_row_y + TAB_ROW_H {
                return true;
            }
            let last_tab_right = self.tab_rects[4].1.right;
            if x > last_tab_right + 4.0 && x < self.pin_btn_rect.left - 4.0 {
                return true;
            }
        }
        false
    }
}

/// 单张卡片在视口坐标系（DIP）中的布局几何（1:1 对齐 EcoPaste `Item` + `Header`）。
#[derive(Debug, Clone)]
pub struct CardGeometry {
    pub index: usize,
    pub rect: RectF,
    pub header_rect: RectF,
    pub body_rect: RectF,
    pub btn_copy: RectF,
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

/// 计算单条记录卡片高度（文本/HTML/富文本/文件统一 120 DIP；图片按 `card_thumb_height.clamp(120, 240)`，与原版 `estimateSize: () => 120` 一致）。
pub fn card_height(item: &ClipItem, thumb_height: i32, font_scale: f32) -> f32 {
    let fs = if font_scale.is_finite() {
        font_scale.clamp(0.85, 1.35)
    } else {
        1.0
    };
    match item.clip_type {
        ClipType::Image => thumb_height.clamp(120, 240) as f32,
        ClipType::Text | ClipType::Html | ClipType::Rtf | ClipType::Files => {
            120.0 + ((fs - 1.0).max(0.0) * 48.0).round()
        }
    }
}

/// 计算虚拟滚动列表的可见卡片与透明细滚动条滑块。
pub fn compute_virtual_list(
    items: &[ClipItem],
    list_rect: RectF,
    scrollbar_track: RectF,
    scroll_y: f32,
    thumb_height: i32,
    font_scale: f32,
) -> VirtualListLayout {
    let n = items.len();
    let mut prefix_y = Vec::with_capacity(n);
    let mut heights = Vec::with_capacity(n);
    let mut cursor = 0.0_f32;
    for (i, item) in items.iter().enumerate() {
        prefix_y.push(cursor);
        let ch = card_height(item, thumb_height, font_scale);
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

    // 二分定位首个底边进入视口的卡片（最大单卡高度 <= 240 DIP）
    let first_idx = prefix_y.partition_point(|&top| top + 260.0 < clamped_scroll);
    let start = first_idx.saturating_sub(1);

    let mut visible_cards = Vec::with_capacity(16);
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

        let card_top = list_rect.top + (top_in_content - clamped_scroll);
        let rect = RectF::new(list_rect.left, card_top, list_rect.right, card_top + h);
        // p-6 内边距 + 18px 顶栏 + 4px 间距接正文
        let header_rect = RectF::new(
            rect.left + CARD_PAD,
            rect.top + CARD_PAD,
            rect.right - CARD_PAD,
            rect.top + CARD_PAD + CARD_HEADER_H,
        );

        // 右侧严格 3 个 14px 极简图标（复制 / 收藏 / 删除，gap = 6.0）
        let act_size = 14.0_f32;
        let act_gap = 6.0_f32;
        let act_y = header_rect.top + (CARD_HEADER_H - act_size) * 0.5;
        let btn_delete = RectF::from_xywh(header_rect.right - act_size, act_y, act_size, act_size);
        let btn_favorite =
            RectF::from_xywh(btn_delete.left - act_gap - act_size, act_y, act_size, act_size);
        let btn_copy =
            RectF::from_xywh(btn_favorite.left - act_gap - act_size, act_y, act_size, act_size);

        let body_rect = RectF::new(
            rect.left + CARD_PAD,
            header_rect.bottom + 4.0,
            rect.right - CARD_PAD,
            (rect.bottom - CARD_PAD).max(header_rect.bottom + 8.0),
        );

        visible_cards.push(CardGeometry {
            index: idx,
            rect,
            header_rect,
            body_rect,
            btn_copy,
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
    let h = heights.get(index).copied().unwrap_or(120.0);
    let bottom = top + h;
    if top < scroll_y {
        top
    } else if bottom > scroll_y + viewport_h {
        (bottom - viewport_h).max(0.0)
    } else {
        scroll_y
    }
}

/// 按原宽高比与显示器物理 DPI 精确等比映射图片至卡片区域内（居中，不反向放大发糊）。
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

/// 左对齐垂直居中映射图片至卡片正文区（1:1 复刻原版 EcoPaste `<img className="max-h-full" />`，高 DPI 物理像素不放大发糊）。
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
    if has_query && metrics.search_clear_rect.contains(x, y) {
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
    if metrics.pin_btn_rect.expand(2.0, 2.0).contains(x, y) {
        return HitZone::PinButton;
    }
    if metrics.settings_btn_rect.expand(2.0, 2.0).contains(x, y) {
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
                if card.btn_delete.expand(2.5, 2.0).contains(x, y) {
                    return HitZone::CardDelete(card.index);
                }
                if card.btn_favorite.expand(2.5, 2.0).contains(x, y) {
                    return HitZone::CardFavorite(card.index);
                }
                if card.btn_copy.expand(2.5, 2.0).contains(x, y) {
                    return HitZone::CardCopy(card.index);
                }
                return HitZone::Card(card.index);
            }
        }
    }

    HitZone::None
}

/// 右键上下文菜单几何。
#[derive(Debug, Clone)]
pub struct ContextMenuLayout {
    pub menu_rect: RectF,
    pub item_rects: Vec<(ContextMenuAction, RectF)>,
}

pub fn compute_context_menu_layout(
    anchor_x: f32,
    anchor_y: f32,
    entries: &[(ContextMenuAction, &'static str, bool)],
    client_w: f32,
    client_h: f32,
) -> ContextMenuLayout {
    let menu_w = 192.0_f32;
    let item_h = 28.0_f32;
    let pad = 4.0_f32;
    let menu_h = pad * 2.0 + (entries.len() as f32) * item_h;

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
    for (i, &(action, _, _)) in entries.iter().enumerate() {
        let r = RectF::from_xywh(
            x + 4.0,
            y + pad + (i as f32) * item_h,
            menu_w - 8.0,
            item_h,
        );
        item_rects.push((action, r));
    }
    ContextMenuLayout {
        menu_rect,
        item_rects,
    }
}

/// 居中确认弹窗 / 备注编辑弹窗几何（适配 372×636 紧凑窗宽与 Ant Design 5 比例）。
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
    let card_w = (client_w - 40.0).clamp(260.0, 340.0);
    let card_h = if with_input { 156.0 + extra_h } else { 142.0 };
    let left = (client_w - card_w) * 0.5;
    let top = (client_h - card_h) * 0.45;
    let card_rect = RectF::from_xywh(left, top, card_w, card_h);
    let input_h = 32.0 + extra_h;
    let input_rect = RectF::new(
        card_rect.left + 16.0,
        card_rect.top + 50.0,
        card_rect.right - 16.0,
        card_rect.top + 50.0 + input_h,
    );
    let edit_h = (19.0 * fs.max(1.0)).ceil().min(input_h - 4.0);
    let edit_top = input_rect.top + (input_h - edit_h) * 0.5;
    let note_edit_rect = RectF::new(
        input_rect.left + 8.0,
        edit_top,
        input_rect.right - 8.0,
        edit_top + edit_h,
    );
    let btn_h = 28.0;
    let btn_w = 78.0;
    let btn_y = card_rect.bottom - 14.0 - btn_h;
    let confirm_rect = RectF::from_xywh(card_rect.right - 16.0 - btn_w, btn_y, btn_w, btn_h);
    let cancel_rect = RectF::from_xywh(confirm_rect.left - 8.0 - 66.0, btn_y, 66.0, btn_h);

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

    fn sample_item(id: &str, clip_type: ClipType, note: &str) -> ClipItem {
        ClipItem {
            id: id.to_string(),
            clip_type,
            group: clip_type.default_group(),
            value: "hello".to_string(),
            search: String::new(),
            count: 5,
            width: 800,
            height: 600,
            favorite: false,
            create_time: "2026-12-19 12:00:00".to_string(),
            note: note.to_string(),
            subtype: String::new(),
            is_truncated: false,
        }
    }

    #[test]
    fn virtual_list_scroll_and_scrollbar_math() {
        let items: Vec<ClipItem> = (0..20)
            .map(|i| {
                if i % 3 == 0 {
                    let mut img = sample_item(&format!("img-{i}"), ClipType::Image, "");
                    img.search = "OCR text".to_string();
                    img
                } else {
                    sample_item(&format!("txt-{i}"), ClipType::Text, "带备注不拉高卡片")
                }
            })
            .collect();
        let metrics = LayoutMetrics::compute(372.0, 636.0, 1.0);
        // 校验原版 EcoPaste 1:1 几何：搜索框 26px、标签行 y=50 h=22、列表 y=84..624、无底部状态栏
        assert!((STATUS_H - 0.0).abs() < 0.01);
        assert!((metrics.search_rect.height() - 26.0).abs() < 0.01);
        assert!((metrics.tab_row_y - 50.0).abs() < 0.01);
        assert!((metrics.list_rect.top - 84.0).abs() < 0.01);
        assert!((metrics.list_rect.bottom - 624.0).abs() < 0.01);
        // 校验滚动条 [w - 8.5, w - 3.0] 与对称卡片区 card_area_right = w - 12.0
        assert!((metrics.scrollbar_track_rect.left - 363.5).abs() < 0.01);
        assert!((metrics.scrollbar_track_rect.right - 369.0).abs() < 0.01);
        assert!((metrics.card_area_right - 360.0).abs() < 0.01);
        assert!(metrics.scrollbar_track_rect.right <= metrics.width - LIST_RIGHT_RESIZE_BORDER_DIP);

        let v0 = compute_virtual_list(
            &items,
            metrics.list_rect,
            metrics.scrollbar_track_rect,
            0.0,
            120,
            1.0,
        );
        assert!(v0.total_height > metrics.list_rect.height());
        assert!(v0.scrollbar_thumb.is_some());
        assert_eq!(v0.visible_cards[0].index, 0);
        // 默认 120 档图片卡与文本卡（含 OCR/备注）均为 120 DIP
        assert!((v0.heights[0] - 120.0).abs() < 0.01);
        assert!((v0.heights[1] - 120.0).abs() < 0.01);

        // 150 档图片卡精确为 150 DIP
        let v150 = compute_virtual_list(
            &items,
            metrics.list_rect,
            metrics.scrollbar_track_rect,
            0.0,
            150,
            1.0,
        );
        assert!((v150.heights[0] - 150.0).abs() < 0.01);
        assert!((v150.heights[1] - 120.0).abs() < 0.01);

        let v_end = compute_virtual_list(
            &items,
            metrics.list_rect,
            metrics.scrollbar_track_rect,
            99999.0,
            120,
            1.0,
        );
        assert!((v_end.clamped_scroll - v_end.max_scroll).abs() < 0.01);
        assert_eq!(v_end.visible_cards.last().unwrap().index, 19);
    }

    #[test]
    fn hit_test_tabs_header_and_card_actions() {
        let items = vec![
            sample_item("1", ClipType::Text, ""),
            sample_item("2", ClipType::Image, "备注"),
        ];
        let metrics = LayoutMetrics::compute(372.0, 636.0, 1.0);
        let vlist = compute_virtual_list(
            &items,
            metrics.list_rect,
            metrics.scrollbar_track_rect,
            0.0,
            120,
            1.0,
        );

        let (tab, tab_r) = metrics.tab_rects[2];
        assert_eq!(tab, CategoryTab::Image);
        assert!((tab_r.width() - 38.0).abs() < 0.01);
        assert!((tab_r.height() - 22.0).abs() < 0.01);
        assert_eq!(
            hit_test_main(&metrics, &vlist, false, tab_r.center_x(), tab_r.center_y()),
            HitZone::Tab(CategoryTab::Image)
        );
        assert_eq!(
            hit_test_main(
                &metrics,
                &vlist,
                false,
                metrics.pin_btn_rect.center_x(),
                metrics.pin_btn_rect.center_y()
            ),
            HitZone::PinButton
        );
        assert_eq!(
            hit_test_main(
                &metrics,
                &vlist,
                false,
                metrics.settings_btn_rect.center_x(),
                metrics.settings_btn_rect.center_y()
            ),
            HitZone::SettingsButton
        );

        let c0 = &vlist.visible_cards[0];
        assert!((c0.header_rect.top - (c0.rect.top + 6.0)).abs() < 0.01);
        assert!((c0.header_rect.height() - 18.0).abs() < 0.01);
        assert!((c0.body_rect.top - (c0.rect.top + 28.0)).abs() < 0.01);
        assert_eq!(
            hit_test_main(
                &metrics,
                &vlist,
                false,
                c0.btn_copy.center_x(),
                c0.btn_copy.center_y()
            ),
            HitZone::CardCopy(0)
        );
        assert_eq!(
            hit_test_main(
                &metrics,
                &vlist,
                false,
                c0.btn_favorite.center_x(),
                c0.btn_favorite.center_y()
            ),
            HitZone::CardFavorite(0)
        );
        assert_eq!(
            hit_test_main(
                &metrics,
                &vlist,
                false,
                c0.btn_delete.center_x(),
                c0.btn_delete.center_y()
            ),
            HitZone::CardDelete(0)
        );
        assert_eq!(
            hit_test_main(&metrics, &vlist, false, c0.body_rect.center_x(), c0.body_rect.center_y()),
            HitZone::Card(0)
        );
        assert_eq!(
            hit_test_main(
                &metrics,
                &vlist,
                true,
                metrics.search_clear_rect.center_x(),
                metrics.search_clear_rect.center_y()
            ),
            HitZone::SearchClear
        );
    }

    #[test]
    fn fit_image_left_preserves_aspect_ratio_without_upscaling() {
        let bounds = RectF::from_xywh(18.0, 112.0, 336.0, 86.0);
        let wide = fit_image_rect_left(bounds, 1920, 1080, 1.0);
        assert!((wide.left - bounds.left).abs() < 0.5);
        assert!((wide.height() - 86.0).abs() < 1.0);
        assert!((wide.width() / wide.height() - 16.0 / 9.0).abs() < 0.02);

        let tiny = fit_image_rect_left(bounds, 64, 48, 1.0);
        assert!((tiny.left - bounds.left).abs() < 0.01);
        assert!((tiny.width() - 64.0).abs() < 0.01);
        assert!((tiny.height() - 48.0).abs() < 0.01);

        // 150% HiDPI 下 96x72 物理像素小图精确映射为 64x48 DIP（靠左垂直居中，绝不放大发糊）
        let hidpi = fit_image_rect_left(bounds, 96, 72, 1.5);
        assert!((hidpi.left - bounds.left).abs() < 0.5);
        assert!((hidpi.width() - 64.0).abs() < 0.01);
        assert!((hidpi.height() - 48.0).abs() < 0.01);
    }

    #[test]
    fn font_scale_adapts_search_bar_and_note_edit() {
        let m100 = LayoutMetrics::compute(372.0, 636.0, 1.0);
        let m115 = LayoutMetrics::compute(372.0, 636.0, 1.15);
        assert!(m115.search_rect.height() > m100.search_rect.height());
        assert!(m115.search_edit_rect.height() >= 21.0);

        let modal115 = compute_modal_layout(372.0, 636.0, true, 1.15);
        assert!(modal115.note_edit_rect.height() >= 21.0);
        assert!(modal115.note_edit_rect.top >= modal115.input_rect.top);
        assert!(modal115.note_edit_rect.bottom <= modal115.input_rect.bottom);
    }

    #[test]
    fn ensure_index_visible_scrolls_cleanly() {
        let prefix = vec![0.0, 132.0, 264.0, 396.0, 528.0];
        let heights = vec![120.0; 5];
        assert_eq!(ensure_index_visible(&prefix, &heights, 4, 0.0, 300.0), 348.0);
        assert_eq!(ensure_index_visible(&prefix, &heights, 0, 200.0, 300.0), 0.0);
    }

    #[test]
    fn format_commas_works() {
        assert_eq!(format_count_commas(0), "0");
        assert_eq!(format_count_commas(999), "999");
        assert_eq!(format_count_commas(14152), "14,152");
        assert_eq!(format_count_commas(1234567), "1,234,567");
    }
}
