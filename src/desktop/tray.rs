use super::{cursor, wide};
use ici::config::{Config, parse_hotkey};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{
        BI_BITFIELDS, BITMAPV5HEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
        GetDC, ReleaseDC,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi},
        Input::KeyboardAndMouse::*,
        Shell::*,
        WindowsAndMessaging::*,
    },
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
pub const PASTE: u32 = 110;
pub const REPEAT: u32 = 111;
pub const RESTORE_PINS: u32 = 112;
pub const TOGGLE_PINS: u32 = 113;
pub const STITCH_SNAP: u32 = 114;
pub const STITCH_FINISH: u32 = 115;
pub const LOOP_SNAP: u32 = 116;
pub const LOOP_INSPECT: u32 = 117;
pub const LOOP_SAVE_APNG: u32 = 118;
pub const KEY: u32 = 120;
pub const HOTKEY_CUSTOM: usize = 140;
pub const HOTKEY_REPEAT: usize = 141;
pub const HOTKEY_OCR: usize = 142;

const KEYS: [(&str, u32, u32); 5] = [
    ("Ctrl + Alt + I", MOD_CONTROL | MOD_ALT, b'I' as u32),
    ("Ctrl + Shift + F8", MOD_CONTROL | MOD_SHIFT, VK_F8 as u32),
    ("Alt + Shift + Q", MOD_ALT | MOD_SHIFT, b'Q' as u32),
    ("Ctrl + Shift + A", MOD_CONTROL | MOD_SHIFT, b'A' as u32),
    ("Alt + Shift + S", MOD_ALT | MOD_SHIFT, b'S' as u32),
];

fn write(buf: &mut [u16], s: &str) {
    buf.fill(0);
    if let Some((_, init)) = buf.split_last_mut() {
        for (a, b) in init.iter_mut().zip(s.encode_utf16()) {
            *a = b;
        }
    }
}

fn create_tray_icon() -> (HICON, bool) {
    unsafe {
        let dpi = GetDpiForSystem().max(96);
        let size = (GetSystemMetricsForDpi(SM_CXSMICON, dpi).clamp(16, 64)) as u32;
        let pixels = ici::canvas::render_brand_icon(size);
        let hdr = BITMAPV5HEADER {
            bV5Size: size_of::<BITMAPV5HEADER>() as u32,
            bV5Width: size as i32,
            bV5Height: -(size as i32),
            bV5Planes: 1,
            bV5BitCount: 32,
            bV5Compression: BI_BITFIELDS,
            bV5RedMask: 0x00ff_0000,
            bV5GreenMask: 0x0000_ff00,
            bV5BlueMask: 0x0000_00ff,
            bV5AlphaMask: 0xff00_0000,
            ..Default::default()
        };
        let screen_dc = GetDC(null_mut());
        let mut bits = null_mut();
        let color_bmp = CreateDIBSection(
            screen_dc,
            (&raw const hdr).cast(),
            DIB_RGB_COLORS,
            &mut bits,
            null_mut(),
            0,
        );
        if !screen_dc.is_null() {
            ReleaseDC(null_mut(), screen_dc);
        }
        if !color_bmp.is_null() && !bits.is_null() {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
            let mask_bmp = CreateBitmap(size as i32, size as i32, 1, 1, null());
            let info = ICONINFO {
                fIcon: 1,
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask_bmp,
                hbmColor: color_bmp,
            };
            let icon = CreateIconIndirect(&info);
            if !mask_bmp.is_null() {
                DeleteObject(mask_bmp);
            }
            DeleteObject(color_bmp);
            if !icon.is_null() {
                return (icon, true);
            }
        } else if !color_bmp.is_null() {
            DeleteObject(color_bmp);
        }
        let fallback = LoadIconW(GetModuleHandleW(null()), 101usize as _);
        (fallback, false)
    }
}

pub struct Tray {
    data: NOTIFYICONDATAW,
    owns_icon: bool,
    key: Option<usize>,
    custom_label: Option<String>,
    has_repeat_key: bool,
    has_ocr_key: bool,
    pub restart: u32,
}
impl Tray {
    pub fn new(hwnd: HWND, config: &Config) -> Self {
        if cfg!(test) {
            return Self {
                data: NOTIFYICONDATAW::default(),
                owns_icon: false,
                key: None,
                custom_label: None,
                has_repeat_key: false,
                has_ocr_key: false,
                restart: 0,
            };
        }
        unsafe {
            let (icon, owns_icon) = create_tray_icon();
            let restart = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
            if restart != 0 {
                let _ = ChangeWindowMessageFilterEx(hwnd, restart, MSGFLT_ALLOW, null_mut());
            }
            let mut tray = Self {
                data: NOTIFYICONDATAW {
                    cbSize: size_of::<NOTIFYICONDATAW>() as _,
                    hWnd: hwnd,
                    uID: 1,
                    uCallbackMessage: EVENT,
                    hIcon: icon,
                    ..Default::default()
                },
                owns_icon,
                key: None,
                custom_label: None,
                has_repeat_key: false,
                has_ocr_key: false,
                restart,
            };
            if let Some(spec) = config.hotkey.as_deref().and_then(parse_hotkey)
                && RegisterHotKey(
                    hwnd,
                    HOTKEY_CUSTOM as i32,
                    spec.mods | MOD_NOREPEAT,
                    spec.vk,
                ) != 0
            {
                tray.custom_label = Some(spec.label);
            }
            if tray.custom_label.is_none() {
                if let Some(pref) = config.shortcut.filter(|&i| i < KEYS.len()) {
                    let _ = tray.set_key(pref);
                }
                if tray.key.is_none() {
                    for i in 0..KEYS.len() {
                        if tray.set_key(i) {
                            break;
                        }
                    }
                }
            }
            if let Some(spec) = config.hotkey_repeat.as_deref().and_then(parse_hotkey)
                && RegisterHotKey(
                    hwnd,
                    HOTKEY_REPEAT as i32,
                    spec.mods | MOD_NOREPEAT,
                    spec.vk,
                ) != 0
            {
                tray.has_repeat_key = true;
            }
            if let Some(spec) = config.hotkey_ocr.as_deref().and_then(parse_hotkey)
                && RegisterHotKey(hwnd, HOTKEY_OCR as i32, spec.mods | MOD_NOREPEAT, spec.vk) != 0
            {
                tray.has_ocr_key = true;
            }
            tray
        }
    }
    pub fn refresh_icon(&mut self, pending: bool) {
        if self.data.hWnd.is_null() || cfg!(test) {
            return;
        }
        let (icon, owns) = create_tray_icon();
        if icon.is_null() {
            return;
        }
        let old = self.data.hIcon;
        let old_owned = self.owns_icon;
        self.data.hIcon = icon;
        self.owns_icon = owns;
        let _ = self.update(false, pending, "");
        if old_owned && !old.is_null() {
            unsafe {
                DestroyIcon(old);
            }
        }
    }
    pub fn has_key(&self) -> bool {
        self.custom_label.is_some() || self.key.is_some()
    }
    pub fn shortcut(&self) -> &str {
        if let Some(custom) = &self.custom_label {
            return custom.as_str();
        }
        self.key.map(|k| KEYS[k].0).unwrap_or("트레이 아이콘 클릭")
    }
    pub fn active_key(&self) -> Option<usize> {
        if self.custom_label.is_some() {
            None
        } else {
            self.key
        }
    }
    pub fn set_key(&mut self, index: usize) -> bool {
        if self.custom_label.is_none() && self.key == Some(index) {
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
            if self.custom_label.take().is_some() {
                UnregisterHotKey(self.data.hWnd, HOTKEY_CUSTOM as i32);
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
        let shortcut = self.shortcut().to_string();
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
}

pub struct MenuState {
    pub pending: bool,
    pub waiting: bool,
    pub pins: usize,
    pub pins_hidden: bool,
    pub has_through_pins: bool,
    pub has_last_region: bool,
    pub stitch_frames: usize,
    pub loop_frames: usize,
    pub delay_sec: u32,
    pub custom_hotkey: Option<String>,
}

pub fn popup_menu(hwnd: HWND, active_key: Option<usize>, state: MenuState) -> u32 {
    unsafe {
        let h = CreatePopupMenu();
        if h.is_null() {
            return 0;
        }
        let append = |id: u32, s: &str, flags: u32| {
            AppendMenuW(h, flags, id as usize, wide(s).as_ptr());
        };
        if state.waiting {
            append(STOP, "화면 선택 취소", 0);
        } else {
            append(
                CALL,
                if state.pending {
                    "B 참고 화면 선택"
                } else {
                    "화면 선택"
                },
                0,
            );
            if state.has_last_region {
                append(REPEAT, "같은 위치 다시 선택", 0);
                append(
                    STITCH_SNAP,
                    &format!("수동 스크롤 프레임 추가 ({}장)", state.stitch_frames),
                    0,
                );
                if state.stitch_frames > 0 {
                    append(STITCH_FINISH, "이어붙인 화면 편집 열기", 0);
                }
                append(
                    LOOP_SNAP,
                    &format!("마이크로 루프 스냅 ({}장 · RAM)", state.loop_frames),
                    0,
                );
                if state.loop_frames >= 2 {
                    append(LOOP_INSPECT, "루프 A·B 정밀 대조 열기", 0);
                    append(LOOP_SAVE_APNG, "루프 APNG 저장…", 0);
                }
            }
            append(DELAY, &format!("{}초 뒤 화면 선택", state.delay_sec), 0);
            append(PASTE, "클립보드 이미지 열기", 0);
            append(OPEN, "이미지 파일 열기…", 0);
            if state.pending {
                append(CANCEL, "참고 선택 취소 · A로 돌아가기", 0)
            } else {
                append(SAMPLE, "샘플로 연습", 0)
            }
        }
        if state.has_through_pins {
            append(RESTORE_PINS, "고정 창 클릭 투과 해제", 0);
        }
        if state.pins > 0 {
            append(
                TOGGLE_PINS,
                if state.pins_hidden {
                    "고정 창 다시 보이기"
                } else {
                    "고정 창 모두 숨기기"
                },
                0,
            );
            append(
                CLEAR_PINS,
                &format!("고정 창 모두 닫기 ({})", state.pins),
                0,
            );
        }
        append(0, "", MF_SEPARATOR);
        if let Some(custom) = &state.custom_hotkey {
            append(
                0,
                &format!("사용자 단축키: {custom}"),
                MF_CHECKED | MF_GRAYED,
            );
        }
        for (i, (s, _, _)) in KEYS.iter().enumerate() {
            append(
                KEY + i as u32,
                s,
                if active_key == Some(i) { MF_CHECKED } else { 0 },
            );
        }
        append(0, "", MF_SEPARATOR);
        append(HELP, concat!("사용법 · ici ", env!("CARGO_PKG_VERSION")), 0);
        append(EXIT, "ici 종료", 0);
        let pos = cursor();
        SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(
            h,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pos.x,
            pos.y,
            0,
            hwnd,
            null_mut(),
        );
        DestroyMenu(h);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        id as _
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
            if self.custom_label.is_some() {
                UnregisterHotKey(self.data.hWnd, HOTKEY_CUSTOM as i32);
            }
            if self.has_repeat_key {
                UnregisterHotKey(self.data.hWnd, HOTKEY_REPEAT as i32);
            }
            if self.has_ocr_key {
                UnregisterHotKey(self.data.hWnd, HOTKEY_OCR as i32);
            }
            Shell_NotifyIconW(NIM_DELETE, &self.data);
            if self.owns_icon && !self.data.hIcon.is_null() {
                DestroyIcon(self.data.hIcon);
            }
        }
    }
}
