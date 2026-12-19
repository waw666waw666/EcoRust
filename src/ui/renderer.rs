//! 纯 Direct2D + DirectWrite 高清硬件加速渲染器（支持 HiDPI、设备丢失自愈、有界 GPU 纹理缓存与矢量图标）。

use std::{
    collections::{HashMap, VecDeque},
    f32::consts::PI,
    path::Path,
};

use windows::{
    core::{w, Result as WinResult, HRESULT},
    Foundation::Numerics::Matrix3x2,
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct2D::{
                Common::{
                    D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F,
                    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
                    D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_SIZE_U,
                },
                D2D1CreateFactory, ID2D1Bitmap, ID2D1BitmapBrush, ID2D1Brush, ID2D1Factory,
                ID2D1HwndRenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
                D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                D2D1_BITMAP_BRUSH_PROPERTIES, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_BITMAP_PROPERTIES,
                D2D1_CAP_STYLE_ROUND, D2D1_COMBINE_MODE_EXCLUDE, D2D1_DASH_STYLE_SOLID,
                D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                D2D1_ELLIPSE, D2D1_EXTEND_MODE_WRAP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
                D2D1_FEATURE_LEVEL_DEFAULT, D2D1_HWND_RENDER_TARGET_PROPERTIES,
                D2D1_LINE_JOIN_ROUND, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
                D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE,
                D2D1_STROKE_STYLE_PROPERTIES, D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE,
            },
            DirectWrite::{
                DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat,
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_LINE_METRICS, DWRITE_MEASURING_MODE_NATURAL,
                DWRITE_PARAGRAPH_ALIGNMENT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT,
                DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
                DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
                DWRITE_WORD_WRAPPING_WRAP,
            },
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        },
    },
};

use crate::{
    config::{AppConfig, PasteTrigger},
    image_cache::PixelLruCache,
    model::{
        card_preview_text, display_meta_summary, display_type_label, now_local_parts,
        parse_hex_color, relative_time_zh, ClipItem, ClipType, ImagePixels,
    },
    theme::{rgb, rgba, ThemePalette},
};

use super::{
    layout::{
        compute_context_menu_layout, compute_modal_layout, fit_image_rect, format_count_commas, pt,
        snap_rect_px, CardGeometry, HitZone, LayoutMetrics, RectF, CARD_RADIUS, SEARCH_RADIUS,
        STATUS_H,
    },
    lightbox::{LightboxContent, LightboxLayout},
    settings_ui::{SettingRowKind, SettingsAction, SettingsLayout},
    UiState,
};

const D2DERR_RECREATE_TARGET_HR: HRESULT = HRESULT(0x8899_000C_u32 as i32);
const MAX_GPU_THUMB_CACHE: usize = 48;

struct TextFormats {
    body: IDWriteTextFormat,
    meta: IDWriteTextFormat,
    badge: IDWriteTextFormat,
    tab: IDWriteTextFormat,
    title: IDWriteTextFormat,
    caption: IDWriteTextFormat,
    caption_right: IDWriteTextFormat,
    caption_center: IDWriteTextFormat,
    menu: IDWriteTextFormat,
    button: IDWriteTextFormat,
    lightbox_text: IDWriteTextFormat,
    section_title: IDWriteTextFormat,
}

impl TextFormats {
    unsafe fn build(dwrite: &IDWriteFactory, scale: f32) -> Result<Self, String> {
        let s = scale.clamp(0.85, 1.35);
        Ok(Self {
            body: make_format(
                dwrite,
                13.0 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                true,
                true,
            )?,
            meta: make_format(
                dwrite,
                11.2 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            badge: make_format(
                dwrite,
                11.0 * s,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                false,
            )?,
            tab: make_format(
                dwrite,
                12.4 * s,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                false,
            )?,
            title: make_format(
                dwrite,
                14.5 * s,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            caption: make_format(
                dwrite,
                11.0 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            caption_right: make_format(
                dwrite,
                11.0 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            caption_center: make_format(
                dwrite,
                12.0 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            menu: make_format(
                dwrite,
                12.5 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            button: make_format(
                dwrite,
                12.0 * s,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                false,
            )?,
            lightbox_text: make_format(
                dwrite,
                13.5 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                true,
                false,
            )?,
            section_title: make_format(
                dwrite,
                11.8 * s,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
        })
    }
}

unsafe fn make_format(
    dwrite: &IDWriteFactory,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    text_align: DWRITE_TEXT_ALIGNMENT,
    para_align: DWRITE_PARAGRAPH_ALIGNMENT,
    wrap: bool,
    ellipsis: bool,
) -> Result<IDWriteTextFormat, String> {
    let fmt = dwrite
        .CreateTextFormat(
            w!("Microsoft YaHei UI"),
            None::<&IDWriteFontCollection>,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("zh-CN"),
        )
        .map_err(|e| format!("CreateTextFormat 失败: {e}"))?;
    let _ = fmt.SetTextAlignment(text_align);
    let _ = fmt.SetParagraphAlignment(para_align);
    let _ = fmt.SetWordWrapping(if wrap {
        DWRITE_WORD_WRAPPING_WRAP
    } else {
        DWRITE_WORD_WRAPPING_NO_WRAP
    });
    if ellipsis {
        if let Ok(sign) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let _ = fmt.SetTrimming(&trimming, &sign);
        }
    }
    Ok(fmt)
}

#[inline]
fn d2d_color_to_bgra(c: D2D1_COLOR_F) -> [u8; 4] {
    let r = (c.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (c.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (c.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    [b, g, r, 255]
}

/// Direct2D + DirectWrite 主渲染器。
pub struct D2dRenderer {
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    stroke_round: ID2D1StrokeStyle,
    target: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    checker_brush: Option<(bool, ID2D1BitmapBrush)>,
    formats: TextFormats,
    cached_font_scale: f32,
    gpu_thumbs: HashMap<String, (ID2D1Bitmap, bool)>,
    gpu_thumb_order: VecDeque<String>,
    lightbox_bitmap: Option<(String, ID2D1Bitmap, bool)>,
}

impl D2dRenderer {
    pub fn new(font_scale: f32) -> Result<Self, String> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory 失败: {e}"))?;
            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory 失败: {e}"))?;
            let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 10.0,
                dashStyle: D2D1_DASH_STYLE_SOLID,
                dashOffset: 0.0,
            };
            let stroke_round = d2d_factory
                .CreateStrokeStyle(&stroke_props, None)
                .map_err(|e| format!("CreateStrokeStyle 失败: {e}"))?;
            let formats = TextFormats::build(&dwrite_factory, font_scale)?;

            Ok(Self {
                d2d_factory,
                dwrite_factory,
                stroke_round,
                target: None,
                brush: None,
                checker_brush: None,
                formats,
                cached_font_scale: font_scale,
                gpu_thumbs: HashMap::with_capacity(MAX_GPU_THUMB_CACHE),
                gpu_thumb_order: VecDeque::with_capacity(MAX_GPU_THUMB_CACHE),
                lightbox_bitmap: None,
            })
        }
    }

    pub fn ensure_font_scale(&mut self, font_scale: f32) {
        if (self.cached_font_scale - font_scale).abs() > 0.01 {
            unsafe {
                if let Ok(f) = TextFormats::build(&self.dwrite_factory, font_scale) {
                    self.formats = f;
                    self.cached_font_scale = font_scale;
                }
            }
        }
    }

    /// 窗口尺寸或 DPI 变化时调整交换链大小。
    pub fn resize(&mut self, pixel_w: u32, pixel_h: u32, dpi: u32) {
        if let Some(rt) = &self.target {
            unsafe {
                rt.SetDpi(dpi as f32, dpi as f32);
                let size = D2D_SIZE_U {
                    width: pixel_w.max(1),
                    height: pixel_h.max(1),
                };
                if rt.Resize(&size).is_err() {
                    self.drop_target();
                }
            }
        }
    }

    /// 立即释放全部 GPU 位图纹理（窗口隐藏或 DPI 变更时调用）。
    pub fn clear_gpu_bitmaps(&mut self) {
        self.gpu_thumbs.clear();
        self.gpu_thumb_order.clear();
        self.lightbox_bitmap = None;
    }

    /// 立即释放单个已删除条目的 GPU 纹理。
    pub fn remove_gpu_thumb(&mut self, id: &str) {
        self.gpu_thumbs.remove(id);
        self.gpu_thumb_order.retain(|k| k != id);
        if self
            .lightbox_bitmap
            .as_ref()
            .is_some_and(|(lid, _, _)| lid == id)
        {
            self.lightbox_bitmap = None;
        }
    }

    /// Lightbox 关闭时立刻释放全分辨率大图 GPU 纹理。
    pub fn clear_lightbox_bitmap(&mut self) {
        self.lightbox_bitmap = None;
    }

    /// 彻底释放 DXGI 交换链、渲染目标及全部 GPU 资源（供隐藏空闲回收与设备丢失恢复调用）。
    pub fn drop_target(&mut self) {
        self.clear_gpu_bitmaps();
        self.checker_brush = None;
        self.brush = None;
        self.target = None;
    }

    fn ensure_target(
        &mut self,
        hwnd: HWND,
        pixel_w: u32,
        pixel_h: u32,
        dpi: u32,
    ) -> Result<bool, String> {
        if self.target.is_some() && self.brush.is_some() {
            return Ok(false);
        }
        unsafe {
            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: dpi as f32,
                dpiY: dpi as f32,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U {
                    width: pixel_w.max(1),
                    height: pixel_h.max(1),
                },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let rt = self
                .d2d_factory
                .CreateHwndRenderTarget(&rt_props, &hwnd_props)
                .map_err(|e| format!("CreateHwndRenderTarget 失败: {e}"))?;
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
            let brush = rt
                .CreateSolidColorBrush(&rgb(0xFF, 0xFF, 0xFF), None)
                .map_err(|e| format!("CreateSolidColorBrush 失败: {e}"))?;
            self.target = Some(rt);
            self.brush = Some(brush);
            self.checker_brush = None;
        }
        Ok(true)
    }

    fn ensure_checker_brush(&mut self, palette: &ThemePalette) {
        if self
            .checker_brush
            .as_ref()
            .is_some_and(|(dark, _)| *dark == palette.is_dark)
        {
            return;
        }
        let Some(rt) = &self.target else {
            return;
        };
        let ca = d2d_color_to_bgra(palette.checker_a);
        let cb = d2d_color_to_bgra(palette.checker_b);
        const TILE: u32 = 16;
        let mut tile = vec![0u8; (TILE * TILE * 4) as usize];
        for y in 0..TILE {
            for x in 0..TILE {
                let col = if ((x / 8) + (y / 8)) % 2 == 0 { ca } else { cb };
                let idx = ((y * TILE + x) * 4) as usize;
                tile[idx..idx + 4].copy_from_slice(&col);
            }
        }
        let bmp_props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let size = D2D_SIZE_U {
            width: TILE,
            height: TILE,
        };
        unsafe {
            if let Ok(bmp) = rt.CreateBitmap(size, Some(tile.as_ptr() as *const _), TILE * 4, &bmp_props) {
                let brush_props = D2D1_BITMAP_BRUSH_PROPERTIES {
                    extendModeX: D2D1_EXTEND_MODE_WRAP,
                    extendModeY: D2D1_EXTEND_MODE_WRAP,
                    interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                };
                if let Ok(bb) = rt.CreateBitmapBrush(&bmp, Some(&brush_props), None) {
                    self.checker_brush = Some((palette.is_dark, bb));
                }
            }
        }
    }

    fn upload_pixels_bitmap(rt: &ID2D1HwndRenderTarget, px: &ImagePixels) -> Option<ID2D1Bitmap> {
        if px.width == 0 || px.height == 0 {
            return None;
        }
        let needed = (px.width as usize)
            .checked_mul(px.height as usize)?
            .checked_mul(4)?;
        if px.bgra.len() < needed {
            return None;
        }
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let size = D2D_SIZE_U {
            width: px.width,
            height: px.height,
        };
        unsafe {
            rt.CreateBitmap(size, Some(px.bgra.as_ptr() as *const _), px.width * 4, &props)
                .ok()
        }
    }

    fn ensure_gpu_thumb(&mut self, id: &str, pixels: &ImagePixels) {
        if self.gpu_thumbs.contains_key(id) {
            return;
        }
        let Some(rt) = &self.target else {
            return;
        };
        let Some(bmp) = Self::upload_pixels_bitmap(rt, pixels) else {
            return;
        };
        while self.gpu_thumbs.len() >= MAX_GPU_THUMB_CACHE {
            if let Some(evict) = self.gpu_thumb_order.pop_front() {
                self.gpu_thumbs.remove(&evict);
            } else {
                break;
            }
        }
        self.gpu_thumbs.insert(id.to_string(), (bmp, pixels.has_alpha));
        self.gpu_thumb_order.push_back(id.to_string());
    }

    /// 渲染完整一帧（若遭遇 `D2DERR_RECREATE_TARGET` 自动重建目标并重绘一次）。
    /// 返回 `Ok(true)` 表示本帧新建/重建了渲染目标或存在缺少缓存的可见图片，调用方应补发缩略图加载。
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        hwnd: HWND,
        pixel_w: u32,
        pixel_h: u32,
        dpi: u32,
        state: &mut UiState,
        cfg: &AppConfig,
        palette: &ThemePalette,
        pixel_cache: &mut PixelLruCache,
        data_dir: &Path,
        now_tick_ms: u64,
    ) -> Result<bool, String> {
        self.ensure_font_scale(cfg.font_scale);
        let dpi_scale = (dpi.max(96) as f32) / 96.0;
        let mut needs_thumb_reload = false;

        for attempt in 0..2 {
            if self.ensure_target(hwnd, pixel_w, pixel_h, dpi)? {
                needs_thumb_reload = true;
            }
            self.ensure_checker_brush(palette);

            // 将可见卡片已解码像素按需上传至有界 GPU 缩略图缓存
            let visible_img_ids: Vec<String> = {
                let vlist = state.virtual_list(cfg);
                vlist
                    .visible_cards
                    .iter()
                    .filter_map(|c| {
                        let it = state.items.get(c.index)?;
                        if it.clip_type == ClipType::Image {
                            Some(it.id.clone())
                        } else {
                            None
                        }
                    })
                    .collect()
            };
            for id in visible_img_ids {
                if !self.gpu_thumbs.contains_key(&id) {
                    if let Some(px) = pixel_cache.get(&id).cloned() {
                        self.ensure_gpu_thumb(&id, &px);
                    } else {
                        needs_thumb_reload = true;
                    }
                }
            }

            // Lightbox 大图按需上传 GPU 纹理
            if let Some(lb) = &state.lightbox {
                if let LightboxContent::Image {
                    pixels: Some(px), ..
                } = &lb.content
                {
                    let need_upload = self
                        .lightbox_bitmap
                        .as_ref()
                        .map_or(true, |(cached_id, _, _)| cached_id != &lb.item.id);
                    if need_upload {
                        if let Some(rt) = &self.target {
                            if let Some(bmp) = Self::upload_pixels_bitmap(rt, px) {
                                self.lightbox_bitmap = Some((lb.item.id.clone(), bmp, px.has_alpha));
                            }
                        }
                    }
                }
            } else if self.lightbox_bitmap.is_some() {
                self.lightbox_bitmap = None;
            }

            let hr = self.draw_frame(state, cfg, palette, data_dir, now_tick_ms, dpi_scale);
            match hr {
                Ok(()) => return Ok(needs_thumb_reload),
                Err(e) if e.code() == D2DERR_RECREATE_TARGET_HR && attempt == 0 => {
                    self.drop_target();
                    needs_thumb_reload = true;
                    continue;
                }
                Err(e) => return Err(format!("Direct2D EndDraw 失败: {e}")),
            }
        }
        Ok(needs_thumb_reload)
    }

    fn draw_frame(
        &self,
        state: &mut UiState,
        cfg: &AppConfig,
        p: &ThemePalette,
        data_dir: &Path,
        now_tick_ms: u64,
        dpi_scale: f32,
    ) -> WinResult<()> {
        let rt = self.target.as_ref().unwrap();
        let brush = self.brush.as_ref().unwrap();
        let metrics = state.metrics();
        let vlist = state.virtual_list(cfg);
        let now_parts = now_local_parts();

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&p.window_bg));

            // 1. 顶部搜索胶囊
            self.draw_search_bar(rt, brush, &metrics, state, p);

            // 2. 分类胶囊页签与右侧工具图标按钮
            self.draw_tab_row(rt, brush, &metrics, state, cfg, p);

            // 3. 虚拟滚动卡片列表（严格裁剪在 list_rect 内）
            let clip_list = RectF::new(
                0.0,
                metrics.list_rect.top,
                metrics.width,
                metrics.list_rect.bottom,
            )
            .to_d2d();
            rt.PushAxisAlignedClip(&clip_list, D2D1_ANTIALIAS_MODE_ALIASED);

            if state.items.is_empty() {
                self.draw_empty_state(rt, brush, metrics.list_rect, state, p);
            } else {
                for card in &vlist.visible_cards {
                    if let Some(item) = state.items.get(card.index) {
                        self.draw_card(rt, brush, card, item, state, p, now_parts, dpi_scale);
                    }
                }
            }

            // 透明轨道细圆角滚动条
            if let Some(thumb) = vlist.scrollbar_thumb {
                let active = state.dragging_scrollbar
                    || matches!(state.hovered, HitZone::ScrollbarThumb | HitZone::ScrollbarTrack);
                brush.SetColor(if active {
                    &p.scrollbar_thumb_hover
                } else {
                    &p.scrollbar_thumb
                });
                rt.FillRoundedRectangle(&thumb.to_rounded(3.0), brush);
            }

            rt.PopAxisAlignedClip();

            // 4. 底部紧凑状态栏
            self.draw_status_bar(rt, brush, &metrics, state, cfg, p);

            // 5. 全窗/弹窗浮层（严格按 Z 轴顺序绘制）
            if state.settings_open {
                self.draw_settings_overlay(rt, brush, state, cfg, p, data_dir);
            }
            if state.lightbox.is_some() {
                self.draw_lightbox_overlay(rt, brush, state, p, dpi_scale);
            }
            if state.context_menu.is_some() {
                self.draw_context_menu(rt, brush, state, p);
            }
            if state.delete_confirm.is_some() {
                self.draw_delete_confirm_modal(rt, brush, state, cfg, p);
            } else if state.note_editor.is_some() {
                self.draw_note_editor_modal(rt, brush, state, cfg, p);
            }

            // 6. 底部居中轻提示 Toast 胶囊（位于状态栏上方，彻底避开原生搜索框与弹窗）
            if let Some(toast) = &state.toast {
                if now_tick_ms < toast.expire_tick_ms {
                    self.draw_toast(rt, brush, metrics.width, metrics.height, &toast.message, p);
                }
            }

            // 7. 1px 细腻外框描边（确保无边框浮窗在任意浅/深色壁纸上清晰利落）
            brush.SetColor(&p.window_border);
            let outer = RectF::new(0.5, 0.5, metrics.width - 0.5, metrics.height - 0.5);
            rt.DrawRoundedRectangle(&outer.to_rounded(8.0), brush, 1.0, None::<&ID2D1StrokeStyle>);

            rt.EndDraw(None, None)
        }
    }

    unsafe fn draw_search_bar(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        m: &LayoutMetrics,
        state: &UiState,
        p: &ThemePalette,
    ) {
        let rr = m.search_rect.to_rounded(SEARCH_RADIUS);
        brush.SetColor(&p.search_bg);
        rt.FillRoundedRectangle(&rr, brush);

        let focused = state.search_focused && !state.has_blocking_overlay();
        brush.SetColor(if focused {
            &p.search_focus_border
        } else {
            &p.search_border
        });
        rt.DrawRoundedRectangle(
            &rr,
            brush,
            if focused { 1.5 } else { 1.0 },
            None::<&ID2D1StrokeStyle>,
        );

        // 左侧放大镜矢量图标
        brush.SetColor(if focused { &p.accent } else { &p.text_muted });
        self.draw_icon_search(rt, brush, m.search_icon_rect);

        // 若有浮层覆盖导致原生 EDIT 隐藏，则在搜索栏内同步绘制占位文字或当前词以保持视觉完整
        if state.has_blocking_overlay() {
            let display = if state.query.is_empty() {
                "搜索剪贴板历史、图片 OCR 或备注..."
            } else {
                state.query.as_str()
            };
            brush.SetColor(if state.query.is_empty() {
                &p.text_muted
            } else {
                &p.text_primary
            });
            draw_str(rt, display, &self.formats.menu, m.search_edit_rect, brush);
        }

        // 右侧清空 × 按钮（仅当搜索词非空时展示）
        if !state.query.is_empty() {
            if state.hovered == HitZone::SearchClear {
                brush.SetColor(&p.pill_hover_bg);
                rt.FillRoundedRectangle(&m.search_clear_rect.to_rounded(6.0), brush);
            }
            brush.SetColor(&p.text_secondary);
            self.draw_icon_close(rt, brush, m.search_clear_rect.inset(6.0, 6.0));
        }
    }

    unsafe fn draw_tab_row(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        m: &LayoutMetrics,
        state: &UiState,
        cfg: &AppConfig,
        p: &ThemePalette,
    ) {
        for (tab, rect) in m.tab_rects {
            let active = state.tab == tab;
            let hovered = state.hovered == HitZone::Tab(tab);
            if active {
                brush.SetColor(&p.accent);
                rt.FillRoundedRectangle(&rect.to_rounded(6.0), brush);
                brush.SetColor(&p.accent_text_on_fill);
            } else {
                if hovered {
                    brush.SetColor(&p.pill_hover_bg);
                    rt.FillRoundedRectangle(&rect.to_rounded(6.0), brush);
                }
                brush.SetColor(if hovered {
                    &p.text_primary
                } else {
                    &p.text_secondary
                });
            }
            draw_str(rt, tab.label_zh(), &self.formats.tab, rect, brush);
        }

        // 右侧 4 个纯矢量工具按钮：置顶、浅/暗切换、设置、关闭
        self.draw_tool_pill(
            rt,
            brush,
            m.pin_btn_rect,
            state.hovered == HitZone::PinButton,
            cfg.pinned,
            false,
            p,
            |r, b, inner| {
                b.SetColor(if cfg.pinned {
                    &p.accent
                } else if state.hovered == HitZone::PinButton {
                    &p.text_primary
                } else {
                    &p.text_secondary
                });
                self.draw_icon_pin(r, b, inner, cfg.pinned);
            },
        );

        self.draw_tool_pill(
            rt,
            brush,
            m.theme_btn_rect,
            state.hovered == HitZone::ThemeButton,
            false,
            false,
            p,
            |r, b, inner| {
                b.SetColor(if state.hovered == HitZone::ThemeButton {
                    &p.text_primary
                } else {
                    &p.text_secondary
                });
                self.draw_icon_sun_moon(r, b, inner, p.is_dark);
            },
        );

        self.draw_tool_pill(
            rt,
            brush,
            m.settings_btn_rect,
            state.hovered == HitZone::SettingsButton,
            state.settings_open,
            false,
            p,
            |r, b, inner| {
                b.SetColor(if state.settings_open {
                    &p.accent
                } else if state.hovered == HitZone::SettingsButton {
                    &p.text_primary
                } else {
                    &p.text_secondary
                });
                self.draw_icon_gear(r, b, inner);
            },
        );

        self.draw_tool_pill(
            rt,
            brush,
            m.close_btn_rect,
            state.hovered == HitZone::CloseButton,
            false,
            true,
            p,
            |r, b, inner| {
                b.SetColor(if state.hovered == HitZone::CloseButton {
                    &p.danger
                } else {
                    &p.text_secondary
                });
                self.draw_icon_close(r, b, inner.inset(1.5, 1.5));
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_tool_pill<F>(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        rect: RectF,
        hovered: bool,
        active: bool,
        danger_hover: bool,
        p: &ThemePalette,
        draw_icon: F,
    ) where
        F: FnOnce(&ID2D1HwndRenderTarget, &ID2D1SolidColorBrush, RectF),
    {
        if active {
            brush.SetColor(&p.accent_soft_bg);
            rt.FillRoundedRectangle(&rect.to_rounded(6.0), brush);
        } else if hovered {
            brush.SetColor(if danger_hover {
                &p.danger_soft_bg
            } else {
                &p.pill_hover_bg
            });
            rt.FillRoundedRectangle(&rect.to_rounded(6.0), brush);
        }
        draw_icon(rt, brush, rect.inset(5.5, 5.5));
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_card(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        card: &CardGeometry,
        item: &ClipItem,
        state: &UiState,
        p: &ThemePalette,
        now_parts: (i32, u32, u32, u32, u32, u32),
        dpi_scale: f32,
    ) {
        let is_selected = state.selected_index == Some(card.index);
        let is_card_hovered = matches!(
            state.hovered,
            HitZone::Card(i)
                | HitZone::CardPreview(i)
                | HitZone::CardCopy(i)
                | HitZone::CardFavorite(i)
                | HitZone::CardDelete(i)
                if i == card.index
        );

        let rr = card.rect.to_rounded(CARD_RADIUS);
        brush.SetColor(if is_selected {
            &p.card_selected_bg
        } else if is_card_hovered {
            &p.card_hover
        } else {
            &p.card_bg
        });
        rt.FillRoundedRectangle(&rr, brush);

        brush.SetColor(if is_selected {
            &p.card_selected_border
        } else {
            &p.card_border
        });
        rt.DrawRoundedRectangle(
            &rr,
            brush,
            if is_selected { 1.5 } else { 1.0 },
            None::<&ID2D1StrokeStyle>,
        );

        // ===== 卡片顶栏元数据 =====
        let show_all_actions = is_card_hovered || is_selected;
        let meta_right = if show_all_actions {
            card.btn_preview.left - 6.0
        } else if item.favorite {
            card.btn_favorite.left - 6.0
        } else {
            card.header_rect.right
        };

        let mut x = card.header_rect.left;
        let type_label = display_type_label(item);
        let badge_w = ((type_label.chars().count() as f32) * 11.5 + 14.0).clamp(40.0, 86.0);
        let badge_rect = RectF::from_xywh(x, card.header_rect.top + 3.0, badge_w, 18.0);
        brush.SetColor(if item.clip_type == ClipType::Image {
            &p.accent_soft_bg
        } else {
            &p.badge_bg
        });
        rt.FillRoundedRectangle(&badge_rect.to_rounded(4.5), brush);
        brush.SetColor(if item.clip_type == ClipType::Image {
            &p.accent
        } else {
            &p.text_secondary
        });
        draw_str(rt, &type_label, &self.formats.badge, badge_rect, brush);
        x = badge_rect.right + 6.0;

        // 颜色类型条目展示直观色块点
        if item.subtype == "color" {
            if let Some((r, g, b)) = parse_hex_color(&item.value) {
                let sw = RectF::from_xywh(x, card.header_rect.top + 6.0, 12.0, 12.0);
                brush.SetColor(&rgb(r, g, b));
                rt.FillRoundedRectangle(&sw.to_rounded(3.0), brush);
                brush.SetColor(&p.card_border);
                rt.DrawRoundedRectangle(&sw.to_rounded(3.0), brush, 0.8, None::<&ID2D1StrokeStyle>);
                x = sw.right + 6.0;
            }
        }

        let meta_summary = display_meta_summary(item);
        let rel_time = relative_time_zh(&item.create_time, now_parts);
        let meta_line = if meta_summary.is_empty() {
            rel_time
        } else {
            format!("{meta_summary} · {rel_time}")
        };
        if meta_right > x + 16.0 {
            let meta_rect = RectF::new(x, card.header_rect.top, meta_right, card.header_rect.bottom);
            brush.SetColor(&p.text_muted);
            draw_str(rt, &meta_line, &self.formats.meta, meta_rect, brush);
        }

        // 卡片右上角操作图标按钮
        if show_all_actions {
            let hp = state.hovered == HitZone::CardPreview(card.index);
            self.draw_tool_pill(rt, brush, card.btn_preview, hp, false, false, p, |r, b, inner| {
                b.SetColor(if hp { &p.text_primary } else { &p.text_secondary });
                self.draw_icon_eye(r, b, inner);
            });

            let hc = state.hovered == HitZone::CardCopy(card.index);
            let copy_bg = if hc {
                p.pill_hover_bg
            } else if is_selected {
                p.card_selected_bg
            } else if is_card_hovered {
                p.card_hover
            } else {
                p.card_bg
            };
            self.draw_tool_pill(rt, brush, card.btn_copy, hc, false, false, p, |r, b, inner| {
                b.SetColor(if hc { &p.accent } else { &p.text_secondary });
                self.draw_icon_copy(r, b, inner, copy_bg);
            });

            let hf = state.hovered == HitZone::CardFavorite(card.index);
            self.draw_tool_pill(rt, brush, card.btn_favorite, hf, false, false, p, |r, b, inner| {
                b.SetColor(if item.favorite || hf {
                    &p.favorite
                } else {
                    &p.text_secondary
                });
                self.draw_icon_star(r, b, inner, item.favorite);
            });

            let hd = state.hovered == HitZone::CardDelete(card.index);
            self.draw_tool_pill(rt, brush, card.btn_delete, hd, false, true, p, |r, b, inner| {
                b.SetColor(if hd { &p.danger } else { &p.text_secondary });
                self.draw_icon_trash(r, b, inner);
            });
        } else if item.favorite {
            // 未悬停时仍清晰常显琥珀色收藏星标
            brush.SetColor(&p.favorite);
            self.draw_icon_star(rt, brush, card.btn_favorite.inset(5.0, 5.0), true);
        }

        // ===== 卡片主体内容 =====
        match item.clip_type {
            ClipType::Image => {
                self.draw_image_card_body(rt, brush, card.body_rect, item, p, dpi_scale);
            }
            ClipType::Text | ClipType::Html | ClipType::Rtf | ClipType::Files => {
                let preview = card_preview_text(item);
                brush.SetColor(&p.text_primary);
                self.draw_text_card_body(rt, brush, &preview, card.body_rect);
            }
        }

        // OCR 识图单行摘要胶囊（图片卡专用）
        if let Some(ocr_r) = card.ocr_rect {
            brush.SetColor(&p.pill_subtle_bg);
            rt.FillRoundedRectangle(&ocr_r.to_rounded(5.0), brush);
            let single_line = item.search.trim().replace(['\r', '\n'], " ");
            let label = format!("OCR · {single_line}");
            brush.SetColor(&p.text_secondary);
            draw_str(rt, &label, &self.formats.caption, ocr_r.inset(7.0, 0.0), brush);
        }

        // 用户备注胶囊
        if let Some(note_r) = card.note_rect {
            brush.SetColor(&p.accent_soft_bg);
            rt.FillRoundedRectangle(&note_r.to_rounded(5.0), brush);
            let label = format!("备注 · {}", item.note.trim());
            brush.SetColor(&p.accent);
            draw_str(rt, &label, &self.formats.caption, note_r.inset(7.0, 0.0), brush);
        }
    }

    unsafe fn draw_text_card_body(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        text: &str,
        rect: RectF,
    ) {
        if text.is_empty() || rect.width() <= 1.0 || rect.height() <= 1.0 {
            return;
        }
        let sample: String = text.chars().take(400).collect();
        let mut utf16: Vec<u16> = sample.encode_utf16().collect();
        let max_w = rect.width().max(1.0);
        let max_h = rect.height().max(1.0);
        if let Ok(tlayout) = self.dwrite_factory.CreateTextLayout(
            &utf16,
            &self.formats.body,
            max_w,
            max_h * 4.0,
        ) {
            let mut metrics_buf = vec![DWRITE_LINE_METRICS::default(); 16];
            let mut line_count: u32 = 0;
            if tlayout
                .GetLineMetrics(Some(&mut metrics_buf), &mut line_count)
                .is_err()
                && (line_count as usize) > metrics_buf.len()
            {
                let capped = (line_count as usize).min(256);
                metrics_buf.resize(capped, DWRITE_LINE_METRICS::default());
                let _ = tlayout.GetLineMetrics(Some(&mut metrics_buf), &mut line_count);
            }
            let valid_lines = (line_count as usize).min(metrics_buf.len());
            if valid_lines > 0 {
                let mut used_h = 0.0_f32;
                let mut fit_lines = 0usize;
                let mut fit_u16_len = 0usize;
                for lm in &metrics_buf[..valid_lines] {
                    if fit_lines > 0 && used_h + lm.height > max_h + 0.5 {
                        break;
                    }
                    used_h += lm.height;
                    fit_lines += 1;
                    fit_u16_len += lm.length as usize;
                }
                let clip_h = used_h.min(max_h).max(1.0);
                let clip_rect = RectF::new(rect.left, rect.top, rect.right, rect.top + clip_h);
                let truncated = (line_count as usize) > fit_lines
                    || (fit_lines > 0 && fit_u16_len < utf16.len())
                    || sample.len() < text.len();

                if truncated && fit_u16_len > 0 && fit_u16_len <= utf16.len() {
                    let mut cut = fit_u16_len;
                    while cut > 0 && matches!(utf16[cut - 1], 0x000A | 0x000D | 0x0020 | 0x0009) {
                        cut -= 1;
                    }
                    if cut > 1 {
                        cut -= 1;
                        if (0xD800..=0xDBFF).contains(&utf16[cut - 1]) {
                            cut -= 1;
                        }
                    }
                    utf16.truncate(cut);
                    utf16.push(0x2026);
                    if let Ok(trunc_layout) = self.dwrite_factory.CreateTextLayout(
                        &utf16,
                        &self.formats.body,
                        max_w,
                        clip_h,
                    ) {
                        let d2d_clip = clip_rect.to_d2d();
                        rt.PushAxisAlignedClip(&d2d_clip, D2D1_ANTIALIAS_MODE_ALIASED);
                        rt.DrawTextLayout(
                            pt(rect.left, rect.top),
                            &trunc_layout,
                            brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        );
                        rt.PopAxisAlignedClip();
                        return;
                    }
                }

                let d2d_clip = clip_rect.to_d2d();
                rt.PushAxisAlignedClip(&d2d_clip, D2D1_ANTIALIAS_MODE_ALIASED);
                rt.DrawTextLayout(
                    pt(rect.left, rect.top),
                    &tlayout,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
                rt.PopAxisAlignedClip();
                return;
            }
        }
        draw_str_color(rt, text, &self.formats.body, rect, brush);
    }

    unsafe fn draw_image_card_body(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        body_rect: RectF,
        item: &ClipItem,
        p: &ThemePalette,
        dpi_scale: f32,
    ) {
        let orig_ratio = if item.width > 0 && item.height > 0 {
            (item.height as f32) / (item.width as f32)
        } else {
            0.0
        };

        if let Some((bmp, has_alpha)) = self.gpu_thumbs.get(&item.id) {
            let px_sz = bmp.GetPixelSize();
            let bmp_ratio = if px_sz.width > 0 {
                (px_sz.height as f32) / (px_sz.width as f32)
            } else {
                0.0
            };
            let is_long = orig_ratio > 2.2 || bmp_ratio > 2.2;

            if is_long && px_sz.width > 0 && px_sz.height > 0 {
                let s = dpi_scale.max(1.0);
                let natural_w_dip = ((px_sz.width as f32) / s).max(1.0);
                let natural_h_dip = ((px_sz.height as f32) / s).max(1.0);
                let draw_w = if natural_w_dip >= body_rect.width() * 0.45 {
                    body_rect.width().min(natural_w_dip)
                } else {
                    body_rect.width().min(natural_w_dip * 1.5)
                }
                .max(1.0);
                let draw_h = body_rect
                    .height()
                    .min(draw_w * (natural_h_dip / natural_w_dip))
                    .max(1.0);
                let dx = body_rect.left + (body_rect.width() - draw_w) * 0.5;
                let dy = body_rect.top + (body_rect.height() - draw_h) * 0.5;
                let draw_r = snap_rect_px(RectF::from_xywh(dx, dy, draw_w, draw_h), s);
                let src_h = ((px_sz.width as f32) * (draw_r.height() / draw_r.width().max(1.0)))
                    .clamp(1.0, px_sz.height as f32);
                let src = RectF::new(0.0, 0.0, px_sz.width as f32, src_h).to_d2d();

                if *has_alpha {
                    self.draw_checkerboard(rt, brush, draw_r, p);
                }
                let dst = draw_r.to_d2d();
                rt.DrawBitmap(
                    bmp,
                    Some(&dst),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    Some(&src),
                );
                brush.SetColor(&p.image_border);
                rt.DrawRectangle(&dst, brush, 1.0, None::<&ID2D1StrokeStyle>);

                // 右上角克制半透明「长图」标签
                let tag_w = 34.0_f32;
                let tag_h = 18.0_f32;
                if draw_r.width() >= tag_w + 12.0 && draw_r.height() >= tag_h + 10.0 {
                    let tag_r = RectF::from_xywh(
                        draw_r.right - tag_w - 6.0,
                        draw_r.top + 6.0,
                        tag_w,
                        tag_h,
                    );
                    brush.SetColor(&rgba(0x14, 0x18, 0x1F, 0.72));
                    rt.FillRoundedRectangle(&tag_r.to_rounded(4.5), brush);
                    brush.SetColor(&rgb(0xFF, 0xFF, 0xFF));
                    draw_str(rt, "长图", &self.formats.badge, tag_r, brush);
                }
            } else {
                let draw_r = fit_image_rect(body_rect, px_sz.width, px_sz.height, dpi_scale);
                if *has_alpha {
                    self.draw_checkerboard(rt, brush, draw_r, p);
                }
                let dst = draw_r.to_d2d();
                rt.DrawBitmap(
                    bmp,
                    Some(&dst),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
                brush.SetColor(&p.image_border);
                rt.DrawRectangle(&dst, brush, 1.0, None::<&ID2D1StrokeStyle>);
            }
        } else {
            let placeholder = if orig_ratio > 2.2 {
                body_rect
            } else if item.width > 0 && item.height > 0 {
                fit_image_rect(body_rect, item.width as u32, item.height as u32, dpi_scale)
            } else {
                body_rect
            };
            brush.SetColor(&p.pill_subtle_bg);
            rt.FillRoundedRectangle(&placeholder.to_rounded(6.0), brush);
            brush.SetColor(&p.text_muted);
            draw_str(rt, "加载缩略图...", &self.formats.caption_center, placeholder, brush);
        }
    }

    unsafe fn draw_checkerboard(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        rect: RectF,
        p: &ThemePalette,
    ) {
        let d2d_r = rect.to_d2d();
        if let Some((_, checker)) = &self.checker_brush {
            checker.SetTransform(&Matrix3x2 {
                M11: 1.0,
                M12: 0.0,
                M21: 0.0,
                M22: 1.0,
                M31: rect.left,
                M32: rect.top,
            });
            rt.FillRectangle(&d2d_r, checker);
        } else {
            brush.SetColor(&p.checker_a);
            rt.FillRectangle(&d2d_r, brush);
        }
    }

    unsafe fn draw_empty_state(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        list_rect: RectF,
        state: &UiState,
        p: &ThemePalette,
    ) {
        let msg = if !state.query.trim().is_empty() {
            "未找到匹配的剪贴板记录"
        } else {
            match state.tab {
                crate::model::CategoryTab::Favorite => "暂无收藏记录，点击卡片星标即可收藏",
                crate::model::CategoryTab::Image => "暂无图片历史记录",
                crate::model::CategoryTab::Files => "暂无文件复制记录",
                _ => "暂无剪贴板历史，复制任意内容即可自动捕获",
            }
        };
        let box_r = RectF::from_xywh(
            list_rect.left + 16.0,
            list_rect.center_y() - 28.0,
            (list_rect.width() - 32.0).max(120.0),
            56.0,
        );
        brush.SetColor(&p.text_muted);
        draw_str(rt, msg, &self.formats.caption_center, box_r, brush);
    }

    unsafe fn draw_status_bar(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        m: &LayoutMetrics,
        state: &UiState,
        cfg: &AppConfig,
        p: &ThemePalette,
    ) {
        brush.SetColor(&p.divider);
        rt.DrawLine(
            pt(0.0, m.status_rect.top),
            pt(m.width, m.status_rect.top),
            brush,
            1.0,
            None::<&ID2D1StrokeStyle>,
        );

        let left_text = format!(
            "共 {} 条 · 当前 {} 条",
            format_count_commas(state.counts.all),
            format_count_commas(state.total_filtered)
        );
        let paste_hint = if cfg.paste_trigger == PasteTrigger::SingleClick {
            "单击粘贴"
        } else {
            "双击粘贴"
        };
        let right_text = format!("{paste_hint} · 空格预览 · {} 呼出", cfg.hotkey);

        let mid = m.width * 0.48;
        let left_r = RectF::new(12.0, m.status_rect.top, mid, m.status_rect.bottom);
        let right_r = RectF::new(mid, m.status_rect.top, m.width - 12.0, m.status_rect.bottom);

        brush.SetColor(&p.text_muted);
        draw_str(rt, &left_text, &self.formats.caption, left_r, brush);
        draw_str(rt, &right_text, &self.formats.caption_right, right_r, brush);
    }

    unsafe fn draw_lightbox_overlay(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        state: &mut UiState,
        p: &ThemePalette,
        dpi_scale: f32,
    ) {
        let full = RectF::new(0.0, 0.0, state.viewport_w, state.viewport_h).to_d2d();
        brush.SetColor(&p.overlay_scrim);
        rt.FillRectangle(&full, brush);

        let hovered = state.hovered;
        let Some(lb) = &mut state.lightbox else {
            return;
        };
        let (sy, ch) = lb.text_scroll_metrics();
        let layout = LightboxLayout::compute(
            state.viewport_w,
            state.viewport_h,
            lb.item.clip_type,
            sy,
            ch,
        );

        let panel_rr = layout.panel_rect.to_rounded(12.0);
        brush.SetColor(&p.surface_elevated);
        rt.FillRoundedRectangle(&panel_rr, brush);
        brush.SetColor(&p.card_border);
        rt.DrawRoundedRectangle(&panel_rr, brush, 1.0, None::<&ID2D1StrokeStyle>);

        // 顶部工具栏分割线
        brush.SetColor(&p.divider);
        rt.DrawLine(
            pt(layout.toolbar_rect.left, layout.toolbar_rect.bottom),
            pt(layout.toolbar_rect.right, layout.toolbar_rect.bottom),
            brush,
            1.0,
            None::<&ID2D1StrokeStyle>,
        );

        // 左侧元数据摘要
        let type_str = display_type_label(&lb.item);
        let meta = display_meta_summary(&lb.item);
        let zoom_s = lb.zoom_label();
        let mut info = type_str;
        if !meta.is_empty() {
            info.push_str(" · ");
            info.push_str(&meta);
        }
        if !zoom_s.is_empty() {
            info.push_str(" · ");
            info.push_str(&zoom_s);
        }
        brush.SetColor(&p.text_secondary);
        draw_str(rt, &info, &self.formats.meta, layout.info_rect, brush);

        // 右侧工具胶囊按钮
        for &(action, label, rect, is_primary) in &layout.buttons {
            let is_hov = hovered == HitZone::LightboxAction(action);
            if is_primary {
                brush.SetColor(if is_hov { &p.accent_hover } else { &p.accent });
                rt.FillRoundedRectangle(&rect.to_rounded(6.0), brush);
                brush.SetColor(&p.accent_text_on_fill);
            } else {
                brush.SetColor(if is_hov {
                    &p.pill_hover_bg
                } else {
                    &p.pill_subtle_bg
                });
                rt.FillRoundedRectangle(&rect.to_rounded(6.0), brush);
                brush.SetColor(if is_hov {
                    &p.text_primary
                } else {
                    &p.text_secondary
                });
            }
            draw_str(rt, label, &self.formats.button, rect, brush);
        }

        // 画布区
        let clip_c = layout.canvas_rect.to_d2d();
        rt.PushAxisAlignedClip(&clip_c, D2D1_ANTIALIAS_MODE_ALIASED);

        match &mut lb.content {
            LightboxContent::Image {
                loading, error, ..
            } => {
                if *loading {
                    brush.SetColor(&p.text_muted);
                    draw_str(rt, "正在解码高清原图...", &self.formats.caption_center, layout.canvas_rect, brush);
                } else if let Some(err_msg) = error {
                    brush.SetColor(&p.danger);
                    draw_str(rt, err_msg, &self.formats.caption_center, layout.canvas_rect, brush);
                } else if let Some(draw_r) = lb.compute_image_draw_rect(layout.canvas_rect, dpi_scale) {
                    if let Some((cached_id, bmp, has_alpha)) = &self.lightbox_bitmap {
                        if cached_id == &lb.item.id {
                            if *has_alpha {
                                self.draw_checkerboard(rt, brush, draw_r, p);
                            }
                            let dst = draw_r.to_d2d();
                            rt.DrawBitmap(
                                bmp,
                                Some(&dst),
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                            brush.SetColor(&p.image_border);
                            rt.DrawRectangle(&dst, brush, 1.0, None::<&ID2D1StrokeStyle>);
                        }
                    }
                }
            }
            LightboxContent::Text {
                full_text,
                scroll_y,
                content_height,
                dragging_scrollbar,
                ..
            } => {
                const MAX_PREVIEW_U16: usize = 65_536;
                let mut utf16: Vec<u16> = full_text.encode_utf16().take(MAX_PREVIEW_U16 + 1).collect();
                if utf16.len() > MAX_PREVIEW_U16 {
                    utf16.truncate(MAX_PREVIEW_U16);
                    utf16.extend(
                        "\n\n…（文本过长，仅预览前段；点击右上角「复制全文」可复制完整内容）"
                            .encode_utf16(),
                    );
                }
                let max_w = layout.text_rect.width().max(60.0);
                if let Ok(tlayout) = self.dwrite_factory.CreateTextLayout(
                    &utf16,
                    &self.formats.lightbox_text,
                    max_w,
                    120_000.0,
                ) {
                    let mut tm = DWRITE_TEXT_METRICS::default();
                    if tlayout.GetMetrics(&mut tm).is_ok() {
                        *content_height = tm.height;
                    }
                    let max_scroll = (*content_height - layout.text_rect.height() + 24.0).max(0.0);
                    *scroll_y = (*scroll_y).clamp(0.0, max_scroll);
                    brush.SetColor(&p.text_primary);
                    rt.DrawTextLayout(
                        pt(layout.text_rect.left, layout.text_rect.top - *scroll_y),
                        &tlayout,
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );

                    if max_scroll > 0.5 {
                        let track_h = layout.scrollbar_track.height().max(24.0);
                        let thumb_h = ((layout.text_rect.height() / (*content_height + 24.0)) * track_h)
                            .clamp(28.0, track_h);
                        let travel = (track_h - thumb_h).max(0.0);
                        let ty = layout.scrollbar_track.top + travel * (*scroll_y / max_scroll);
                        let thumb_r = RectF::new(
                            layout.scrollbar_track.left,
                            ty,
                            layout.scrollbar_track.right,
                            ty + thumb_h,
                        );
                        let active = *dragging_scrollbar
                            || matches!(
                                hovered,
                                HitZone::LightboxScrollbarThumb | HitZone::LightboxScrollbarTrack
                            );
                        brush.SetColor(if active {
                            &p.scrollbar_thumb_hover
                        } else {
                            &p.scrollbar_thumb
                        });
                        rt.FillRoundedRectangle(&thumb_r.to_rounded(3.0), brush);
                    }
                }
            }
        }

        rt.PopAxisAlignedClip();
    }

    unsafe fn draw_settings_overlay(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        state: &UiState,
        cfg: &AppConfig,
        p: &ThemePalette,
        data_dir: &Path,
    ) {
        let full = RectF::new(0.0, 0.0, state.viewport_w, state.viewport_h).to_d2d();
        brush.SetColor(&p.overlay_scrim);
        rt.FillRectangle(&full, brush);

        let layout = SettingsLayout::compute(
            state.viewport_w,
            state.viewport_h,
            cfg,
            state.settings_scroll_y,
            state.hotkey_registered,
        );

        let panel_rr = layout.panel_rect.to_rounded(12.0);
        brush.SetColor(&p.surface_elevated);
        rt.FillRoundedRectangle(&panel_rr, brush);
        brush.SetColor(&p.card_border);
        rt.DrawRoundedRectangle(&panel_rr, brush, 1.0, None::<&ID2D1StrokeStyle>);

        // 顶栏标题与关闭图标
        let title_r = RectF::new(
            layout.header_rect.left + 16.0,
            layout.header_rect.top,
            layout.close_x_rect.left - 8.0,
            layout.header_rect.bottom,
        );
        brush.SetColor(&p.text_primary);
        draw_str(rt, "设置", &self.formats.title, title_r, brush);

        let close_hov = state.hovered == HitZone::SettingsControl(SettingsAction::CloseHeader);
        self.draw_tool_pill(
            rt,
            brush,
            layout.close_x_rect,
            close_hov,
            false,
            true,
            p,
            |r, b, inner| {
                b.SetColor(if close_hov { &p.danger } else { &p.text_secondary });
                self.draw_icon_close(r, b, inner.inset(1.5, 1.5));
            },
        );

        brush.SetColor(&p.divider);
        rt.DrawLine(
            pt(layout.header_rect.left, layout.header_rect.bottom),
            pt(layout.header_rect.right, layout.header_rect.bottom),
            brush,
            1.0,
            None::<&ID2D1StrokeStyle>,
        );

        // 主体分组区（裁剪在 body_viewport 内）
        let clip_b = layout.body_viewport.to_d2d();
        rt.PushAxisAlignedClip(&clip_b, D2D1_ANTIALIAS_MODE_ALIASED);

        let data_dir_str = data_dir.to_string_lossy();
        for sec in &layout.sections {
            let sec_rr = sec.card_rect.to_rounded(9.0);
            brush.SetColor(&p.surface_section);
            rt.FillRoundedRectangle(&sec_rr, brush);
            brush.SetColor(&p.card_border);
            rt.DrawRoundedRectangle(&sec_rr, brush, 1.0, None::<&ID2D1StrokeStyle>);

            brush.SetColor(&p.accent);
            draw_str(rt, sec.title, &self.formats.section_title, sec.title_rect, brush);

            for (ri, row) in sec.rows.iter().enumerate() {
                if ri > 0 {
                    brush.SetColor(&p.divider);
                    rt.DrawLine(
                        pt(row.row_rect.left, row.row_rect.top),
                        pt(row.row_rect.right, row.row_rect.top),
                        brush,
                        0.8,
                        None::<&ID2D1StrokeStyle>,
                    );
                }
                match &row.kind {
                    SettingRowKind::Segmented {
                        track_rect,
                        segments,
                    } => {
                        if let Some(badge_text) = row.badge_danger {
                            let lbl_w = ((row.label.chars().count() as f32) * 12.6 + 6.0)
                                .min((track_rect.left - row.row_rect.left - 6.0).max(40.0));
                            let lbl_r = RectF::new(
                                row.row_rect.left,
                                row.row_rect.top,
                                row.row_rect.left + lbl_w,
                                row.row_rect.bottom,
                            );
                            brush.SetColor(&p.text_primary);
                            draw_str(rt, row.label, &self.formats.menu, lbl_r, brush);

                            let avail_right = track_rect.left - 6.0;
                            let badge_l = lbl_r.right + 4.0;
                            if avail_right - badge_l >= 38.0 {
                                let badge_w = ((badge_text.chars().count() as f32) * 11.2 + 10.0)
                                    .min(avail_right - badge_l);
                                let badge_r = RectF::from_xywh(
                                    badge_l,
                                    row.row_rect.center_y() - 9.0,
                                    badge_w,
                                    18.0,
                                );
                                brush.SetColor(&p.danger_soft_bg);
                                rt.FillRoundedRectangle(&badge_r.to_rounded(4.5), brush);
                                brush.SetColor(&p.danger);
                                draw_str(rt, badge_text, &self.formats.badge, badge_r, brush);
                            }
                        } else {
                            let lbl_r = RectF::new(
                                row.row_rect.left,
                                row.row_rect.top,
                                track_rect.left - 8.0,
                                row.row_rect.bottom,
                            );
                            brush.SetColor(&p.text_primary);
                            draw_str(rt, row.label, &self.formats.menu, lbl_r, brush);
                        }

                        brush.SetColor(&p.pill_subtle_bg);
                        rt.FillRoundedRectangle(&track_rect.to_rounded(7.0), brush);

                        for seg in segments {
                            let seg_hov =
                                state.hovered == HitZone::SettingsControl(seg.action);
                            if seg.active {
                                brush.SetColor(&p.accent);
                                rt.FillRoundedRectangle(&seg.rect.to_rounded(5.5), brush);
                                brush.SetColor(&p.accent_text_on_fill);
                            } else {
                                if seg_hov {
                                    brush.SetColor(&p.pill_hover_bg);
                                    rt.FillRoundedRectangle(&seg.rect.to_rounded(5.5), brush);
                                }
                                brush.SetColor(if seg_hov {
                                    &p.text_primary
                                } else {
                                    &p.text_secondary
                                });
                            }
                            draw_str(rt, seg.label, &self.formats.button, seg.rect, brush);
                        }
                    }
                    SettingRowKind::Toggle {
                        action,
                        switch_rect,
                        checked,
                    } => {
                        let hov = state.hovered == HitZone::SettingsControl(*action);
                        let lbl_r = RectF::new(
                            row.row_rect.left,
                            row.row_rect.top,
                            switch_rect.left - 8.0,
                            row.row_rect.bottom,
                        );
                        brush.SetColor(&p.text_primary);
                        draw_str(rt, row.label, &self.formats.menu, lbl_r, brush);

                        brush.SetColor(if *checked {
                            if hov { &p.accent_hover } else { &p.accent }
                        } else if hov {
                            &p.toggle_track_off_hover
                        } else {
                            &p.toggle_track_off
                        });
                        let r = switch_rect.height() * 0.5;
                        rt.FillRoundedRectangle(&switch_rect.to_rounded(r), brush);

                        let knob_r = (switch_rect.height() - 4.0) * 0.5;
                        let cx = if *checked {
                            switch_rect.right - 2.0 - knob_r
                        } else {
                            switch_rect.left + 2.0 + knob_r
                        };
                        let cy = switch_rect.center_y();
                        brush.SetColor(&p.toggle_knob);
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: pt(cx, cy),
                                radiusX: knob_r,
                                radiusY: knob_r,
                            },
                            brush,
                        );
                    }
                    SettingRowKind::PathAction {
                        action,
                        button_rect,
                        button_label,
                    } => {
                        let hov = state.hovered == HitZone::SettingsControl(*action);
                        let top_r = RectF::new(
                            row.row_rect.left,
                            row.row_rect.top + 3.0,
                            button_rect.left - 8.0,
                            row.row_rect.top + 21.0,
                        );
                        let sub_r = RectF::new(
                            row.row_rect.left,
                            row.row_rect.top + 22.0,
                            button_rect.left - 8.0,
                            row.row_rect.bottom - 2.0,
                        );
                        brush.SetColor(&p.text_primary);
                        draw_str(rt, row.label, &self.formats.menu, top_r, brush);
                        brush.SetColor(&p.text_muted);
                        draw_str(rt, &data_dir_str, &self.formats.caption, sub_r, brush);

                        brush.SetColor(if hov {
                            &p.pill_hover_bg
                        } else {
                            &p.pill_subtle_bg
                        });
                        rt.FillRoundedRectangle(&button_rect.to_rounded(6.0), brush);
                        brush.SetColor(&p.card_border);
                        rt.DrawRoundedRectangle(
                            &button_rect.to_rounded(6.0),
                            brush,
                            1.0,
                            None::<&ID2D1StrokeStyle>,
                        );
                        brush.SetColor(&p.text_primary);
                        draw_str(rt, button_label, &self.formats.button, *button_rect, brush);
                    }
                    SettingRowKind::StatusBadge => {
                        let status_text = format!(
                            "EcoPaste.db 兼容 · 共 {} 条记录",
                            format_count_commas(state.counts.all)
                        );
                        let pill_r = RectF::new(
                            row.row_rect.left,
                            row.row_rect.top + 4.0,
                            row.row_rect.right,
                            row.row_rect.bottom - 4.0,
                        );
                        brush.SetColor(&p.accent_soft_bg);
                        rt.FillRoundedRectangle(&pill_r.to_rounded(6.0), brush);
                        brush.SetColor(&p.accent);
                        draw_str(
                            rt,
                            &status_text,
                            &self.formats.caption,
                            pill_r.inset(8.0, 0.0),
                            brush,
                        );
                    }
                }
            }
        }

        if let Some(thumb) = layout.scrollbar_thumb {
            let active = state.dragging_settings_scrollbar
                || matches!(
                    state.hovered,
                    HitZone::SettingsScrollbarThumb | HitZone::SettingsScrollbarTrack
                );
            brush.SetColor(if active {
                &p.scrollbar_thumb_hover
            } else {
                &p.scrollbar_thumb
            });
            rt.FillRoundedRectangle(&thumb.to_rounded(3.0), brush);
        }

        rt.PopAxisAlignedClip();

        // 底部栏
        brush.SetColor(&p.divider);
        rt.DrawLine(
            pt(layout.footer_rect.left, layout.footer_rect.top),
            pt(layout.footer_rect.right, layout.footer_rect.top),
            brush,
            1.0,
            None::<&ID2D1StrokeStyle>,
        );

        let foot_hint = format!("{} 呼出 · 修改实时保存 · Esc 返回", cfg.hotkey);
        let hint_r = RectF::new(
            layout.footer_rect.left + 16.0,
            layout.footer_rect.top,
            layout.done_btn_rect.left - 8.0,
            layout.footer_rect.bottom,
        );
        brush.SetColor(&p.text_muted);
        draw_str(rt, &foot_hint, &self.formats.caption, hint_r, brush);

        let done_hov = state.hovered == HitZone::SettingsControl(SettingsAction::CloseDone);
        brush.SetColor(if done_hov { &p.accent_hover } else { &p.accent });
        rt.FillRoundedRectangle(&layout.done_btn_rect.to_rounded(7.0), brush);
        brush.SetColor(&p.accent_text_on_fill);
        draw_str(rt, "完成", &self.formats.button, layout.done_btn_rect, brush);
    }

    unsafe fn draw_context_menu(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        state: &UiState,
        p: &ThemePalette,
    ) {
        let Some(menu) = &state.context_menu else {
            return;
        };
        let layout = compute_context_menu_layout(
            menu.anchor_x,
            menu.anchor_y,
            &menu.entries,
            state.viewport_w,
            state.viewport_h,
        );
        let rr = layout.menu_rect.to_rounded(9.0);
        brush.SetColor(&p.surface_elevated);
        rt.FillRoundedRectangle(&rr, brush);
        brush.SetColor(&p.card_border);
        rt.DrawRoundedRectangle(&rr, brush, 1.0, None::<&ID2D1StrokeStyle>);

        for ((action, label, is_danger), (_, rect)) in menu.entries.iter().zip(layout.item_rects.iter()) {
            let hov = state.hovered == HitZone::ContextMenuItem(*action);
            if hov {
                brush.SetColor(if *is_danger {
                    &p.danger_soft_bg
                } else {
                    &p.pill_hover_bg
                });
                rt.FillRoundedRectangle(&rect.to_rounded(6.0), brush);
            }
            brush.SetColor(if *is_danger {
                &p.danger
            } else {
                &p.text_primary
            });
            draw_str(rt, label, &self.formats.menu, rect.inset(10.0, 0.0), brush);
        }
    }

    unsafe fn draw_delete_confirm_modal(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        state: &UiState,
        cfg: &AppConfig,
        p: &ThemePalette,
    ) {
        let Some(confirm) = &state.delete_confirm else {
            return;
        };
        let full = RectF::new(0.0, 0.0, state.viewport_w, state.viewport_h).to_d2d();
        brush.SetColor(&p.overlay_scrim);
        rt.FillRectangle(&full, brush);

        let m = compute_modal_layout(state.viewport_w, state.viewport_h, false, cfg.font_scale);
        let rr = m.card_rect.to_rounded(12.0);
        brush.SetColor(&p.surface_elevated);
        rt.FillRoundedRectangle(&rr, brush);
        brush.SetColor(&p.card_border);
        rt.DrawRoundedRectangle(&rr, brush, 1.0, None::<&ID2D1StrokeStyle>);

        let title_r = RectF::new(m.card_rect.left + 18.0, m.card_rect.top + 14.0, m.card_rect.right - 18.0, m.card_rect.top + 38.0);
        brush.SetColor(&p.text_primary);
        draw_str(rt, "确认删除该条记录？", &self.formats.title, title_r, brush);

        let desc_r = RectF::new(m.card_rect.left + 18.0, m.card_rect.top + 46.0, m.card_rect.right - 18.0, m.cancel_rect.top - 10.0);
        brush.SetColor(&p.text_secondary);
        draw_str(rt, &confirm.preview, &self.formats.body, desc_r, brush);

        let cancel_hov = state.hovered == HitZone::ModalCancel;
        brush.SetColor(if cancel_hov { &p.pill_hover_bg } else { &p.pill_subtle_bg });
        rt.FillRoundedRectangle(&m.cancel_rect.to_rounded(7.0), brush);
        brush.SetColor(&p.text_primary);
        draw_str(rt, "取消", &self.formats.button, m.cancel_rect, brush);

        let confirm_hov = state.hovered == HitZone::ModalConfirm;
        brush.SetColor(if confirm_hov { &p.danger_hover } else { &p.danger });
        rt.FillRoundedRectangle(&m.confirm_rect.to_rounded(7.0), brush);
        brush.SetColor(&p.accent_text_on_fill);
        draw_str(rt, "确认删除", &self.formats.button, m.confirm_rect, brush);
    }

    unsafe fn draw_note_editor_modal(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        state: &UiState,
        cfg: &AppConfig,
        p: &ThemePalette,
    ) {
        let full = RectF::new(0.0, 0.0, state.viewport_w, state.viewport_h).to_d2d();
        brush.SetColor(&p.overlay_scrim);
        rt.FillRectangle(&full, brush);

        let m = compute_modal_layout(state.viewport_w, state.viewport_h, true, cfg.font_scale);
        let rr = m.card_rect.to_rounded(12.0);
        brush.SetColor(&p.surface_elevated);
        rt.FillRoundedRectangle(&rr, brush);
        brush.SetColor(&p.card_border);
        rt.DrawRoundedRectangle(&rr, brush, 1.0, None::<&ID2D1StrokeStyle>);

        let title_r = RectF::new(m.card_rect.left + 18.0, m.card_rect.top + 14.0, m.card_rect.right - 18.0, m.card_rect.top + 38.0);
        brush.SetColor(&p.text_primary);
        draw_str(rt, "编辑条目备注", &self.formats.title, title_r, brush);

        // 输入框视觉外框（内部由原生子 note_edit 承接中文输入法）
        let in_rr = m.input_rect.to_rounded(7.0);
        brush.SetColor(&p.surface_section);
        rt.FillRoundedRectangle(&in_rr, brush);
        brush.SetColor(&p.accent);
        rt.DrawRoundedRectangle(&in_rr, brush, 1.5, None::<&ID2D1StrokeStyle>);

        let cancel_hov = state.hovered == HitZone::ModalCancel;
        brush.SetColor(if cancel_hov { &p.pill_hover_bg } else { &p.pill_subtle_bg });
        rt.FillRoundedRectangle(&m.cancel_rect.to_rounded(7.0), brush);
        brush.SetColor(&p.text_primary);
        draw_str(rt, "取消", &self.formats.button, m.cancel_rect, brush);

        let confirm_hov = state.hovered == HitZone::ModalConfirm;
        brush.SetColor(if confirm_hov { &p.accent_hover } else { &p.accent });
        rt.FillRoundedRectangle(&m.confirm_rect.to_rounded(7.0), brush);
        brush.SetColor(&p.accent_text_on_fill);
        draw_str(rt, "保存备注", &self.formats.button, m.confirm_rect, brush);
    }

    unsafe fn draw_toast(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        client_w: f32,
        client_h: f32,
        msg: &str,
        p: &ThemePalette,
    ) {
        let est_w = ((msg.chars().count() as f32) * 12.5 + 30.0).clamp(96.0, client_w - 40.0);
        let y = (client_h - STATUS_H - 42.0).max(16.0);
        let rect = RectF::from_xywh((client_w - est_w) * 0.5, y, est_w, 30.0);
        brush.SetColor(&p.toast_bg);
        rt.FillRoundedRectangle(&rect.to_rounded(15.0), brush);
        brush.SetColor(&p.toast_text);
        draw_str(rt, msg, &self.formats.button, rect, brush);
    }

    // ==================== 矢量几何图标绘制（零 Emoji 缺字方块） ====================

    unsafe fn draw_icon_search(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
    ) {
        let cx = r.left + r.width() * 0.44;
        let cy = r.top + r.height() * 0.44;
        let rad = r.width().min(r.height()) * 0.31;
        rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: pt(cx, cy),
                radiusX: rad,
                radiusY: rad,
            },
            brush,
            1.5,
            &self.stroke_round,
        );
        let d = rad * 0.72;
        rt.DrawLine(
            pt(cx + d, cy + d),
            pt(r.right - 1.5, r.bottom - 1.5),
            brush,
            1.6,
            &self.stroke_round,
        );
    }

    unsafe fn draw_icon_close(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
    ) {
        rt.DrawLine(pt(r.left, r.top), pt(r.right, r.bottom), brush, 1.6, &self.stroke_round);
        rt.DrawLine(pt(r.right, r.top), pt(r.left, r.bottom), brush, 1.6, &self.stroke_round);
    }

    unsafe fn draw_icon_pin(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        pinned: bool,
    ) {
        let w = r.width();
        let h = r.height();
        let p = |ux: f32, uy: f32| pt(r.left + ux * w, r.top + uy * h);

        // 倾斜 45 度现代图钉几何（头部 + 托盘 + 针尖）
        if let Ok(geo) = self.d2d_factory.CreatePathGeometry() {
            if let Ok(sink) = geo.Open() {
                let pts = [
                    p(0.62, 0.12),
                    p(0.88, 0.38),
                    p(0.76, 0.50),
                    p(0.68, 0.45),
                    p(0.55, 0.58),
                    p(0.63, 0.72),
                    p(0.54, 0.80),
                    p(0.20, 0.46),
                    p(0.28, 0.37),
                    p(0.42, 0.45),
                    p(0.55, 0.32),
                    p(0.50, 0.24),
                ];
                sink.BeginFigure(
                    pts[0],
                    if pinned {
                        D2D1_FIGURE_BEGIN_FILLED
                    } else {
                        D2D1_FIGURE_BEGIN_HOLLOW
                    },
                );
                sink.AddLines(&pts[1..]);
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                if sink.Close().is_ok() {
                    if pinned {
                        rt.FillGeometry(&geo, brush, None::<&ID2D1Brush>);
                    } else {
                        rt.DrawGeometry(&geo, brush, 1.35, &self.stroke_round);
                    }
                }
            }
        }
        // 针尖
        rt.DrawLine(p(0.37, 0.63), p(0.12, 0.88), brush, 1.5, &self.stroke_round);
    }

    unsafe fn draw_icon_sun_moon(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        is_dark: bool,
    ) {
        let cx = r.center_x();
        let cy = r.center_y();
        let unit = r.width().min(r.height()) * 0.5;

        if is_dark {
            // 太阳图标：中心圆 + 8 条光线
            let core_r = unit * 0.44;
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: pt(cx, cy),
                    radiusX: core_r,
                    radiusY: core_r,
                },
                brush,
                1.4,
                &self.stroke_round,
            );
            for i in 0..8 {
                let a = (i as f32) * (PI * 0.25);
                let (s, c) = a.sin_cos();
                rt.DrawLine(
                    pt(cx + c * unit * 0.72, cy + s * unit * 0.72),
                    pt(cx + c * unit * 0.98, cy + s * unit * 0.98),
                    brush,
                    1.35,
                    &self.stroke_round,
                );
            }
        } else {
            // 弯月矢量几何（两圆差集精确生成封闭新月，零尖刺折角）
            let outer_r = unit * 0.86;
            let cut_r = outer_r * 0.88;
            let outer_ellipse = D2D1_ELLIPSE {
                point: pt(cx, cy),
                radiusX: outer_r,
                radiusY: outer_r,
            };
            let cut_ellipse = D2D1_ELLIPSE {
                point: pt(cx + outer_r * 0.36, cy - outer_r * 0.34),
                radiusX: cut_r,
                radiusY: cut_r,
            };
            if let (Ok(g_outer), Ok(g_cut), Ok(path)) = (
                self.d2d_factory.CreateEllipseGeometry(&outer_ellipse),
                self.d2d_factory.CreateEllipseGeometry(&cut_ellipse),
                self.d2d_factory.CreatePathGeometry(),
            ) {
                if let Ok(sink) = path.Open() {
                    if g_outer
                        .CombineWithGeometry(&g_cut, D2D1_COMBINE_MODE_EXCLUDE, None, 0.25, &sink)
                        .is_ok()
                        && sink.Close().is_ok()
                    {
                        rt.DrawGeometry(&path, brush, 1.35, &self.stroke_round);
                    }
                }
            }
        }
    }

    unsafe fn draw_icon_gear(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
    ) {
        let cx = r.center_x();
        let cy = r.center_y();
        let unit = r.width().min(r.height()) * 0.5;
        rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: pt(cx, cy),
                radiusX: unit * 0.32,
                radiusY: unit * 0.32,
            },
            brush,
            1.35,
            &self.stroke_round,
        );
        rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: pt(cx, cy),
                radiusX: unit * 0.68,
                radiusY: unit * 0.68,
            },
            brush,
            1.35,
            &self.stroke_round,
        );
        for i in 0..8 {
            let a = (i as f32) * (PI * 0.25);
            let (s, c) = a.sin_cos();
            rt.DrawLine(
                pt(cx + c * unit * 0.68, cy + s * unit * 0.68),
                pt(cx + c * unit * 0.98, cy + s * unit * 0.98),
                brush,
                1.65,
                &self.stroke_round,
            );
        }
    }

    unsafe fn draw_icon_eye(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
    ) {
        let cx = r.center_x();
        let cy = r.center_y();
        let rx = r.width() * 0.48;
        let ry = r.height() * 0.32;
        if let Ok(geo) = self.d2d_factory.CreatePathGeometry() {
            if let Ok(sink) = geo.Open() {
                let mut pts = Vec::with_capacity(20);
                let steps = 10;
                for i in 0..=steps {
                    let u = -1.0 + 2.0 * (i as f32 / steps as f32);
                    let y_off = -(1.0 - u * u) * ry;
                    pts.push(pt(cx + u * rx, cy + y_off));
                }
                for i in (0..=steps).rev() {
                    let u = -1.0 + 2.0 * (i as f32 / steps as f32);
                    let y_off = (1.0 - u * u) * ry;
                    pts.push(pt(cx + u * rx, cy + y_off));
                }
                sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLines(&pts[1..]);
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                if sink.Close().is_ok() {
                    rt.DrawGeometry(&geo, brush, 1.35, &self.stroke_round);
                }
            }
        }
        let pupil = r.width().min(r.height()) * 0.16;
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: pt(cx, cy),
                radiusX: pupil,
                radiusY: pupil,
            },
            brush,
        );
    }

    unsafe fn draw_icon_copy(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        bg: D2D1_COLOR_F,
    ) {
        let w = r.width() * 0.68;
        let h = r.height() * 0.72;
        let back = RectF::from_xywh(r.right - w, r.top, w, h);
        let front = RectF::from_xywh(r.left, r.bottom - h, w, h);

        let cur_color = brush.GetColor();
        rt.DrawRoundedRectangle(&back.to_rounded(2.0), brush, 1.3, &self.stroke_round);
        brush.SetColor(&bg);
        rt.FillRoundedRectangle(&front.to_rounded(2.0), brush);
        brush.SetColor(&cur_color);
        rt.DrawRoundedRectangle(&front.to_rounded(2.0), brush, 1.3, &self.stroke_round);
    }

    unsafe fn draw_icon_star(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
        filled: bool,
    ) {
        let cx = r.center_x();
        let cy = r.center_y() + 0.4;
        let outer = r.width().min(r.height()) * 0.48;
        let inner = outer * 0.43;

        let mut pts = [D2D_POINT_2F::default(); 10];
        for (i, slot) in pts.iter_mut().enumerate() {
            let angle = -PI * 0.5 + (i as f32) * (PI / 5.0);
            let rad = if i % 2 == 0 { outer } else { inner };
            *slot = pt(cx + angle.cos() * rad, cy + angle.sin() * rad);
        }

        if let Ok(geo) = self.d2d_factory.CreatePathGeometry() {
            if let Ok(sink) = geo.Open() {
                sink.BeginFigure(
                    pts[0],
                    if filled {
                        D2D1_FIGURE_BEGIN_FILLED
                    } else {
                        D2D1_FIGURE_BEGIN_HOLLOW
                    },
                );
                sink.AddLines(&pts[1..]);
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                if sink.Close().is_ok() {
                    if filled {
                        rt.FillGeometry(&geo, brush, None::<&ID2D1Brush>);
                    } else {
                        rt.DrawGeometry(&geo, brush, 1.35, &self.stroke_round);
                    }
                }
            }
        }
    }

    unsafe fn draw_icon_trash(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        r: RectF,
    ) {
        let w = r.width();
        let h = r.height();
        let p = |ux: f32, uy: f32| pt(r.left + ux * w, r.top + uy * h);

        // 顶盖横条与小把手
        rt.DrawLine(p(0.14, 0.24), p(0.86, 0.24), brush, 1.35, &self.stroke_round);
        rt.DrawLine(p(0.36, 0.12), p(0.64, 0.12), brush, 1.35, &self.stroke_round);

        // 桶身梯形轮廓
        if let Ok(geo) = self.d2d_factory.CreatePathGeometry() {
            if let Ok(sink) = geo.Open() {
                let pts = [p(0.24, 0.28), p(0.30, 0.90), p(0.70, 0.90), p(0.76, 0.28)];
                sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLines(&pts[1..]);
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                if sink.Close().is_ok() {
                    rt.DrawGeometry(&geo, brush, 1.35, &self.stroke_round);
                }
            }
        }
        // 内部双竖纹
        rt.DrawLine(p(0.43, 0.42), p(0.44, 0.74), brush, 1.2, &self.stroke_round);
        rt.DrawLine(p(0.57, 0.42), p(0.56, 0.74), brush, 1.2, &self.stroke_round);
    }
}

#[inline]
unsafe fn draw_str(
    rt: &ID2D1HwndRenderTarget,
    text: &str,
    fmt: &IDWriteTextFormat,
    rect: RectF,
    brush: &ID2D1SolidColorBrush,
) {
    if text.is_empty() || rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let r = rect.to_d2d();
    rt.DrawText(
        &utf16,
        fmt,
        &r,
        brush,
        D2D1_DRAW_TEXT_OPTIONS_CLIP,
        DWRITE_MEASURING_MODE_NATURAL,
    );
}

#[inline]
unsafe fn draw_str_color(
    rt: &ID2D1HwndRenderTarget,
    text: &str,
    fmt: &IDWriteTextFormat,
    rect: RectF,
    brush: &ID2D1SolidColorBrush,
) {
    if text.is_empty() || rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let r = rect.to_d2d();
    rt.DrawText(
        &utf16,
        fmt,
        &r,
        brush,
        D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        DWRITE_MEASURING_MODE_NATURAL,
    );
}
