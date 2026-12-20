//! 窗内大图与全文预览 Lightbox 状态、几何布局与缩放平移交互。

use crate::model::{parse_files_json, ClipItem, ClipType, ImagePixels};

use super::layout::{snap_rect_px, HitZone, RectF, SCROLLBAR_W};

/// Lightbox 顶部工具栏动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightboxAction {
    ZoomFit,
    ZoomActual,
    RunOcr,
    CopyFull,
    CopyPlain,
    Close,
}

/// Lightbox 预览内容载荷（关闭时即刻释放完整像素与长文本内存）。
#[derive(Debug, Clone)]
pub enum LightboxContent {
    Image {
        pixels: Option<ImagePixels>,
        loading: bool,
        error: Option<String>,
        /// 相对适配视图的缩放倍率（`0.5 ..= 4.0`，`1.0` 为刚好适配画布）。
        zoom: f32,
        /// 是否处于 1:1 原像素模式。
        actual_1_1: bool,
        pan_x: f32,
        pan_y: f32,
        dragging: bool,
        drag_last_x: f32,
        drag_last_y: f32,
    },
    Text {
        full_text: String,
        scroll_y: f32,
        /// 由渲染器在创建 `IDWriteTextLayout` 后回填的真实文档高度。
        content_height: f32,
        dragging_scrollbar: bool,
        scrollbar_drag_offset: f32,
    },
}

/// Lightbox 运行时状态。
#[derive(Debug, Clone)]
pub struct LightboxState {
    pub item: ClipItem,
    pub content: LightboxContent,
}

impl LightboxState {
    pub fn open_image(item: ClipItem) -> Self {
        Self {
            item,
            content: LightboxContent::Image {
                pixels: None,
                loading: true,
                error: None,
                zoom: 1.0,
                actual_1_1: false,
                pan_x: 0.0,
                pan_y: 0.0,
                dragging: false,
                drag_last_x: 0.0,
                drag_last_y: 0.0,
            },
        }
    }

    pub fn open_text(item: ClipItem) -> Self {
        let full_text = match item.clip_type {
            ClipType::Files => {
                let paths = parse_files_json(&item.value);
                if paths.is_empty() {
                    item.value.clone()
                } else {
                    paths.join("\n")
                }
            }
            ClipType::Html | ClipType::Rtf => {
                if !item.search.trim().is_empty() {
                    item.search.clone()
                } else {
                    crate::model::strip_html_to_text(&item.value)
                }
            }
            _ => item.value.clone(),
        };
        Self {
            item,
            content: LightboxContent::Text {
                full_text,
                scroll_y: 0.0,
                content_height: 0.0,
                dragging_scrollbar: false,
                scrollbar_drag_offset: 0.0,
            },
        }
    }

    pub fn is_image(&self) -> bool {
        matches!(self.content, LightboxContent::Image { .. })
    }

    pub fn set_image_pixels(&mut self, id: &str, pixels: ImagePixels) {
        if self.item.id != id {
            return;
        }
        if let LightboxContent::Image {
            pixels: slot,
            loading,
            error,
            ..
        } = &mut self.content
        {
            *slot = Some(pixels);
            *loading = false;
            *error = None;
        }
    }

    pub fn set_image_error(&mut self, id: &str, msg: String) {
        if self.item.id != id {
            return;
        }
        if let LightboxContent::Image {
            loading, error, ..
        } = &mut self.content
        {
            *loading = false;
            *error = Some(msg);
        }
    }

    /// 计算图片在给定画布中的绘制矩形（按物理像素与 `dpi_scale` 精确映射，1:1 严格对齐物理像素，支持滚轮缩放与拖拽平移）。
    pub fn compute_image_draw_rect(&self, canvas: RectF, dpi_scale: f32) -> Option<RectF> {
        let LightboxContent::Image {
            pixels: Some(px),
            zoom,
            actual_1_1,
            pan_x,
            pan_y,
            ..
        } = &self.content
        else {
            return None;
        };
        let s = dpi_scale.max(1.0);
        let iw_dip = ((px.width as f32) / s).max(1.0);
        let ih_dip = ((px.height as f32) / s).max(1.0);
        let cw = (canvas.width() - 16.0).max(16.0);
        let ch = (canvas.height() - 16.0).max(16.0);

        let fit_scale = (cw / iw_dip).min(ch / ih_dip).min(1.0);
        let scale = if *actual_1_1 {
            (*zoom).clamp(0.5, 4.0)
        } else {
            fit_scale * (*zoom).clamp(0.5, 4.0)
        };
        let dw = (iw_dip * scale).max(1.0);
        let dh = (ih_dip * scale).max(1.0);
        let x = canvas.center_x() - dw * 0.5 + *pan_x;
        let y = canvas.center_y() - dh * 0.5 + *pan_y;
        Some(snap_rect_px(RectF::from_xywh(x, y, dw, dh), s))
    }

    pub fn text_scroll_metrics(&self) -> (f32, f32) {
        match &self.content {
            LightboxContent::Text {
                scroll_y,
                content_height,
                ..
            } => (*scroll_y, *content_height),
            LightboxContent::Image { .. } => (0.0, 0.0),
        }
    }

    pub fn is_dragging_text_scrollbar(&self) -> bool {
        matches!(
            self.content,
            LightboxContent::Text {
                dragging_scrollbar: true,
                ..
            }
        )
    }

    pub fn start_text_scrollbar_drag(&mut self, y: f32, thumb_top: f32) {
        if let LightboxContent::Text {
            dragging_scrollbar,
            scrollbar_drag_offset,
            ..
        } = &mut self.content
        {
            *dragging_scrollbar = true;
            *scrollbar_drag_offset = y - thumb_top;
        }
    }

    pub fn move_text_scrollbar_drag(
        &mut self,
        y: f32,
        track: RectF,
        thumb_h: f32,
        max_scroll: f32,
    ) -> bool {
        if let LightboxContent::Text {
            scroll_y,
            dragging_scrollbar,
            scrollbar_drag_offset,
            ..
        } = &mut self.content
        {
            if *dragging_scrollbar && max_scroll > 0.5 {
                let travel = (track.height() - thumb_h).max(1.0);
                let new_top = (y - *scrollbar_drag_offset).clamp(track.top, track.top + travel);
                let ratio = (new_top - track.top) / travel;
                *scroll_y = (ratio * max_scroll).clamp(0.0, max_scroll);
                return true;
            }
        }
        false
    }

    pub fn jump_text_scrollbar(&mut self, y: f32, track: RectF, thumb_h: f32, max_scroll: f32) {
        if let LightboxContent::Text { scroll_y, .. } = &mut self.content {
            if max_scroll > 0.5 {
                let travel = (track.height() - thumb_h).max(1.0);
                let target_top = (y - thumb_h * 0.5).clamp(track.top, track.top + travel);
                let ratio = (target_top - track.top) / travel;
                *scroll_y = (ratio * max_scroll).clamp(0.0, max_scroll);
            }
        }
    }

    /// 当前是否处于 1:1 原像素缩放模式。
    pub fn is_zoom_actual(&self) -> bool {
        matches!(
            self.content,
            LightboxContent::Image {
                actual_1_1: true,
                ..
            }
        )
    }

    /// 当前是否处于「适应画布（100%）」缩放模式。
    pub fn is_zoom_fit(&self) -> bool {
        matches!(
            self.content,
            LightboxContent::Image {
                actual_1_1: false,
                zoom,
                ..
            } if (zoom - 1.0).abs() < 0.02
        )
    }

    /// 当前缩放百分比显示文案（如 `100%`）。
    pub fn zoom_label(&self) -> String {
        match &self.content {
            LightboxContent::Image {
                zoom, actual_1_1, ..
            } => {
                let pct = ((*zoom) * 100.0).round() as i32;
                if *actual_1_1 {
                    format!("1:1 · {pct}%")
                } else {
                    format!("{pct}%")
                }
            }
            LightboxContent::Text { .. } => String::new(),
        }
    }

    pub fn zoom_fit(&mut self) {
        if let LightboxContent::Image {
            zoom,
            actual_1_1,
            pan_x,
            pan_y,
            ..
        } = &mut self.content
        {
            *zoom = 1.0;
            *actual_1_1 = false;
            *pan_x = 0.0;
            *pan_y = 0.0;
        }
    }

    pub fn zoom_actual(&mut self) {
        if let LightboxContent::Image {
            zoom,
            actual_1_1,
            pan_x,
            pan_y,
            ..
        } = &mut self.content
        {
            *actual_1_1 = true;
            *zoom = 1.0;
            *pan_x = 0.0;
            *pan_y = 0.0;
        }
    }

    pub fn zoom_by_wheel(&mut self, wheel_delta: i32) {
        if let LightboxContent::Image { zoom, .. } = &mut self.content {
            let factor = if wheel_delta > 0 { 1.15_f32 } else { 1.0 / 1.15_f32 };
            *zoom = (*zoom * factor).clamp(0.5, 4.0);
        }
    }

    pub fn start_drag(&mut self, x: f32, y: f32) {
        if let LightboxContent::Image {
            dragging,
            drag_last_x,
            drag_last_y,
            ..
        } = &mut self.content
        {
            *dragging = true;
            *drag_last_x = x;
            *drag_last_y = y;
        }
    }

    pub fn move_drag(&mut self, x: f32, y: f32) -> bool {
        if let LightboxContent::Image {
            dragging,
            drag_last_x,
            drag_last_y,
            pan_x,
            pan_y,
            ..
        } = &mut self.content
        {
            if *dragging {
                *pan_x += x - *drag_last_x;
                *pan_y += y - *drag_last_y;
                *drag_last_x = x;
                *drag_last_y = y;
                return true;
            }
        }
        false
    }

    pub fn end_drag(&mut self) -> bool {
        match &mut self.content {
            LightboxContent::Image { dragging, .. } => {
                let was = *dragging;
                *dragging = false;
                was
            }
            LightboxContent::Text {
                dragging_scrollbar, ..
            } => {
                let was = *dragging_scrollbar;
                *dragging_scrollbar = false;
                was
            }
        }
    }

    pub fn scroll_text(&mut self, wheel_delta: i32, viewport_h: f32) {
        if let LightboxContent::Text {
            scroll_y,
            content_height,
            ..
        } = &mut self.content
        {
            let step = -(wheel_delta as f32 / 120.0) * 56.0;
            let max_scroll = (*content_height - viewport_h + 24.0).max(0.0);
            *scroll_y = (*scroll_y + step).clamp(0.0, max_scroll);
        }
    }
}

/// Lightbox 几何布局。
#[derive(Debug, Clone)]
pub struct LightboxLayout {
    pub panel_rect: RectF,
    pub toolbar_rect: RectF,
    pub info_rect: RectF,
    pub canvas_rect: RectF,
    pub text_rect: RectF,
    pub scrollbar_track: RectF,
    pub scrollbar_thumb: Option<RectF>,
    pub text_max_scroll: f32,
    pub buttons: Vec<(LightboxAction, &'static str, RectF, bool)>,
}

impl LightboxLayout {
    pub fn compute(
        client_w: f32,
        client_h: f32,
        clip_type: ClipType,
        text_scroll_y: f32,
        text_content_height: f32,
    ) -> Self {
        let is_image = clip_type == ClipType::Image;
        let pad = 10.0_f32;
        let panel_rect = RectF::new(
            pad,
            pad,
            (client_w - pad).max(pad + 280.0),
            (client_h - pad).max(pad + 260.0),
        );
        let toolbar_h = 44.0_f32;
        let toolbar_rect = RectF::new(
            panel_rect.left,
            panel_rect.top,
            panel_rect.right,
            panel_rect.top + toolbar_h,
        );

        // 适配 420×680 默认窗与 380×480 最小窗的现代胶囊按钮密度，保证左侧尺寸与倍率完整可读
        let narrow = panel_rect.width() < 420.0;
        let compact_img = panel_rect.width() < 540.0;
        let compact_txt = panel_rect.width() < 450.0;
        let btn_h = 28.0_f32;
        let btn_y = toolbar_rect.top + (toolbar_h - btn_h) * 0.5;
        let gap = if narrow { 5.0_f32 } else { 6.0_f32 };

        // 从右向左排列顶部操作按钮，保证绝不挤占或溢出；纯文本条目隐藏重复的「纯文本复制」
        let specs: Vec<(LightboxAction, &'static str, f32, bool)> = if is_image {
            if narrow {
                vec![
                    (LightboxAction::Close, "关闭", 44.0, false),
                    (LightboxAction::CopyFull, "复制", 46.0, true),
                    (LightboxAction::RunOcr, "OCR", 44.0, false),
                    (LightboxAction::ZoomActual, "1:1", 36.0, false),
                    (LightboxAction::ZoomFit, "适应", 44.0, false),
                ]
            } else if compact_img {
                vec![
                    (LightboxAction::Close, "关闭", 48.0, false),
                    (LightboxAction::CopyFull, "复制", 50.0, true),
                    (LightboxAction::RunOcr, "OCR", 48.0, false),
                    (LightboxAction::ZoomActual, "1:1", 38.0, false),
                    (LightboxAction::ZoomFit, "适应", 46.0, false),
                ]
            } else {
                vec![
                    (LightboxAction::Close, "关闭", 52.0, false),
                    (LightboxAction::CopyFull, "复制图片", 70.0, true),
                    (LightboxAction::RunOcr, "OCR 识图", 72.0, false),
                    (LightboxAction::ZoomActual, "1:1", 40.0, false),
                    (LightboxAction::ZoomFit, "适应", 48.0, false),
                ]
            }
        } else if clip_type == ClipType::Text {
            if compact_txt {
                vec![
                    (LightboxAction::Close, "关闭", 48.0, false),
                    (LightboxAction::CopyFull, "复制全文", 68.0, true),
                ]
            } else {
                vec![
                    (LightboxAction::Close, "关闭 (Esc)", 78.0, false),
                    (LightboxAction::CopyFull, "复制全文", 72.0, true),
                ]
            }
        } else if compact_txt {
            vec![
                (LightboxAction::Close, "关闭", 48.0, false),
                (LightboxAction::CopyPlain, "纯文本", 56.0, false),
                (LightboxAction::CopyFull, "复制全文", 68.0, true),
            ]
        } else {
            vec![
                (LightboxAction::Close, "关闭 (Esc)", 78.0, false),
                (LightboxAction::CopyPlain, "纯文本复制", 80.0, false),
                (LightboxAction::CopyFull, "复制全文", 72.0, true),
            ]
        };

        let mut cursor_r = toolbar_rect.right - 12.0;
        let mut buttons = Vec::with_capacity(specs.len());
        for (action, label, w, is_primary) in specs {
            let rect = RectF::from_xywh(cursor_r - w, btn_y, w, btn_h);
            cursor_r = rect.left - gap;
            buttons.push((action, label, rect, is_primary));
        }
        buttons.reverse();

        let info_rect = RectF::new(
            toolbar_rect.left + 12.0,
            toolbar_rect.top + 4.0,
            (cursor_r - 4.0).max(toolbar_rect.left + 44.0),
            toolbar_rect.bottom - 4.0,
        );

        let canvas_rect = RectF::new(
            panel_rect.left + 10.0,
            toolbar_rect.bottom + 8.0,
            panel_rect.right - 10.0,
            panel_rect.bottom - 10.0,
        );
        let scrollbar_track = RectF::new(
            panel_rect.right - 9.0,
            toolbar_rect.bottom + 10.0,
            panel_rect.right - 9.0 + SCROLLBAR_W,
            panel_rect.bottom - 10.0,
        );
        let text_rect = RectF::new(
            panel_rect.left + 16.0,
            toolbar_rect.bottom + 12.0,
            panel_rect.right - 16.0,
            panel_rect.bottom - 14.0,
        );

        let viewport_h = text_rect.height().max(1.0);
        let text_max_scroll = if !is_image {
            (text_content_height - viewport_h + 24.0).max(0.0)
        } else {
            0.0
        };
        let scrollbar_thumb = if !is_image && text_max_scroll > 0.5 && text_content_height > 0.0 {
            let track_h = scrollbar_track.height().max(24.0);
            let thumb_h =
                ((viewport_h / (text_content_height + 24.0)) * track_h).clamp(28.0, track_h);
            let travel = (track_h - thumb_h).max(0.0);
            let clamped = text_scroll_y.clamp(0.0, text_max_scroll);
            let ty = scrollbar_track.top + travel * (clamped / text_max_scroll);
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
            panel_rect,
            toolbar_rect,
            info_rect,
            canvas_rect,
            text_rect,
            scrollbar_track,
            scrollbar_thumb,
            text_max_scroll,
            buttons,
        }
    }

    pub fn hit_test(&self, x: f32, y: f32) -> HitZone {
        for &(action, _, rect, _) in &self.buttons {
            if rect.contains(x, y) {
                return HitZone::LightboxAction(action);
            }
        }
        if let Some(thumb) = self.scrollbar_thumb {
            let thumb_hit = RectF::new(thumb.left - 3.0, thumb.top, thumb.right + 3.0, thumb.bottom);
            if thumb_hit.contains(x, y) {
                return HitZone::LightboxScrollbarThumb;
            }
            let track_hit = RectF::new(
                self.scrollbar_track.left - 3.0,
                self.scrollbar_track.top,
                self.scrollbar_track.right + 3.0,
                self.scrollbar_track.bottom,
            );
            if track_hit.contains(x, y) {
                return HitZone::LightboxScrollbarTrack;
            }
        }
        if self.canvas_rect.contains(x, y) {
            return HitZone::LightboxCanvas;
        }
        if self.panel_rect.contains(x, y) {
            return HitZone::None;
        }
        HitZone::LightboxBackdrop
    }
}
