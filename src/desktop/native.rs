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
        Imaging::{BitmapPixelFormat, SoftwareBitmap},
    },
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::*,
            Dxgi::IDXGIDevice,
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

pub fn capture(monitor: isize, cancel: &AtomicBool) -> std::result::Result<Image, String> {
    if cfg!(test) {
        return Err("Monitor capture disabled in tests".into());
    }
    frame(Target::Monitor(monitor), cancel)
        .map_err(|e| format!("화면을 가져올 수 없습니다. 트레이에서 PNG를 열 수도 있습니다.\n{e}"))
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
    let mut device = None;
    let mut context = None;
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        if unsafe {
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
            )
        }
        .is_ok()
        {
            break;
        }
    }
    let dev = device.ok_or("그래픽 장치 오류")?;
    let ctx = context.ok_or("그래픽 컨텍스트 오류")?;
    let dx: IDXGIDevice = dev.cast()?;
    let rt: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dx)? }.cast()?;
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
    let size = item.Size()?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &rt,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        1,
        size,
    )?;
    let session = pool.CreateCaptureSession(&item)?;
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
            return Err("디스플레이 변경 감지".into());
        }
        let surface: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        // SAFETY: the staging texture matches the capture format and device. Read
        // only valid pixels (not driver padding) while the surface is mapped.
        unsafe {
            let texture: ID3D11Texture2D = surface.GetInterface()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);
            let mut image = Image::new(actual.Width, actual.Height, 0)?;
            if desc.Width != image.w as u32 || desc.Height != image.h as u32 {
                return Err("해상도 변경 감지".into());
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
            for (y, row) in image.pixels.chunks_exact_mut(image.w as usize).enumerate() {
                let ptr = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                std::ptr::copy_nonoverlapping(ptr, row.as_mut_ptr().cast(), row.len() * 4);
            }
            ctx.Unmap(&staging, 0);
            Ok(image)
        }
    })();
    let _ = pool.RemoveFrameArrived(arrived_token);
    let _ = session.Close();
    let _ = pool.Close();
    result
}

pub fn available_ocr_languages() -> Vec<(String, String)> {
    let Ok(_rt) = Runtime::start() else {
        return vec![];
    };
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
        } else if lower.starts_with("zh") {
            "中文".to_string()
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
        } else {
            3
        }
    });
    out.truncate(3);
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
    let limit = OcrEngine::MaxImageDimension()? as i32;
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
    let (padded, pad) = ici::ocr::pad_for_ocr(image, limit)?;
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
    if cancel.load(Ordering::Relaxed) {
        return Err("인식 취소".into());
    }
    let op = engine.RecognizeAsync(&bitmap)?;
    let started = Instant::now();
    while op.Status()?.0 == 0 {
        if cancel.load(Ordering::Relaxed) || started.elapsed() > Duration::from_secs(12) {
            let _ = op.Cancel();
            return Err("인식 취소 또는 시간 초과".into());
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    let result = op.GetResults()?;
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
    ici::ocr::unpad_words(&mut words, pad, image.bounds());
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
