//! Windows GDI surface wrapper, export cards, callout stamps, and live overlay renderer.
mod card;
mod overlay;
mod select;
mod surface;

pub use card::{card, card_with_layout, recommend_vertical, render_callout_stamp};
pub use surface::{Surface, thumbnail};

use super::wide;
use windows_sys::Win32::Graphics::Gdi::*;

pub const BG: u32 = 0x14171e;
pub const DOCK: u32 = 0x1c202a;
pub const DOCK_BORDER: u32 = 0x2f3646;
pub const BTN: u32 = 0x252b38;
pub const BTN_HOVER: u32 = 0x343c4e;
pub const BTN_ACTIVE: u32 = 0x5d4ce4;
pub const BTN_DISABLED: u32 = 0x191d26;
pub const KEYCAP_BG: u32 = 0x151821;
pub const KEYCAP_FG: u32 = 0x8f98ab;
pub const ENTRY_BG: u32 = 0x1b202b;
pub const PAPER: u32 = 0xf4f5f1;
pub const MUTED: u32 = 0x98a1b3;
pub const DISABLED_FG: u32 = 0x565f72;
pub const MINT: u32 = 0x92f1bf;
pub const MINT_HOVER: u32 = 0xa9f6ce;
pub const INK: u32 = 0x13221b;
pub const DANGER: u32 = 0xff5d52;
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
            if bold { 650 } else { 400 },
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
