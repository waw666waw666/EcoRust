//! WIC 图像解码/缩放/PNG 编码、磁盘缩略图缓存与有界像素 LRU 缓存。
//!
//! 所有像素输出均为 32bpp 预乘 BGRA（`GUID_WICPixelFormat32bppPBGRA`），可直接上传至 Direct2D。

use std::{
    collections::HashMap,
    fs,
    io::Read,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use windows::{
    core::{Interface, GUID, PCWSTR},
    Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE, RPC_E_CHANGED_MODE, S_FALSE, S_OK},
        Graphics::{
            Gdi::{BITMAPINFOHEADER, BI_RGB},
            Imaging::{
                CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
                GUID_WICPixelFormat32bppPBGRA, IWICBitmapDecoder, IWICBitmapFrameEncode,
                IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone,
                WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant,
                WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
            },
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED,
        },
    },
};

use crate::model::ImagePixels;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const THUMB_MAX_W: u32 = 960;
const THUMB_MAX_H: u32 = 640;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// RAII COM 套间初始化守卫：仅当 `CoInitializeEx` 返回 `S_OK` / `S_FALSE` 时在析构时配对调用 `CoUninitialize`，
/// 遇到 `RPC_E_CHANGED_MODE` 时保持现有套间且不卸载，彻底消除 COM 引用计数泄漏。
struct ComInitGuard {
    should_uninit: bool,
}

impl ComInitGuard {
    fn init_sta() -> Result<Self, String> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            hr.ok().map_err(|e| format!("初始化 COM 套间失败: {e}"))?;
            Ok(Self {
                should_uninit: false,
            })
        }
    }
}

impl Drop for ComInitGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

/// 绑定 `IWICImagingFactory` 与 `ComInitGuard` 的安全上下文。
/// 注意字段顺序：`factory` 声明在 `_com` 之前，确保 Rust 按声明顺序先释放 WIC 工厂再卸载 COM。
struct WicContext {
    factory: IWICImagingFactory,
    _com: ComInitGuard,
}

impl WicContext {
    fn new() -> Result<Self, String> {
        let com = ComInitGuard::init_sta()?;
        let factory = unsafe {
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
        }
        .map_err(|e| format!("创建 WIC 工厂失败: {e}"))?;
        Ok(Self { factory, _com: com })
    }
}

/// 生成磁盘缩略图缓存文件名（使用完整原文件名，避免 `foo.png` 与 `foo.jpg` 冲突）。
pub fn thumb_cache_filename(image_filename: &str) -> String {
    format!("{image_filename}_t960.png")
}

/// 仅读取磁盘文件前 24 字节快速解析 PNG IHDR 宽高（零 WIC 解码开销）。
fn read_png_header_dimensions(path: &Path) -> Option<(u32, u32)> {
    let mut file = fs::File::open(path).ok()?;
    let mut hdr = [0u8; 24];
    file.read_exact(&mut hdr).ok()?;
    if hdr[..8] != PNG_SIGNATURE || &hdr[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([hdr[16], hdr[17], hdr[18], hdr[19]]);
    let h = u32::from_be_bytes([hdr[20], hdr[21], hdr[22], hdr[23]]);
    if w > 0 && h > 0 {
        Some((w, h))
    } else {
        None
    }
}

/// 快速探测磁盘图片文件宽高（优先读取 PNG IHDR 前 24 字节，非 PNG 或异常时回退 WIC 查询）。
pub fn probe_image_dimensions(path: &Path) -> Result<(u32, u32), String> {
    if let Some(dims) = read_png_header_dimensions(path) {
        return Ok(dims);
    }
    let wic = WicContext::new()?;
    let wide = to_wide_null(path);
    unsafe {
        let decoder = wic
            .factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(|e| format!("WIC 打开图片失败 ({}): {e}", path.display()))?;
        let frame = decoder
            .GetFrame(0)
            .map_err(|e| format!("读取图像首帧失败: {e}"))?;
        let (mut w, mut h) = (0u32, 0u32);
        frame
            .GetSize(&mut w, &mut h)
            .map_err(|e| format!("查询图像尺寸失败: {e}"))?;
        if w == 0 || h == 0 {
            return Err("图像尺寸无效 (0x0)".to_string());
        }
        Ok((w, h))
    }
}

fn to_wide_null(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// 同目录生成唯一临时文件路径，确保 `fs::rename` 原子落盘且避免多线程冲突。
fn unique_tmp_path(out_path: &Path) -> PathBuf {
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let name = out_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("img");
    out_path.with_file_name(format!("{name}.{pid}.{seq}.tmp"))
}

/// 计算等比适配 `(max_w, max_h)` 且绝不放大的目标尺寸；若两者均为 0 则保持原尺寸。
fn fit_dimensions(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (1, 1);
    }
    if max_w == 0 && max_h == 0 {
        return (src_w, src_h);
    }
    let sx = if max_w > 0 && src_w > max_w {
        max_w as f64 / src_w as f64
    } else {
        1.0
    };
    let sy = if max_h > 0 && src_h > max_h {
        max_h as f64 / src_h as f64
    } else {
        1.0
    };
    let scale = sx.min(sy);
    if scale >= 1.0 {
        return (src_w, src_h);
    }
    let mut tw = ((src_w as f64 * scale).round() as u32).max(1);
    let mut th = ((src_h as f64 * scale).round() as u32).max(1);
    if max_w > 0 {
        tw = tw.min(max_w);
    }
    if max_h > 0 {
        th = th.min(max_h);
    }
    (tw, th)
}

/// 将任意 `IWICBitmapSource`（可选缩放）转换为 32bpp 预乘 BGRA 像素缓冲区。
fn source_to_pbgra(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    src_w: u32,
    src_h: u32,
    target_w: u32,
    target_h: u32,
) -> Result<ImagePixels, String> {
    let stride = target_w
        .checked_mul(4)
        .ok_or_else(|| "图像宽度溢出".to_string())?;
    let total_bytes = (stride as usize)
        .checked_mul(target_h as usize)
        .ok_or_else(|| "图像像素缓冲溢出".to_string())?;

    let mut bgra = vec![0u8; total_bytes];
    unsafe {
        let conv = factory
            .CreateFormatConverter()
            .map_err(|e| format!("创建 WIC 格式转换器失败: {e}"))?;
        if target_w != src_w || target_h != src_h {
            let scaler = factory
                .CreateBitmapScaler()
                .map_err(|e| format!("创建 WIC 缩放器失败: {e}"))?;
            scaler
                .Initialize(source, target_w, target_h, WICBitmapInterpolationModeFant)
                .map_err(|e| format!("初始化 WIC 缩放器失败: {e}"))?;
            conv.Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| format!("初始化 WIC 像素格式转换失败: {e}"))?;
        } else {
            conv.Initialize(
                source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| format!("初始化 WIC 像素格式转换失败: {e}"))?;
        }
        conv.CopyPixels(std::ptr::null(), stride, &mut bgra)
            .map_err(|e| format!("读取 WIC 像素数据失败: {e}"))?;
    }

    let has_alpha = bgra.chunks_exact(4).any(|px| px[3] < 255);

    Ok(ImagePixels {
        width: target_w,
        height: target_h,
        bgra,
        has_alpha,
    })
}

/// 将任意 `IWICBitmapSource` 转为直通道 32bpp BGRA 并原子写入 PNG 文件。
fn encode_source_as_png(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    width: u32,
    height: u32,
    out_path: &Path,
) -> Result<(), String> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("创建图片输出目录失败: {e}"))?;
        }
    }
    let tmp_path = unique_tmp_path(out_path);
    let tmp_wide = to_wide_null(&tmp_path);

    let encode_res: Result<(), String> = (|| unsafe {
        let conv = factory
            .CreateFormatConverter()
            .map_err(|e| format!("创建编码格式转换器失败: {e}"))?;
        conv.Initialize(
            source,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .map_err(|e| format!("初始化编码格式转换器失败: {e}"))?;

        let stream = factory
            .CreateStream()
            .map_err(|e| format!("创建 WIC 输出流失败: {e}"))?;
        stream
            .InitializeFromFilename(PCWSTR(tmp_wide.as_ptr()), GENERIC_WRITE.0)
            .map_err(|e| format!("打开 PNG 临时输出文件失败: {e}"))?;

        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
            .map_err(|e| format!("创建 PNG 编码器失败: {e}"))?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("初始化 PNG 编码器失败: {e}"))?;

        let mut frame: Option<IWICBitmapFrameEncode> = None;
        encoder
            .CreateNewFrame(&mut frame, std::ptr::null_mut())
            .map_err(|e| format!("创建 PNG 编码帧失败: {e}"))?;
        let frame = frame.ok_or_else(|| "创建 PNG 编码帧返回空对象".to_string())?;
        frame
            .Initialize(None)
            .map_err(|e| format!("初始化 PNG 编码帧失败: {e}"))?;
        frame
            .SetSize(width, height)
            .map_err(|e| format!("设置 PNG 尺寸失败: {e}"))?;
        let mut fmt: GUID = GUID_WICPixelFormat32bppBGRA;
        frame
            .SetPixelFormat(&mut fmt)
            .map_err(|e| format!("设置 PNG 像素格式失败: {e}"))?;
        frame
            .WriteSource(&conv, std::ptr::null())
            .map_err(|e| format!("写入 PNG 像素流失败: {e}"))?;
        frame
            .Commit()
            .map_err(|e| format!("提交 PNG 帧失败: {e}"))?;
        encoder
            .Commit()
            .map_err(|e| format!("提交 PNG 编码器失败: {e}"))?;
        Ok(())
    })();

    if let Err(e) = encode_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    fs::rename(&tmp_path, out_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("原子落盘 PNG 失败: {e}")
    })
}

/// 使用 WIC 解码图片文件，按等比（不放大）缩放到 `(max_w, max_h)` 内并转为 32bpp PBGRA。
/// 当 `max_w == 0 && max_h == 0` 时按原始尺寸解码。
pub fn decode_scaled_bgra(path: &Path, max_w: u32, max_h: u32) -> Result<ImagePixels, String> {
    let wic = WicContext::new()?;
    let wide = to_wide_null(path);
    let decoder: IWICBitmapDecoder = unsafe {
        wic.factory.CreateDecoderFromFilename(
            PCWSTR(wide.as_ptr()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )
    }
    .map_err(|e| format!("WIC 打开图片失败 ({}): {e}", path.display()))?;

    let frame = unsafe { decoder.GetFrame(0) }.map_err(|e| format!("读取图像首帧失败: {e}"))?;
    let (mut src_w, mut src_h) = (0u32, 0u32);
    unsafe { frame.GetSize(&mut src_w, &mut src_h) }
        .map_err(|e| format!("获取图像尺寸失败: {e}"))?;
    if src_w == 0 || src_h == 0 {
        return Err("图像尺寸无效 (0x0)".to_string());
    }

    let (tw, th) = fit_dimensions(src_w, src_h, max_w, max_h);
    source_to_pbgra(&wic.factory, &frame, src_w, src_h, tw, th)
}

/// 优先读取 `<thumbs_dir>/<filename>_t960.png` 缓存缩略图；不存在、损坏或尺寸不足以清晰覆盖目标框时
/// 回源原图解码并按 960x640 Fant 刷新缓存，杜绝 HiDPI 二次放大发糊。
pub fn load_or_create_thumbnail(
    image_path: &Path,
    thumbs_dir: &Path,
    max_w: u32,
    max_h: u32,
) -> Result<ImagePixels, String> {
    let image_name = image_path
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("img");
    let thumb_path = thumbs_dir.join(thumb_cache_filename(image_name));

    let cached_dims = if thumb_path.is_file() {
        read_png_header_dimensions(&thumb_path)
    } else {
        None
    };

    // 调用方请求超过 960x640 上限或无界原尺寸时直接回源原图，绝不读取小缓存
    let can_use_cache =
        max_w > 0 && max_h > 0 && max_w <= THUMB_MAX_W && max_h <= THUMB_MAX_H;
    let mut thumb_corrupt = false;

    if can_use_cache {
        if let Some((cw, ch)) = cached_dims {
            let cache_sufficient = if cw >= max_w || ch >= max_h {
                true
            } else {
                // 缓存小于目标框时，仅当确认原图本身不大于缓存才复用，防止旧小图放大发糊
                match read_png_header_dimensions(image_path) {
                    Some((ow, oh)) => cw >= ow && ch >= oh,
                    None => false,
                }
            };
            if cache_sufficient {
                match decode_scaled_bgra(&thumb_path, max_w, max_h) {
                    Ok(pixels) => return Ok(pixels),
                    Err(_) => thumb_corrupt = true,
                }
            }
        }
    }

    let wic = WicContext::new()?;
    let wide = to_wide_null(image_path);
    let decoder = unsafe {
        wic.factory.CreateDecoderFromFilename(
            PCWSTR(wide.as_ptr()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )
    }
    .map_err(|e| format!("WIC 打开原图失败 ({}): {e}", image_path.display()))?;

    let frame = unsafe { decoder.GetFrame(0) }.map_err(|e| format!("读取原图首帧失败: {e}"))?;
    let (mut src_w, mut src_h) = (0u32, 0u32);
    unsafe { frame.GetSize(&mut src_w, &mut src_h) }
        .map_err(|e| format!("获取原图尺寸失败: {e}"))?;
    if src_w == 0 || src_h == 0 {
        return Err("原图尺寸无效 (0x0)".to_string());
    }

    let (t960_w, t960_h) = fit_dimensions(src_w, src_h, THUMB_MAX_W, THUMB_MAX_H);
    let (want_w, want_h) = fit_dimensions(src_w, src_h, max_w, max_h);
    let need_write_thumb = thumb_corrupt || cached_dims != Some((t960_w, t960_h));

    if need_write_thumb {
        let thumb_source: IWICBitmapSource = if t960_w != src_w || t960_h != src_h {
            let scaler = unsafe {
                let scaler = wic
                    .factory
                    .CreateBitmapScaler()
                    .map_err(|e| format!("创建缩略图缩放器失败: {e}"))?;
                scaler
                    .Initialize(&frame, t960_w, t960_h, WICBitmapInterpolationModeFant)
                    .map_err(|e| format!("初始化缩略图缩放器失败: {e}"))?;
                scaler
            };
            scaler
                .cast()
                .map_err(|e| format!("转换缩放器接口失败: {e}"))?
        } else {
            frame
                .cast()
                .map_err(|e| format!("转换帧接口失败: {e}"))?
        };

        // 尽力生成/刷新磁盘缩略图，忽略磁盘只读/权限等非致命错误
        let _ = fs::create_dir_all(thumbs_dir);
        let _ = encode_source_as_png(&wic.factory, &thumb_source, t960_w, t960_h, &thumb_path);

        if want_w == t960_w && want_h == t960_h {
            return source_to_pbgra(&wic.factory, &thumb_source, t960_w, t960_h, want_w, want_h);
        }
    }

    source_to_pbgra(&wic.factory, &frame, src_w, src_h, want_w, want_h)
}

/// 使用 WIC 将 `ImagePixels`（32bpp BGRA/PBGRA）原子编码保存为 PNG 文件。
pub fn save_bgra_as_png(pixels: &ImagePixels, out_path: &Path) -> Result<(), String> {
    if pixels.width == 0 || pixels.height == 0 {
        return Err("无法保存尺寸为 0 的图像".to_string());
    }
    let stride = pixels
        .width
        .checked_mul(4)
        .ok_or_else(|| "图像行步长溢出".to_string())?;
    let expected = (stride as usize)
        .checked_mul(pixels.height as usize)
        .ok_or_else(|| "图像字节数溢出".to_string())?;
    if pixels.bgra.len() < expected {
        return Err(format!(
            "像素缓冲长度不足: 实际 {} 字节，需要 {} 字节",
            pixels.bgra.len(),
            expected
        ));
    }

    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("创建输出目录失败: {e}"))?;
        }
    }

    let wic = WicContext::new()?;
    let tmp_path = unique_tmp_path(out_path);
    let tmp_wide = to_wide_null(&tmp_path);

    let encode_res: Result<(), String> = (|| unsafe {
        let stream = wic
            .factory
            .CreateStream()
            .map_err(|e| format!("创建 WIC 文件流失败: {e}"))?;
        stream
            .InitializeFromFilename(PCWSTR(tmp_wide.as_ptr()), GENERIC_WRITE.0)
            .map_err(|e| format!("打开临时 PNG 文件失败: {e}"))?;

        let encoder = wic
            .factory
            .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
            .map_err(|e| format!("创建 PNG 编码器失败: {e}"))?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("初始化 PNG 编码器失败: {e}"))?;

        let mut frame: Option<IWICBitmapFrameEncode> = None;
        encoder
            .CreateNewFrame(&mut frame, std::ptr::null_mut())
            .map_err(|e| format!("创建 PNG 帧失败: {e}"))?;
        let frame = frame.ok_or_else(|| "创建 PNG 帧返回空对象".to_string())?;
        frame
            .Initialize(None)
            .map_err(|e| format!("初始化 PNG 帧失败: {e}"))?;
        frame
            .SetSize(pixels.width, pixels.height)
            .map_err(|e| format!("设置 PNG 尺寸失败: {e}"))?;
        let mut fmt: GUID = GUID_WICPixelFormat32bppBGRA;
        frame
            .SetPixelFormat(&mut fmt)
            .map_err(|e| format!("设置 PNG 像素格式失败: {e}"))?;
        if fmt != GUID_WICPixelFormat32bppBGRA {
            return Err("PNG 编码器未接受 32bppBGRA 像素格式，已中止以防行步长错位".to_string());
        }
        frame
            .WritePixels(pixels.height, stride, &pixels.bgra[..expected])
            .map_err(|e| format!("写入 PNG 像素数据失败: {e}"))?;
        frame
            .Commit()
            .map_err(|e| format!("提交 PNG 帧失败: {e}"))?;
        encoder
            .Commit()
            .map_err(|e| format!("提交 PNG 编码器失败: {e}"))?;
        Ok(())
    })();

    if let Err(e) = encode_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    fs::rename(&tmp_path, out_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("原子替换 PNG 文件失败: {e}")
    })
}

/// 从 PNG 字节流快速读取 IHDR 宽高；若结构异常则回退到 WIC 解码查询。
fn probe_png_dimensions(png_bytes: &[u8]) -> Result<(u32, u32), String> {
    if png_bytes.len() >= 24 && png_bytes.starts_with(&PNG_SIGNATURE) && &png_bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([png_bytes[16], png_bytes[17], png_bytes[18], png_bytes[19]]);
        let h = u32::from_be_bytes([png_bytes[20], png_bytes[21], png_bytes[22], png_bytes[23]]);
        if w > 0 && h > 0 {
            return Ok((w, h));
        }
    }
    let wic = WicContext::new()?;
    unsafe {
        let stream = wic
            .factory
            .CreateStream()
            .map_err(|e| format!("创建内存流失败: {e}"))?;
        stream
            .InitializeFromMemory(png_bytes)
            .map_err(|e| format!("绑定 PNG 内存流失败: {e}"))?;
        let decoder = wic
            .factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| format!("WIC 解析 PNG 失败: {e}"))?;
        let frame = decoder
            .GetFrame(0)
            .map_err(|e| format!("读取 PNG 帧失败: {e}"))?;
        let (mut w, mut h) = (0u32, 0u32);
        frame
            .GetSize(&mut w, &mut h)
            .map_err(|e| format!("查询 PNG 尺寸失败: {e}"))?;
        if w == 0 || h == 0 {
            return Err("PNG 尺寸无效".to_string());
        }
        Ok((w, h))
    }
}

/// 为剪贴板原始 `CF_DIB` 载荷拼接标准 14 字节 `BITMAPFILEHEADER`，生成完整内存 BMP。
fn wrap_dib_as_bmp(dib: &[u8]) -> Result<Vec<u8>, String> {
    if dib.len() < 12 {
        return Err("CF_DIB 数据过短".to_string());
    }
    let bi_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]);
    let header_and_palette: u32 = if bi_size >= 40 && dib.len() >= bi_size as usize {
        let bit_count = u16::from_le_bytes([dib[14], dib[15]]);
        let compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
        let clr_used = u32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]);
        // BI_BITFIELDS(3) / BI_ALPHABITFIELDS(6) 仅在 40 字节 BITMAPINFOHEADER 后额外附加色掩码
        let extra_masks: u32 = if bi_size == 40 {
            match compression {
                3 => 12,
                6 => 16,
                _ => 0,
            }
        } else {
            0
        };
        let palette_bytes: u32 = if clr_used > 0 {
            clr_used.saturating_mul(4)
        } else if bit_count > 0 && bit_count <= 8 {
            (1u32 << bit_count).saturating_mul(4)
        } else {
            0
        };
        bi_size
            .saturating_add(extra_masks)
            .saturating_add(palette_bytes)
    } else if bi_size == 12 {
        let bit_count = u16::from_le_bytes([dib[10], dib[11]]);
        let palette_bytes: u32 = if bit_count > 0 && bit_count <= 8 {
            (1u32 << bit_count).saturating_mul(3)
        } else {
            0
        };
        bi_size.saturating_add(palette_bytes)
    } else {
        return Err(format!("不支持的 DIB 头大小: {bi_size}"));
    };

    let total_size = 14usize
        .checked_add(dib.len())
        .ok_or_else(|| "BMP 文件体积溢出".to_string())?;
    let off_bits = 14u32
        .saturating_add(header_and_palette)
        .min(total_size.min(u32::MAX as usize) as u32);

    let mut bmp = Vec::with_capacity(total_size);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(total_size.min(u32::MAX as usize) as u32).to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&off_bits.to_le_bytes());
    bmp.extend_from_slice(dib);
    Ok(bmp)
}

/// 将剪贴板采集到的 `PNG` 或 `CF_DIB` 字节流原子落盘为 PNG 文件，返回 `(width, height, file_bytes)`。
pub fn save_dib_or_png_to_file(
    png_bytes: Option<&[u8]>,
    dib_bytes: Option<&[u8]>,
    out_path: &Path,
) -> Result<(u32, u32, u64), String> {
    if let Some(png) = png_bytes {
        if png.len() >= 24 && png.starts_with(&PNG_SIGNATURE) {
            let (w, h) = probe_png_dimensions(png)?;
            if let Some(parent) = out_path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent).map_err(|e| format!("创建图片目录失败: {e}"))?;
                }
            }
            let tmp_path = unique_tmp_path(out_path);
            fs::write(&tmp_path, png).map_err(|e| format!("写入临时 PNG 失败: {e}"))?;
            fs::rename(&tmp_path, out_path).map_err(|e| {
                let _ = fs::remove_file(&tmp_path);
                format!("原子落盘 PNG 失败: {e}")
            })?;
            return Ok((w, h, png.len() as u64));
        }
    }

    if let Some(dib) = dib_bytes {
        let bmp = wrap_dib_as_bmp(dib)?;
        let wic = WicContext::new()?;
        let (_stream, _decoder, frame, w, h) = unsafe {
            let stream = wic
                .factory
                .CreateStream()
                .map_err(|e| format!("创建 WIC 内存流失败: {e}"))?;
            stream
                .InitializeFromMemory(&bmp)
                .map_err(|e| format!("绑定 BMP 内存流失败: {e}"))?;
            let decoder = wic
                .factory
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
                .map_err(|e| format!("WIC 解码 CF_DIB 失败: {e}"))?;
            let frame = decoder
                .GetFrame(0)
                .map_err(|e| format!("获取 DIB 帧失败: {e}"))?;
            let (mut w, mut h) = (0u32, 0u32);
            frame
                .GetSize(&mut w, &mut h)
                .map_err(|e| format!("获取 DIB 尺寸失败: {e}"))?;
            if w == 0 || h == 0 {
                return Err("DIB 图像尺寸无效 (0x0)".to_string());
            }
            (stream, decoder, frame, w, h)
        };
        encode_source_as_png(&wic.factory, &frame, w, h, out_path)?;
        let file_bytes = fs::metadata(out_path).map(|m| m.len()).unwrap_or(0);
        return Ok((w, h, file_bytes));
    }

    Err("剪贴板缺少有效的 PNG 或 CF_DIB 图像数据".to_string())
}

/// 读取 PNG 文件字节并同步通过 WIC 解码为标准 32bpp 自底向上 `CF_DIB` 载荷（不含 14 字节 BMP 文件头），
/// 返回 `(png_bytes, cf_dib_bytes)`，确保所有 Windows 应用（微信/QQ/Chrome/画图/Word/资源管理器）均可正常粘贴图片。
/// 当源图包含半透明/全透明像素时，`cf_dib_bytes` 按白底合成以防旧应用粘贴出纯黑底，`png_bytes` 保留完整 Alpha。
pub fn encode_png_to_dib_bytes(png_path: &Path) -> Result<(Vec<u8>, Vec<u8>), String> {
    let png_bytes =
        fs::read(png_path).map_err(|e| format!("读取 PNG 文件失败 ({}): {e}", png_path.display()))?;
    if png_bytes.is_empty() {
        return Err("PNG 文件为空".to_string());
    }

    let wic = WicContext::new()?;
    let (w, h, mut top_down) = unsafe {
        let stream = wic
            .factory
            .CreateStream()
            .map_err(|e| format!("创建 WIC 流失败: {e}"))?;
        stream
            .InitializeFromMemory(&png_bytes)
            .map_err(|e| format!("绑定 PNG 内存流失败: {e}"))?;
        let decoder = wic
            .factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| format!("WIC 解码 PNG 失败: {e}"))?;
        let frame = decoder
            .GetFrame(0)
            .map_err(|e| format!("获取 PNG 帧失败: {e}"))?;
        let (mut w, mut h) = (0u32, 0u32);
        frame
            .GetSize(&mut w, &mut h)
            .map_err(|e| format!("获取 PNG 尺寸失败: {e}"))?;
        if w == 0 || h == 0 {
            return Err("PNG 图像尺寸无效 (0x0)".to_string());
        }

        let conv = wic
            .factory
            .CreateFormatConverter()
            .map_err(|e| format!("创建 DIB 转换器失败: {e}"))?;
        conv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .map_err(|e| format!("初始化 BGRA 转换失败: {e}"))?;

        let stride = w
            .checked_mul(4)
            .ok_or_else(|| "DIB 宽度溢出".to_string())?;
        let pixel_bytes = (stride as usize)
            .checked_mul(h as usize)
            .ok_or_else(|| "DIB 像素大小溢出".to_string())?;
        let mut buf = vec![0u8; pixel_bytes];
        conv.CopyPixels(std::ptr::null(), stride, &mut buf)
            .map_err(|e| format!("提取 PNG 像素失败: {e}"))?;
        (w, h, buf)
    };

    // 32bpp BI_RGB CF_DIB 对老旧应用无可靠 Alpha 语义：将半透明/全透明像素按白底 (255, 255, 255) 合成，alpha 置 255
    for px in top_down.chunks_exact_mut(4) {
        let a = px[3];
        if a < 255 {
            let alpha = u32::from(a);
            let inv = 255 - alpha;
            px[0] = ((u32::from(px[0]) * alpha + 255 * inv + 127) / 255) as u8;
            px[1] = ((u32::from(px[1]) * alpha + 255 * inv + 127) / 255) as u8;
            px[2] = ((u32::from(px[2]) * alpha + 255 * inv + 127) / 255) as u8;
            px[3] = 255;
        }
    }

    let stride = (w as usize) * 4;
    let img_size = u32::try_from(top_down.len()).map_err(|_| "DIB 图像超过 4GB 上限".to_string())?;
    let header_size = std::mem::size_of::<BITMAPINFOHEADER>();
    debug_assert_eq!(header_size, 40);

    let bih = BITMAPINFOHEADER {
        biSize: header_size as u32,
        biWidth: i32::try_from(w).map_err(|_| "DIB 宽度超出 i32".to_string())?,
        // 正高度表示标准自底向上 DIB，兼容性最广
        biHeight: i32::try_from(h).map_err(|_| "DIB 高度超出 i32".to_string())?,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: img_size,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };

    let mut cf_dib = Vec::with_capacity(header_size + top_down.len());
    let hdr_bytes = unsafe { std::slice::from_raw_parts(&bih as *const BITMAPINFOHEADER as *const u8, header_size) };
    cf_dib.extend_from_slice(hdr_bytes);
    for row in (0..h as usize).rev() {
        let start = row * stride;
        cf_dib.extend_from_slice(&top_down[start..start + stride]);
    }

    Ok((png_bytes, cf_dib))
}

struct LruEntry {
    pixels: ImagePixels,
    last_used: u64,
}

/// 严格受条目数与总字节数双重约束的像素 LRU 缓存。
pub struct PixelLruCache {
    max_entries: usize,
    max_bytes: usize,
    total_bytes: usize,
    tick: u64,
    entries: HashMap<String, LruEntry>,
}

impl PixelLruCache {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            max_entries,
            max_bytes,
            total_bytes: 0,
            tick: 0,
            entries: HashMap::new(),
        }
    }

    pub fn get(&mut self, key: &str) -> Option<&ImagePixels> {
        let entry = self.entries.get_mut(key)?;
        self.tick = self.tick.wrapping_add(1);
        entry.last_used = self.tick;
        Some(&entry.pixels)
    }

    pub fn insert(&mut self, key: String, val: ImagePixels) {
        if let Some(old) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.pixels.bgra.len());
        }

        let item_bytes = val.bgra.len();
        if self.max_entries == 0 || item_bytes > self.max_bytes {
            return;
        }

        while !self.entries.is_empty()
            && (self.entries.len() >= self.max_entries
                || self.total_bytes.saturating_add(item_bytes) > self.max_bytes)
        {
            let oldest_key = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(k, _)| k.clone());
            if let Some(k) = oldest_key {
                if let Some(removed) = self.entries.remove(&k) {
                    self.total_bytes = self.total_bytes.saturating_sub(removed.pixels.bgra.len());
                }
            } else {
                break;
            }
        }

        self.tick = self.tick.wrapping_add(1);
        self.total_bytes = self.total_bytes.saturating_add(item_bytes);
        self.entries.insert(
            key,
            LruEntry {
                pixels: val,
                last_used: self.tick,
            },
        );
    }

    pub fn remove(&mut self, key: &str) {
        if let Some(removed) = self.entries.remove(key) {
            self.total_bytes = self.total_bytes.saturating_sub(removed.pixels.bgra.len());
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }

    /// 按最近使用顺序收缩缓存至给定条目与字节上限（用于隐藏待机时仅保留首屏热缩略图，兼顾低内存与秒开零闪白）。
    pub fn trim_to(&mut self, keep_entries: usize, keep_bytes: usize) {
        while self.entries.len() > keep_entries || self.total_bytes > keep_bytes {
            let oldest_key = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(k, _)| k.clone());
            if let Some(k) = oldest_key {
                if let Some(removed) = self.entries.remove(&k) {
                    self.total_bytes = self.total_bytes.saturating_sub(removed.pixels.bgra.len());
                }
            } else {
                break;
            }
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_pixels(w: u32, h: u32, b: u8, g: u8, r: u8, a: u8) -> ImagePixels {
        let mut bgra = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            bgra.extend_from_slice(&[b, g, r, a]);
        }
        ImagePixels {
            width: w,
            height: h,
            bgra,
            has_alpha: a < 255,
        }
    }

    #[test]
    fn pixel_lru_cache_eviction_bounds() {
        let mut cache = PixelLruCache::new(2, 160);
        // 每个 4x4 像素占用 64 字节
        cache.insert("a".to_string(), make_pixels(4, 4, 1, 2, 3, 255));
        cache.insert("b".to_string(), make_pixels(4, 4, 4, 5, 6, 255));
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.total_bytes(), 128);

        // 刷新 "a" 为最近使用，插入 "c" 应淘汰 "b"
        assert!(cache.get("a").is_some());
        cache.insert("c".to_string(), make_pixels(4, 4, 7, 8, 9, 255));
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.total_bytes(), 128);
        assert!(cache.get("b").is_none());
        assert!(cache.get("a").is_some());
        assert!(cache.get("c").is_some());

        // 插入 144 字节（6x6）触发字节上限淘汰，全部旧项均应被驱逐
        cache.insert("big".to_string(), make_pixels(6, 6, 9, 9, 9, 255));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.total_bytes(), 144);
        assert!(cache.get("big").is_some());

        // 超过 max_bytes 的单条不存入且不破坏已有缓存约束
        cache.insert("huge".to_string(), make_pixels(10, 10, 0, 0, 0, 255));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.total_bytes(), 144);

        cache.remove("big");
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.total_bytes(), 0);
        cache.clear();
        assert!(cache.is_empty());
    }

    #[test]
    fn save_bgra_as_png_and_decode_scaled_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "ecorust_wic_test_{}_{}",
            std::process::id(),
            TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let png_path = dir.join("sample.png");
        let thumbs_dir = dir.join("thumbs");
        let src = make_pixels(16, 8, 0x33, 0x66, 0xCC, 0xFF);
        save_bgra_as_png(&src, &png_path).unwrap();
        assert!(png_path.is_file());

        // 原尺寸解码回环验证（不透明图 has_alpha == false）
        let decoded = decode_scaled_bgra(&png_path, 0, 0).unwrap();
        assert_eq!(decoded.width, 16);
        assert_eq!(decoded.height, 8);
        assert!(!decoded.has_alpha);
        assert_eq!(&decoded.bgra[0..4], &[0x33, 0x66, 0xCC, 0xFF]);

        // 等比缩放解码验证（16x8 -> 8x4，不放大）
        let scaled = decode_scaled_bgra(&png_path, 8, 8).unwrap();
        assert_eq!(scaled.width, 8);
        assert_eq!(scaled.height, 4);
        assert!(!scaled.has_alpha);

        // 缩略图缓存命名与复用（完整文件名避免 foo.png / foo.jpg 碰撞）
        assert_eq!(thumb_cache_filename("foo.png"), "foo.png_t960.png");
        assert_ne!(
            thumb_cache_filename("foo.png"),
            thumb_cache_filename("foo.jpg")
        );
        let thumb = load_or_create_thumbnail(&png_path, &thumbs_dir, 8, 8).unwrap();
        assert_eq!(thumb.width, 8);
        assert_eq!(thumb.height, 4);
        assert!(thumbs_dir.join(thumb_cache_filename("sample.png")).is_file());

        // PNG -> CF_DIB -> PNG 往返验证
        let (png_raw, dib_raw) = encode_png_to_dib_bytes(&png_path).unwrap();
        assert!(png_raw.starts_with(&PNG_SIGNATURE));
        assert_eq!(dib_raw.len(), 40 + 16 * 8 * 4);
        let from_dib_path = dir.join("from_dib.png");
        let (dw, dh, dbytes) =
            save_dib_or_png_to_file(None, Some(&dib_raw), &from_dib_path).unwrap();
        assert_eq!((dw, dh), (16, 8));
        assert!(dbytes > 0);
        let decoded_dib = decode_scaled_bgra(&from_dib_path, 0, 0).unwrap();
        assert_eq!(&decoded_dib.bgra[0..4], &[0x33, 0x66, 0xCC, 0xFF]);

        // 高分请求不走小缓存 + 过期小缓存自动刷新验证
        let hi_path = dir.join("hires.png");
        let hi_src = make_pixels(1200, 600, 0x10, 0x20, 0x30, 0xFF);
        save_bgra_as_png(&hi_src, &hi_path).unwrap();
        let hi_thumb_path = thumbs_dir.join(thumb_cache_filename("hires.png"));

        let card_px = load_or_create_thumbnail(&hi_path, &thumbs_dir, 480, 320).unwrap();
        assert_eq!((card_px.width, card_px.height), (480, 240));
        assert_eq!(read_png_header_dimensions(&hi_thumb_path), Some((960, 480)));

        // 超出 960x640 上限时直接回源原图，绝不被 960x480 缓存截断
        let full_px = load_or_create_thumbnail(&hi_path, &thumbs_dir, 1200, 600).unwrap();
        assert_eq!((full_px.width, full_px.height), (1200, 600));

        // 模拟旧版小缓存（200x100），请求 480x320 时应回源原图并刷新为 960x480
        let stale = make_pixels(200, 100, 0xAA, 0xBB, 0xCC, 0xFF);
        save_bgra_as_png(&stale, &hi_thumb_path).unwrap();
        let refreshed = load_or_create_thumbnail(&hi_path, &thumbs_dir, 480, 320).unwrap();
        assert_eq!((refreshed.width, refreshed.height), (480, 240));
        assert_eq!(read_png_header_dimensions(&hi_thumb_path), Some((960, 480)));

        // 透明 PNG：解码标记 has_alpha == true，CF_DIB 按白底合成，PNG 原字节保持透明
        let alpha_path = dir.join("alpha.png");
        let mut alpha_bgra = Vec::with_capacity(2 * 1 * 4);
        // 像素 0: 全透明黑 (0, 0, 0, 0) -> 白底合成应为 (255, 255, 255, 255)
        alpha_bgra.extend_from_slice(&[0, 0, 0, 0]);
        // 像素 1: 半透明黑 (0, 0, 0, 128) -> (0*128 + 255*127 + 127) / 255 = 127
        alpha_bgra.extend_from_slice(&[0, 0, 0, 128]);
        let alpha_src = ImagePixels {
            width: 2,
            height: 1,
            bgra: alpha_bgra,
            has_alpha: true,
        };
        save_bgra_as_png(&alpha_src, &alpha_path).unwrap();

        let decoded_alpha = decode_scaled_bgra(&alpha_path, 0, 0).unwrap();
        assert!(decoded_alpha.has_alpha);

        let (alpha_png_raw, alpha_dib_raw) = encode_png_to_dib_bytes(&alpha_path).unwrap();
        assert!(alpha_png_raw.starts_with(&PNG_SIGNATURE));
        assert_eq!(alpha_dib_raw.len(), 40 + 2 * 1 * 4);
        assert_eq!(&alpha_dib_raw[40..44], &[255, 255, 255, 255]);
        assert_eq!(&alpha_dib_raw[44..48], &[127, 127, 127, 255]);

        let _ = fs::remove_dir_all(&dir);
    }
}
