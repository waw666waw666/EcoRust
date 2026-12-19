//! Windows 原生 WinRT OCR 引擎封装（零外部模型、零常驻内存，仅在后台工作线程按需调用）。

use std::path::Path;

use windows::{
    core::HSTRING,
    Globalization::Language,
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat,
        BitmapTransform, ColorManagementMode, ExifOrientationMode, SoftwareBitmap,
    },
    Media::Ocr::OcrEngine,
    Storage::{FileAccessMode, StorageFile},
    Win32::{
        Foundation::{S_FALSE, S_OK},
        System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
    },
};

/// 作用域 RAII COM MTA 套间守卫：
/// 仅当 `CoInitializeEx(COINIT_MULTITHREADED)` 返回 `S_OK` / `S_FALSE` 时在析构时配对调用 `CoUninitialize`，
/// 遇到 `RPC_E_CHANGED_MODE` 或其他失败不调用，杜绝工作线程 COM 引用计数泄漏或错误卸载。
struct ComInitGuard {
    should_uninit: bool,
}

impl ComInitGuard {
    fn init_mta() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let should_uninit = hr == S_OK || hr == S_FALSE;
        Self { should_uninit }
    }
}

impl Drop for ComInitGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

/// 将路径规范化为 WinRT `StorageFile::GetFileFromPathAsync` 可接受的标准 Win32 绝对路径
/// （补全相对路径并剥离 `\\?\` 扩展前缀，统一反斜杠）。
fn normalize_winrt_path(path: &Path) -> Result<String, String> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| format!("获取当前工作目录失败: {e}"))?
            .join(path)
    };
    let resolved = std::fs::canonicalize(&abs).unwrap_or(abs);
    let raw = resolved.to_string_lossy();
    let stripped = if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.into_owned()
    };
    Ok(stripped.replace('/', r"\"))
}

/// 按优先级创建系统 OCR 引擎：用户语言配置 -> `zh-Hans-CN` -> `en-US` -> 任意已安装语言包。
fn create_ocr_engine() -> Result<OcrEngine, String> {
    if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok(engine);
    }
    for tag in ["zh-Hans-CN", "en-US"] {
        if let Ok(lang) = Language::CreateLanguage(&HSTRING::from(tag)) {
            if OcrEngine::IsLanguageSupported(&lang).unwrap_or(false) {
                if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                    return Ok(engine);
                }
            }
        }
    }
    if let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() {
        let count = langs.Size().unwrap_or(0);
        for i in 0..count {
            if let Ok(lang) = langs.GetAt(i) {
                if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                    return Ok(engine);
                }
            }
        }
    }
    Err("系统未安装可用的 Windows OCR 识别语言包".to_string())
}

/// 解码图像并确保像素格式为 BGRA8 且尺寸不超过 `OcrEngine::MaxImageDimension()`（兼容 4K/长截图）。
fn decode_ocr_bitmap(decoder: &BitmapDecoder) -> Result<SoftwareBitmap, String> {
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(2600).max(256);
    let orig_w = decoder.OrientedPixelWidth().or_else(|_| decoder.PixelWidth()).unwrap_or(0);
    let orig_h = decoder.OrientedPixelHeight().or_else(|_| decoder.PixelHeight()).unwrap_or(0);

    if orig_w > max_dim || orig_h > max_dim {
        let scale = (max_dim as f64 / orig_w.max(1) as f64)
            .min(max_dim as f64 / orig_h.max(1) as f64);
        let scaled_w = ((orig_w as f64 * scale).floor() as u32).clamp(1, max_dim);
        let scaled_h = ((orig_h as f64 * scale).floor() as u32).clamp(1, max_dim);

        let transform = BitmapTransform::new()
            .map_err(|e| format!("创建 OCR 缩放变换失败: {e}"))?;
        transform
            .SetScaledWidth(scaled_w)
            .map_err(|e| format!("设置 OCR 缩放宽度失败: {e}"))?;
        transform
            .SetScaledHeight(scaled_h)
            .map_err(|e| format!("设置 OCR 缩放高度失败: {e}"))?;
        let _ = transform.SetInterpolationMode(BitmapInterpolationMode::Fant);

        return decoder
            .GetSoftwareBitmapTransformedAsync(
                BitmapPixelFormat::Bgra8,
                BitmapAlphaMode::Premultiplied,
                &transform,
                ExifOrientationMode::RespectExifOrientation,
                ColorManagementMode::DoNotColorManage,
            )
            .map_err(|e| format!("启动 OCR 图像缩放解码失败: {e}"))?
            .get()
            .map_err(|e| format!("等待 OCR 图像缩放解码失败: {e}"));
    }

    match decoder
        .GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied)
        .and_then(|op| op.get())
    {
        Ok(bmp) => Ok(bmp),
        Err(_) => decoder
            .GetSoftwareBitmapAsync()
            .map_err(|e| format!("启动 OCR 位图解码失败: {e}"))?
            .get()
            .map_err(|e| format!("获取 OCR 位图失败: {e}")),
    }
}

/// 同步执行 Windows 原生 OCR 文本识别（仅应在后台工作线程调用，严禁阻塞 UI 线程）。
pub fn recognize_image_file(path: &Path) -> Result<String, String> {
    if !path.is_file() {
        return Err(format!("待识别图片不存在: {}", path.display()));
    }

    // 所有 WinRT 对象均在内部作用域中创建与析构，确保严格先于 `_com` 释放再执行 CoUninitialize
    let _com = ComInitGuard::init_mta();
    {
        let engine = create_ocr_engine()?;
        let winrt_path = normalize_winrt_path(path)?;

        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(winrt_path))
            .map_err(|e| format!("打开 OCR 图片文件失败: {e}"))?
            .get()
            .map_err(|e| format!("读取 OCR StorageFile 失败: {e}"))?;

        let stream = file
            .OpenAsync(FileAccessMode::Read)
            .map_err(|e| format!("打开 OCR 文件流失败: {e}"))?
            .get()
            .map_err(|e| format!("获取 OCR 文件流失败: {e}"))?;

        let decoder = BitmapDecoder::CreateAsync(&stream)
            .map_err(|e| format!("创建 WinRT 图像解码器失败: {e}"))?
            .get()
            .map_err(|e| format!("等待 WinRT 图像解码器失败: {e}"))?;

        let bitmap = decode_ocr_bitmap(&decoder)?;

        let result = engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| format!("启动 OCR 识别失败: {e}"))?
            .get()
            .map_err(|e| format!("等待 OCR 识别结果失败: {e}"))?;

        // 优先按行拼接以保留自然换行结构，回退至 result.Text()
        if let Ok(lines) = result.Lines() {
            let count = lines.Size().unwrap_or(0);
            if count > 0 {
                let mut out = Vec::with_capacity(count as usize);
                for i in 0..count {
                    if let Ok(line) = lines.GetAt(i) {
                        if let Ok(text) = line.Text() {
                            let s = text.to_string();
                            if !s.trim().is_empty() {
                                out.push(s);
                            }
                        }
                    }
                }
                if !out.is_empty() {
                    return Ok(out.join("\n"));
                }
            }
        }

        let text = result
            .Text()
            .map_err(|e| format!("提取 OCR 文本失败: {e}"))?;
        Ok(text.to_string().trim().to_string())
    }
}

/// 检查当前系统是否具备可用的 Windows 原生 OCR 引擎。
pub fn is_available() -> bool {
    let _com = ComInitGuard::init_mta();
    {
        let engine = create_ocr_engine();
        engine.is_ok()
    }
}
