use super::{draw, wide};
use ici::image::Image;
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr::copy_nonoverlapping};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HGLOBAL, HWND, SYSTEMTIME},
    System::{
        DataExchange::*,
        Memory::*,
        Ole::{CF_DIB, CF_DIBV5, CF_UNICODETEXT},
        SystemInformation::{GetLocalTime, GetSystemTime},
    },
    UI::Controls::Dialogs::*,
};

pub fn utc_now_rfc3339() -> String {
    let mut st = SYSTEMTIME::default();
    unsafe { GetSystemTime(&mut st) };
    ici::context::format_utc_rfc3339(
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond,
    )
}

pub fn choose_idk_clip(owner: HWND, prefix: &str) -> Result<Option<PathBuf>, String> {
    let mut path = vec![0u16; 32768];
    let mut st = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut st) };
    let default = ici::context::format_clip_filename(
        prefix, st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond,
    );
    let name = wide(&default);
    path[..name.len()].copy_from_slice(&name);
    let filter = wide("idk 클립 (*.idk.clip.json)\0*.idk.clip.json\0JSON 파일\0*.json\0");
    let ext = wide("json");
    let mut params = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as _,
        hwndOwner: owner,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as _,
        lpstrDefExt: ext.as_ptr(),
        Flags: OFN_EXPLORER
            | OFN_DONTADDTORECENT
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_OVERWRITEPROMPT,
        ..Default::default()
    };
    unsafe {
        if GetSaveFileNameW(&mut params) == 0 {
            let code = CommDlgExtendedError();
            if code != 0 {
                return Err(format!("파일 선택 오류 {code}"));
            }
            return Ok(None);
        }
    }
    Ok(Some(PathBuf::from(OsString::from_wide(
        &path[..path.iter().position(|&u| u == 0).unwrap_or(path.len())],
    ))))
}

pub fn choose(owner: HWND, save: bool, prefix: &str) -> Result<Option<PathBuf>, String> {
    let mut path = vec![0u16; 32768];
    if save {
        let mut st = SYSTEMTIME::default();
        unsafe { GetLocalTime(&mut st) };
        let default = ici::save::format_filename(
            prefix, st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond,
        );
        let name = wide(&default);
        path[..name.len()].copy_from_slice(&name)
    }
    let filter = if save {
        wide("PNG 이미지\0*.png\0")
    } else {
        wide(
            "이미지 파일 (PNG; JPG; BMP; WebP)\0*.png;*.jpg;*.jpeg;*.bmp;*.webp\0PNG 이미지\0*.png\0",
        )
    };
    let ext = wide("png");
    let mut params = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as _,
        hwndOwner: owner,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as _,
        lpstrDefExt: ext.as_ptr(),
        Flags: OFN_EXPLORER
            | OFN_DONTADDTORECENT
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    unsafe {
        if (if save {
            GetSaveFileNameW(&mut params)
        } else {
            GetOpenFileNameW(&mut params)
        }) == 0
        {
            let code = CommDlgExtendedError();
            if code != 0 {
                return Err(format!("파일 선택 오류 {code}"));
            }
            return Ok(None);
        }
    }
    Ok(Some(PathBuf::from(OsString::from_wide(
        &path[..path.iter().position(|&u| u == 0).unwrap_or(path.len())],
    ))))
}

// Allocate all formats before opening the clipboard. Ownership transfers only
// for formats accepted by SetClipboardData.
struct Block(HGLOBAL);
impl Block {
    fn make(bytes: &[u8]) -> Result<Self, String> {
        Self::parts(&[bytes])
    }
    fn parts(parts: &[&[u8]]) -> Result<Self, String> {
        unsafe {
            let block = Block(GlobalAlloc(
                GMEM_MOVEABLE,
                parts.iter().map(|p| p.len()).sum(),
            ));
            if block.0.is_null() {
                return Err("클립보드 메모리 부족".into());
            }
            let dest = GlobalLock(block.0);
            if dest.is_null() {
                return Err("클립보드 버퍼 오류".into());
            }
            let mut ptr = dest.cast::<u8>();
            for bytes in parts {
                copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
                ptr = ptr.add(bytes.len());
            }
            GlobalUnlock(block.0);
            Ok(block)
        }
    }
    fn send(mut self, id: u32) -> bool {
        if id == 0 || unsafe { SetClipboardData(id, self.0) }.is_null() {
            return false;
        }
        self.0 = std::ptr::null_mut();
        true
    }
}
fn retry_open(mut open: impl FnMut() -> bool, mut wait: impl FnMut(u64)) -> bool {
    for delay in [5, 10, 20, 30, 40] {
        if open() {
            return true;
        }
        wait(delay);
    }
    open()
}
impl Drop for Block {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                GlobalFree(self.0);
            }
        }
    }
}
fn publish(hwnd: HWND, items: Vec<(u32, Block)>) -> Result<(), String> {
    #[cfg(test)]
    if std::env::var("RUNNER_ENVIRONMENT").as_deref() != Ok("github-hosted")
        || std::env::var("ICI_TEST_CLIPBOARD").as_deref() != Ok("disposable")
    {
        return Err("Clipboard access disabled in tests".into());
    }
    let exclude = Block::make(&1u32.to_le_bytes())?;
    let no_history = Block::make(&0u32.to_le_bytes())?;
    let no_cloud = Block::make(&0u32.to_le_bytes())?;
    unsafe {
        let fmt_monitor =
            RegisterClipboardFormatW(wide("ExcludeClipboardContentFromMonitorProcessing").as_ptr());
        let fmt_history = RegisterClipboardFormatW(wide("CanIncludeInClipboardHistory").as_ptr());
        let fmt_cloud = RegisterClipboardFormatW(wide("CanUploadClipboardDataToCloud").as_ptr());
        if fmt_monitor == 0 || fmt_history == 0 || fmt_cloud == 0 {
            return Err("기록 제외 설정 실패".into());
        }
        if !retry_open(
            || OpenClipboard(hwnd) != 0,
            |ms| std::thread::sleep(std::time::Duration::from_millis(ms)),
        ) {
            return Err("클립보드 사용 중입니다. 다시 시도하거나 PNG로 저장하세요.".into());
        }
        let mut ok = false;
        if EmptyClipboard() != 0
            && exclude.send(fmt_monitor)
            && no_history.send(fmt_history)
            && no_cloud.send(fmt_cloud)
        {
            for (id, b) in items {
                ok |= b.send(id)
            }
        }
        CloseClipboard();
        if !ok {
            return Err("복사하지 못했습니다. 다시 시도해 주세요.".into());
        }
    }
    Ok(())
}
pub fn copy_text(hwnd: HWND, text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("복사할 글자가 없습니다.".into());
    }
    let bytes: Vec<_> = wide(text).into_iter().flat_map(u16::to_le_bytes).collect();
    publish(hwnd, vec![(CF_UNICODETEXT.into(), Block::make(&bytes)?)])
}

fn with_dib<R>(img: &Image, use_parts: impl FnOnce(&[u8], &[u8]) -> R) -> R {
    let head = draw::info(img.w, img.h).bmiHeader;
    // BITMAPINFOHEADER has no padding (40 bytes); negative height is top down.
    unsafe {
        let header = std::slice::from_raw_parts((&raw const head).cast::<u8>(), size_of_val(&head));
        let pixels =
            std::slice::from_raw_parts(img.pixels.as_ptr().cast::<u8>(), img.pixels.len() * 4);
        use_parts(header, pixels)
    }
}
pub fn dib(img: &Image) -> Vec<u8> {
    with_dib(img, |head, pixels| [head, pixels].concat())
}
pub fn copy_image(hwnd: HWND, img: &Image) -> Result<(), String> {
    let png = unsafe { RegisterClipboardFormatW(wide("PNG").as_ptr()) };
    let file = Block::make(&img.png()?)?;
    let bitmap = with_dib(img, |head, pixels| Block::parts(&[head, pixels]))?;
    publish(hwnd, vec![(png, file), (CF_DIB.into(), bitmap)])
}

/// Parse an uncompressed 24-bit or 32-bit Windows CF_DIB / CF_DIBV5 payload into an opaque Image.
pub fn parse_dib(bytes: &[u8]) -> Result<Image, String> {
    Image::read_dib(bytes)
}

/// Explicitly read an image from the Windows clipboard when requested by the user.
pub fn read_image(hwnd: HWND) -> Result<Image, String> {
    #[cfg(test)]
    if std::env::var("RUNNER_ENVIRONMENT").as_deref() != Ok("github-hosted")
        || std::env::var("ICI_TEST_CLIPBOARD").as_deref() != Ok("disposable")
    {
        return Err("Clipboard access disabled in tests".into());
    }
    unsafe {
        let png_fmt = RegisterClipboardFormatW(wide("PNG").as_ptr());
        if !retry_open(
            || OpenClipboard(hwnd) != 0,
            |ms| std::thread::sleep(std::time::Duration::from_millis(ms)),
        ) {
            return Err("클립보드 사용 중입니다. 잠시 뒤 다시 시도하세요.".into());
        }
        let read_fmt = |fmt: u32| -> Option<Vec<u8>> {
            if fmt == 0 || IsClipboardFormatAvailable(fmt) == 0 {
                return None;
            }
            let handle = GetClipboardData(fmt);
            if handle.is_null() {
                return None;
            }
            let size = GlobalSize(handle);
            if size == 0 || size > 128 * 1024 * 1024 {
                return None;
            }
            let raw = GlobalLock(handle);
            if raw.is_null() {
                return None;
            }
            let mut copy = Vec::new();
            let result = if copy.try_reserve_exact(size).is_ok() {
                copy.extend_from_slice(std::slice::from_raw_parts(raw.cast::<u8>(), size));
                Some(copy)
            } else {
                None
            };
            GlobalUnlock(handle);
            result
        };
        let png_bytes = read_fmt(png_fmt);
        let dibv5_bytes = read_fmt(CF_DIBV5 as u32);
        let dib_bytes = if dibv5_bytes.is_none() || png_bytes.is_some() {
            read_fmt(CF_DIB as u32)
        } else {
            None
        };
        CloseClipboard();
        let mut last_err = None;
        if let Some(bytes) = png_bytes {
            match Image::read_png(std::io::Cursor::new(bytes)) {
                Ok(img) => return Ok(img),
                Err(e) => last_err = Some(e),
            }
        }
        if let Some(bytes) = dibv5_bytes {
            match parse_dib(&bytes) {
                Ok(img) => return Ok(img),
                Err(e) => last_err = Some(e),
            }
        }
        if let Some(bytes) = dib_bytes {
            match parse_dib(&bytes) {
                Ok(img) => return Ok(img),
                Err(e) => last_err = Some(e),
            }
        }
        if let Some(e) = last_err {
            return Err(e);
        }
    }
    Err("클립보드에 이미지가 없습니다.".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn busy_clipboard_retries_briefly_without_spin() {
        let mut attempts = 0;
        let mut elapsed = 0;
        assert!(retry_open(
            || {
                attempts += 1;
                attempts == 3
            },
            |ms| elapsed += ms
        ));
        assert_eq!(elapsed, 15);
        let mut elapsed = 0;
        assert!(!retry_open(|| false, |ms| elapsed += ms));
        assert_eq!(elapsed, 105);
    }
    #[test]
    fn top_down_bgra() {
        let img = Image::new(3, 2, 0x112233).unwrap();
        let data = dib(&img);
        assert_eq!(data.len(), 40 + 24);
        assert_eq!(&data[8..12], &(-2i32).to_le_bytes());
        assert_eq!(&data[40..44], &[0x33, 0x22, 0x11, 0xff]);
        let roundtrip = parse_dib(&data).unwrap();
        assert_eq!(roundtrip.pixels, img.pixels);
    }
}

// Only the disposable Windows CI runner may replace its clipboard.
#[test]
#[ignore = "overwrites the clipboard of an isolated GitHub-hosted Windows runner"]
fn isolated_clipboard_roundtrip() {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    assert_eq!(
        std::env::var("RUNNER_ENVIRONMENT").as_deref(),
        Ok("github-hosted")
    );
    assert_eq!(
        std::env::var("ICI_TEST_CLIPBOARD").as_deref(),
        Ok("disposable")
    );
    unsafe fn verify(hwnd: HWND, format: u32, expected: &[u8]) {
        unsafe {
            assert_ne!(OpenClipboard(hwnd), 0);
            assert_eq!(GetClipboardOwner(), hwnd);
            for (name, flag_val) in [
                ("ExcludeClipboardContentFromMonitorProcessing", 1u32),
                ("CanIncludeInClipboardHistory", 0u32),
                ("CanUploadClipboardDataToCloud", 0u32),
            ] {
                let id = RegisterClipboardFormatW(wide(name).as_ptr());
                assert_ne!(IsClipboardFormatAvailable(id), 0, "missing {name}");
                let fh = GetClipboardData(id);
                assert!(!fh.is_null(), "null data for {name}");
                assert!(GlobalSize(fh) >= 4);
                let fp = GlobalLock(fh);
                assert!(!fp.is_null());
                let raw_val = std::slice::from_raw_parts(fp.cast::<u8>(), 4);
                let matches_flag = raw_val == flag_val.to_le_bytes();
                GlobalUnlock(fh);
                assert!(matches_flag, "unexpected DWORD for {name}");
            }
            let handle = GetClipboardData(format);
            assert!(!handle.is_null());
            assert!(GlobalSize(handle) >= expected.len());
            let raw = GlobalLock(handle);
            assert!(!raw.is_null());
            let matches = std::slice::from_raw_parts(raw.cast::<u8>(), expected.len()) == expected;
            GlobalUnlock(handle);
            CloseClipboard();
            assert!(matches);
        }
    }
    unsafe {
        let hwnd = CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!hwnd.is_null());
        let text = "여기를, 이렇게.";
        copy_text(hwnd, text).unwrap();
        let bytes: Vec<_> = wide(text).into_iter().flat_map(u16::to_le_bytes).collect();
        verify(hwnd, CF_UNICODETEXT as u32, &bytes);
        let mut img = Image::new(5, 4, 0x996655).unwrap();
        img.fill(ici::image::Area::new(1, 1, 3, 1), 0xff00ff);
        copy_image(hwnd, &img).unwrap();
        verify(hwnd, CF_DIB as u32, &dib(&img));
        verify(
            hwnd,
            RegisterClipboardFormatW(wide("PNG").as_ptr()),
            &img.png().unwrap(),
        );
        let pasted = read_image(hwnd).unwrap();
        assert_eq!(pasted.pixels, img.pixels);
        DestroyWindow(hwnd);
    }
}
