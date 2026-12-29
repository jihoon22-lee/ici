//! One requested frame per session. WinRT objects never leave the calling thread.
use ici::{
    image::{Area, Image},
    ocr::{Reading, Word},
};
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use windows::{
    Foundation::TypedEventHandler,
    Globalization::Language,
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        Imaging::{
            BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform,
            ColorManagementMode, ExifOrientationMode, SoftwareBitmap,
        },
    },
    Media::Ocr::OcrEngine,
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream},
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::*,
            Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, IDXGIDevice},
            Gdi::HMONITOR,
        },
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
            RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
        },
    },
    core::{HSTRING, IInspectable, Interface, factory},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
// Capture and OCR run on separate workers. Keep the MTA alive across gaps
// between them so cached WinRT factories remain valid for the whole app.
use windows_sys::Win32::System::Com::{
    CO_MTA_USAGE_COOKIE, CoDecrementMTAUsage, CoIncrementMTAUsage,
};
pub struct ProcessRuntime(CO_MTA_USAGE_COOKIE);
impl ProcessRuntime {
    pub fn start() -> Option<Self> {
        let mut cookie = std::ptr::null_mut();
        (unsafe { CoIncrementMTAUsage(&mut cookie) } >= 0).then(|| Self(cookie))
    }
}
impl Drop for ProcessRuntime {
    fn drop(&mut self) {
        unsafe {
            CoDecrementMTAUsage(self.0);
        }
    }
}
struct Runtime;
impl Runtime {
    fn start() -> Result<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        Ok(Self)
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

pub fn visible_windows(monitor: Area, skip_hwnd: isize) -> Vec<Area> {
    if cfg!(test) {
        return vec![];
    }
    use windows_sys::{
        Win32::{
            Foundation::{HWND, LPARAM, RECT},
            Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            UI::WindowsAndMessaging::{
                EnumWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowRect, IsIconic,
                IsWindowVisible, WS_EX_TOOLWINDOW,
            },
        },
        core::BOOL,
    };
    struct State {
        monitor: Area,
        skip: HWND,
        out: Vec<Area>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, lp: LPARAM) -> BOOL {
        let state = unsafe { &mut *(lp as *mut State) };
        if hwnd == state.skip
            || unsafe { IsWindowVisible(hwnd) } == 0
            || unsafe { IsIconic(hwnd) } != 0
        {
            return 1;
        }
        let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        if ex & WS_EX_TOOLWINDOW != 0 {
            return 1;
        }
        // Fast local pre-filter before paying two cross-process DWM LPC roundtrips.
        let mut quick_rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut quick_rect) } != 0 {
            let m = state.monitor;
            if i64::from(quick_rect.right) <= i64::from(m.x) - 16
                || i64::from(quick_rect.left) >= i64::from(m.x) + i64::from(m.w) + 16
                || i64::from(quick_rect.bottom) <= i64::from(m.y) - 16
                || i64::from(quick_rect.top) >= i64::from(m.y) + i64::from(m.h) + 16
            {
                return 1;
            }
        }
        let mut cloaked = 0u32;
        let _ = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&raw mut cloaked).cast(),
                size_of::<u32>() as u32,
            )
        };
        if cloaked != 0 {
            return 1;
        }
        let mut rect = RECT::default();
        let ok = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&raw mut rect).cast(),
                size_of::<RECT>() as u32,
            )
        } >= 0
            || unsafe { GetWindowRect(hwnd, &mut rect) } != 0;
        if !ok {
            return 1;
        }
        let raw_w = i64::from(rect.right) - i64::from(rect.left);
        let raw_h = i64::from(rect.bottom) - i64::from(rect.top);
        if raw_w < 24 || raw_h < 24 || raw_w > i64::from(i32::MAX) || raw_h > i64::from(i32::MAX) {
            return 1;
        }
        let raw = Area::new(rect.left, rect.top, raw_w as i32, raw_h as i32);
        if let Some(clipped) = raw.clip(state.monitor) {
            let local = Area::new(
                clipped.x - state.monitor.x,
                clipped.y - state.monitor.y,
                clipped.w,
                clipped.h,
            );
            if local.w < state.monitor.w || local.h < state.monitor.h {
                state.out.push(local);
            }
        }
        if state.out.len() >= 48 { 0 } else { 1 }
    }
    let mut state = State {
        monitor,
        skip: skip_hwnd as HWND,
        out: Vec::new(),
    };
    unsafe {
        EnumWindows(Some(visit), (&raw mut state) as LPARAM);
    }
    state.out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ImageKind {
    Png,
    Jpeg,
    Bmp,
    Webp,
}

fn sniff_image_kind(head: &[u8]) -> Option<ImageKind> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageKind::Png)
    } else if head.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(ImageKind::Jpeg)
    } else if head.starts_with(b"BM") {
        Some(ImageKind::Bmp)
    } else if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some(ImageKind::Webp)
    } else {
        None
    }
}

/// Decode PNG, JPEG, BMP, or WebP from disk with TOCTOU-safe 64 MiB limit,
/// magic-byte sniffing, WIC codec allowlist, 36M pixel cap, single-frame limit,
/// and white-background alpha flattening.
pub fn read_image_file(path: &std::path::Path) -> std::result::Result<Image, String> {
    use std::io::Read;
    const MAX_BYTES: u64 = 64 * 1024 * 1024;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("일반 이미지 파일을 선택하세요.".into());
    }
    if meta.len() == 0 || meta.len() > MAX_BYTES {
        return Err("64MB 이하의 이미지 파일을 선택하세요.".into());
    }
    let mut bytes = Vec::new();
    let reserve = (meta.len() as usize).min(MAX_BYTES as usize);
    bytes
        .try_reserve_exact(reserve)
        .map_err(|_| "이미지 파일 메모리가 부족합니다.")?;
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_BYTES {
        return Err("64MB 이하의 이미지 파일을 선택하세요.".into());
    }
    let kind = sniff_image_kind(&bytes)
        .ok_or("지원하는 정지 이미지(PNG · JPG · BMP · WebP)를 선택하세요.")?;
    if kind == ImageKind::Png {
        return Image::read_png(std::io::Cursor::new(bytes));
    }
    std::thread::spawn(move || {
        decode_winrt(&bytes, kind).map_err(|e| format!("이미지를 열지 못했습니다.\n{e}"))
    })
    .join()
    .map_err(|_| "이미지 디코딩 작업이 중단됐습니다.".to_string())?
}

fn decode_winrt(bytes: &[u8], kind: ImageKind) -> Result<Image> {
    const WEBP_DECODER_ID: windows::core::GUID =
        windows::core::GUID::from_u128(0x7693e886_51c9_4070_8419_9f70738ec8fa);
    let _rt = Runtime::start()?;
    let writer = DataWriter::new()?;
    writer.WriteBytes(bytes)?;
    let buf = writer.DetachBuffer()?;
    let stream = InMemoryRandomAccessStream::new()?;
    stream.WriteAsync(&buf)?.join()?;
    stream.Seek(0)?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let codec_id = decoder.DecoderInformation()?.CodecId()?;
    let allowed = [
        BitmapDecoder::PngDecoderId()?,
        BitmapDecoder::JpegDecoderId()?,
        BitmapDecoder::BmpDecoderId()?,
        WEBP_DECODER_ID,
    ];
    if !allowed.contains(&codec_id) {
        return Err("지원하는 정지 이미지(PNG · JPG · BMP · WebP)를 선택하세요.".into());
    }
    if decoder.FrameCount()? > 1 {
        return Err("정지 이미지(PNG · JPG · BMP · WebP)를 선택하세요.".into());
    }
    let w = i32::try_from(decoder.OrientedPixelWidth()?)
        .map_err(|_| "지원 범위를 벗어난 이미지입니다.")?;
    let h = i32::try_from(decoder.OrientedPixelHeight()?)
        .map_err(|_| "지원 범위를 벗어난 이미지입니다.")?;
    let mut out = Image::new(w, h, 0xffffff)?;
    let transform = BitmapTransform::new()?;
    let provider = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Straight,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?;
    let raw = provider.DetachPixelData()?;
    if raw.len() != out.pixels.len() * 4 {
        return Err("이미지 픽셀 크기가 일치하지 않습니다.".into());
    }
    // Some 32-bit GDI BMPs carry an all-zero alpha channel; treat them as opaque.
    let preserve_zero_alpha =
        kind == ImageKind::Bmp && raw.as_chunks::<4>().0.iter().all(|&[_, _, _, a]| a == 0);
    if preserve_zero_alpha {
        for (dest, &[b, g, r, _]) in out.pixels.iter_mut().zip(raw.as_chunks::<4>().0) {
            *dest = 0xff000000 | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
        }
    } else {
        for (dest, &[b, g, r, a]) in out.pixels.iter_mut().zip(raw.as_chunks::<4>().0) {
            *dest = ici::image::flatten_white(r, g, b, a);
        }
    }
    Ok(out)
}

pub fn capture(monitor: isize, cancel: &AtomicBool) -> std::result::Result<Image, String> {
    if cfg!(test) {
        return Err("Monitor capture disabled in tests".into());
    }
    frame(Target::Monitor(monitor), cancel).map_err(|e| {
        format!("화면을 가져올 수 없습니다. 트레이에서 이미지 파일을 열 수도 있습니다.\n{e}")
    })
}

enum Target {
    Monitor(isize),
    #[cfg(test)]
    Fixture(isize),
}
fn frame(target: Target, cancel: &AtomicBool) -> Result<Image> {
    let _rt = Runtime::start()?;
    if !GraphicsCaptureSession::IsSupported()? {
        return Err("화면 캡처 미지원".into());
    }
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    let item: GraphicsCaptureItem = match target {
        Target::Monitor(handle) => unsafe { interop.CreateForMonitor(HMONITOR(handle as _))? },
        #[cfg(test)]
        Target::Fixture(hwnd) => unsafe {
            interop.CreateForWindow(windows::Win32::Foundation::HWND(hwnd as _))?
        },
    };
    let size = item.Size()?;
    let mut setup = None;
    let mut last_err: Option<Box<dyn std::error::Error>> = None;
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let attempt = (|| -> Result<(
            ID3D11Device,
            ID3D11DeviceContext,
            Direct3D11CaptureFramePool,
            GraphicsCaptureSession,
        )> {
            let mut device = None;
            let mut context = None;
            unsafe {
                D3D11CreateDevice(
                    None,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )?;
            }
            let dev = device.ok_or("그래픽 장치 오류")?;
            let ctx = context.ok_or("그래픽 컨텍스트 오류")?;
            let dx: IDXGIDevice = dev.cast()?;
            let rt: IDirect3DDevice =
                unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dx)? }.cast()?;
            // Windows 11 build 26200 can dispatch capture cleanup after the last
            // apartment has closed (observed GraphicsCapture.dll_unloaded). Keep
            // only the already activated code module resident, never a frame,
            // capture session, target window or monitor connection.
            unsafe {
                use windows_sys::Win32::System::LibraryLoader::{
                    GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW,
                };
                let mut module = std::ptr::null_mut();
                GetModuleHandleExW(
                    GET_MODULE_HANDLE_EX_FLAG_PIN,
                    windows_sys::core::w!("GraphicsCapture.dll"),
                    &mut module,
                );
            }
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                &rt,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                1,
                size,
            )?;
            let session = match pool.CreateCaptureSession(&item) {
                Ok(s) => s,
                Err(e) => {
                    let _ = pool.Close();
                    return Err(e.into());
                }
            };
            Ok((dev, ctx, pool, session))
        })();
        match attempt {
            Ok(v) => {
                setup = Some(v);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let (dev, ctx, pool, session) = match setup {
        Some(v) => v,
        None => return Err(last_err.unwrap_or_else(|| "그래픽 장치 오류".into())),
    };
    let ready = Arc::new((Mutex::new(false), Condvar::new()));
    let signal = ready.clone();
    let arrived_token = pool.FrameArrived(&TypedEventHandler::<
        Direct3D11CaptureFramePool,
        IInspectable,
    >::new(move |_, _| {
        let (lock, cvar) = &*signal;
        if let Ok(mut arrived) = lock.lock() {
            *arrived = true;
            cvar.notify_all();
        }
        Ok(())
    }))?;
    // End the session on every path, including a display change or a timeout.
    let result = (|| -> Result<Image> {
        session.SetIsCursorCaptureEnabled(false)?;
        // Suppress the Windows 11 yellow capture border flash when policy allows.
        let _ = session.SetIsBorderRequired(false);
        if cancel.load(Ordering::Relaxed) {
            return Err("캡처 취소".into());
        }
        session.StartCapture()?;
        let start = Instant::now();
        let frame = loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("캡처 취소".into());
            }
            if let Ok(f) = pool.TryGetNextFrame() {
                break f;
            }
            let Some(remaining) = Duration::from_secs(2).checked_sub(start.elapsed()) else {
                return Err("첫 프레임 시간 초과".into());
            };
            let (lock, cvar) = &*ready;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            if *guard {
                *guard = false;
                drop(guard);
            } else {
                let (mut g, _) = cvar
                    .wait_timeout(guard, remaining.min(Duration::from_millis(25)))
                    .unwrap_or_else(|e| e.into_inner());
                *g = false;
            }
        };
        let actual = frame.ContentSize()?;
        if size != actual {
            let _ = frame.Close();
            return Err("디스플레이 변경 감지".into());
        }
        let surface: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        // SAFETY: the staging texture matches the capture format and device. Read
        // only valid pixels (not driver padding) while the surface is mapped.
        let read_result = unsafe {
            let texture: ID3D11Texture2D = surface.GetInterface()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);
            let mut image = Image::new(actual.Width, actual.Height, 0)?;
            if desc.Width != image.w as u32 || desc.Height != image.h as u32 {
                return Err("해상도 변경 감지".into());
            }
            if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
                || desc.SampleDesc.Count != 1
                || desc.MipLevels != 1
                || desc.ArraySize != 1
            {
                return Err("지원하지 않는 캡처 픽셀 형식입니다.".into());
            }
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging = None;
            dev.CreateTexture2D(&desc, None, Some(&mut staging))?;
            let staging = staging.ok_or("캡처 버퍼 준비 실패")?;
            ctx.CopyResource(&staging, &texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            struct MappedGuard<'a> {
                ctx: &'a ID3D11DeviceContext,
                res: &'a ID3D11Texture2D,
            }
            impl Drop for MappedGuard<'_> {
                fn drop(&mut self) {
                    unsafe {
                        self.ctx.Unmap(self.res, 0);
                    }
                }
            }
            let _unmap = MappedGuard {
                ctx: &ctx,
                res: &staging,
            };
            let row_bytes = (image.w as usize)
                .checked_mul(4)
                .ok_or("캡처 버퍼 크기 오류")?;
            if mapped.pData.is_null() || (mapped.RowPitch as usize) < row_bytes {
                return Err("캡처 메모리 매핑 오류".into());
            }
            let pitch = mapped.RowPitch as usize;
            for (y, row) in image.pixels.chunks_exact_mut(image.w as usize).enumerate() {
                let offset = y.checked_mul(pitch).ok_or("캡처 오프셋 오류")?;
                let ptr = mapped.pData.cast::<u8>().add(offset);
                std::ptr::copy_nonoverlapping(ptr, row.as_mut_ptr().cast(), row_bytes);
                for px in row.iter_mut() {
                    *px |= 0xff000000;
                }
            }
            Ok(image)
        };
        let _ = frame.Close();
        read_result
    })();
    let _ = pool.RemoveFrameArrived(arrived_token);
    let _ = session.Close();
    let _ = pool.Close();
    result
}

static OCR_LANG_CACHE: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
static OCR_MAX_DIM_CACHE: std::sync::OnceLock<i32> = std::sync::OnceLock::new();

/// Returns cached installed Windows OCR languages without blocking the UI thread.
/// Populated lazily inside the OCR worker thread on first run.
pub fn cached_ocr_languages() -> Option<Vec<(String, String)>> {
    if cfg!(test) {
        return None;
    }
    OCR_LANG_CACHE.get().cloned()
}

/// Returns cached `OcrEngine::MaxImageDimension()`, defaulting to 4096 before first OCR run.
pub fn ocr_max_dimension() -> i32 {
    OCR_MAX_DIM_CACHE.get().copied().unwrap_or(4096)
}

fn populate_ocr_metadata() {
    if OCR_MAX_DIM_CACHE.get().is_none()
        && let Ok(limit) = OcrEngine::MaxImageDimension()
    {
        let _ = OCR_MAX_DIM_CACHE.set((limit as i32).max(512));
    }
    if OCR_LANG_CACHE.get().is_none() {
        let langs = query_ocr_languages_in_apartment();
        if !langs.is_empty() {
            let _ = OCR_LANG_CACHE.set(langs);
        }
    }
}

fn query_ocr_languages_in_apartment() -> Vec<(String, String)> {
    let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() else {
        return vec![];
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for lang in langs {
        let Ok(tag_h) = lang.LanguageTag() else {
            continue;
        };
        let tag = tag_h.to_string();
        let lower = tag.to_ascii_lowercase();
        let label = if lower.starts_with("ko") {
            "한국어".to_string()
        } else if lower.starts_with("en") {
            "English".to_string()
        } else if lower.starts_with("ja") {
            "日本語".to_string()
        } else if lower.starts_with("zh-hant")
            || lower.starts_with("zh-tw")
            || lower.starts_with("zh-hk")
        {
            "中文(繁)".to_string()
        } else if lower.starts_with("zh") {
            "中文(简)".to_string()
        } else {
            lang.NativeName()
                .or_else(|_| lang.DisplayName())
                .map(|s| s.to_string())
                .unwrap_or_else(|_| tag.clone())
        };
        if !out.iter().any(|(_, existing)| *existing == label) {
            out.push((tag, label));
        }
    }
    out.sort_by_key(|(tag, _)| {
        let l = tag.to_ascii_lowercase();
        if l.starts_with("ko") {
            0
        } else if l.starts_with("en") {
            1
        } else if l.starts_with("ja") {
            2
        } else if l.starts_with("zh-hans") || l.starts_with("zh-cn") {
            3
        } else if l.starts_with("zh") {
            4
        } else {
            5
        }
    });
    out
}

pub fn recognize(image: &Image, tag: &str) -> std::result::Result<String, String> {
    recognize_layout(image, tag, &AtomicBool::new(false)).map(|r| r.text)
}
pub fn recognize_layout(
    image: &Image,
    tag: &str,
    cancel: &AtomicBool,
) -> std::result::Result<Reading, String> {
    read(image, tag, cancel).map_err(|e| {
        format!("글자를 읽지 못했습니다. Windows 언어 팩을 확인하거나 다른 언어를 선택하세요.\n{e}")
    })
}
fn read(image: &Image, tag: &str, cancel: &AtomicBool) -> Result<Reading> {
    let _rt = Runtime::start()?;
    populate_ocr_metadata();
    let limit = OcrEngine::MaxImageDimension()? as i32;
    let _ = OCR_MAX_DIM_CACHE.set(limit.max(512));
    if image.w.max(image.h) > limit {
        return Err(format!("가로·세로 {limit}px 이내의 부분을 선택하세요.").into());
    }
    let engine = if tag.is_empty() {
        OcrEngine::TryCreateFromUserProfileLanguages()?
    } else {
        let lang = Language::CreateLanguage(&HSTRING::from(tag))?;
        if !OcrEngine::IsLanguageSupported(&lang)? {
            return Err(format!("{tag} OCR 미설치").into());
        }
        OcrEngine::TryCreateFromLanguage(&lang)?
    };
    let (padded, pad) = ici::ocr::pad_for_ocr_cow(image, limit)?;
    let writer = DataWriter::new()?;
    // u32 BGRA is contiguous on Windows x64; WriteBytes takes a copy.
    let bytes = unsafe {
        std::slice::from_raw_parts(padded.pixels.as_ptr().cast::<u8>(), padded.pixels.len() * 4)
    };
    writer.WriteBytes(bytes)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        padded.w,
        padded.h,
    )?;
    drop(padded);
    if cancel.load(Ordering::Acquire) {
        return Err("인식 취소".into());
    }
    let op = engine.RecognizeAsync(&bitmap)?;
    let done: Arc<(
        Mutex<Option<windows::core::Result<windows::Media::Ocr::OcrResult>>>,
        Condvar,
    )> = Arc::new((Mutex::new(None), Condvar::new()));
    let signal = done.clone();
    op.when(move |res| {
        let (lock, cvar) = &*signal;
        if let Ok(mut slot) = lock.lock() {
            *slot = Some(res);
            cvar.notify_all();
        }
    })?;
    let started = Instant::now();
    let result = loop {
        if cancel.load(Ordering::Acquire) || started.elapsed() > Duration::from_secs(12) {
            let _ = op.Cancel();
            return Err("인식 취소 또는 시간 초과".into());
        }
        let (lock, cvar) = &*done;
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(res) = guard.as_ref() {
            break res.clone()?;
        }
        let (guard, _) = cvar
            .wait_timeout(guard, Duration::from_millis(50))
            .unwrap_or_else(|e| e.into_inner());
        if let Some(res) = guard.as_ref() {
            break res.clone()?;
        }
    };
    let mut lines = Vec::new();
    let mut words = Vec::new();
    for line in result.Lines()? {
        lines.push(line.Text()?.to_string());
        for item in line.Words()? {
            let r = item.BoundingRect()?;
            words.push(Word {
                bounds: Area::new(
                    r.X.round() as _,
                    r.Y.round() as _,
                    r.Width.round() as _,
                    r.Height.round() as _,
                ),
                text: item.Text()?.to_string(),
            })
        }
    }
    ici::ocr::unpad_and_filter_words(&mut words, pad, image.bounds());
    Ok(Reading::from_lines(lines, words))
}

/// Exercise the capture path without acquiring a desktop or any other app's
/// window. The test owns the HWND until the capture thread has joined.
#[test]
#[ignore = "requires an interactive Windows compositor and briefly shows a synthetic window"]
fn capture_only_the_fixture_window() {
    let _process = ProcessRuntime::start().unwrap();
    use super::wide;
    use std::{
        ptr::{null, null_mut},
        sync::mpsc,
    };
    use windows_sys::Win32::{
        Foundation::*, Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    };
    unsafe extern "system" fn fixture(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
        match msg {
            WM_CLOSE => 0,
            WM_PAINT => unsafe {
                let mut p = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut p);
                let brush = CreateSolidBrush(0x7cd62a);
                FillRect(dc, &p.rcPaint, brush);
                DeleteObject(brush);
                EndPaint(hwnd, &p);
                0
            },
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }
    unsafe {
        let name = wide("Ici.Test.Solid");
        let h = GetModuleHandleW(null());
        assert_ne!(
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(fixture),
                hInstance: h,
                lpszClassName: name.as_ptr(),
                ..Default::default()
            }),
            0
        );
        let window = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            name.as_ptr(),
            name.as_ptr(),
            WS_POPUP,
            0,
            0,
            240,
            112,
            null_mut(),
            null_mut(),
            h,
            null(),
        );
        assert!(!window.is_null());
        SetWindowPos(
            window,
            HWND_BOTTOM,
            0,
            0,
            240,
            112,
            SWP_SHOWWINDOW | SWP_NOACTIVATE,
        );
        UpdateWindow(window);
        let handle = window as isize;
        for _ in 0..3 {
            let (tx, rx) = mpsc::channel();
            let worker = std::thread::spawn(move || {
                let result = frame(Target::Fixture(handle), &AtomicBool::new(false))
                    .map_err(|e| e.to_string());
                let _ = tx.send(result);
            });
            let mut msg = MSG::default();
            let result = loop {
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
                match rx.recv_timeout(Duration::from_millis(10)) {
                    Ok(img) => break img,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    _ => panic!("capture worker disconnected"),
                }
            };
            worker.join().unwrap();
            let image = result.unwrap();
            let rgb = image
                .pixel(ici::image::Point::new(image.w / 2, image.h / 2))
                .unwrap();
            for (shift, expected) in [(16, 42), (8, 214), (0, 124)] {
                assert!(
                    ((rgb >> shift) & 0xffu32).abs_diff(expected) <= 8,
                    "unexpected synthetic color {rgb:#08x}"
                );
            }
        }
        DestroyWindow(window);
        UnregisterClassW(name.as_ptr(), h);
    }
}
