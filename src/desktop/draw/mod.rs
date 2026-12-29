//! Windows GDI surface wrapper, export cards, callout stamps, and live overlay renderer.
mod card;
mod overlay;
mod select;
mod surface;

pub use card::{
    card, card_with_layout, card_with_options, recommend_vertical, render_callout_stamp,
};
pub use ici::theme::*;
pub use surface::{Surface, thumbnail};

use super::wide;
use std::ptr::null;
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HWND},
    Graphics::Gdi::*,
    System::LibraryLoader::{GetProcAddress, LoadLibraryW},
};

pub const CENTER: u32 = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
pub const LEFT: u32 = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
pub const RIGHT: u32 = DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;

pub fn colorref(rgb: u32) -> u32 {
    rgb.swap_bytes() >> 8
}

pub fn info(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as _,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn font(px: i32, bold: bool) -> HFONT {
    unsafe {
        CreateFontW(
            -px,
            0,
            0,
            0,
            if bold { 700 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            0,
            0,
            CLEARTYPE_QUALITY as _,
            0,
            wide("Malgun Gothic").as_ptr(),
        )
    }
}

/// Grayscale anti-aliased Korean UI font for transparent callout stamps
/// (avoids ClearType RGB subpixel fringing against alpha masks).
pub fn font_antialiased(px: i32, bold: bool) -> HFONT {
    unsafe {
        CreateFontW(
            -px,
            0,
            0,
            0,
            if bold { 700 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            0,
            0,
            ANTIALIASED_QUALITY as _,
            0,
            wide("Malgun Gothic").as_ptr(),
        )
    }
}

/// Fixed-width font for HEX swatches, coordinates, zoom percentages, and keycaps.
pub fn mono_font(px: i32, bold: bool) -> HFONT {
    unsafe {
        CreateFontW(
            -px,
            0,
            0,
            0,
            if bold { 700 } else { 400 },
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            0,
            0,
            CLEARTYPE_QUALITY as _,
            0,
            wide("Consolas").as_ptr(),
        )
    }
}

/// Best-effort dark themed scrollbar for the child EDIT control on Windows 10/11.
pub fn apply_dark_scrollbar(hwnd: HWND) {
    unsafe {
        let lib = LoadLibraryW(wide("uxtheme.dll").as_ptr());
        if lib.is_null() {
            return;
        }
        if let Some(proc) = GetProcAddress(lib, c"SetWindowTheme".as_ptr().cast()) {
            let set_theme: unsafe extern "system" fn(HWND, *const u16, *const u16) -> i32 =
                std::mem::transmute(proc);
            let _ = set_theme(hwnd, wide("DarkMode_Explorer").as_ptr(), null());
        }
        FreeLibrary(lib);
    }
}
