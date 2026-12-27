use super::{draw, wide};
use ici::image::Image;
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr::copy_nonoverlapping};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HGLOBAL, HWND},
    System::{
        DataExchange::*,
        Memory::*,
        Ole::{CF_DIB, CF_UNICODETEXT},
    },
    UI::Controls::Dialogs::*,
};

pub fn choose(owner: HWND, save: bool) -> Result<Option<PathBuf>, String> {
    let mut path = vec![0u16; 32768];
    if save {
        let name = wide("ici.png");
        path[..name.len()].copy_from_slice(&name)
    }
    let filter = wide("PNG 이미지\0*.png\0");
    let ext = wide("png");
    let mut params = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as _,
        hwndOwner: owner,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as _,
        lpstrDefExt: ext.as_ptr(),
        Flags: OFN_EXPLORER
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
        unsafe {
            let block = Block(GlobalAlloc(GMEM_MOVEABLE, bytes.len()));
            if block.0.is_null() {
                return Err("클립보드 메모리 부족".into());
            }
            let dest = GlobalLock(block.0);
            if dest.is_null() {
                return Err("클립보드 버퍼 오류".into());
            }
            copy_nonoverlapping(bytes.as_ptr(), dest.cast(), bytes.len());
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
    let exclude = Block::make(&1u32.to_le_bytes())?;
    unsafe {
        let format =
            RegisterClipboardFormatW(wide("ExcludeClipboardContentFromMonitorProcessing").as_ptr());
        if format == 0 {
            return Err("기록 제외 설정 실패".into());
        }
        if OpenClipboard(hwnd) == 0 {
            return Err("클립보드 사용 중입니다. 다시 시도하거나 PNG로 저장하세요.".into());
        }
        let mut ok = false;
        if EmptyClipboard() != 0 && exclude.send(format) {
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

pub fn dib(img: &Image) -> Vec<u8> {
    let head = draw::info(img.w, img.h).bmiHeader;
    let mut bytes = Vec::with_capacity(size_of_val(&head) + img.pixels.len() * 4);
    // BITMAPINFOHEADER has no padding (40 bytes); negative height is top down.
    unsafe {
        bytes.extend_from_slice(std::slice::from_raw_parts(
            (&raw const head).cast::<u8>(),
            size_of_val(&head),
        ));
        bytes.extend_from_slice(std::slice::from_raw_parts(
            img.pixels.as_ptr().cast::<u8>(),
            img.pixels.len() * 4,
        ));
    }
    bytes
}
pub fn copy_image(hwnd: HWND, img: &Image) -> Result<(), String> {
    let png = unsafe { RegisterClipboardFormatW(wide("PNG").as_ptr()) };
    publish(
        hwnd,
        vec![
            (png, Block::make(&img.png()?)?),
            (CF_DIB.into(), Block::make(&dib(img))?),
        ],
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn top_down_bgra() {
        let img = Image::new(3, 2, 0x112233).unwrap();
        let data = dib(&img);
        assert_eq!(data.len(), 40 + 24);
        assert_eq!(&data[8..12], &(-2i32).to_le_bytes());
        assert_eq!(&data[40..44], &[0x33, 0x22, 0x11, 0xff]);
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
            let mask = RegisterClipboardFormatW(
                wide("ExcludeClipboardContentFromMonitorProcessing").as_ptr(),
            );
            assert_ne!(IsClipboardFormatAvailable(mask), 0);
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
        DestroyWindow(hwnd);
    }
}
