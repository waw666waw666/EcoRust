//! 纯 Direct2D + DirectWrite 高清硬件加速渲染器（精工 Segoe Fluent 图标 + 双层微影 + 丝滑圆角图片裁剪 + 独立偏好设置渲染器）。

use std::{
    collections::{HashMap, VecDeque},
    f32::consts::PI,
    mem::ManuallyDrop,
    path::Path,
};

use windows::{
    core::{w, Result as WinResult, HRESULT, PCWSTR},
    Foundation::Numerics::Matrix3x2,
    Win32::{
        Foundation::{BOOL, HWND},
        Graphics::{
            Direct2D::{
                Common::{
                    D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F,
                    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
                    D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
                },
                D2D1CreateFactory, ID2D1Bitmap, ID2D1BitmapBrush, ID2D1Brush, ID2D1Factory,
                ID2D1Geometry, ID2D1HwndRenderTarget, ID2D1Layer, ID2D1SolidColorBrush,
                ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                D2D1_BITMAP_BRUSH_PROPERTIES, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_BITMAP_PROPERTIES,
                D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_SOLID, D2D1_DRAW_TEXT_OPTIONS_CLIP,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_ELLIPSE, D2D1_EXTEND_MODE_WRAP,
                D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
                D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS,
                D2D1_LINE_JOIN_ROUND, D2D1_PRESENT_OPTIONS_NONE, D2D1_QUADRATIC_BEZIER_SEGMENT,
                D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                D2D1_RENDER_TARGET_USAGE_NONE, D2D1_STROKE_STYLE_PROPERTIES,
                D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
            },
            DirectWrite::{
                DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat,
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_LINE_METRICS,
                DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
            },
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        },
    },
};

use crate::{
    config::AppConfig,
    image_cache::PixelLruCache,
    model::{
        card_preview_text, display_meta_summary, display_type_label, now_local_parts,
        parse_files_json, parse_hex_color, relative_time_zh, ClipItem, ClipType, GroupCounts,
        ImagePixels,
    },
    theme::{rgb, rgba, ThemePalette},
};

use super::{
    layout::{
        compute_context_menu_layout, compute_modal_layout, fit_image_rect, fit_image_rect_left,
        format_count_commas, pt, snap_rect_px, CardGeometry, HitZone, LayoutMetrics, RectF,
    },
    lightbox::{LightboxAction, LightboxContent, LightboxLayout},
    settings_ui::{PrefHitZone, PrefPage, PrefRowKind, PrefState},
    ContextMenuAction, UiState,
};

const D2DERR_RECREATE_TARGET_HR: HRESULT = HRESULT(0x8899_000C_u32 as i32);
const MAX_GPU_THUMB_CACHE: usize = 48;

// 实机已验证 100% 存在的 Segoe Fluent Icons / Segoe MDL2 Assets 码点
const GLYPH_SEARCH: &str = "\u{E721}";
const GLYPH_CLEAR: &str = "\u{E711}";
const GLYPH_CLOSE: &str = "\u{E8BB}";
const GLYPH_COPY: &str = "\u{E8C8}";
const GLYPH_PREVIEW: &str = "\u{E7B3}";
const GLYPH_STAR_EMPTY: &str = "\u{E734}";
const GLYPH_STAR_FILL: &str = "\u{E735}";
const GLYPH_DELETE: &str = "\u{E74D}";
const GLYPH_NOTE: &str = "\u{E70F}";
const GLYPH_FILE: &str = "\u{E8A5}";
const GLYPH_CLIPBOARD: &str = "\u{E71D}";
const GLYPH_HISTORY: &str = "\u{E81C}";
const GLYPH_KEYBOARD: &str = "\u{E765}";
const GLYPH_FOLDER: &str = "\u{E838}";
const GLYPH_INFO: &str = "\u{E946}";

struct TextFormats {
    body: IDWriteTextFormat,
    body_single: IDWriteTextFormat,
    meta: IDWriteTextFormat,
    meta_medium: IDWriteTextFormat,
    badge: IDWriteTextFormat,
    tab: IDWriteTextFormat,
    tab_bold: IDWriteTextFormat,
    title: IDWriteTextFormat,
    logo_bold: IDWriteTextFormat,
    caption: IDWriteTextFormat,
    caption_center: IDWriteTextFormat,
    menu: IDWriteTextFormat,
    menu_medium: IDWriteTextFormat,
    button: IDWriteTextFormat,
    kbd: IDWriteTextFormat,
    lightbox_text: IDWriteTextFormat,
    section_title: IDWriteTextFormat,
    icon_sm: Option<IDWriteTextFormat>,
    icon_md: Option<IDWriteTextFormat>,
    icon_lg: Option<IDWriteTextFormat>,
}

impl TextFormats {
    unsafe fn build(dwrite: &IDWriteFactory, scale: f32) -> Result<Self, String> {
        let s = scale.clamp(0.85, 1.35);
        let ui_font = w!("Microsoft YaHei UI");
        let mono_font = w!("Consolas");
        let icon_font = detect_icon_font(dwrite);

        let (icon_sm, icon_md, icon_lg) = if let Some(fam) = icon_font {
            (
                make_icon_format(dwrite, fam, 12.0).ok(),
                make_icon_format(dwrite, fam, 14.0).ok(),
                make_icon_format(dwrite, fam, 16.0).ok(),
            )
        } else {
            (None, None, None)
        };

        Ok(Self {
            body: make_format(
                dwrite,
                ui_font,
                13.5 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                true,
                true,
            )?,
            body_single: make_format(
                dwrite,
                ui_font,
                13.5 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            meta: make_format(
                dwrite,
                ui_font,
                12.0 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            meta_medium: make_format(
                dwrite,
                ui_font,
                12.0 * s,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            badge: make_format(
                dwrite,
                ui_font,
                10.5 * s,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                false,
            )?,
            tab: make_format(
                dwrite,
                ui_font,
                12.5 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                false,
            )?,
            tab_bold: make_format(
                dwrite,
                ui_font,
                12.5 * s,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                false,
            )?,
            title: make_format(
                dwrite,
                ui_font,
                13.5 * s,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            logo_bold: make_format(
                dwrite,
                ui_font,
                11.0,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                false,
            )?,
            caption: make_format(
                dwrite,
                ui_font,
                11.5 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            caption_center: make_format(
                dwrite,
                ui_font,
                12.0 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            menu: make_format(
                dwrite,
                ui_font,
                12.5 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            menu_medium: make_format(
                dwrite,
                ui_font,
                13.0 * s,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            button: make_format(
                dwrite,
                ui_font,
                12.0 * s,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                false,
            )?,
            kbd: make_format(
                dwrite,
                mono_font,
                11.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                false,
            )?,
            lightbox_text: make_format(
                dwrite,
                ui_font,
                13.5 * s,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                true,
                false,
            )?,
            section_title: make_format(
                dwrite,
                ui_font,
                13.0 * s,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false,
                true,
            )?,
            icon_sm,
            icon_md,
            icon_lg,
        })
    }
}

unsafe fn detect_icon_font(dwrite: &IDWriteFactory) -> Option<PCWSTR> {
    let mut collection: Option<IDWriteFontCollection> = None;
    if dwrite
        .GetSystemFontCollection(&mut collection, false)
        .is_ok()
    {
        if let Some(col) = collection {
            let mut idx = 0u32;
            let mut exists = BOOL(0);
            if col
                .FindFamilyName(w!("Segoe Fluent Icons"), &mut idx, &mut exists)
                .is_ok()
                && exists.as_bool()
            {
                return Some(w!("Segoe Fluent Icons"));
            }
            exists = BOOL(0);
            if col
                .FindFamilyName(w!("Segoe MDL2 Assets"), &mut idx, &mut exists)
                .is_ok()
                && exists.as_bool()
            {
                return Some(w!("Segoe MDL2 Assets"));
            }
        }
    }
    None
}

unsafe fn make_icon_format(
    dwrite: &IDWriteFactory,
    family: PCWSTR,
    size: f32,
) -> Result<IDWriteTextFormat, String> {
    make_format(
        dwrite,
        family,
        size,
        DWRITE_FONT_WEIGHT_NORMAL,
        DWRITE_TEXT_ALIGNMENT_CENTER,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        false,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
unsafe fn make_format(
    dwrite: &IDWriteFactory,
    family: PCWSTR,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    text_align: DWRITE_TEXT_ALIGNMENT,
    para_align: DWRITE_PARAGRAPH_ALIGNMENT,
    wrap: bool,
    ellipsis: bool,
) -> Result<IDWriteTextFormat, String> {
    let fmt = dwrite
        .CreateTextFormat(
            family,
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

unsafe fn create_round_stroke(d2d_factory: &ID2D1Factory) -> Result<ID2D1StrokeStyle, String> {
    let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 10.0,
        dashStyle: D2D1_DASH_STYLE_SOLID,
        dashOffset: 0.0,
    };
    d2d_factory
        .CreateStrokeStyle(&stroke_props, None)
        .map_err(|e| format!("CreateStrokeStyle 失败: {e}"))
}

unsafe fn create_hwnd_target(
    d2d_factory: &ID2D1Factory,
    hwnd: HWND,
    pixel_w: u32,
    pixel_h: u32,
    dpi: u32,
) -> Result<(ID2D1HwndRenderTarget, ID2D1SolidColorBrush), String> {
    let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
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
    let rt = d2d_factory
        .CreateHwndRenderTarget(&rt_props, &hwnd_props)
        .map_err(|e| format!("CreateHwndRenderTarget 失败: {e}"))?;
    rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
    let brush = rt
        .CreateSolidColorBrush(&rgb(0xFF, 0xFF, 0xFF), None)
        .map_err(|e| format!("CreateSolidColorBrush 失败: {e}"))?;
    Ok((rt, brush))
}

/// Direct2D + DirectWrite 主浮窗渲染器。
pub struct D2dRenderer {
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    stroke_round: ID2D1StrokeStyle,
    target: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    clip_layer: Option<ID2D1Layer>,
    checker_brush: Option<(bool, ID2D1BitmapBrush)>,
    formats: TextFormats,
    cached_font_scale: f32,
    gpu_thumbs: HashMap<String, (ID2D1Bitmap, bool)>,
    gpu_thumb_order: VecDeque<String>,
    lightbox_bitmap: Option<(String, ID2D1Bitmap, bool)>,
    file_exists_cache: HashMap<String, bool>,
}

impl D2dRenderer {
    pub fn new(font_scale: f32) -> Result<Self, String> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory 失败: {e}"))?;
            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory 失败: {e}"))?;
            let stroke_round = create_round_stroke(&d2d_factory)?;
            let formats = TextFormats::build(&dwrite_factory, font_scale)?;

            Ok(Self {
                d2d_factory,
                dwrite_factory,
                stroke_round,
                target: None,
                brush: None,
                clip_layer: None,
                checker_brush: None,
                formats,
                cached_font_scale: font_scale,
                gpu_thumbs: HashMap::with_capacity(MAX_GPU_THUMB_CACHE),
                gpu_thumb_order: VecDeque::with_capacity(MAX_GPU_THUMB_CACHE),
                lightbox_bitmap: None,
                file_exists_cache: HashMap::with_capacity(64),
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

    /// 复用主渲染器已有的 Direct2D / DirectWrite 工厂创建独立偏好设置渲染器，
    /// 彻底避免每次打开偏好设置重复创建工厂导致的显存池翻倍与内核句柄泄漏。
    pub fn create_pref_renderer(&self, font_scale: f32) -> Result<PrefRenderer, String> {
        PrefRenderer::from_factories(
            self.d2d_factory.clone(),
            self.dwrite_factory.clone(),
            font_scale,
        )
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

    /// 立即释放全部 GPU 位图纹理与路径存在缓存。
    pub fn clear_gpu_bitmaps(&mut self) {
        self.gpu_thumbs.clear();
        self.gpu_thumb_order.clear();
        self.lightbox_bitmap = None;
        self.file_exists_cache.clear();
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

    /// 彻底释放 DXGI 交换链、渲染目标及全部 GPU 资源。
    pub fn drop_target(&mut self) {
        self.clear_gpu_bitmaps();
        self.clip_layer = None;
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
            let (rt, brush) = create_hwnd_target(&self.d2d_factory, hwnd, pixel_w, pixel_h, dpi)?;
            let clip_layer = rt.CreateLayer(None).ok();
            self.target = Some(rt);
            self.brush = Some(brush);
            self.clip_layer = clip_layer;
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
                let col = if ((x / 8) + (y / 8)) % 2 == 0 {
                    ca
                } else {
                    cb
                };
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
            if let Ok(bmp) =
                rt.CreateBitmap(size, Some(tile.as_ptr() as *const _), TILE * 4, &bmp_props)
            {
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
        self.gpu_thumbs
            .insert(id.to_string(), (bmp, pixels.has_alpha));
        self.gpu_thumb_order.push_back(id.to_string());
    }

    /// 渲染完整一帧（遭遇 `D2DERR_RECREATE_TARGET` 自动自愈重绘）。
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

            let (visible_img_ids, visible_file_paths): (Vec<String>, Vec<String>) = {
                let vlist = state.virtual_list(cfg);
                let mut imgs = Vec::new();
                let mut files = Vec::new();
                for c in &vlist.visible_cards {
                    if let Some(it) = state.items.get(c.index) {
                        match it.clip_type {
                            ClipType::Image => imgs.push(it.id.clone()),
                            ClipType::Files => {
                                for fp in parse_files_json(&it.value).into_iter().take(4) {
                                    if !self.file_exists_cache.contains_key(&fp) {
                                        files.push(fp);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                (imgs, files)
            };
            if self.file_exists_cache.len() > 256 {
                self.file_exists_cache.clear();
            }
            for fp in visible_file_paths {
                let exists = if fp.starts_with(r"\\") {
                    true
                } else {
                    Path::new(&fp).exists()
                };
                self.file_exists_cache.insert(fp, exists);
            }
            for id in visible_img_ids {
                if !self.gpu_thumbs.contains_key(&id) {
                    if let Some(px) = pixel_cache.get(&id).cloned() {
                        self.ensure_gpu_thumb(&id, &px);
                    } else {
                        needs_thumb_reload = true;
                    }
                }
            }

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
                                self.lightbox_bitmap =
                                    Some((lb.item.id.clone(), bmp, px.has_alpha));
                            }
                        }
                    }
                }
            } else if self.lightbox_bitmap.is_some() {
                self.lightbox_bitmap = None;
            }

            let hr = self.draw_frame(state, cfg, palette, now_tick_ms, dpi_scale);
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

            // 0. 顶部极简拖拽把手条（扩大后的 20 DIP 拖拽区视觉锚点）
            let grip_w = 36.0_f32;
            let grip_h = 3.5_f32;
            let grip_rect = RectF::from_xywh(
                (metrics.width - grip_w) * 0.5,
                (metrics.search_rect.top - grip_h) * 0.5,
                grip_w,
                grip_h,
            );
            brush.SetColor(&if p.is_dark {
                rgba(0x94, 0xA3, 0xB8, 0.28)
            } else {
                rgba(0x94, 0xA3, 0xB8, 0.42)
            });
            rt.FillRoundedRectangle(&grip_rect.to_rounded(grip_h * 0.5), brush);

            // 1. 顶部搜索框
            self.draw_search_bar(rt, brush, &metrics, state, p);

            // 2. 分类页签 + 右上角 2 枚精工圆角按钮（Pin + Settings）
            self.draw_tab_row(rt, brush, &metrics, state, cfg, p);

            // 3. 虚拟滚动自适应气泡列表（上下留 4px 柔光与微影安全边）
            let clip_top = (metrics.list_rect.top - 4.0).max(metrics.tab_row_y + 24.0);
            let clip_bottom = (metrics.list_rect.bottom + 4.0).min(metrics.height - 2.0);
            let clip_list = RectF::new(0.0, clip_top, metrics.width, clip_bottom).to_d2d();
            rt.PushAxisAlignedClip(&clip_list, D2D1_ANTIALIAS_MODE_ALIASED);

            if state.items.is_empty() {
                self.draw_empty_state(rt, brush, metrics.list_rect, state, p);
            } else {
                for card in &vlist.visible_cards {
                    if let Some(item) = state.items.get(card.index) {
                        self.draw_card(
                            rt,
                            brush,
                            &metrics,
                            card,
                            item,
                            state,
                            cfg,
                            p,
                            now_parts,
                            dpi_scale,
                        );
                    }
                }
            }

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

            // 4. 弹窗与浮层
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

            // 5. 底部轻提示胶囊 Toast
            if let Some(toast) = &state.toast {
                if now_tick_ms < toast.expire_tick_ms {
                    self.draw_toast(rt, brush, metrics.width, metrics.height, &toast.message, p);
                }
            }

            // 6. 深色模式下保留极细提亮外边；浅色模式直接由 Win11 DWM 柔和投影勾勒，彻底杜绝灰色选中外框感
            if p.is_dark {
                brush.SetColor(&p.window_border);
                let outer = RectF::new(0.5, 0.5, metrics.width - 0.5, metrics.height - 0.5);
                rt.DrawRoundedRectangle(&outer.to_rounded(8.0), brush, 1.0, None::<&ID2D1StrokeStyle>);
            }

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
        let focused = state.search_focused && !state.has_blocking_overlay();
        let hovered = !state.has_blocking_overlay()
            && (state.search_edit_hovered
                || matches!(state.hovered, HitZone::SearchBox | HitZone::SearchClear));
        let radius = m.search_radius;

        if p.is_fluent && !focused {
            brush.SetColor(&p.card_shadow_near);
            rt.FillRoundedRectangle(&m.search_rect.offset(0.0, 1.0).to_rounded(radius), brush);
        }

        if focused {
            let ring_r = m.search_rect.expand(1.2, 1.2);
            brush.SetColor(&p.focus_ring);
            rt.DrawRoundedRectangle(
                &ring_r.to_rounded(radius + 1.2),
                brush,
                2.2,
                None::<&ID2D1StrokeStyle>,
            );
        }

        brush.SetColor(&p.search_bg);
        rt.FillRoundedRectangle(&m.search_rect.to_rounded(radius), brush);

        brush.SetColor(if focused {
            &p.search_focus_border
        } else if hovered {
            &p.card_hover_border
        } else {
            &p.search_border
        });
        rt.DrawRoundedRectangle(
            &m.search_rect
                .inset(0.5, 0.5)
                .to_rounded((radius - 0.5).max(0.5)),
            brush,
            1.0,
            None::<&ID2D1StrokeStyle>,
        );

        // 左侧搜索图标（优先 Segoe Fluent Icons）
        brush.SetColor(&p.text_muted);
        if let Some(icon_fmt) = &self.formats.icon_sm {
            draw_glyph(rt, GLYPH_SEARCH, icon_fmt, m.search_icon_rect, brush);
        } else {
            draw_icon_search_vec(rt, brush, &self.stroke_round, m.search_icon_rect);
        }

        // 浮层遮挡原生 EDIT 时同步绘制占位词或输入词
        if state.has_blocking_overlay() {
            let display = if state.query.is_empty() {
                "搜索"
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

        // 右侧清空按钮
        if !state.query.is_empty() {
            let clear_hov = state.hovered == HitZone::SearchClear;
            let clear_prs = state.pressed == HitZone::SearchClear;
            let cx = m.search_clear_rect.center_x();
            let cy = m.search_clear_rect.center_y();
            brush.SetColor(if clear_prs {
                &p.text_primary
            } else if clear_hov {
                &p.text_secondary
            } else {
                &p.text_muted
            });
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(cx, cy),
                    radiusX: 7.5,
                    radiusY: 7.5,
                },
                brush,
            );
            brush.SetColor(&p.search_bg);
            if let Some(icon_fmt) = &self.formats.icon_sm {
                draw_glyph(rt, GLYPH_CLEAR, icon_fmt, m.search_clear_rect, brush);
            } else {
                let d = 2.6_f32;
                rt.DrawLine(
                    pt(cx - d, cy - d),
                    pt(cx + d, cy + d),
                    brush,
                    1.25,
                    &self.stroke_round,
                );
                rt.DrawLine(
                    pt(cx + d, cy - d),
                    pt(cx - d, cy + d),
                    brush,
                    1.25,
                    &self.stroke_round,
                );
            }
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
        if p.is_fluent {
            // 方案 B：软灰槽内 5 等分 + 纯白浮雕滑块
            brush.SetColor(&p.segment_track_bg);
            rt.FillRoundedRectangle(&m.segment_track_rect.to_rounded(8.0), brush);

            for (tab, rect) in m.tab_rects {
                let active = state.tab == tab;
                let hovered = state.hovered == HitZone::Tab(tab);
                if active {
                    brush.SetColor(&p.card_shadow_near);
                    rt.FillRoundedRectangle(&rect.offset(0.0, 1.0).to_rounded(6.0), brush);
                    brush.SetColor(&p.segment_thumb_bg);
                    rt.FillRoundedRectangle(&rect.to_rounded(6.0), brush);
                    brush.SetColor(&p.segment_thumb_border);
                    rt.DrawRoundedRectangle(
                        &rect.inset(0.5, 0.5).to_rounded(5.5),
                        brush,
                        1.0,
                        None::<&ID2D1StrokeStyle>,
                    );
                    brush.SetColor(&p.segment_thumb_text);
                    draw_str(rt, tab.label_zh(), &self.formats.tab_bold, rect, brush);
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
                    draw_str(rt, tab.label_zh(), &self.formats.tab, rect, brush);
                }
            }
        } else {
            // 方案 A：紧凑主题蓝胶囊选中态
            for (tab, rect) in m.tab_rects {
                let active = state.tab == tab;
                let hovered = state.hovered == HitZone::Tab(tab);
                if active {
                    brush.SetColor(&rgba(0x16, 0x77, 0xFF, 0.24));
                    rt.FillRoundedRectangle(&rect.offset(0.0, 1.0).to_rounded(5.0), brush);
                    brush.SetColor(&p.segment_thumb_bg);
                    rt.FillRoundedRectangle(&rect.to_rounded(5.0), brush);
                    brush.SetColor(&p.segment_thumb_text);
                    draw_str(rt, tab.label_zh(), &self.formats.tab_bold, rect, brush);
                } else if hovered {
                    brush.SetColor(&p.pill_hover_bg);
                    rt.FillRoundedRectangle(&rect.to_rounded(5.0), brush);
                    brush.SetColor(&p.accent);
                    draw_str(rt, tab.label_zh(), &self.formats.tab, rect, brush);
                } else {
                    brush.SetColor(&p.text_primary);
                    draw_str(rt, tab.label_zh(), &self.formats.tab, rect, brush);
                }
            }
        }

        // 右上角严格 2 枚 28×28 精工圆角按钮：Pin 图钉 + 圆角六边形螺母设置
        let pin_hov = state.hovered == HitZone::PinButton;
        let pin_prs = state.pressed == HitZone::PinButton;
        self.draw_top_icon_button(rt, brush, m.pin_btn_rect, pin_hov, pin_prs, cfg.pinned, p);
        brush.SetColor(if cfg.pinned || pin_hov {
            &p.accent
        } else {
            &p.text_secondary
        });
        draw_icon_pin(
            &self.d2d_factory,
            rt,
            brush,
            &self.stroke_round,
            m.pin_btn_rect.inset(5.5, 5.5),
            cfg.pinned,
        );

        let set_hov = state.hovered == HitZone::SettingsButton;
        let set_prs = state.pressed == HitZone::SettingsButton;
        self.draw_top_icon_button(rt, brush, m.settings_btn_rect, set_hov, set_prs, false, p);
        brush.SetColor(if set_hov || set_prs {
            &p.accent
        } else {
            &p.text_secondary
        });
        draw_icon_hex_nut(
            &self.d2d_factory,
            rt,
            brush,
            &self.stroke_round,
            m.settings_btn_rect.inset(5.5, 5.5),
        );
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_top_icon_button(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        rect: RectF,
        hovered: bool,
        pressed: bool,
        active: bool,
        p: &ThemePalette,
    ) {
        if active {
            brush.SetColor(&p.accent_soft_bg);
            rt.FillRoundedRectangle(&rect.to_rounded(7.0), brush);
            brush.SetColor(&p.accent_soft_border);
            rt.DrawRoundedRectangle(
                &rect.inset(0.5, 0.5).to_rounded(6.5),
                brush,
                1.0,
                None::<&ID2D1StrokeStyle>,
            );
        } else if p.is_fluent {
            if !pressed {
                brush.SetColor(&p.card_shadow_near);
                rt.FillRoundedRectangle(&rect.offset(0.0, 1.0).to_rounded(7.0), brush);
            }
            brush.SetColor(if pressed {
                &p.btn_pressed_bg
            } else if hovered {
                &p.btn_hover_bg
            } else {
                &p.btn_bg
            });
            rt.FillRoundedRectangle(&rect.to_rounded(7.0), brush);
            brush.SetColor(&p.btn_border);
            rt.DrawRoundedRectangle(
                &rect.inset(0.5, 0.5).to_rounded(6.5),
                brush,
                1.0,
                None::<&ID2D1StrokeStyle>,
            );
        } else if pressed {
            brush.SetColor(&p.btn_pressed_bg);
            rt.FillRoundedRectangle(&rect.to_rounded(7.0), brush);
        } else if hovered {
            brush.SetColor(&p.btn_hover_bg);
            rt.FillRoundedRectangle(&rect.to_rounded(7.0), brush);
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_card(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        metrics: &LayoutMetrics,
        card: &CardGeometry,
        item: &ClipItem,
        state: &UiState,
        cfg: &AppConfig,
        p: &ThemePalette,
        now_parts: (i32, u32, u32, u32, u32, u32),
        dpi_scale: f32,
    ) {
        let radius = metrics.card_radius;
        let is_selected = state.selected_index == Some(card.index);
        let is_card_hovered = matches!(
            state.hovered,
            HitZone::Card(i)
                | HitZone::CardCopy(i)
                | HitZone::CardPreview(i)
                | HitZone::CardFavorite(i)
                | HitZone::CardDelete(i)
                if i == card.index
        );

        // 1. 柔和双层微影（far + near）
        brush.SetColor(&p.card_shadow_far);
        rt.FillRoundedRectangle(
            &card.rect.offset(0.0, 2.0).expand(0.5, 0.5).to_rounded(radius + 1.0),
            brush,
        );
        brush.SetColor(&p.card_shadow_near);
        rt.FillRoundedRectangle(&card.rect.offset(0.0, 1.0).to_rounded(radius), brush);

        // 2. 方案 A 选中态柔和 2px focus_ring 外晕
        if is_selected && !p.is_fluent {
            let ring_r = card.rect.expand(1.2, 1.2);
            brush.SetColor(&p.focus_ring);
            rt.DrawRoundedRectangle(
                &ring_r.to_rounded(radius + 1.2),
                brush,
                2.2,
                None::<&ID2D1StrokeStyle>,
            );
        }

        // 3. 卡片底色与 1px 细腻边框
        brush.SetColor(if is_selected {
            &p.card_selected_bg
        } else if is_card_hovered {
            &p.card_hover
        } else {
            &p.card_bg
        });
        rt.FillRoundedRectangle(&card.rect.to_rounded(radius), brush);

        brush.SetColor(if is_selected {
            &p.card_selected_border
        } else if is_card_hovered {
            &p.card_hover_border
        } else {
            &p.card_border
        });
        rt.DrawRoundedRectangle(
            &card
                .rect
                .inset(0.5, 0.5)
                .to_rounded((radius - 0.5).max(0.5)),
            brush,
            1.0,
            None::<&ID2D1StrokeStyle>,
        );

        // 4. 方案 B 选中态左侧 3px 圆角主题蓝指示条
        if is_selected && p.is_fluent {
            let inset_v = (card.rect.height() * 0.18).clamp(8.0, 22.0);
            let bar = RectF::new(
                card.rect.left + 2.5,
                card.rect.top + inset_v,
                card.rect.left + 5.5,
                (card.rect.bottom - inset_v).max(card.rect.top + inset_v + 8.0),
            );
            brush.SetColor(&p.accent);
            rt.FillRoundedRectangle(&bar.to_rounded(1.5), brush);
        }

        // 5. 卡片顶栏元信息（位置与宽度完全固定，绝不随悬停改变 -> 0px 零跳动）
        let type_label = display_type_label(item);
        let meta_summary = display_meta_summary(item);
        let rel_time = relative_time_zh(&item.create_time, now_parts);
        let meta_line = if meta_summary.is_empty() {
            format!("{type_label}  {rel_time}")
        } else {
            format!("{type_label}  {meta_summary}  {rel_time}")
        };
        brush.SetColor(&p.text_secondary);
        draw_str(rt, &meta_line, &self.formats.meta, card.header_rect, brush);

        // 6. 固定备注行（如有备注，始终固定显示于顶栏与正文之间，悬停 0px 零跳动）
        if let Some(note_r) = card.note_rect {
            let icon_r = RectF::from_xywh(note_r.left, note_r.center_y() - 6.0, 12.0, 12.0);
            brush.SetColor(&p.accent);
            if let Some(icon_fmt) = &self.formats.icon_sm {
                draw_glyph(rt, GLYPH_NOTE, icon_fmt, icon_r, brush);
            } else {
                draw_icon_note_vec(&self.d2d_factory, rt, brush, &self.stroke_round, icon_r);
            }
            let text_r = RectF::new(note_r.left + 16.0, note_r.top, note_r.right, note_r.bottom);
            draw_str(rt, item.note.trim(), &self.formats.meta_medium, text_r, brush);
        }

        // 7. 卡片正文 Body
        let max_lines = (cfg.max_preview_lines as usize).clamp(2, 5);
        match item.clip_type {
            ClipType::Image => {
                self.draw_image_card_body(rt, brush, card.body_rect, item, p, dpi_scale);
            }
            ClipType::Files => {
                self.draw_files_card_body(rt, brush, card.body_rect, item, p);
            }
            ClipType::Text | ClipType::Html | ClipType::Rtf => {
                if item.subtype == "color" {
                    if let Some((r, g, b)) = parse_hex_color(&item.value) {
                        self.draw_color_card_body(
                            rt,
                            brush,
                            card.body_rect,
                            item.value.trim(),
                            (r, g, b),
                            p,
                        );
                    } else {
                        let preview = card_preview_text(item);
                        brush.SetColor(&p.text_primary);
                        self.draw_text_card_body(rt, brush, &preview, card.body_rect, max_lines);
                    }
                } else {
                    let preview = card_preview_text(item);
                    brush.SetColor(&p.text_primary);
                    self.draw_text_card_body(rt, brush, &preview, card.body_rect, max_lines);
                }
            }
        }

        // 8. 绝对定位悬浮微胶囊操作条（悬停或选中时浮于右上角；非悬停时仅收藏条目显示金色星标）
        let show_capsule = is_card_hovered || is_selected;
        if show_capsule {
            self.draw_card_action_capsule(rt, brush, card, item, state, p);
        } else if item.favorite {
            brush.SetColor(&p.favorite);
            if let Some(icon_fmt) = &self.formats.icon_sm {
                draw_glyph(rt, GLYPH_STAR_FILL, icon_fmt, card.fav_indicator_rect, brush);
            } else {
                draw_icon_star_vec(
                    &self.d2d_factory,
                    rt,
                    brush,
                    &self.stroke_round,
                    card.fav_indicator_rect,
                    true,
                );
            }
        }
    }

    unsafe fn draw_card_action_capsule(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        card: &CardGeometry,
        item: &ClipItem,
        state: &UiState,
        p: &ThemePalette,
    ) {
        let bar = card.action_bar_rect;
        // 微胶囊柔影 + 实底 + 细描边
        brush.SetColor(&p.card_shadow_near);
        rt.FillRoundedRectangle(&bar.offset(0.0, 2.0).to_rounded(7.0), brush);
        brush.SetColor(&p.action_bar_bg);
        rt.FillRoundedRectangle(&bar.to_rounded(7.0), brush);
        brush.SetColor(&p.action_bar_border);
        rt.DrawRoundedRectangle(
            &bar.inset(0.5, 0.5).to_rounded(6.5),
            brush,
            1.0,
            None::<&ID2D1StrokeStyle>,
        );

        // 复制按钮
        let hc = state.hovered == HitZone::CardCopy(card.index);
        let pc = state.pressed == HitZone::CardCopy(card.index);
        if pc {
            brush.SetColor(&p.btn_pressed_bg);
            rt.FillRoundedRectangle(&card.btn_copy.to_rounded(5.0), brush);
        } else if hc {
            brush.SetColor(&p.accent_soft_bg);
            rt.FillRoundedRectangle(&card.btn_copy.to_rounded(5.0), brush);
        }
        brush.SetColor(if pc {
            &p.accent_pressed
        } else if hc {
            &p.accent
        } else {
            &p.text_secondary
        });
        if let Some(icon_fmt) = &self.formats.icon_sm {
            draw_glyph(rt, GLYPH_COPY, icon_fmt, card.btn_copy, brush);
        } else {
            draw_icon_copy_vec(rt, brush, &self.stroke_round, card.btn_copy.inset(4.0, 4.0), p.action_bar_bg);
        }

        // 可选眼睛预览按钮
        if let Some(btn_preview) = card.btn_preview {
            let hp = state.hovered == HitZone::CardPreview(card.index);
            let pp = state.pressed == HitZone::CardPreview(card.index);
            if pp {
                brush.SetColor(&p.btn_pressed_bg);
                rt.FillRoundedRectangle(&btn_preview.to_rounded(5.0), brush);
            } else if hp {
                brush.SetColor(&p.accent_soft_bg);
                rt.FillRoundedRectangle(&btn_preview.to_rounded(5.0), brush);
            }
            brush.SetColor(if pp {
                &p.accent_pressed
            } else if hp {
                &p.accent
            } else {
                &p.text_secondary
            });
            if let Some(icon_fmt) = &self.formats.icon_sm {
                draw_glyph(rt, GLYPH_PREVIEW, icon_fmt, btn_preview, brush);
            } else {
                draw_icon_eye_vec(rt, brush, &self.stroke_round, btn_preview.inset(4.0, 4.0));
            }
        }

        // 收藏按钮
        let hf = state.hovered == HitZone::CardFavorite(card.index);
        let pf = state.pressed == HitZone::CardFavorite(card.index);
        if pf || hf {
            brush.SetColor(&p.favorite_soft_bg);
            rt.FillRoundedRectangle(&card.btn_favorite.to_rounded(5.0), brush);
        }
        brush.SetColor(if item.favorite || hf || pf {
            &p.favorite
        } else {
            &p.text_secondary
        });
        if let Some(icon_fmt) = &self.formats.icon_sm {
            let g = if item.favorite {
                GLYPH_STAR_FILL
            } else {
                GLYPH_STAR_EMPTY
            };
            draw_glyph(rt, g, icon_fmt, card.btn_favorite, brush);
        } else {
            draw_icon_star_vec(
                &self.d2d_factory,
                rt,
                brush,
                &self.stroke_round,
                card.btn_favorite.inset(4.0, 4.0),
                item.favorite,
            );
        }

        // 删除按钮
        let hd = state.hovered == HitZone::CardDelete(card.index);
        let pd = state.pressed == HitZone::CardDelete(card.index);
        if pd || hd {
            brush.SetColor(&p.danger_soft_bg);
            rt.FillRoundedRectangle(&card.btn_delete.to_rounded(5.0), brush);
        }
        brush.SetColor(if pd {
            &p.danger_pressed
        } else if hd {
            &p.danger
        } else {
            &p.text_secondary
        });
        if let Some(icon_fmt) = &self.formats.icon_sm {
            draw_glyph(rt, GLYPH_DELETE, icon_fmt, card.btn_delete, brush);
        } else {
            draw_icon_trash_vec(
                &self.d2d_factory,
                rt,
                brush,
                &self.stroke_round,
                card.btn_delete.inset(4.0, 4.0),
            );
        }
    }

    unsafe fn draw_color_card_body(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        body_rect: RectF,
        value: &str,
        rgb_val: (u8, u8, u8),
        p: &ThemePalette,
    ) {
        let (r, g, b) = rgb_val;
        let cx = body_rect.left + 10.0;
        let cy = body_rect.center_y();

        brush.SetColor(&rgba(r, g, b, 0.35));
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: pt(cx, cy),
                radiusX: 10.0,
                radiusY: 10.0,
            },
            brush,
        );
        brush.SetColor(&rgb(r, g, b));
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: pt(cx, cy),
                radiusX: 7.0,
                radiusY: 7.0,
            },
            brush,
        );

        let text_r = RectF::new(
            body_rect.left + 28.0,
            body_rect.top,
            body_rect.right,
            body_rect.bottom,
        );
        brush.SetColor(&p.text_primary);
        draw_str(rt, value, &self.formats.body_single, text_r, brush);
    }

    unsafe fn draw_files_card_body(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        body_rect: RectF,
        item: &ClipItem,
        p: &ThemePalette,
    ) {
        let files = parse_files_json(&item.value);
        if files.is_empty() {
            brush.SetColor(&p.text_primary);
            self.draw_text_card_body(rt, brush, &item.value, body_rect, 3);
            return;
        }
        let max_rows = files.len().min(3);
        let row_h = (body_rect.height() / (max_rows as f32)).clamp(18.0, 24.0);
        for (i, path) in files.iter().take(max_rows).enumerate() {
            let y = body_rect.top + (i as f32) * row_h;
            if y + 12.0 > body_rect.bottom + 1.0 {
                break;
            }
            let exists = self.file_exists_cache.get(path).copied().unwrap_or(true);
            let name = Path::new(path)
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(path.as_str());

            let icon_r = RectF::from_xywh(body_rect.left, y + (row_h - 14.0) * 0.5, 14.0, 14.0);
            brush.SetColor(if exists {
                &p.text_secondary
            } else {
                &p.danger
            });
            if let Some(icon_fmt) = &self.formats.icon_sm {
                draw_glyph(rt, GLYPH_FILE, icon_fmt, icon_r, brush);
            } else {
                draw_icon_file_vec(&self.d2d_factory, rt, brush, &self.stroke_round, icon_r);
            }

            let text_r = RectF::new(
                body_rect.left + 19.0,
                y,
                body_rect.right,
                (y + row_h).min(body_rect.bottom),
            );
            let max_w = text_r.width().max(1.0);
            let max_h = text_r.height().max(1.0);
            brush.SetColor(if exists { &p.text_primary } else { &p.danger });

            let utf16: Vec<u16> = name.encode_utf16().collect();
            if let Ok(tlayout) = self.dwrite_factory.CreateTextLayout(
                &utf16,
                &self.formats.body_single,
                max_w,
                max_h,
            ) {
                rt.DrawTextLayout(
                    pt(text_r.left, text_r.top),
                    &tlayout,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
                if !exists {
                    let mut tm = DWRITE_TEXT_METRICS::default();
                    let strike_w = if tlayout.GetMetrics(&mut tm).is_ok() {
                        tm.width.min(max_w)
                    } else {
                        max_w
                    };
                    let mid_y = text_r.center_y();
                    rt.DrawLine(
                        pt(text_r.left, mid_y),
                        pt(text_r.left + strike_w, mid_y),
                        brush,
                        1.0,
                        None::<&ID2D1StrokeStyle>,
                    );
                }
            } else {
                draw_str(rt, name, &self.formats.body_single, text_r, brush);
            }
        }
    }

    /// 精确截断文本至 `max_lines` 行并在末尾补 `…`，绝不拦腰裁半截字。
    unsafe fn draw_text_card_body(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        text: &str,
        rect: RectF,
        max_lines: usize,
    ) {
        if text.is_empty() || rect.width() <= 1.0 || rect.height() <= 1.0 {
            return;
        }
        let line_cap = max_lines.clamp(1, 5);
        let sample: String = text.chars().take(420).collect();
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
                    if fit_lines >= line_cap || (fit_lines > 0 && used_h + lm.height > max_h + 1.0)
                    {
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

    unsafe fn draw_rounded_bitmap(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        bmp: &ID2D1Bitmap,
        draw_r: RectF,
        src_rect: Option<D2D_RECT_F>,
        has_alpha: bool,
        radius: f32,
        p: &ThemePalette,
    ) {
        let dst = draw_r.to_d2d();
        let src_ptr = src_rect.as_ref().map(|r| r as *const D2D_RECT_F);

        if let (Some(layer), Ok(rrect_geo)) = (
            self.clip_layer.as_ref(),
            self.d2d_factory
                .CreateRoundedRectangleGeometry(&draw_r.to_rounded(radius)),
        ) {
            let mask: ID2D1Geometry = rrect_geo.into();
            let params = D2D1_LAYER_PARAMETERS {
                contentBounds: dst,
                geometricMask: ManuallyDrop::new(Some(mask)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2 {
                    M11: 1.0,
                    M12: 0.0,
                    M21: 0.0,
                    M22: 1.0,
                    M31: 0.0,
                    M32: 0.0,
                },
                opacity: 1.0,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            rt.PushLayer(&params, layer);
            if has_alpha {
                self.draw_checkerboard(rt, brush, draw_r, p);
            }
            rt.DrawBitmap(
                bmp,
                Some(&dst),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                src_ptr,
            );
            rt.PopLayer();
            let _ = ManuallyDrop::into_inner(params.geometricMask);
            let _ = ManuallyDrop::into_inner(params.opacityBrush);
        } else {
            if has_alpha {
                self.draw_checkerboard(rt, brush, draw_r, p);
            }
            rt.DrawBitmap(
                bmp,
                Some(&dst),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                src_ptr,
            );
        }

        brush.SetColor(&p.image_border);
        rt.DrawRoundedRectangle(
            &draw_r.inset(0.5, 0.5).to_rounded((radius - 0.5).max(0.5)),
            brush,
            1.0,
            None::<&ID2D1StrokeStyle>,
        );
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
        let img_bounds = if p.is_fluent {
            // 方案 B：柔和浅灰圆角画廊托底框
            brush.SetColor(&p.image_stage_bg);
            rt.FillRoundedRectangle(&body_rect.to_rounded(7.0), brush);
            brush.SetColor(&p.divider);
            rt.DrawRoundedRectangle(
                &body_rect.inset(0.5, 0.5).to_rounded(6.5),
                brush,
                1.0,
                None::<&ID2D1StrokeStyle>,
            );
            body_rect.inset(6.0, 6.0)
        } else {
            body_rect
        };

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
                let draw_w = natural_w_dip.min(img_bounds.width()).max(1.0);
                let draw_h = img_bounds
                    .height()
                    .min(draw_w * (natural_h_dip / natural_w_dip))
                    .max(1.0);
                let dx = if p.is_fluent {
                    img_bounds.left + (img_bounds.width() - draw_w) * 0.5
                } else {
                    img_bounds.left
                };
                let dy = img_bounds.top + (img_bounds.height() - draw_h) * 0.5;
                let draw_r = snap_rect_px(RectF::from_xywh(dx, dy, draw_w, draw_h), s);
                let src_h = ((px_sz.width as f32) * (draw_r.height() / draw_r.width().max(1.0)))
                    .clamp(1.0, px_sz.height as f32);
                let src = RectF::new(0.0, 0.0, px_sz.width as f32, src_h).to_d2d();

                self.draw_rounded_bitmap(rt, brush, bmp, draw_r, Some(src), *has_alpha, 5.0, p);

                let tag_w = 34.0_f32;
                let tag_h = 17.0_f32;
                if draw_r.width() >= tag_w + 10.0 && draw_r.height() >= tag_h + 8.0 {
                    let tag_r = RectF::from_xywh(
                        draw_r.right - tag_w - 5.0,
                        draw_r.top + 5.0,
                        tag_w,
                        tag_h,
                    );
                    brush.SetColor(&rgba(0x0F, 0x17, 0x2A, 0.72));
                    rt.FillRoundedRectangle(&tag_r.to_rounded(4.0), brush);
                    brush.SetColor(&rgb(0xFF, 0xFF, 0xFF));
                    draw_str(rt, "长图", &self.formats.badge, tag_r, brush);
                }
            } else {
                let draw_r = if p.is_fluent {
                    fit_image_rect(img_bounds, px_sz.width, px_sz.height, dpi_scale)
                } else {
                    fit_image_rect_left(img_bounds, px_sz.width, px_sz.height, dpi_scale)
                };
                self.draw_rounded_bitmap(rt, brush, bmp, draw_r, None, *has_alpha, 5.0, p);
            }
        } else {
            let placeholder = if orig_ratio > 2.2 {
                img_bounds
            } else if item.width > 0 && item.height > 0 {
                if p.is_fluent {
                    fit_image_rect(img_bounds, item.width as u32, item.height as u32, dpi_scale)
                } else {
                    fit_image_rect_left(
                        img_bounds,
                        item.width as u32,
                        item.height as u32,
                        dpi_scale,
                    )
                }
            } else {
                img_bounds
            };
            brush.SetColor(&p.pill_subtle_bg);
            rt.FillRoundedRectangle(&placeholder.to_rounded(5.0), brush);
            brush.SetColor(&p.text_muted);
            draw_str(
                rt,
                "加载中...",
                &self.formats.caption_center,
                placeholder,
                brush,
            );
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
        let pressed = state.pressed;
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

        let panel_rr = layout.panel_rect.to_rounded(10.0);
        brush.SetColor(&p.surface_elevated);
        rt.FillRoundedRectangle(&panel_rr, brush);
        brush.SetColor(&p.card_border);
        rt.DrawRoundedRectangle(&panel_rr, brush, 1.0, None::<&ID2D1StrokeStyle>);

        brush.SetColor(&p.divider);
        rt.DrawLine(
            pt(layout.toolbar_rect.left, layout.toolbar_rect.bottom),
            pt(layout.toolbar_rect.right, layout.toolbar_rect.bottom),
            brush,
            1.0,
            None::<&ID2D1StrokeStyle>,
        );

        let meta = display_meta_summary(&lb.item);
        let zoom_s = lb.zoom_label();
        let info = if layout.panel_rect.width() < 410.0 && lb.item.clip_type == ClipType::Image {
            if lb.item.width > 0 && lb.item.height > 0 && !zoom_s.is_empty() {
                format!("{}×{}  {}", lb.item.width, lb.item.height, zoom_s)
            } else if !meta.is_empty() {
                meta
            } else {
                display_type_label(&lb.item)
            }
        } else {
            let mut s = display_type_label(&lb.item);
            if !meta.is_empty() {
                s.push_str("  ");
                s.push_str(&meta);
            }
            if !zoom_s.is_empty() {
                s.push_str("  ");
                s.push_str(&zoom_s);
            }
            s
        };
        brush.SetColor(&p.text_secondary);
        draw_str(rt, &info, &self.formats.meta, layout.info_rect, brush);

        let is_fit = lb.is_zoom_fit();
        let is_actual = lb.is_zoom_actual();
        for &(action, label, rect, is_primary) in &layout.buttons {
            let is_hov = hovered == HitZone::LightboxAction(action);
            let is_prs = pressed == HitZone::LightboxAction(action);
            let is_active_zoom = (action == LightboxAction::ZoomFit && is_fit)
                || (action == LightboxAction::ZoomActual && is_actual);

            if is_primary {
                brush.SetColor(if is_prs {
                    &p.accent_pressed
                } else if is_hov {
                    &p.accent_hover
                } else {
                    &p.accent
                });
                rt.FillRoundedRectangle(&rect.to_rounded(6.0), brush);
                brush.SetColor(&p.accent_text_on_fill);
            } else if is_active_zoom {
                brush.SetColor(&p.accent_soft_bg);
                rt.FillRoundedRectangle(&rect.to_rounded(6.0), brush);
                brush.SetColor(&p.accent_soft_border);
                rt.DrawRoundedRectangle(
                    &rect.inset(0.5, 0.5).to_rounded(5.5),
                    brush,
                    1.0,
                    None::<&ID2D1StrokeStyle>,
                );
                brush.SetColor(&p.accent);
            } else {
                brush.SetColor(if is_prs {
                    &p.btn_pressed_bg
                } else if is_hov {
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

        let clip_c = layout.canvas_rect.to_d2d();
        rt.PushAxisAlignedClip(&clip_c, D2D1_ANTIALIAS_MODE_ALIASED);

        match &mut lb.content {
            LightboxContent::Image {
                loading, error, ..
            } => {
                if *loading {
                    brush.SetColor(&p.text_muted);
                    draw_str(
                        rt,
                        "正在解码高清原图...",
                        &self.formats.caption_center,
                        layout.canvas_rect,
                        brush,
                    );
                } else if let Some(err_msg) = error {
                    brush.SetColor(&p.danger);
                    draw_str(
                        rt,
                        err_msg,
                        &self.formats.caption_center,
                        layout.canvas_rect,
                        brush,
                    );
                } else if let Some(draw_r) =
                    lb.compute_image_draw_rect(layout.canvas_rect, dpi_scale)
                {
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
                let mut utf16: Vec<u16> =
                    full_text.encode_utf16().take(MAX_PREVIEW_U16 + 1).collect();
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
                    let max_scroll =
                        (*content_height - layout.text_rect.height() + 24.0).max(0.0);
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
                        let thumb_h =
                            ((layout.text_rect.height() / (*content_height + 24.0)) * track_h)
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

        // 双层柔和跌落阴影
        brush.SetColor(&rgba(0x0F, 0x17, 0x2A, if p.is_dark { 0.42 } else { 0.10 }));
        rt.FillRoundedRectangle(
            &layout.menu_rect.offset(0.0, 5.0).expand(2.0, 2.0).to_rounded(11.0),
            brush,
        );
        brush.SetColor(&rgba(0x0F, 0x17, 0x2A, if p.is_dark { 0.30 } else { 0.08 }));
        rt.FillRoundedRectangle(&layout.menu_rect.offset(0.0, 2.0).to_rounded(9.0), brush);

        let rr = layout.menu_rect.to_rounded(9.0);
        brush.SetColor(&p.surface_elevated);
        rt.FillRoundedRectangle(&rr, brush);
        brush.SetColor(&p.window_border);
        rt.DrawRoundedRectangle(&rr, brush, 1.0, None::<&ID2D1StrokeStyle>);

        if let Some(sep_y) = layout.separator_y {
            brush.SetColor(&p.divider);
            rt.DrawLine(
                pt(layout.menu_rect.left + 10.0, sep_y),
                pt(layout.menu_rect.right - 10.0, sep_y),
                brush,
                1.0,
                None::<&ID2D1StrokeStyle>,
            );
        }

        let item_is_fav = state
            .items
            .get(menu.item_index)
            .is_some_and(|it| it.favorite);

        for ((action, label, is_danger), (_, rect)) in
            menu.entries.iter().zip(layout.item_rects.iter())
        {
            let hov = state.hovered == HitZone::ContextMenuItem(*action);
            if hov {
                brush.SetColor(if *is_danger {
                    &p.danger_soft_bg
                } else {
                    &p.pill_hover_bg
                });
                rt.FillRoundedRectangle(&rect.to_rounded(6.0), brush);
            }

            let icon_r = RectF::from_xywh(rect.left + 8.0, rect.center_y() - 7.0, 14.0, 14.0);
            brush.SetColor(if *is_danger {
                &p.danger
            } else if *action == ContextMenuAction::ToggleFavorite && item_is_fav {
                &p.favorite
            } else {
                &p.text_secondary
            });
            self.draw_context_menu_icon(rt, brush, *action, item_is_fav, icon_r);

            brush.SetColor(if *is_danger {
                &p.danger
            } else {
                &p.text_primary
            });
            let text_r = RectF::new(rect.left + 28.0, rect.top, rect.right - 8.0, rect.bottom);
            draw_str(rt, label, &self.formats.menu, text_r, brush);
        }
    }

    unsafe fn draw_context_menu_icon(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        action: ContextMenuAction,
        item_is_fav: bool,
        r: RectF,
    ) {
        let glyph = match action {
            ContextMenuAction::Copy => Some(GLYPH_COPY),
            ContextMenuAction::PastePlain => Some(GLYPH_FILE),
            ContextMenuAction::Preview => Some(GLYPH_PREVIEW),
            ContextMenuAction::ToggleFavorite => Some(if item_is_fav {
                GLYPH_STAR_FILL
            } else {
                GLYPH_STAR_EMPTY
            }),
            ContextMenuAction::EditNote => Some(GLYPH_NOTE),
            ContextMenuAction::OpenInBrowser => None,
            ContextMenuAction::RunOcr => Some(GLYPH_SEARCH),
            ContextMenuAction::RevealFile => Some(GLYPH_FOLDER),
            ContextMenuAction::Delete => Some(GLYPH_DELETE),
        };
        if let (Some(g), Some(icon_fmt)) = (glyph, &self.formats.icon_sm) {
            draw_glyph(rt, g, icon_fmt, r, brush);
            return;
        }
        // 矢量回退（以及外链跳转图标）
        match action {
            ContextMenuAction::OpenInBrowser => {
                let b = r.inset(1.5, 1.5);
                rt.DrawLine(
                    pt(b.left + 1.0, b.bottom - 1.0),
                    pt(b.right - 1.0, b.top + 1.0),
                    brush,
                    1.3,
                    &self.stroke_round,
                );
                rt.DrawLine(
                    pt(b.center_x(), b.top + 1.0),
                    pt(b.right - 1.0, b.top + 1.0),
                    brush,
                    1.3,
                    &self.stroke_round,
                );
                rt.DrawLine(
                    pt(b.right - 1.0, b.top + 1.0),
                    pt(b.right - 1.0, b.center_y()),
                    brush,
                    1.3,
                    &self.stroke_round,
                );
            }
            ContextMenuAction::Delete => {
                draw_icon_trash_vec(&self.d2d_factory, rt, brush, &self.stroke_round, r);
            }
            ContextMenuAction::ToggleFavorite => {
                draw_icon_star_vec(
                    &self.d2d_factory,
                    rt,
                    brush,
                    &self.stroke_round,
                    r,
                    item_is_fav,
                );
            }
            ContextMenuAction::EditNote => {
                draw_icon_note_vec(&self.d2d_factory, rt, brush, &self.stroke_round, r);
            }
            ContextMenuAction::Preview => {
                draw_icon_eye_vec(rt, brush, &self.stroke_round, r);
            }
            _ => {
                draw_icon_file_vec(&self.d2d_factory, rt, brush, &self.stroke_round, r);
            }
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
        let rr = m.card_rect.to_rounded(10.0);
        brush.SetColor(&p.surface_elevated);
        rt.FillRoundedRectangle(&rr, brush);
        brush.SetColor(&p.card_border);
        rt.DrawRoundedRectangle(&rr, brush, 1.0, None::<&ID2D1StrokeStyle>);

        let title_r = RectF::new(
            m.card_rect.left + 16.0,
            m.card_rect.top + 14.0,
            m.card_rect.right - 16.0,
            m.card_rect.top + 36.0,
        );
        brush.SetColor(&p.text_primary);
        draw_str(rt, "确定要删除此项吗？", &self.formats.title, title_r, brush);

        let desc_r = RectF::new(
            m.card_rect.left + 16.0,
            m.card_rect.top + 44.0,
            m.card_rect.right - 16.0,
            m.cancel_rect.top - 10.0,
        );
        brush.SetColor(&p.text_secondary);
        draw_str(rt, &confirm.preview, &self.formats.body, desc_r, brush);

        let cancel_hov = state.hovered == HitZone::ModalCancel;
        brush.SetColor(if cancel_hov {
            &p.pill_hover_bg
        } else {
            &p.pill_subtle_bg
        });
        rt.FillRoundedRectangle(&m.cancel_rect.to_rounded(6.0), brush);
        brush.SetColor(&p.text_primary);
        draw_str(rt, "取消", &self.formats.button, m.cancel_rect, brush);

        let confirm_hov = state.hovered == HitZone::ModalConfirm;
        let confirm_prs = state.pressed == HitZone::ModalConfirm;
        brush.SetColor(if confirm_prs {
            &p.danger_pressed
        } else if confirm_hov {
            &p.danger_hover
        } else {
            &p.danger
        });
        rt.FillRoundedRectangle(&m.confirm_rect.to_rounded(6.0), brush);
        brush.SetColor(&p.accent_text_on_fill);
        draw_str(rt, "确定", &self.formats.button, m.confirm_rect, brush);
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
        let rr = m.card_rect.to_rounded(10.0);
        brush.SetColor(&p.surface_elevated);
        rt.FillRoundedRectangle(&rr, brush);
        brush.SetColor(&p.card_border);
        rt.DrawRoundedRectangle(&rr, brush, 1.0, None::<&ID2D1StrokeStyle>);

        let title_r = RectF::new(
            m.card_rect.left + 16.0,
            m.card_rect.top + 14.0,
            m.card_rect.right - 16.0,
            m.card_rect.top + 36.0,
        );
        brush.SetColor(&p.text_primary);
        draw_str(rt, "编辑备注", &self.formats.title, title_r, brush);

        let ring_r = m.input_rect.expand(1.2, 1.2);
        brush.SetColor(&p.focus_ring);
        rt.DrawRoundedRectangle(
            &ring_r.to_rounded(7.2),
            brush,
            2.2,
            None::<&ID2D1StrokeStyle>,
        );
        brush.SetColor(&p.search_bg);
        rt.FillRoundedRectangle(&m.input_rect.to_rounded(6.0), brush);
        brush.SetColor(&p.search_focus_border);
        rt.DrawRoundedRectangle(
            &m.input_rect.inset(0.5, 0.5).to_rounded(5.5),
            brush,
            1.0,
            None::<&ID2D1StrokeStyle>,
        );

        let cancel_hov = state.hovered == HitZone::ModalCancel;
        brush.SetColor(if cancel_hov {
            &p.pill_hover_bg
        } else {
            &p.pill_subtle_bg
        });
        rt.FillRoundedRectangle(&m.cancel_rect.to_rounded(6.0), brush);
        brush.SetColor(&p.text_primary);
        draw_str(rt, "取消", &self.formats.button, m.cancel_rect, brush);

        let confirm_hov = state.hovered == HitZone::ModalConfirm;
        let confirm_prs = state.pressed == HitZone::ModalConfirm;
        brush.SetColor(if confirm_prs {
            &p.accent_pressed
        } else if confirm_hov {
            &p.accent_hover
        } else {
            &p.accent
        });
        rt.FillRoundedRectangle(&m.confirm_rect.to_rounded(6.0), brush);
        brush.SetColor(&p.accent_text_on_fill);
        draw_str(rt, "保存", &self.formats.button, m.confirm_rect, brush);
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
        let est_w = ((msg.chars().count() as f32) * 12.2 + 28.0).clamp(96.0, client_w - 32.0);
        let y = (client_h - 44.0).max(16.0);
        let rect = RectF::from_xywh((client_w - est_w) * 0.5, y, est_w, 28.0);
        brush.SetColor(&rgba(0x00, 0x00, 0x00, 0.22));
        rt.FillRoundedRectangle(&rect.offset(0.0, 3.0).to_rounded(14.0), brush);
        brush.SetColor(&p.toast_bg);
        rt.FillRoundedRectangle(&rect.to_rounded(14.0), brush);
        brush.SetColor(&p.toast_text);
        draw_str(rt, msg, &self.formats.button, rect, brush);
    }
}

// =========================================================================
// 独立 680×510 左右分栏偏好设置窗口渲染器（关闭即销毁，零常驻显存）
// =========================================================================

pub struct PrefRenderer {
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    stroke_round: ID2D1StrokeStyle,
    target: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    formats: TextFormats,
    cached_font_scale: f32,
}

impl PrefRenderer {
    pub fn new(font_scale: f32) -> Result<Self, String> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("Pref D2D1CreateFactory 失败: {e}"))?;
            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("Pref DWriteCreateFactory 失败: {e}"))?;
            Self::from_factories(d2d_factory, dwrite_factory, font_scale)
        }
    }

    pub fn from_factories(
        d2d_factory: ID2D1Factory,
        dwrite_factory: IDWriteFactory,
        font_scale: f32,
    ) -> Result<Self, String> {
        unsafe {
            let stroke_round = create_round_stroke(&d2d_factory)?;
            let formats = TextFormats::build(&dwrite_factory, font_scale.clamp(0.9, 1.15))?;
            Ok(Self {
                d2d_factory,
                dwrite_factory,
                stroke_round,
                target: None,
                brush: None,
                formats,
                cached_font_scale: font_scale,
            })
        }
    }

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

    pub fn drop_target(&mut self) {
        self.brush = None;
        self.target = None;
    }

    fn ensure_target(&mut self, hwnd: HWND, pixel_w: u32, pixel_h: u32, dpi: u32) -> Result<(), String> {
        if self.target.is_some() && self.brush.is_some() {
            return Ok(());
        }
        unsafe {
            let (rt, brush) = create_hwnd_target(&self.d2d_factory, hwnd, pixel_w, pixel_h, dpi)?;
            self.target = Some(rt);
            self.brush = Some(brush);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        hwnd: HWND,
        pixel_w: u32,
        pixel_h: u32,
        dpi: u32,
        pref_state: &PrefState,
        cfg: &AppConfig,
        palette: &ThemePalette,
        counts: GroupCounts,
        hotkey_registered: bool,
        data_dir: &Path,
    ) -> Result<(), String> {
        let clamped_fs = cfg.font_scale.clamp(0.9, 1.15);
        if (self.cached_font_scale - clamped_fs).abs() > 0.01 {
            unsafe {
                if let Ok(f) = TextFormats::build(&self.dwrite_factory, clamped_fs) {
                    self.formats = f;
                    self.cached_font_scale = clamped_fs;
                }
            }
        }

        for attempt in 0..2 {
            self.ensure_target(hwnd, pixel_w, pixel_h, dpi)?;
            let hr = self.draw_pref_frame(
                pref_state,
                cfg,
                palette,
                counts,
                hotkey_registered,
                data_dir,
            );
            match hr {
                Ok(()) => return Ok(()),
                Err(e) if e.code() == D2DERR_RECREATE_TARGET_HR && attempt == 0 => {
                    self.drop_target();
                    continue;
                }
                Err(e) => return Err(format!("Pref Direct2D EndDraw 失败: {e}")),
            }
        }
        Ok(())
    }

    fn draw_pref_frame(
        &self,
        pref_state: &PrefState,
        cfg: &AppConfig,
        p: &ThemePalette,
        counts: GroupCounts,
        hotkey_registered: bool,
        data_dir: &Path,
    ) -> WinResult<()> {
        let rt = self.target.as_ref().unwrap();
        let brush = self.brush.as_ref().unwrap();
        let layout = pref_state.layout(cfg, hotkey_registered);
        let data_dir_str = data_dir.to_string_lossy();

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&p.pref_content_bg));

            // 1. 顶部 38px 标题栏
            brush.SetColor(&p.pref_sidebar_bg);
            rt.FillRectangle(&layout.titlebar_rect.to_d2d(), brush);
            brush.SetColor(&p.divider);
            rt.DrawLine(
                pt(layout.titlebar_rect.left, layout.titlebar_rect.bottom),
                pt(layout.titlebar_rect.right, layout.titlebar_rect.bottom),
                brush,
                1.0,
                None::<&ID2D1StrokeStyle>,
            );

            // 品牌蓝标 E + 标题
            brush.SetColor(&p.accent);
            rt.FillRoundedRectangle(&layout.logo_rect.to_rounded(5.0), brush);
            brush.SetColor(&p.accent_text_on_fill);
            draw_str(rt, "E", &self.formats.logo_bold, layout.logo_rect, brush);

            brush.SetColor(&p.text_primary);
            draw_str(rt, "偏好设置", &self.formats.title, layout.title_text_rect, brush);

            // 关闭按钮
            let close_hov = pref_state.hovered == PrefHitZone::CloseButton;
            let close_prs = pref_state.pressed == PrefHitZone::CloseButton;
            if close_prs || close_hov {
                brush.SetColor(if close_prs { &p.danger_pressed } else { &p.danger });
                rt.FillRoundedRectangle(&layout.close_btn_rect.to_rounded(6.0), brush);
                brush.SetColor(&rgb(0xFF, 0xFF, 0xFF));
            } else {
                brush.SetColor(&p.text_secondary);
            }
            if let Some(icon_fmt) = &self.formats.icon_sm {
                draw_glyph(rt, GLYPH_CLOSE, icon_fmt, layout.close_btn_rect, brush);
            } else {
                let c = layout.close_btn_rect.inset(11.0, 7.0);
                rt.DrawLine(pt(c.left, c.top), pt(c.right, c.bottom), brush, 1.4, &self.stroke_round);
                rt.DrawLine(pt(c.right, c.top), pt(c.left, c.bottom), brush, 1.4, &self.stroke_round);
            }

            // 2. 左侧 172px 导航栏
            brush.SetColor(&p.pref_sidebar_bg);
            rt.FillRectangle(&layout.sidebar_rect.to_d2d(), brush);
            brush.SetColor(&p.divider);
            rt.DrawLine(
                pt(layout.sidebar_rect.right, layout.sidebar_rect.top),
                pt(layout.sidebar_rect.right, layout.sidebar_rect.bottom),
                brush,
                1.0,
                None::<&ID2D1StrokeStyle>,
            );

            for (page, nav_r) in layout.nav_rects {
                let active = pref_state.page == page;
                let hov = pref_state.hovered == PrefHitZone::NavTab(page);
                if active {
                    brush.SetColor(&rgba(0x16, 0x77, 0xFF, 0.24));
                    rt.FillRoundedRectangle(&nav_r.offset(0.0, 2.0).to_rounded(8.0), brush);
                    brush.SetColor(&p.accent);
                    rt.FillRoundedRectangle(&nav_r.to_rounded(8.0), brush);
                } else if hov {
                    brush.SetColor(&p.pill_hover_bg);
                    rt.FillRoundedRectangle(&nav_r.to_rounded(8.0), brush);
                }

                let icon_r = RectF::from_xywh(nav_r.left + 12.0, nav_r.center_y() - 8.0, 16.0, 16.0);
                brush.SetColor(if active {
                    &p.accent_text_on_fill
                } else if hov {
                    &p.text_primary
                } else {
                    &p.text_secondary
                });
                self.draw_pref_nav_icon(rt, brush, page, icon_r);

                let lbl_r = RectF::new(nav_r.left + 38.0, nav_r.top, nav_r.right - 10.0, nav_r.bottom);
                brush.SetColor(if active {
                    &p.accent_text_on_fill
                } else {
                    &p.text_primary
                });
                draw_str(rt, page.label_zh(), &self.formats.menu_medium, lbl_r, brush);
            }

            // 3. 右侧内容区（裁剪在 body_viewport 内）
            let clip_b = layout.body_viewport.to_d2d();
            rt.PushAxisAlignedClip(&clip_b, D2D1_ANTIALIAS_MODE_ALIASED);

            for sec in &layout.sections {
                brush.SetColor(&p.text_primary);
                draw_str(rt, sec.title, &self.formats.section_title, sec.title_rect, brush);

                // 分组纯白圆角卡片（radius = 9.0）+ 微影 + 细边框
                brush.SetColor(&p.card_shadow_near);
                rt.FillRoundedRectangle(&sec.card_rect.offset(0.0, 1.0).to_rounded(9.0), brush);
                brush.SetColor(&p.surface_section);
                rt.FillRoundedRectangle(&sec.card_rect.to_rounded(9.0), brush);
                brush.SetColor(&p.card_border);
                rt.DrawRoundedRectangle(
                    &sec.card_rect.inset(0.5, 0.5).to_rounded(8.5),
                    brush,
                    1.0,
                    None::<&ID2D1StrokeStyle>,
                );

                for (ri, row) in sec.rows.iter().enumerate() {
                    if ri > 0 {
                        brush.SetColor(&p.divider);
                        rt.DrawLine(
                            pt(sec.card_rect.left + 14.0, row.row_rect.top),
                            pt(sec.card_rect.right - 14.0, row.row_rect.top),
                            brush,
                            1.0,
                            None::<&ID2D1StrokeStyle>,
                        );
                    }

                    // 计算左侧主/副标题可用右边界
                    let ctrl_left = match &row.kind {
                        PrefRowKind::Segmented { track_rect, .. } => track_rect.left,
                        PrefRowKind::Toggle { switch_rect, .. } => switch_rect.left,
                        PrefRowKind::ActionButton { button_rect, .. } => button_rect.left,
                        PrefRowKind::KbdPill { pill_rect, .. } => pill_rect.left,
                        PrefRowKind::HistoryStatsBadge { badge_rect } => badge_rect.left,
                    };
                    let text_right = (ctrl_left - 12.0).max(row.row_rect.left + 80.0);

                    let dynamic_sub = match &row.kind {
                        PrefRowKind::ActionButton {
                            show_data_dir_sub: true,
                            ..
                        } => Some(data_dir_str.as_ref()),
                        _ => None,
                    };
                    let sub_text = dynamic_sub.unwrap_or(row.subtitle);

                    if sub_text.is_empty() {
                        let title_r = RectF::new(
                            row.row_rect.left,
                            row.row_rect.top,
                            text_right,
                            row.row_rect.bottom,
                        );
                        brush.SetColor(&p.text_primary);
                        draw_str(rt, row.title, &self.formats.menu_medium, title_r, brush);
                    } else {
                        let mid_y = row.row_rect.center_y();
                        let title_r = RectF::new(
                            row.row_rect.left,
                            mid_y - 18.0,
                            text_right,
                            mid_y + 1.0,
                        );
                        let sub_r = RectF::new(
                            row.row_rect.left,
                            mid_y + 1.0,
                            text_right,
                            mid_y + 18.0,
                        );
                        if let Some(badge_text) = row.badge_danger {
                            let est_w = ((row.title.chars().count() as f32) * 13.5 + 4.0)
                                .min((text_right - row.row_rect.left - 58.0).max(52.0));
                            let tr = RectF::new(
                                title_r.left,
                                title_r.top,
                                title_r.left + est_w,
                                title_r.bottom,
                            );
                            brush.SetColor(&p.text_primary);
                            draw_str(rt, row.title, &self.formats.menu_medium, tr, brush);

                            let badge_r = RectF::from_xywh(
                                tr.right + 6.0,
                                title_r.center_y() - 8.5,
                                52.0_f32.min((text_right - tr.right - 6.0).max(38.0)),
                                17.0,
                            );
                            brush.SetColor(&p.danger_soft_bg);
                            rt.FillRoundedRectangle(&badge_r.to_rounded(4.5), brush);
                            brush.SetColor(&p.danger);
                            draw_str(rt, badge_text, &self.formats.badge, badge_r, brush);
                        } else {
                            brush.SetColor(&p.text_primary);
                            draw_str(rt, row.title, &self.formats.menu_medium, title_r, brush);
                        }
                        brush.SetColor(&p.text_secondary);
                        draw_str(rt, sub_text, &self.formats.caption, sub_r, brush);
                    }

                    // 右侧交互控件
                    match &row.kind {
                        PrefRowKind::Segmented {
                            track_rect,
                            segments,
                        } => {
                            brush.SetColor(&p.pill_subtle_bg);
                            rt.FillRoundedRectangle(&track_rect.to_rounded(7.0), brush);
                            brush.SetColor(&p.divider);
                            rt.DrawRoundedRectangle(
                                &track_rect.inset(0.5, 0.5).to_rounded(6.5),
                                brush,
                                1.0,
                                None::<&ID2D1StrokeStyle>,
                            );

                            for seg in segments {
                                let hov = pref_state.hovered == PrefHitZone::Control(seg.action);
                                let prs = pref_state.pressed == PrefHitZone::Control(seg.action);
                                if seg.active {
                                    brush.SetColor(&rgba(0x16, 0x77, 0xFF, 0.22));
                                    rt.FillRoundedRectangle(
                                        &seg.rect.offset(0.0, 1.0).to_rounded(5.0),
                                        brush,
                                    );
                                    brush.SetColor(if prs {
                                        &p.accent_pressed
                                    } else {
                                        &p.accent
                                    });
                                    rt.FillRoundedRectangle(&seg.rect.to_rounded(5.0), brush);
                                    brush.SetColor(&p.accent_text_on_fill);
                                } else {
                                    if prs {
                                        brush.SetColor(&p.btn_pressed_bg);
                                        rt.FillRoundedRectangle(&seg.rect.to_rounded(5.0), brush);
                                    } else if hov {
                                        brush.SetColor(&p.pill_hover_bg);
                                        rt.FillRoundedRectangle(&seg.rect.to_rounded(5.0), brush);
                                    }
                                    brush.SetColor(if hov {
                                        &p.text_primary
                                    } else {
                                        &p.text_secondary
                                    });
                                }
                                draw_str(rt, seg.label, &self.formats.button, seg.rect, brush);
                            }
                        }
                        PrefRowKind::Toggle {
                            action,
                            switch_rect,
                            checked,
                        } => {
                            let hov = pref_state.hovered == PrefHitZone::Control(*action);
                            brush.SetColor(if *checked {
                                if hov { &p.accent_hover } else { &p.accent }
                            } else if hov {
                                &p.toggle_track_off_hover
                            } else {
                                &p.toggle_track_off
                            });
                            let rad = switch_rect.height() * 0.5;
                            rt.FillRoundedRectangle(&switch_rect.to_rounded(rad), brush);

                            let knob_r = (switch_rect.height() - 4.0) * 0.5;
                            let cx = if *checked {
                                switch_rect.right - 2.0 - knob_r
                            } else {
                                switch_rect.left + 2.0 + knob_r
                            };
                            let cy = switch_rect.center_y();
                            // 润泽带微投影滑球
                            brush.SetColor(&rgba(0x00, 0x00, 0x00, 0.22));
                            rt.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: pt(cx, cy + 1.0),
                                    radiusX: knob_r,
                                    radiusY: knob_r,
                                },
                                brush,
                            );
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
                        PrefRowKind::ActionButton {
                            action,
                            button_rect,
                            button_label,
                            primary,
                            ..
                        } => {
                            let hov = pref_state.hovered == PrefHitZone::Control(*action);
                            let prs = pref_state.pressed == PrefHitZone::Control(*action);
                            if *primary {
                                brush.SetColor(if prs {
                                    &p.accent_pressed
                                } else if hov {
                                    &p.accent_hover
                                } else {
                                    &p.accent
                                });
                                rt.FillRoundedRectangle(&button_rect.to_rounded(7.0), brush);
                                brush.SetColor(&p.accent_text_on_fill);
                            } else {
                                brush.SetColor(if prs {
                                    &p.btn_pressed_bg
                                } else if hov {
                                    &p.btn_hover_bg
                                } else {
                                    &p.btn_bg
                                });
                                rt.FillRoundedRectangle(&button_rect.to_rounded(7.0), brush);
                                brush.SetColor(if hov { &p.accent_hover } else { &p.btn_border });
                                rt.DrawRoundedRectangle(
                                    &button_rect.inset(0.5, 0.5).to_rounded(6.5),
                                    brush,
                                    1.0,
                                    None::<&ID2D1StrokeStyle>,
                                );
                                brush.SetColor(if hov { &p.accent } else { &p.text_primary });
                            }
                            draw_str(rt, button_label, &self.formats.button, *button_rect, brush);
                        }
                        PrefRowKind::KbdPill {
                            pill_rect,
                            pill_text,
                        } => {
                            brush.SetColor(&p.pref_content_bg);
                            rt.FillRoundedRectangle(&pill_rect.to_rounded(6.0), brush);
                            brush.SetColor(&p.btn_border);
                            rt.DrawRoundedRectangle(
                                &pill_rect.inset(0.5, 0.5).to_rounded(5.5),
                                brush,
                                1.0,
                                None::<&ID2D1StrokeStyle>,
                            );
                            brush.SetColor(&p.text_primary);
                            draw_str(rt, pill_text, &self.formats.kbd, *pill_rect, brush);
                        }
                        PrefRowKind::HistoryStatsBadge { badge_rect } => {
                            let stats = format!(
                                "共 {} 条 · {} 张图片",
                                format_count_commas(counts.all),
                                format_count_commas(counts.image)
                            );
                            brush.SetColor(&p.accent_soft_bg);
                            rt.FillRoundedRectangle(&badge_rect.to_rounded(6.0), brush);
                            brush.SetColor(&p.accent_soft_border);
                            rt.DrawRoundedRectangle(
                                &badge_rect.inset(0.5, 0.5).to_rounded(5.5),
                                brush,
                                1.0,
                                None::<&ID2D1StrokeStyle>,
                            );
                            brush.SetColor(&p.accent);
                            draw_str(rt, &stats, &self.formats.button, *badge_rect, brush);
                        }
                    }
                }
            }

            if let Some(thumb) = layout.scrollbar_thumb {
                let active = pref_state.dragging_scrollbar
                    || matches!(
                        pref_state.hovered,
                        PrefHitZone::ScrollbarThumb | PrefHitZone::ScrollbarTrack
                    );
                brush.SetColor(if active {
                    &p.scrollbar_thumb_hover
                } else {
                    &p.scrollbar_thumb
                });
                rt.FillRoundedRectangle(&thumb.to_rounded(3.0), brush);
            }

            rt.PopAxisAlignedClip();

            // 4. 深色模式下保留极细提亮外边；浅色模式由 DWM 投影自然界定，消除灰色外框
            if p.is_dark {
                brush.SetColor(&p.window_border);
                let outer = RectF::new(0.5, 0.5, layout.width - 0.5, layout.height - 0.5);
                rt.DrawRoundedRectangle(&outer.to_rounded(8.0), brush, 1.0, None::<&ID2D1StrokeStyle>);
            }

            rt.EndDraw(None, None)
        }
    }

    unsafe fn draw_pref_nav_icon(
        &self,
        rt: &ID2D1HwndRenderTarget,
        brush: &ID2D1SolidColorBrush,
        page: PrefPage,
        r: RectF,
    ) {
        if page == PrefPage::General {
            draw_icon_hex_nut(&self.d2d_factory, rt, brush, &self.stroke_round, r);
            return;
        }
        let glyph = match page {
            PrefPage::Clipboard => GLYPH_CLIPBOARD,
            PrefPage::History => GLYPH_HISTORY,
            PrefPage::General => unreachable!(),
            PrefPage::Shortcut => GLYPH_KEYBOARD,
            PrefPage::Data => GLYPH_FOLDER,
            PrefPage::About => GLYPH_INFO,
        };
        if let Some(icon_fmt) = self.formats.icon_md.as_ref().or(self.formats.icon_lg.as_ref()) {
            draw_glyph(rt, glyph, icon_fmt, r, brush);
        } else {
            draw_icon_file_vec(&self.d2d_factory, rt, brush, &self.stroke_round, r);
        }
    }
}

// =========================================================================
// 精工矢量图标与 Fluent 字形绘制原语
// =========================================================================

/// 绘制单色 Segoe Fluent Icons 字形（短暂切灰度抗锯齿，杜绝 ClearType 彩边）。
#[inline]
unsafe fn draw_glyph(
    rt: &ID2D1HwndRenderTarget,
    glyph: &str,
    fmt: &IDWriteTextFormat,
    rect: RectF,
    brush: &ID2D1SolidColorBrush,
) {
    rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
    draw_str(rt, glyph, fmt, rect, brush);
    rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
}

/// 1:1 复刻定稿 HTML 顶栏圆角六边形螺母设置图标（彻底淘汰 8 根硬刺海星）。
unsafe fn draw_icon_hex_nut(
    d2d_factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    stroke: &ID2D1StrokeStyle,
    r: RectF,
) {
    let cx = r.center_x();
    let cy = r.center_y();
    let rad = r.width().min(r.height()) * 0.46;
    let mut verts = [D2D_POINT_2F::default(); 6];
    for (k, slot) in verts.iter_mut().enumerate() {
        let a = -PI * 0.5 + (k as f32) * (PI / 3.0);
        *slot = pt(cx + rad * a.cos(), cy + rad * a.sin());
    }

    let t = 0.25_f32;
    let lerp = |a: D2D_POINT_2F, b: D2D_POINT_2F, u: f32| {
        pt(a.x + (b.x - a.x) * u, a.y + (b.y - a.y) * u)
    };
    let mut edge_start = [D2D_POINT_2F::default(); 6];
    let mut edge_end = [D2D_POINT_2F::default(); 6];
    for k in 0..6 {
        let next = (k + 1) % 6;
        edge_start[k] = lerp(verts[k], verts[next], t);
        edge_end[k] = lerp(verts[k], verts[next], 1.0 - t);
    }

    if let Ok(geo) = d2d_factory.CreatePathGeometry() {
        if let Ok(sink) = geo.Open() {
            sink.BeginFigure(edge_start[0], D2D1_FIGURE_BEGIN_HOLLOW);
            for k in 0..6 {
                let next = (k + 1) % 6;
                sink.AddLine(edge_end[k]);
                let q = D2D1_QUADRATIC_BEZIER_SEGMENT {
                    point1: verts[next],
                    point2: edge_start[next],
                };
                sink.AddQuadraticBezier(&q);
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_ok() {
                rt.DrawGeometry(&geo, brush, 1.45, stroke);
            }
        }
    }

    let hole_r = rad * 0.34;
    rt.DrawEllipse(
        &D2D1_ELLIPSE {
            point: pt(cx, cy),
            radiusX: hole_r,
            radiusY: hole_r,
        },
        brush,
        1.45,
        stroke,
    );
}

/// 1:1 复刻定稿 HTML `lets-icons:pin` 造型（未置顶 -45° 倾斜，置顶 0° 竖直高亮）。
unsafe fn draw_icon_pin(
    d2d_factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    stroke: &ID2D1StrokeStyle,
    r: RectF,
    pinned: bool,
) {
    let w = r.width();
    let h = r.height();
    let cx = r.center_x();
    let cy = r.center_y();
    let angle = if pinned { 0.0_f32 } else { -PI * 0.25 };
    let (sin_a, cos_a) = angle.sin_cos();
    let p = |ux: f32, uy: f32| {
        let dx = (ux - 0.5) * w;
        let dy = (uy - 0.5) * h;
        pt(cx + dx * cos_a - dy * sin_a, cy + dx * sin_a + dy * cos_a)
    };

    if let Ok(geo) = d2d_factory.CreatePathGeometry() {
        if let Ok(sink) = geo.Open() {
            let pts = [
                p(0.36, 0.16),
                p(0.64, 0.16),
                p(0.59, 0.39),
                p(0.72, 0.50),
                p(0.72, 0.57),
                p(0.28, 0.57),
                p(0.28, 0.50),
                p(0.41, 0.39),
            ];
            sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddLines(&pts[1..]);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_ok() {
                rt.DrawGeometry(&geo, brush, 1.45, stroke);
            }
        }
    }
    rt.DrawLine(p(0.50, 0.57), p(0.50, 0.87), brush, 1.45, stroke);
}

unsafe fn draw_icon_search_vec(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    stroke: &ID2D1StrokeStyle,
    r: RectF,
) {
    let cx = r.left + r.width() * 0.43;
    let cy = r.top + r.height() * 0.43;
    let rad = r.width().min(r.height()) * 0.31;
    rt.DrawEllipse(
        &D2D1_ELLIPSE {
            point: pt(cx, cy),
            radiusX: rad,
            radiusY: rad,
        },
        brush,
        1.3,
        stroke,
    );
    let d = rad * 0.72;
    rt.DrawLine(
        pt(cx + d, cy + d),
        pt(r.right - 1.2, r.bottom - 1.2),
        brush,
        1.35,
        stroke,
    );
}

unsafe fn draw_icon_note_vec(
    d2d_factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    stroke: &ID2D1StrokeStyle,
    r: RectF,
) {
    let w = r.width();
    let h = r.height();
    let p = |ux: f32, uy: f32| pt(r.left + ux * w, r.top + uy * h);
    if let Ok(geo) = d2d_factory.CreatePathGeometry() {
        if let Ok(sink) = geo.Open() {
            let pts = [
                p(0.54, 0.16),
                p(0.18, 0.16),
                p(0.18, 0.86),
                p(0.84, 0.86),
                p(0.84, 0.48),
            ];
            sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddLines(&pts[1..]);
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                rt.DrawGeometry(&geo, brush, 1.25, stroke);
            }
        }
    }
    rt.DrawLine(p(0.46, 0.56), p(0.86, 0.16), brush, 1.4, stroke);
}

unsafe fn draw_icon_file_vec(
    d2d_factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    stroke: &ID2D1StrokeStyle,
    r: RectF,
) {
    let w = r.width();
    let h = r.height();
    let p = |ux: f32, uy: f32| pt(r.left + ux * w, r.top + uy * h);
    if let Ok(geo) = d2d_factory.CreatePathGeometry() {
        if let Ok(sink) = geo.Open() {
            let pts = [
                p(0.22, 0.12),
                p(0.60, 0.12),
                p(0.82, 0.34),
                p(0.82, 0.88),
                p(0.22, 0.88),
            ];
            sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddLines(&pts[1..]);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_ok() {
                rt.DrawGeometry(&geo, brush, 1.2, stroke);
            }
        }
    }
    rt.DrawLine(p(0.58, 0.14), p(0.58, 0.35), brush, 1.15, stroke);
    rt.DrawLine(p(0.58, 0.35), p(0.80, 0.35), brush, 1.15, stroke);
}

unsafe fn draw_icon_copy_vec(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    stroke: &ID2D1StrokeStyle,
    r: RectF,
    bg: D2D1_COLOR_F,
) {
    let w = r.width() * 0.68;
    let h = r.height() * 0.72;
    let back = RectF::from_xywh(r.right - w, r.top, w, h);
    let front = RectF::from_xywh(r.left, r.bottom - h, w, h);
    let cur_color = brush.GetColor();
    rt.DrawRoundedRectangle(&back.to_rounded(2.0), brush, 1.3, stroke);
    brush.SetColor(&bg);
    rt.FillRoundedRectangle(&front.to_rounded(2.0), brush);
    brush.SetColor(&cur_color);
    rt.DrawRoundedRectangle(&front.to_rounded(2.0), brush, 1.3, stroke);
}

unsafe fn draw_icon_eye_vec(
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    stroke: &ID2D1StrokeStyle,
    r: RectF,
) {
    let cx = r.center_x();
    let cy = r.center_y();
    rt.DrawEllipse(
        &D2D1_ELLIPSE {
            point: pt(cx, cy),
            radiusX: r.width() * 0.45,
            radiusY: r.height() * 0.28,
        },
        brush,
        1.3,
        stroke,
    );
    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: pt(cx, cy),
            radiusX: 1.8,
            radiusY: 1.8,
        },
        brush,
    );
}

unsafe fn draw_icon_star_vec(
    d2d_factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    stroke: &ID2D1StrokeStyle,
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
    if let Ok(geo) = d2d_factory.CreatePathGeometry() {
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
                    rt.DrawGeometry(&geo, brush, 1.35, stroke);
                }
            }
        }
    }
}

unsafe fn draw_icon_trash_vec(
    d2d_factory: &ID2D1Factory,
    rt: &ID2D1HwndRenderTarget,
    brush: &ID2D1SolidColorBrush,
    stroke: &ID2D1StrokeStyle,
    r: RectF,
) {
    let w = r.width();
    let h = r.height();
    let p = |ux: f32, uy: f32| pt(r.left + ux * w, r.top + uy * h);
    rt.DrawLine(p(0.14, 0.24), p(0.86, 0.24), brush, 1.35, stroke);
    rt.DrawLine(p(0.36, 0.12), p(0.64, 0.12), brush, 1.35, stroke);
    if let Ok(geo) = d2d_factory.CreatePathGeometry() {
        if let Ok(sink) = geo.Open() {
            let pts = [p(0.24, 0.28), p(0.30, 0.90), p(0.70, 0.90), p(0.76, 0.28)];
            sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddLines(&pts[1..]);
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                rt.DrawGeometry(&geo, brush, 1.35, stroke);
            }
        }
    }
    rt.DrawLine(p(0.43, 0.42), p(0.44, 0.74), brush, 1.2, stroke);
    rt.DrawLine(p(0.57, 0.42), p(0.56, 0.74), brush, 1.2, stroke);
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
