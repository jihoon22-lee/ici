use super::{cursor, wide};
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

pub const EVENT: u32 = WM_APP + 10;
pub const CALL: u32 = 101;
pub const OPEN: u32 = 102;
pub const CANCEL: u32 = 103;
pub const EXIT: u32 = 104;
pub const SAMPLE: u32 = 105;
pub const DELAY: u32 = 106;
pub const STOP: u32 = 107;
pub const HELP: u32 = 108;
pub const CLEAR_PINS: u32 = 109;
pub const KEY: u32 = 110;
const KEYS: [(&str, u32, u32); 3] = [
    ("Ctrl + Alt + I", MOD_CONTROL | MOD_ALT, b'I' as u32),
    ("Ctrl + Shift + F8", MOD_CONTROL | MOD_SHIFT, VK_F8 as u32),
    ("Alt + Shift + Q", MOD_ALT | MOD_SHIFT, b'Q' as u32),
];

fn write(buf: &mut [u16], s: &str) {
    buf.fill(0);
    for (a, b) in buf
        .split_last_mut()
        .unwrap()
        .1
        .iter_mut()
        .zip(s.encode_utf16())
    {
        *a = b
    }
}

pub struct Tray {
    data: NOTIFYICONDATAW,
    key: Option<usize>,
    pub restart: u32,
}
impl Tray {
    pub fn new(hwnd: HWND, preferred_key: Option<usize>) -> Self {
        if cfg!(test) {
            return Self {
                data: NOTIFYICONDATAW::default(),
                key: None,
                restart: 0,
            };
        }
        let mut pixels = [0u32; 32 * 32];
        for y in 0..32usize {
            for x in 0..32usize {
                let d = x.min(31 - x) as i32;
                let e = y.min(31 - y) as i32;
                if (7 - d).max(0).pow(2) + (7 - e).max(0).pow(2) > 49 {
                    continue;
                }
                let text = ((5..8).contains(&x) || (24..27).contains(&x))
                    && ((8..11).contains(&y) || (13..24).contains(&y))
                    || ((11..21).contains(&x)
                        && (13..24).contains(&y)
                        && (x < 14 || !(16..21).contains(&y)));
                pixels[y * 32 + x] = if text { 0xff18261e } else { 0xff92f1bf }
            }
        }
        unsafe {
            let icon = CreateIcon(
                null_mut(),
                32,
                32,
                1,
                32,
                [0u8; 128].as_ptr(),
                pixels.as_ptr().cast(),
            );
            let mut tray = Self {
                data: NOTIFYICONDATAW {
                    cbSize: size_of::<NOTIFYICONDATAW>() as _,
                    hWnd: hwnd,
                    uID: 1,
                    uCallbackMessage: EVENT,
                    hIcon: icon,
                    ..Default::default()
                },
                key: None,
                restart: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            };
            if let Some(pref) = preferred_key.filter(|&i| i < KEYS.len()) {
                let _ = tray.set_key(pref);
            }
            if tray.key.is_none() {
                for i in 0..KEYS.len() {
                    if tray.set_key(i) {
                        break;
                    }
                }
            }
            tray
        }
    }
    pub fn shortcut(&self) -> &'static str {
        self.key.map(|k| KEYS[k].0).unwrap_or("트레이 아이콘 클릭")
    }
    pub fn set_key(&mut self, index: usize) -> bool {
        if self.key == Some(index) {
            return true;
        }
        let Some(&(_, mods, key)) = KEYS.get(index) else {
            return false;
        };
        unsafe {
            if RegisterHotKey(
                self.data.hWnd,
                KEY as i32 + index as i32,
                mods | MOD_NOREPEAT,
                key,
            ) == 0
            {
                return false;
            }
            if let Some(old) = self.key {
                UnregisterHotKey(self.data.hWnd, KEY as i32 + old as i32);
            }
        }
        self.key = Some(index);
        true
    }
    pub fn update(&mut self, first: bool, pending: bool, msg: &str) -> bool {
        if self.data.hWnd.is_null() {
            return true;
        }
        let hint = if pending {
            "참고할 화면 선택"
        } else {
            "화면 선택"
        };
        let shortcut = self.shortcut();
        write(
            &mut self.data.szTip,
            &format!("ici  •  {hint}  •  {shortcut}"),
        );
        self.data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        if !msg.is_empty() {
            self.data.uFlags |= NIF_INFO;
            self.data.dwInfoFlags = NIIF_INFO;
            write(&mut self.data.szInfoTitle, "ici.  Just point.");
            write(&mut self.data.szInfo, msg);
        }
        unsafe { Shell_NotifyIconW(if first { NIM_ADD } else { NIM_MODIFY }, &self.data) != 0 }
    }
    pub fn menu(&self, pending: bool, waiting: bool, pins: usize) -> u32 {
        unsafe {
            let h = CreatePopupMenu();
            let append = |id: u32, s: &str, flags: u32| {
                AppendMenuW(h, flags, id as usize, wide(s).as_ptr());
            };
            if waiting {
                append(STOP, "화면 선택 취소", 0);
            } else {
                append(
                    CALL,
                    if pending {
                        "B 참고 화면 선택"
                    } else {
                        "화면 선택"
                    },
                    0,
                );
                append(DELAY, "3초 뒤 화면 선택", 0);
                append(OPEN, "PNG 열기…", 0);
                if pending {
                    append(CANCEL, "참고 선택 취소 · A로 돌아가기", 0)
                } else {
                    append(SAMPLE, "샘플로 연습", 0)
                }
            }
            if pins > 0 {
                append(CLEAR_PINS, &format!("고정 창 모두 닫기  ({pins})"), 0);
            }
            append(0, "", MF_SEPARATOR);
            for (i, (s, _, _)) in KEYS.iter().enumerate() {
                append(
                    KEY + i as u32,
                    s,
                    if self.key == Some(i) { MF_CHECKED } else { 0 },
                );
            }
            append(0, "", MF_SEPARATOR);
            append(
                HELP,
                concat!("사용법   ·   ici ", env!("CARGO_PKG_VERSION")),
                0,
            );
            append(EXIT, "ici 종료", 0);
            let pos = cursor();
            SetForegroundWindow(self.data.hWnd);
            let id = TrackPopupMenu(
                h,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                pos.x,
                pos.y,
                0,
                self.data.hWnd,
                null_mut(),
            );
            DestroyMenu(h);
            PostMessageW(self.data.hWnd, WM_NULL, 0, 0);
            id as _
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        if self.data.hWnd.is_null() {
            return;
        }
        unsafe {
            if let Some(k) = self.key {
                UnregisterHotKey(self.data.hWnd, KEY as i32 + k as i32);
            }
            Shell_NotifyIconW(NIM_DELETE, &self.data);
            DestroyIcon(self.data.hIcon);
        }
    }
}
