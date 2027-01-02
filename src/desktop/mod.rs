mod actions;
mod ai;
mod draw;
mod ipc;
mod native;
mod output;
mod pin;
mod session;
mod smoke;
#[cfg(test)]
mod timings;
mod tray;
#[cfg(test)]
mod ui_tests;
mod uia;
mod zoom;

use ici::{
    edit::Intent,
    image::{Area, Image, Point},
    inspect, keymap, task,
};
use session::{Action, Page, Quick, Session};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{
        LibraryLoader::GetModuleHandleW,
        RemoteDesktop::{
            NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
            WTSUnRegisterSessionNotification,
        },
        Threading::CreateMutexW,
    },
    UI::{
        Controls::{
            EM_GETSEL, EM_REPLACESEL, EM_SCROLLCARET, EM_SETMARGINS, EM_SETSEL, EM_SETTABSTOPS,
        },
        HiDpi::*,
        Input::KeyboardAndMouse::*,
        Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP},
        WindowsAndMessaging::*,
    },
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) };
    p
}
fn tell(s: &str) {
    #[cfg(test)]
    if cfg!(test) {
        ui_tests::errors(s);
        return;
    }
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(s).as_ptr(),
            wide("ici. Just point.").as_ptr(),
            MB_OK | MB_ICONINFORMATION | MB_TOPMOST,
        );
    }
}
fn invalidate(w: HWND) {
    unsafe {
        InvalidateRect(w, null(), 0);
    }
}
fn invalidate_rect(w: HWND, a: Area) {
    let rect = RECT {
        left: a.x,
        top: a.y,
        right: a.right(),
        bottom: a.bottom(),
    };
    unsafe {
        InvalidateRect(w, &rect, 0);
    }
}

#[derive(Clone, Copy)]
struct Monitor {
    handle: isize,
    area: Area,
    dpi: u32,
}
fn monitor_from_handle(h: HMONITOR) -> Option<Monitor> {
    unsafe {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        if GetMonitorInfoW(h, &mut info) == 0 {
            return None;
        }
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        let r = info.rcMonitor;
        let (w, h_px) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h_px <= 0 {
            return None;
        }
        Some(Monitor {
            handle: h as _,
            area: Area::new(r.left, r.top, w, h_px),
            dpi: x.max(96),
        })
    }
}

fn enum_monitors() -> Vec<Monitor> {
    if cfg!(test) {
        return monitor().into_iter().collect();
    }
    unsafe extern "system" fn cb(h: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> i32 {
        let list = unsafe { &mut *(lp as *mut Vec<Monitor>) };
        if let Some(m) = monitor_from_handle(h) {
            list.push(m);
        }
        1
    }
    let mut out: Vec<Monitor> = Vec::new();
    unsafe {
        EnumDisplayMonitors(null_mut(), null(), Some(cb), (&raw mut out) as LPARAM);
    }
    out.sort_by_key(|m| (m.area.x, m.area.y));
    out
}

fn monitor() -> Result<Monitor, String> {
    unsafe {
        let h = MonitorFromPoint(cursor(), MONITOR_DEFAULTTONEAREST);
        monitor_from_handle(h).ok_or_else(|| "모니터 정보를 읽지 못했습니다.".into())
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CaptureOrigin {
    None,
    Monitor(isize),
    Demo,
    File,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Monitor,
    Repeat,
    StitchSnap,
    LoopSnap,
    Png,
    Clipboard,
    Sample,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum CapturePurpose {
    Normal,
    Stitch,
    Loop,
}
struct CaptureFrame {
    image: Image,
    monitor: Monitor,
    auto_crop: Option<Area>,
}
enum Modal {
    TrayMenu {
        hwnd: HWND,
        active_key: Option<usize>,
        state: tray::MenuState,
    },
    PinMenu {
        hwnd: HWND,
        collapsed: bool,
        total_pins: usize,
    },
    OpenFile {
        owner: HWND,
        display: Monitor,
    },
    SaveFile {
        owner: HWND,
        prefix: &'static str,
        pin_hwnd: Option<HWND>,
        keep_open: bool,
    },
    SaveIdkClip {
        owner: HWND,
        prefix: &'static str,
    },
    SaveApng {
        owner: HWND,
    },
    ConfirmPublishMcp {
        owner: HWND,
        context_json: String,
        summary: String,
        has_warning: bool,
    },
    ConfirmOcr {
        owner: HWND,
        tag: String,
        boost: bool,
        persist_lang: bool,
    },
    HelpBox {
        text: String,
    },
}

enum ModalResult {
    TrayMenu(u32),
    PinMenu(HWND, u32),
    OpenFile(Monitor, Option<PathBuf>),
    SaveFile(Option<HWND>, Option<PathBuf>, bool),
    SaveIdkClip(Option<PathBuf>),
    SaveApng(Option<PathBuf>),
    ConfirmPublishMcp(bool, String),
    ConfirmOcr(bool, String, bool, bool),
    Done,
}

const TRAY_RESTORE_TIMER: usize = 2;
pub(super) const WM_APP_TASK: u32 = WM_APP + 11;

struct App {
    hwnd: HWND,
    pins: Vec<pin::Pin>,
    pins_hidden: bool,
    editing_pin: Option<HWND>,
    countdown_hwnd: HWND,
    countdown_secs: u32,
    entry: HWND,
    entry_font: HFONT,
    entry_bg_brush: HBRUSH,
    tray: tray::Tray,
    config: ici::config::Config,
    s: Session,
    previous: HWND,
    paint_buffer: RefCell<Option<draw::Surface>>,

    frame: Option<task::Task<CaptureFrame>>,
    uia_task: Option<task::Task<ici::uia::UiaSnapshot>>,
    uia_stage2_task: Option<task::Task<ici::uia::UiaSnapshot>>,
    ai_task: Option<task::Task<ici::ai::AiResult>>,
    mcp: Option<ipc::McpServer>,
    active_point_req: Option<ipc::PendingPoint>,
    stitcher: Option<ici::stitch::ScrollStitcher>,
    loop_buf: ici::loop_buf::LoopBuffer,
    loop_origin: Option<Instant>,
    capture_purpose: CapturePurpose,
    pending_windows: Vec<Area>,
    pending_quick: Option<Quick>,
    text: Option<task::Task<ici::ocr::Reading>>,
    decode: Option<task::Task<Vec<Image>>>,
    pending_launch: Option<ici::launch::LaunchOptions>,
    ocr_boosted: bool,
    ocr_sub_offset: Option<(i32, i32)>,
    delay: Option<Instant>,
    toast_until: Option<Instant>,
    timer_active: bool,
    practice: bool,
    back: Page,
    swatch: Option<u32>,
    pressed: Option<Action>,
    mouse_select_drag: bool,
    select_pan_mouse: Option<Point>,
    in_modal: bool,
    pending_modal: Option<Modal>,
    pending_tray_restore: bool,
    pending_display_change: bool,
    pending_suspend: bool,
    tray_restore_retries: u8,
    wts_registered: bool,
    capture_origin: CaptureOrigin,
    last_region: Option<(isize, Area)>,
    demo_last_crop: Option<Area>,
}

impl Drop for App {
    fn drop(&mut self) {
        if let Some(req) = self.active_point_req.take() {
            req.cancel();
        }
        self.mcp = None;
        self.frame = None;
        self.uia_task = None;
        self.uia_stage2_task = None;
        self.ai_task = None;
        self.text = None;
        self.decode = None;
        self.destroy_countdown();
        self.pins.clear();
        unsafe {
            if self.timer_active && !self.hwnd.is_null() {
                KillTimer(self.hwnd, 1);
            }
            if !self.hwnd.is_null() {
                KillTimer(self.hwnd, TRAY_RESTORE_TIMER);
            }
            if self.wts_registered && !self.hwnd.is_null() {
                let _ = WTSUnRegisterSessionNotification(self.hwnd);
            }
            if !self.entry.is_null() && IsWindow(self.entry) != 0 {
                DestroyWindow(self.entry);
            }
            if !self.entry_font.is_null() {
                DeleteObject(self.entry_font);
            }
            if !self.entry_bg_brush.is_null() {
                let _ = ENTRY_BRUSH.try_with(|c| c.set(null_mut()));
                DeleteObject(self.entry_bg_brush);
            }
        }
    }
}

impl App {
    fn apply_preferences(&mut self) {
        if let Some(color) = self.config.ink_color {
            self.s.ink.color = color;
        }
        if let Some(weight) = self.config.ink_weight {
            self.s.ink.weight = weight;
        }
        if let Some(lang) = &self.config.ocr_lang {
            self.s.language = lang.clone();
        }
        self.s.pair_vertical = self.config.pair_vertical;
        self.s.ai_configured = self.config.ai_endpoint.is_some();
    }
    fn save_config(&self) {
        if !cfg!(test) {
            let _ = self.config.save_default();
        }
    }
    pub(super) fn set_help(&mut self, open: bool) {
        self.s.show_help = open;
        if self.s.is_input() {
            unsafe {
                ShowWindow(self.entry, if open { SW_HIDE } else { SW_SHOW });
                SetFocus(if open { self.hwnd } else { self.entry });
            }
        }
        invalidate(self.hwnd);
    }
    fn help(&mut self) {
        if self.s.page != Page::Hidden {
            self.set_help(!self.s.show_help);
            return;
        }
        self.pending_modal = Some(Modal::HelpBox {
            text: keymap::tray_help_text(env!("CARGO_PKG_VERSION"), self.tray.shortcut()),
        });
    }
    fn present(&self, hwnd: HWND, dc: HDC, dirty: Area) {
        let mut r = RECT::default();
        unsafe {
            GetClientRect(hwnd, &mut r);
        }
        if !self.countdown_hwnd.is_null() && hwnd == self.countdown_hwnd {
            if let Some(buf) = draw::Surface::new(r.right, r.bottom) {
                let area = Area::new(0, 0, r.right, r.bottom);
                buf.rect(area, draw::DOCK, 0);
                buf.canvas(|c| {
                    c.stroke_rounded_rect(area, 10.0, 2.0, draw::MINT, 240);
                });
                buf.mono_text(
                    area,
                    &format!("ici {}", self.countdown_secs),
                    (r.bottom / 2).max(14),
                    true,
                    draw::MINT,
                    draw::CENTER,
                );
                buf.present(dc);
            }
            return;
        }
        if hwnd != self.hwnd {
            if let Some(pin) = self.pins.iter().find(|p| p.hwnd == hwnd) {
                pin.paint(dc, r.right, r.bottom);
            }
            return;
        }
        let mut slot = self.paint_buffer.borrow_mut();
        if slot
            .as_ref()
            .is_none_or(|old| old.w != r.right || old.h != r.bottom)
        {
            *slot = draw::Surface::new(r.right, r.bottom);
        }
        let Some(buf) = slot.as_ref() else { return };
        self.s.paint(buf);
        buf.present_rect(dc, dirty)
    }
    fn select_ocr_word_in_entry(&self, needle: &str) {
        if needle.is_empty() {
            return;
        }
        unsafe {
            let len = GetWindowTextLengthW(self.entry);
            if len <= 0 {
                return;
            }
            let mut buf = vec![0u16; len as usize + 1];
            let n = GetWindowTextW(self.entry, buf.as_mut_ptr(), buf.len() as _);
            if n <= 0 {
                return;
            }
            let hay = &buf[..(n as usize).min(buf.len())];
            let pat: Vec<u16> = needle.encode_utf16().collect();
            if pat.is_empty() || pat.len() > hay.len() {
                return;
            }
            if let Some(pos) = hay.windows(pat.len()).position(|w| w == pat.as_slice()) {
                SendMessageW(self.entry, EM_SETSEL, pos, (pos + pat.len()) as isize);
                SendMessageW(self.entry, EM_SCROLLCARET, 0, 0);
                SetFocus(self.entry);
            }
        }
    }
    fn open_selected_callout_editor(&mut self) -> Result<bool, String> {
        let Some(idx) = self.s.active_shot().and_then(ici::edit::Shot::selected) else {
            return Ok(false);
        };
        let Some((mark, _)) = self
            .s
            .active_shot()
            .and_then(ici::edit::Shot::selected_mark)
        else {
            return Ok(false);
        };
        if mark.tool != ici::edit::Tool::Callout {
            return Ok(false);
        }
        let existing = mark.label.as_deref().unwrap_or("").to_string();
        let at = mark.a;
        let tail = mark.tail;
        self.s.callout_at = Some(at);
        self.s.callout_tail = tail;
        self.s.editing_callout_idx = Some(idx);
        self.entry_page(Page::Callout, &existing)?;
        Ok(true)
    }
    fn handle(&mut self, msg: u32, wp: usize, lp: isize) -> Result<bool, String> {
        let p = Point::new(lp as i16 as i32, (lp >> 16) as i16 as i32);
        match msg {
            WM_HOTKEY if wp == tray::HOTKEY_REPEAT => self.call(Source::Repeat)?,
            WM_HOTKEY if wp == tray::HOTKEY_OCR => {
                self.pending_quick = Some(Quick::Text);
                self.call(Source::Monitor)?;
            }
            WM_HOTKEY => self.call(Source::Monitor)?,
            WM_DROPFILES => {
                let hdrop = wp as HDROP;
                let mut paths = Vec::new();
                unsafe {
                    let count = DragQueryFileW(hdrop, u32::MAX, null_mut(), 0).min(2);
                    for i in 0..count {
                        let len = DragQueryFileW(hdrop, i, null_mut(), 0);
                        if len > 0 && len <= 32768 {
                            let mut buf = vec![0u16; len as usize + 1];
                            let n = DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32);
                            if n > 0 {
                                let p = PathBuf::from(String::from_utf16_lossy(
                                    &buf[..(n as usize).min(buf.len())],
                                ));
                                paths.push(p);
                            }
                        }
                    }
                    DragFinish(hdrop);
                }
                self.open_files_async(paths)?;
                return Ok(true);
            }
            WM_COPYDATA => {
                let cds = unsafe {
                    (lp as *const windows_sys::Win32::System::DataExchange::COPYDATASTRUCT).as_ref()
                };
                if let Some(cds) = cds
                    && !cds.lpData.is_null()
                    && cds.cbData > 0
                {
                    if cds.dwData == ici::launch::COPYDATA_MAGIC_V2
                        && (cds.cbData as usize) <= ici::launch::MAX_COPYDATA_V2_BYTES
                    {
                        let bytes = unsafe {
                            std::slice::from_raw_parts(cds.lpData.cast::<u8>(), cds.cbData as usize)
                        };
                        if let Some((raw_paths, opts)) = ici::launch::decode_copydata_v2(bytes) {
                            let paths: Vec<PathBuf> =
                                raw_paths.into_iter().filter(|p| p.is_file()).collect();
                            if !paths.is_empty() {
                                self.open_files_async_with_options(paths, Some(opts))?;
                            }
                        }
                    } else if cds.dwData == ici::launch::COPYDATA_MAGIC_V1
                        && (cds.cbData as usize) <= ici::launch::MAX_COPYDATA_V1_BYTES
                    {
                        let bytes = unsafe {
                            std::slice::from_raw_parts(cds.lpData.cast::<u8>(), cds.cbData as usize)
                        };
                        if let Some(raw_paths) = ici::launch::decode_copydata_v1(bytes) {
                            let paths: Vec<PathBuf> =
                                raw_paths.into_iter().filter(|p| p.is_file()).collect();
                            if !paths.is_empty() {
                                self.open_files_async(paths)?;
                            }
                        }
                    }
                }
                return Ok(true);
            }
            tray::EVENT => match lp as u32 {
                WM_LBUTTONUP => self.tray_action(tray::CALL)?,
                WM_RBUTTONUP => {
                    self.pending_modal = Some(Modal::TrayMenu {
                        hwnd: self.hwnd,
                        active_key: self.tray.active_key(),
                        state: tray::MenuState {
                            pending: self.s.pending(),
                            waiting: self.waiting(),
                            pins: self.pins.len(),
                            pins_hidden: self.pins_hidden,
                            has_through_pins: self.pins.iter().any(|p| p.click_through),
                            has_last_region: self.last_region.is_some(),
                            stitch_frames: self
                                .stitcher
                                .as_ref()
                                .map_or(0, ici::stitch::ScrollStitcher::frame_count),
                            loop_frames: self.loop_buf.len(),
                            delay_sec: self.config.delay_sec.unwrap_or(3).clamp(1, 10),
                            custom_hotkey: self.config.hotkey.clone(),
                        },
                    });
                }
                _ => return Ok(true),
            },
            WM_TIMER if wp == TRAY_RESTORE_TIMER => {
                if self.tray.update(true, self.s.pending(), "") || self.tray_restore_retries == 0 {
                    unsafe {
                        KillTimer(self.hwnd, TRAY_RESTORE_TIMER);
                    }
                    self.tray_restore_retries = 0;
                } else {
                    self.tray_restore_retries -= 1;
                }
                return Ok(true);
            }
            WM_APP_TASK | WM_TIMER => {
                if !self.poll()? {
                    return Ok(true);
                }
            }
            ipc::WM_APP_MCP => {
                let pending = self
                    .mcp
                    .as_ref()
                    .and_then(ipc::McpServer::try_take_point_request);
                if let Some(req) = pending {
                    if self.s.page == Page::Hidden
                        && !self.waiting()
                        && self.active_point_req.is_none()
                    {
                        self.s.mcp_banner = Some(format!(
                            "{}이(가) 화면 지정을 요청했습니다 — '{}' · Esc 취소 시 0바이트 반환",
                            req.req.client_name, req.req.reason
                        ));
                        self.active_point_req = Some(req);
                        if let Err(e) = self.call(Source::Monitor) {
                            if let Some(r) = self.active_point_req.take() {
                                r.cancel();
                            }
                            self.s.mcp_banner = None;
                            return Err(e);
                        }
                    } else {
                        req.cancel();
                    }
                }
                return Ok(true);
            }
            WM_DISPLAYCHANGE => self.handle_display_change(),
            WM_POWERBROADCAST if wp == PBT_APMSUSPEND as usize => self.handle_suspend(),
            WM_WTSSESSION_CHANGE
                if matches!(
                    wp as u32,
                    WTS_SESSION_LOCK | WTS_REMOTE_DISCONNECT | WTS_CONSOLE_DISCONNECT
                ) =>
            {
                self.handle_suspend();
            }
            WM_DPICHANGED => {
                self.tray.refresh_icon(self.s.pending());
                if self.s.page != Page::Hidden {
                    let dpi = (wp & 0xffff).max(96) as u32;
                    self.s.scale = Session::compute_scale(self.s.screen, dpi);
                    self.s.layout();
                }
            }
            WM_CLOSE => self.escape()?,
            // Holding Enter must not accept a new screen or empty the clipboard twice.
            WM_KEYDOWN
                if self.s.page != Page::Hidden
                    && (lp & (1 << 30) == 0 || (VK_LEFT..=VK_DOWN).contains(&(wp as u16))) =>
            {
                self.key(wp as u16)?
            }
            WM_MOUSEWHEEL
                if matches!(self.s.page, Page::Edit | Page::Inspect | Page::Ocr)
                    && !self.s.show_help =>
            {
                let r = self.s.screen;
                let local = Point::new(p.x - r.x, p.y - r.y);
                if self.s.view.contains(local) {
                    self.s.cursor = local;
                    self.s.magnify((wp >> 16) as i16 as i32, local);
                    self.swatch = None;
                    self.s.swatch = None;
                }
            }
            WM_MBUTTONDOWN if !self.s.show_help && self.s.begin_pan(p) => unsafe {
                SetCapture(self.hwnd);
            },
            WM_MBUTTONUP if self.s.zoom.pan.is_some() => {
                self.s.pan_to(p);
                self.s.zoom.pan = None;
                unsafe {
                    ReleaseCapture();
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP if self.s.zoom.pan.is_some() => return Ok(true),
            WM_LBUTTONDBLCLK => {
                self.s.cursor = p;
                if self.s.page == Page::Edit
                    && self.s.tool == ici::edit::Tool::Move
                    && self.s.view.contains(p)
                    && self.open_selected_callout_editor()?
                {
                    invalidate(self.hwnd);
                    return Ok(true);
                }
                return Ok(false);
            }
            WM_LBUTTONDOWN => {
                self.s.cursor = p;
                self.s.focused_btn = None;
                if self.s.show_help {
                    self.set_help(false);
                    return Ok(true);
                }
                if let Some(mode) = self.s.select_chip_hit(p) {
                    self.s.quick = mode;
                    invalidate(self.hwnd);
                    return Ok(true);
                }
                if let Some(apply) = self.s.redact_chip_hit(p) {
                    if apply {
                        self.apply_redact_hints();
                    } else {
                        self.dismiss_redact_hints();
                    }
                    invalidate(self.hwnd);
                    return Ok(true);
                }
                self.pressed = self.s.hit(p);
                if self.pressed.is_none() && self.s.page == Page::Pair && self.s.view.contains(p) {
                    let is_second = if self.s.is_pair_vertical() {
                        p.y >= self.s.view.y + self.s.view.h / 2
                    } else {
                        p.x >= self.s.view.x + self.s.view.w / 2
                    };
                    self.s.edit_shot(usize::from(is_second), true)?;
                    invalidate(self.hwnd);
                    return Ok(true);
                }
                if self.pressed.is_none()
                    && self.s.page == Page::Ocr
                    && self.text.is_none()
                    && self.s.view.contains(p)
                {
                    self.s.down = Some(p);
                    self.s.ocr_drag_rect = None;
                    self.s.shift_held = unsafe { GetKeyState(VK_SHIFT as _) < 0 };
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    invalidate(self.hwnd);
                    return Ok(true);
                }
                if self.pressed.is_none() && self.s.page == Page::Edit && self.s.view.contains(p) {
                    if self.s.tool == ici::edit::Tool::Callout {
                        self.s.down = Some(p);
                        unsafe {
                            SetCapture(self.hwnd);
                        }
                        invalidate(self.hwnd);
                        return Ok(true);
                    }
                    if self.s.tool == ici::edit::Tool::Move {
                        let Some((w, h)) = self.s.active_shot().map(ici::edit::Shot::size) else {
                            return Ok(true);
                        };
                        let src_pt = self.s.zoom.map(self.s.view, Area::new(0, 0, w, h), p);
                        let tol = ((w.max(h) as f64
                            / self.s.view.w.max(self.s.view.h).max(1) as f64)
                            * 10.0)
                            .round()
                            .clamp(6.0, 28.0) as i32;
                        if let Some(handle) = self
                            .s
                            .active_shot()
                            .and_then(|s| s.hit_selected_handle(src_pt, tol + 4))
                        {
                            self.s.active_handle = Some(handle);
                            self.s.shift_held = unsafe { GetKeyState(VK_SHIFT as _) < 0 };
                            self.s.down = Some(p);
                            unsafe {
                                SetCapture(self.hwnd);
                            }
                            invalidate(self.hwnd);
                            return Ok(true);
                        }
                        let hit = self.s.active_shot().and_then(|s| s.hit_mark(src_pt, tol));
                        if hit.is_none()
                            && self
                                .s
                                .active_shot()
                                .is_some_and(|s| s.hit_pre_trim_mark(src_pt, tol))
                        {
                            self.show_toast(
                                "자르기(X) 이전에 그린 표시는 이동할 수 없습니다 (Z로 자르기 취소 가능)",
                                false,
                            );
                        }
                        if let Some(shot) = self.s.active_shot_mut() {
                            shot.select(hit);
                        }
                        if hit.is_some() {
                            self.s.move_origin = Some(src_pt);
                            self.s.down = Some(p);
                            unsafe {
                                SetCapture(self.hwnd);
                            }
                        }
                        invalidate(self.hwnd);
                        return Ok(true);
                    }
                }
                if self.pressed.is_none()
                    && self.s.page == Page::Inspect
                    && self.s.view.contains(p)
                    && self
                        .s
                        .inspect
                        .as_ref()
                        .is_some_and(|i| i.mode == inspect::InspectMode::Flicker)
                {
                    self.s
                        .inspect_set_mode(inspect::InspectMode::Flicker, false);
                    invalidate(self.hwnd);
                    return Ok(true);
                }
                if self.pressed.is_none()
                    && (matches!(self.s.page, Page::Select | Page::Edit)
                        || self.s.inspect.as_ref().is_some_and(|i| {
                            matches!(
                                i.mode,
                                inspect::InspectMode::Split | inspect::InspectMode::Onion
                            )
                        }))
                    && self.s.view.contains(p)
                {
                    self.s.shift_held = unsafe { GetKeyState(VK_SHIFT as _) < 0 };
                    self.s.alt_held = unsafe { GetKeyState(VK_MENU as _) < 0 };
                    self.s.down = Some(p);
                    self.mouse_select_drag = self.s.page == Page::Select;
                    self.select_pan_mouse = None;
                    self.s.move_split()
                }
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            WM_LBUTTONUP => {
                let pressed = self.pressed.take();
                let was_panning = self.select_pan_mouse.take().is_some()
                    && self.mouse_select_drag
                    && unsafe { GetKeyState(VK_SPACE as _) < 0 };
                self.mouse_select_drag = false;
                if !was_panning {
                    self.s.cursor = p;
                }
                self.s.shift_held = unsafe { GetKeyState(VK_SHIFT as _) < 0 };
                self.s.alt_held = unsafe { GetKeyState(VK_MENU as _) < 0 };
                unsafe {
                    ReleaseCapture();
                }
                if self.s.page == Page::Edit
                    && self.s.tool == ici::edit::Tool::Callout
                    && let Some(down_pt) = self.s.down.take()
                {
                    if let Some((w, h)) = self.s.active_shot().map(ici::edit::Shot::size) {
                        let a_src = self.s.zoom.map(self.s.view, Area::new(0, 0, w, h), down_pt);
                        let b_src = self.s.zoom.map(self.s.view, Area::new(0, 0, w, h), p);
                        let drag_px = ((p.x - down_pt.x) as f64).hypot((p.y - down_pt.y) as f64);
                        self.s.editing_callout_idx = None;
                        if drag_px >= 10.0 {
                            self.s.callout_tail = Some(a_src);
                            self.s.callout_at = Some(b_src);
                        } else {
                            self.s.callout_tail = None;
                            self.s.callout_at = Some(a_src);
                        }
                        self.entry_page(Page::Callout, "")?;
                    }
                    invalidate(self.hwnd);
                    return Ok(true);
                }
                if self.s.page == Page::Ocr
                    && let Some(down_pt) = self.s.down.take()
                {
                    let drag_rect = self.s.ocr_drag_rect.take();
                    if let Some((w, h)) = self.s.active_shot().map(ici::edit::Shot::size) {
                        let a = self.s.zoom.map(self.s.view, Area::new(0, 0, w, h), down_pt);
                        let b = self.s.zoom.map(self.s.view, Area::new(0, 0, w, h), p);
                        let dist = ((p.x - down_pt.x) as f64).hypot((p.y - down_pt.y) as f64);
                        if dist >= 8.0 {
                            let rect = drag_rect.unwrap_or_else(|| Area::span(a, b));
                            if self.s.shift_held && rect.w >= 8 && rect.h >= 8 {
                                self.start_ocr_region(rect)?;
                            } else {
                                let picked: Vec<&str> = self
                                    .s
                                    .ocr_words
                                    .iter()
                                    .filter(|wd| {
                                        let cx = wd.bounds.x + wd.bounds.w / 2;
                                        let cy = wd.bounds.y + wd.bounds.h / 2;
                                        rect.contains(Point::new(cx, cy))
                                    })
                                    .map(|wd| wd.text.as_str())
                                    .collect();
                                if !picked.is_empty() {
                                    let joined = picked.join(" ");
                                    output::copy_text(self.hwnd, &joined)?;
                                    self.show_toast(
                                        format!("영역 단어 {}개 복사했습니다.", picked.len()),
                                        false,
                                    );
                                }
                            }
                        } else if let Some((idx, wd)) = self
                            .s
                            .ocr_words
                            .iter()
                            .enumerate()
                            .find(|(_, wd)| wd.bounds.contains(a))
                        {
                            let word_text = wd.text.clone();
                            self.s.ocr_selected_word = Some(idx);
                            if unsafe { GetKeyState(VK_CONTROL as _) < 0 } {
                                output::copy_text(self.hwnd, &word_text)?;
                                self.show_toast(format!("단어 복사: {word_text}"), false);
                            } else {
                                self.select_ocr_word_in_entry(&word_text);
                            }
                        }
                    }
                    invalidate(self.hwnd);
                    return Ok(true);
                }
                if self.s.down.is_some() {
                    self.end_drag()?;
                }
                if let Some(action) = pressed.filter(|a| Some(*a) == self.s.hit(p)) {
                    self.act(action)?
                }
            }
            WM_MOUSEMOVE => {
                if self.s.show_help {
                    return Ok(true);
                }
                self.s.focused_btn = None;
                let prev = self.s.cursor;
                let prev_swatch = self.swatch;
                let prev_win = self.s.hovered_window();
                let prev_chip = self.s.select_chip_hit(prev);
                self.s.pan_to(p);
                // Holding Space while mouse-dragging in Select pans the entire selection box.
                let mut panned_select = false;
                if self.s.page == Page::Select
                    && self.mouse_select_drag
                    && !self.s.match_size
                    && let Some(down) = self.s.down
                    && unsafe { GetKeyState(VK_SPACE as _) < 0 }
                {
                    let anchor = self.select_pan_mouse.replace(p).unwrap_or(prev);
                    let min_x = down.x.min(prev.x);
                    let max_x = down.x.max(prev.x);
                    let min_y = down.y.min(prev.y);
                    let max_y = down.y.max(prev.y);
                    let lo_x = self.s.view.x - min_x;
                    let hi_x = self.s.view.right() - max_x;
                    let lo_y = self.s.view.y - min_y;
                    let hi_y = self.s.view.bottom() - max_y;
                    let dx = if lo_x <= hi_x {
                        (p.x - anchor.x).clamp(lo_x, hi_x)
                    } else {
                        0
                    };
                    let dy = if lo_y <= hi_y {
                        (p.y - anchor.y).clamp(lo_y, hi_y)
                    } else {
                        0
                    };
                    self.s.down = Some(Point::new(down.x + dx, down.y + dy));
                    self.s.cursor = Point::new(prev.x + dx, prev.y + dy);
                    panned_select = true;
                }
                if !panned_select {
                    self.select_pan_mouse = None;
                    self.s.cursor = p;
                }
                if self.s.down.is_some() {
                    self.s.shift_held = unsafe { GetKeyState(VK_SHIFT as _) < 0 };
                    self.s.alt_held = unsafe { GetKeyState(VK_MENU as _) < 0 };
                    if self.s.page == Page::Ocr
                        && let Some(down_pt) = self.s.down
                        && let Some((w, h)) = self.s.active_shot().map(ici::edit::Shot::size)
                    {
                        let a = self.s.zoom.map(self.s.view, Area::new(0, 0, w, h), down_pt);
                        let b = self.s.zoom.map(self.s.view, Area::new(0, 0, w, h), p);
                        self.s.ocr_drag_rect = Some(Area::span(a, b));
                    }
                    self.s.move_split()
                }
                if self.s.view.contains(p)
                    && matches!(self.s.page, Page::Select | Page::Edit)
                    && let Some(img) = self.s.input.as_ref().or(self.s.preview.as_deref())
                {
                    self.swatch = img.pixel(self.s.zoom.map(self.s.view, img.bounds(), p));
                } else if self.s.page == Page::Edit {
                    self.swatch = None;
                }
                self.s.swatch = self.swatch;
                let hint_area = |at: Point| {
                    self.s.page == Page::Select
                        && (at.x - self.s.screen.w / 2).abs() <= self.s.px(330)
                        && at.y >= self.s.px(18)
                        && at.y < self.s.px(62)
                };
                if self.s.down.is_none()
                    && self.s.zoom.pan.is_none()
                    && self.s.hit(prev) == self.s.hit(p)
                    && prev_win == self.s.hovered_window()
                    && prev_chip == self.s.select_chip_hit(p)
                    && !(self.s.page == Page::Select && !self.s.show_help)
                    && hint_area(prev) == hint_area(p)
                {
                    if self.s.page == Page::Edit
                        && prev_swatch != self.swatch
                        && let Some(btn) = self.s.buttons.iter().find(|b| b.action == Action::Color)
                    {
                        // Only repaint the tiny top-right Color swatch button instead of full 4K.
                        invalidate_rect(self.hwnd, btn.area);
                    }
                    return Ok(true);
                }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                self.s.zoom.pan = None;
                self.s.down = None;
                self.s.move_origin = None;
                self.s.active_handle = None;
                self.s.ocr_drag_rect = None;
                self.mouse_select_drag = false;
                self.select_pan_mouse = None;
                self.pressed = None;
            }
            WM_RBUTTONUP => self.escape()?,
            WM_SETCURSOR => {
                let over_button = !self.s.show_help
                    && (self
                        .s
                        .hit(self.s.cursor)
                        .is_some_and(|a| self.s.is_enabled(a))
                        || self.s.select_chip_hit(self.s.cursor).is_some());
                let over_canvas = !self.s.show_help && self.s.view.contains(self.s.cursor);
                let over_move_mark = over_canvas
                    && self.s.page == Page::Edit
                    && self.s.tool == ici::edit::Tool::Move
                    && self.s.active_shot().is_some_and(|shot| {
                        let (w, h) = shot.size();
                        let pt = self
                            .s
                            .zoom
                            .map(self.s.view, Area::new(0, 0, w, h), self.s.cursor);
                        let tol = ((w.max(h) as f64
                            / self.s.view.w.max(self.s.view.h).max(1) as f64)
                            * 10.0)
                            .round()
                            .clamp(6.0, 28.0) as i32;
                        shot.hit_mark(pt, tol).is_some()
                    });
                let over_callout = over_canvas
                    && self.s.page == Page::Edit
                    && self.s.tool == ici::edit::Tool::Callout;
                let over_flicker = over_canvas
                    && self
                        .s
                        .inspect
                        .as_ref()
                        .is_some_and(|v| v.mode == inspect::InspectMode::Flicker);
                let cross = over_canvas
                    && matches!(self.s.page, Page::Select | Page::Edit)
                    && !over_button
                    && !over_move_mark
                    && !over_callout
                    && !(self.s.page == Page::Edit && self.s.tool == ici::edit::Tool::Move);
                let slide_h = over_canvas
                    && self
                        .s
                        .inspect
                        .as_ref()
                        .is_some_and(|v| v.is_split() && v.horizontal);
                let slide_w = over_canvas
                    && self.s.inspect.as_ref().is_some_and(|v| {
                        (v.is_split() && !v.horizontal) || v.mode == inspect::InspectMode::Onion
                    });
                unsafe {
                    SetCursor(LoadCursorW(
                        null_mut(),
                        if self.s.zoom.pan.is_some() || over_move_mark {
                            IDC_SIZEALL
                        } else if over_button || over_flicker {
                            IDC_HAND
                        } else if over_callout {
                            IDC_IBEAM
                        } else if cross {
                            IDC_CROSS
                        } else if slide_h {
                            IDC_SIZENS
                        } else if slide_w {
                            IDC_SIZEWE
                        } else {
                            IDC_ARROW
                        },
                    ));
                }
                return Ok(true);
            }
            id if id != 0 && id == self.tray.restart => {
                self.restore_tray();
            }
            _ => return Ok(false),
        }
        invalidate(self.hwnd);
        Ok(true)
    }
    fn handle_suspend(&mut self) {
        self.stitcher = None;
        self.loop_buf.clear();
        self.loop_origin = None;
        self.capture_purpose = CapturePurpose::Normal;
        self.stop_capture();
        if self.s.page != Page::Hidden {
            self.finish();
        }
    }
    fn handle_display_change(&mut self) {
        self.last_region = None;
        self.stitcher = None;
        self.loop_buf.clear();
        self.loop_origin = None;
        self.capture_purpose = CapturePurpose::Normal;
        self.stop_capture();
        if self.s.page != Page::Hidden {
            self.finish();
        }
        for pin in &mut self.pins {
            let _ = pin.clamp_to_display();
        }
    }
    fn restore_tray(&mut self) {
        if !self.tray.update(true, self.s.pending(), "") {
            self.tray_restore_retries = 5;
            unsafe {
                SetTimer(self.hwnd, TRAY_RESTORE_TIMER, 500, None);
            }
        }
    }
    fn end_drag(&mut self) -> Result<(), String> {
        let selecting = self.s.page == Page::Select;
        self.mouse_select_drag = false;
        self.select_pan_mouse = None;
        self.swatch = None;
        self.s.swatch = None;
        self.s.finish_drag()?;
        if selecting && self.s.page == Page::Edit {
            if let Some(rect) = self.s.last_crop {
                match self.capture_origin {
                    CaptureOrigin::Monitor(mon) => {
                        self.last_region = Some((mon, rect));
                        self.start_uia_stage2(rect);
                    }
                    CaptureOrigin::Demo => {
                        self.demo_last_crop = Some(rect);
                    }
                    CaptureOrigin::File | CaptureOrigin::None => {}
                }
            }
            if self.s.shots.len() == 1
                && let Some(action) = self.s.quick.action()
            {
                self.act(action)?
            }
        }
        Ok(())
    }
    fn select_key(&mut self, key: u16) -> Result<(), String> {
        let n = if unsafe { GetKeyState(VK_SHIFT as _) } < 0 {
            10
        } else {
            1
        };
        let s = &mut self.s;
        match key {
            VK_ESCAPE => return self.escape(),
            VK_LEFT => s.nudge(-n, 0),
            VK_RIGHT => s.nudge(n, 0),
            VK_UP => s.nudge(0, -n),
            VK_DOWN => s.nudge(0, n),
            VK_SPACE if self.mouse_select_drag => return Ok(()),
            VK_SPACE if s.down.is_none() && !s.match_size => {
                s.nudge(0, 0);
                s.down = Some(s.cursor)
            }
            VK_SPACE | VK_RETURN => {
                if s.match_size {
                    s.down = Some(s.cursor)
                } else if s.down.is_none() {
                    s.down = Some(Point::new(s.view.x, s.view.y));
                    s.cursor = Point::new(s.view.right(), s.view.bottom());
                }
                unsafe {
                    ReleaseCapture();
                }
                return self.end_drag();
            }
            VK_TAB if s.shots.is_empty() => s.quick = s.quick.next(),
            0x31..=0x34 if s.shots.is_empty() => {
                s.quick = [Quick::Edit, Quick::Copy, Quick::Text, Quick::Pin][key as usize - 0x31]
            }
            0x4c => s.lens = !s.lens,
            0x51 => s.toggle_size(),
            0x57 if (!s.windows.is_empty() || s.uia_snapshot.is_some()) && s.down.is_none() => {
                let next = s.snap_mode.next();
                s.snap_mode = next;
                self.config.snap_mode = Some(next);
                self.save_config();
            }
            0x47 if s.down.is_none() && s.same_rect.is_some() => {
                if s.select_same_rect()? {
                    self.paint_buffer.take();
                    if let Some(rect) = self.s.last_crop {
                        self.start_uia_stage2(rect);
                    }
                    if self.s.shots.len() == 1
                        && let Some(action) = self.s.quick.action()
                    {
                        self.act(action)?;
                    }
                }
            }
            0x4d if s.down.is_none() => {
                return self.switch_select_monitor();
            }
            0x43 if s.down.is_none() => {
                let keep_open = unsafe { GetKeyState(VK_SHIFT as _) < 0 };
                self.swatch = s
                    .input
                    .as_ref()
                    .and_then(|img| img.pixel(s.view.map(s.cursor, img.w, img.h)));
                return self.copy_color(keep_open, false);
            }
            _ => {}
        }
        Ok(())
    }
    fn key(&mut self, key: u16) -> Result<(), String> {
        if key == VK_F1 && self.s.down.is_none() {
            self.help();
            return Ok(());
        }
        if self.s.show_help {
            if key == VK_ESCAPE {
                self.set_help(false);
            }
            return Ok(());
        }
        if self.s.page == Page::Select {
            return self.select_key(key);
        }
        if (self.s.down.is_some() || self.s.zoom.pan.is_some()) && key != VK_ESCAPE {
            return Ok(());
        }
        if matches!(self.s.page, Page::Edit | Page::Inspect | Page::Ocr)
            && matches!(
                key,
                VK_OEM_PLUS | VK_OEM_MINUS | VK_ADD | VK_SUBTRACT | 0x30 | VK_NUMPAD0
            )
            && (!self.s.is_input() || unsafe { GetKeyState(VK_CONTROL as _) < 0 })
        {
            let delta = match key {
                VK_ADD | VK_OEM_PLUS => 1,
                VK_SUBTRACT | VK_OEM_MINUS => -1,
                _ => 0,
            };
            self.s.magnify(delta, self.s.cursor);
            self.swatch = None;
            self.s.swatch = None;
            return Ok(());
        }
        if self.s.inspect.is_some() {
            let alt = unsafe { GetKeyState(VK_MENU as _) < 0 };
            let shift = unsafe { GetKeyState(VK_SHIFT as _) < 0 };
            let step = if shift { 10 } else { 1 };
            match key {
                VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN if alt => {
                    let d = if shift { 4 } else { 1 };
                    let (dx, dy) = match key {
                        VK_LEFT => (-d, 0),
                        VK_RIGHT => (d, 0),
                        VK_UP => (0, -d),
                        _ => (0, d),
                    };
                    if let Some(view) = &mut self.s.inspect {
                        if let Err(e) = view.nudge_offset(dx, dy) {
                            self.show_toast(e, true);
                        } else {
                            self.s.preview = Some(view.view());
                            self.s.invalidate_scaled();
                        }
                    }
                    return Ok(());
                }
                VK_SPACE => {
                    if let Some(mode) = self.s.inspect.as_ref().map(|v| v.mode) {
                        let next = match mode {
                            inspect::InspectMode::Flicker => inspect::InspectMode::Flicker,
                            inspect::InspectMode::Diff => inspect::InspectMode::Split,
                            _ => inspect::InspectMode::Diff,
                        };
                        self.s.inspect_set_mode(next, false);
                    }
                    return Ok(());
                }
                0x44 => {
                    self.s.inspect_set_mode(inspect::InspectMode::Diff, false);
                    return Ok(());
                }
                0x56 => {
                    self.s.inspect_set_mode(inspect::InspectMode::Split, false);
                    return Ok(());
                }
                0x54 => {
                    self.s.inspect_set_mode(inspect::InspectMode::Diff, true);
                    return Ok(());
                }
                0x4f => {
                    self.s.inspect_set_mode(inspect::InspectMode::Onion, false);
                    return Ok(());
                }
                0x46 => {
                    self.s
                        .inspect_set_mode(inspect::InspectMode::Flicker, false);
                    return Ok(());
                }
                0x47 if shift => {
                    if let Some(view) = &mut self.s.inspect
                        && view.reset_offset().is_ok()
                    {
                        self.s.preview = Some(view.view());
                        self.s.invalidate_scaled();
                        self.show_toast("픽셀 정렬을 (0, 0)으로 초기화했습니다.", false);
                    }
                    return Ok(());
                }
                0x47 => return self.act(Action::AutoAlign),
                0x48 => return self.act(Action::SplitAxis),
                0x43 if shift => {
                    if let Some(view) = &self.s.inspect {
                        let summary = view.summary_text();
                        output::copy_text(self.hwnd, &summary)?;
                        self.show_toast("대조 수치 요약을 복사했습니다.", false);
                    }
                    return Ok(());
                }
                0x43 if self.s.inspect.as_ref().is_some_and(|v| !v.exact) => {
                    return self.act(Action::CommonCrop);
                }
                VK_TAB
                    if self
                        .s
                        .inspect
                        .as_ref()
                        .is_some_and(|v| v.is_diff() && !v.diff_regions().is_empty()) =>
                {
                    let stepped = self.s.inspect.as_mut().and_then(|v| v.step_region(shift));
                    if let Some((idx, total, reg)) = stepped
                        && let Some(full) = self.s.preview.as_ref().map(|p| p.bounds())
                    {
                        self.s.zoom.focus_region(full, reg);
                        self.s.invalidate_scaled();
                        self.show_toast(format!("변경 영역 {}/{total}", idx + 1), false);
                    }
                    return Ok(());
                }
                VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END => {
                    let mut need_split = false;
                    if let Some(view) = self.s.inspect.as_mut() {
                        if view.mode == inspect::InspectMode::Onion {
                            let cur = i32::from(view.onion_alpha);
                            let delta = if shift { 32 } else { 12 };
                            let next = match key {
                                VK_LEFT | VK_UP => cur - delta,
                                VK_RIGHT | VK_DOWN => cur + delta,
                                VK_HOME => 0,
                                _ => 255,
                            }
                            .clamp(0, 255) as u8;
                            view.set_onion_alpha(next);
                        } else {
                            let max = view.axis_len();
                            let pos = match key {
                                VK_LEFT | VK_UP => view.split - step,
                                VK_RIGHT | VK_DOWN => view.split + step,
                                VK_HOME => 0,
                                _ => max,
                            };
                            view.position(pos);
                            need_split = !view.is_split();
                        }
                    }
                    if need_split {
                        self.s.inspect_set_mode(inspect::InspectMode::Split, false);
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
        if self.s.page == Page::Edit && self.s.active_shot().is_some_and(|s| s.selected().is_some())
        {
            let step = if unsafe { GetKeyState(VK_SHIFT as _) < 0 } {
                10
            } else {
                1
            };
            let ctrl_down = unsafe { GetKeyState(VK_CONTROL as _) < 0 };
            match key {
                0x44 if ctrl_down => {
                    self.s.preview.take();
                    if self
                        .s
                        .active_shot_mut()
                        .is_some_and(|s| s.duplicate_selected(16, 16))
                    {
                        self.s.refresh_edit_preview();
                        self.show_toast("선택한 표시를 복제했습니다.", false);
                    } else {
                        self.s.refresh_edit_preview();
                    }
                    return Ok(());
                }
                VK_RETURN if !ctrl_down && self.s.tool == ici::edit::Tool::Move => {
                    if self.open_selected_callout_editor()? {
                        return Ok(());
                    }
                }
                VK_DELETE | VK_BACK => {
                    self.s.preview.take();
                    if self
                        .s
                        .active_shot_mut()
                        .is_some_and(|s| s.delete_selected())
                    {
                        self.s.show(Page::Edit)?;
                        self.show_toast("선택한 표시를 삭제했습니다.", false);
                    } else {
                        self.s.refresh_edit_preview();
                        self.show_toast("변경 이력 한도(300회)에 도달했습니다.", true);
                    }
                    return Ok(());
                }
                VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
                    let (dx, dy) = match key {
                        VK_LEFT => (-step, 0),
                        VK_RIGHT => (step, 0),
                        VK_UP => (0, -step),
                        _ => (0, step),
                    };
                    self.s.preview.take();
                    if self
                        .s
                        .active_shot_mut()
                        .is_some_and(|s| s.move_selected(dx, dy))
                    {
                        self.s.refresh_edit_preview();
                    } else {
                        self.s.refresh_edit_preview();
                        self.show_toast("변경 이력 한도(300회)에 도달했습니다.", true);
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
        let ctrl = unsafe { GetKeyState(VK_CONTROL as _) < 0 };
        let shift = unsafe { GetKeyState(VK_SHIFT as _) < 0 };
        let alt = unsafe { GetKeyState(VK_MENU as _) < 0 };
        let plain = !ctrl && !alt;
        if key == VK_TAB
            && !ctrl
            && !alt
            && matches!(self.s.page, Page::Edit | Page::Pair | Page::Inspect)
        {
            self.s.cycle_focus(shift);
            return Ok(());
        }
        if matches!(key, VK_SPACE | VK_RETURN)
            && !ctrl
            && !alt
            && let Some(idx) = self.s.focused_btn.take()
            && let Some(btn) = self.s.buttons.get(idx).copied()
            && self.s.is_enabled(btn.action)
        {
            return self.act(btn.action);
        }
        let a = match key {
            VK_ESCAPE => return self.escape(),
            0x31..=0x34 if self.s.page == Page::Ocr && ctrl && !alt => {
                Action::Format(key as usize - 0x31)
            }
            0x35 if self.s.page == Page::Ocr && ctrl && !alt => Action::CodeBlock,
            0x49 if self.s.page == Page::Ocr && ctrl && !alt => Action::AiRefine,
            0x42 if self.s.page == Page::Ocr && ctrl && !alt => Action::Boost,
            0x4c if self.s.page == Page::Ocr && ctrl && !alt && !self.s.ocr_langs.is_empty() => {
                // Cycle through Auto ("") -> all installed OCR languages (no 3-language cap).
                if self.s.language.is_empty() {
                    Action::OcrLang(0)
                } else if let Some(cur) = self
                    .s
                    .ocr_langs
                    .iter()
                    .position(|(tag, _)| tag == &self.s.language)
                {
                    if cur + 1 < self.s.ocr_langs.len() {
                        Action::OcrLang(cur + 1)
                    } else {
                        Action::OcrAuto
                    }
                } else {
                    Action::OcrAuto
                }
            }
            0x43 if ctrl && shift && !alt && self.s.page == Page::Pair => Action::Text,
            0x43 if ctrl && !alt && self.s.page != Page::Select => {
                if self.s.buttons.iter().any(|b| b.action == Action::Copy) {
                    self.copy_current(shift)?;
                }
                return Ok(());
            }
            0x56 if ctrl && !alt && self.s.page == Page::Edit && self.s.shots.len() == 1 => {
                let img = output::read_image(self.hwnd)?;
                self.s.shots.push(ici::edit::Shot::new(img));
                if let Err(e) = self.s.show(Page::Pair) {
                    self.s.shots.pop();
                    return Err(e);
                }
                self.show_toast("클립보드 이미지를 B 참고 화면으로 불러왔습니다.", false);
                return Ok(());
            }
            0x41 if ctrl
                && shift
                && !alt
                && !self.s.is_input()
                && matches!(
                    self.s.page,
                    Page::Edit | Page::Pair | Page::Inspect | Page::Ocr
                ) =>
            {
                self.act(Action::PublishMcp)?;
                return Ok(());
            }
            0x45 if ctrl
                && shift
                && !alt
                && !self.s.is_input()
                && matches!(self.s.page, Page::Edit | Page::Pair | Page::Inspect) =>
            {
                self.act(Action::ExportIdkClip)?;
                return Ok(());
            }
            0x52 if ctrl && shift && !alt && self.s.page == Page::Edit => {
                self.apply_redact_hints();
                return Ok(());
            }
            0x53 if ctrl && !alt && !self.s.is_input() => {
                if self.s.buttons.iter().any(|b| b.action == Action::Save) {
                    self.save_current(shift);
                }
                return Ok(());
            }
            0x5a if ctrl && !alt && !self.s.is_input() && shift => Action::Redo,
            0x5a if ctrl && !alt && !self.s.is_input() => Action::Undo,
            0x59 if ctrl && !alt && !self.s.is_input() => Action::Redo,
            VK_RETURN
                if matches!(self.s.page, Page::Note | Page::Callout)
                    || self.s.page == Page::Edit && self.s.shots.len() == 2 =>
            {
                Action::Accept
            }
            VK_RETURN => {
                if self.s.buttons.iter().any(|b| b.action == Action::Copy) {
                    self.copy_current(shift && !self.s.is_input())?;
                }
                return Ok(());
            }
            _ if self.s.is_input() || !plain => return Ok(()),
            0x41 if self.s.page == Page::Pair => {
                self.s.edit_shot(0, true)?;
                return Ok(());
            }
            0x42 if self.s.page == Page::Pair => {
                self.s.edit_shot(1, true)?;
                return Ok(());
            }
            0x45 => Action::Mark(ici::edit::Tool::Move),
            0x41 => Action::Mark(ici::edit::Tool::Arrow),
            0x42 => Action::Mark(ici::edit::Tool::Highlight),
            0x48 => Action::Mark(ici::edit::Tool::Marker),
            0x52 => Action::Mark(ici::edit::Tool::Mask),
            0x4e => Action::Mark(ici::edit::Tool::Number),
            0x4b => Action::Mark(ici::edit::Tool::Callout),
            0x47 => Action::Mark(ici::edit::Tool::Ruler),
            0x58 if self.s.page == Page::Pair => Action::Swap,
            0x58 => Action::Mark(ici::edit::Tool::Trim),
            0x56 => Action::InkColor,
            0x57 => Action::Weight,
            0x59 => Action::Redo,
            0x5a if shift => Action::Redo,
            0x5a => Action::Undo,
            0x54 if self.s.page == Page::Pair => Action::Text,
            0x54 => Action::Ocr,
            0x53 => {
                if self.s.buttons.iter().any(|b| b.action == Action::Save) {
                    self.save_current(shift);
                }
                return Ok(());
            }
            0x50 => Action::Pin,
            0x46 => Action::Reference,
            0x44 => Action::Inspect,
            0x4c if self.s.page == Page::Pair => Action::PairLayout,
            0x4d => Action::Note,
            0x43 => {
                if let Some(img) = self.s.preview.as_deref()
                    && self.s.view.contains(self.s.cursor)
                {
                    self.swatch =
                        img.pixel(self.s.zoom.map(self.s.view, img.bounds(), self.s.cursor));
                    self.s.swatch = self.swatch;
                }
                Action::Color
            }
            0x31..=0x35 => Action::Preset(Intent::ALL[key as usize - 0x31].0),
            _ => return Ok(()),
        };
        if self.s.buttons.iter().any(|b| b.action == a) {
            self.act(a)?
        }
        Ok(())
    }
}
thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static ENTRY_BRUSH: Cell<HBRUSH> = const { Cell::new(null_mut()) };
    static ORIG_ENTRY_PROC: Cell<WNDPROC> = const { Cell::new(None) };
    pub(super) static CALLOUT_PLAIN_ENTER: Cell<bool> = const { Cell::new(false) };
}

// Intercept WM_COPY / WM_CUT on the child EDIT control so Ctrl+C and right-click
// copy always route through output::copy_text with all 3 Windows privacy flags,
// and forward plain Enter on Page::Callout directly to confirm the callout.
unsafe extern "system" fn entry_proc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_KEYDOWN
        && wp == VK_RETURN as usize
        && CALLOUT_PLAIN_ENTER.with(Cell::get)
        && unsafe { GetKeyState(VK_SHIFT as _) >= 0 }
    {
        unsafe {
            let owner = GetParent(hwnd);
            if !owner.is_null() {
                SendMessageW(owner, WM_KEYDOWN, wp, lp);
            }
        }
        return 0;
    }
    if msg == WM_COPY || msg == WM_CUT {
        unsafe {
            let mut start = 0u32;
            let mut end = 0u32;
            SendMessageW(
                hwnd,
                EM_GETSEL,
                (&raw mut start) as usize,
                (&raw mut end) as isize,
            );
            if end > start {
                let len = GetWindowTextLengthW(hwnd);
                if len > 0 {
                    let mut buf = vec![0u16; len as usize + 1];
                    let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as _);
                    if n > 0 {
                        let s = (start as usize).min(n as usize);
                        let e = (end as usize).min(n as usize);
                        if e > s {
                            let selected = String::from_utf16_lossy(&buf[s..e]);
                            let owner = GetParent(hwnd);
                            if output::copy_text(owner, &selected).is_ok() && msg == WM_CUT {
                                let empty = [0u16];
                                SendMessageW(hwnd, EM_REPLACESEL, 1, empty.as_ptr() as isize);
                            }
                        }
                    }
                }
            }
            return 0;
        }
    }
    let orig = ORIG_ENTRY_PROC.with(Cell::get);
    unsafe { CallWindowProcW(orig, hwnd, msg, wp, lp) }
}

fn run_modal(modal: Modal) -> Result<ModalResult, String> {
    match modal {
        Modal::TrayMenu {
            hwnd,
            active_key,
            state,
        } => Ok(ModalResult::TrayMenu(tray::popup_menu(
            hwnd, active_key, state,
        ))),
        Modal::PinMenu {
            hwnd,
            collapsed,
            total_pins,
        } => Ok(ModalResult::PinMenu(
            hwnd,
            pin::popup_menu(hwnd, collapsed, total_pins),
        )),
        Modal::OpenFile { owner, display } => Ok(ModalResult::OpenFile(
            display,
            output::choose(owner, false, "")?,
        )),
        Modal::SaveFile {
            owner,
            prefix,
            pin_hwnd,
            keep_open,
        } => Ok(ModalResult::SaveFile(
            pin_hwnd,
            output::choose(owner, true, prefix)?,
            keep_open,
        )),
        Modal::SaveIdkClip { owner, prefix } => Ok(ModalResult::SaveIdkClip(
            output::choose_idk_clip(owner, prefix)?,
        )),
        Modal::SaveApng { owner } => Ok(ModalResult::SaveApng(output::choose(
            owner, true, "ici-loop",
        )?)),
        Modal::ConfirmPublishMcp {
            owner,
            context_json,
            summary,
            has_warning,
        } => {
            let icon = if has_warning {
                MB_ICONWARNING
            } else {
                MB_ICONQUESTION
            };
            let ok = cfg!(test)
                || unsafe {
                    MessageBoxW(
                        owner,
                        wide(&summary).as_ptr(),
                        wide("ici MCP 1회 전송 확인").as_ptr(),
                        MB_OKCANCEL | icon,
                    ) == IDOK
                };
            Ok(ModalResult::ConfirmPublishMcp(ok, context_json))
        }
        Modal::ConfirmOcr {
            owner,
            tag,
            boost,
            persist_lang,
        } => {
            let ok = cfg!(test)
                || unsafe {
                    MessageBoxW(
                        owner,
                        wide("다시 읽으면 모든 형식의 편집 내용이 바뀝니다. 계속할까요?").as_ptr(),
                        wide("ici").as_ptr(),
                        MB_OKCANCEL | MB_ICONQUESTION,
                    ) == IDOK
                };
            Ok(ModalResult::ConfirmOcr(ok, tag, boost, persist_lang))
        }
        Modal::HelpBox { text } => {
            tell(&text);
            Ok(ModalResult::Done)
        }
    }
}

fn report_window_error(hwnd: HWND, e: String) {
    let shown_in_overlay = !cfg!(test)
        && APP.with(|slot| {
            if let Ok(mut state) = slot.try_borrow_mut()
                && let Some(app) = state.as_mut()
                && app.s.page != Page::Hidden
            {
                app.show_toast(e.clone(), true);
                return true;
            }
            false
        });
    if !shown_in_overlay {
        APP.with(|slot| {
            if let Ok(mut state) = slot.try_borrow_mut()
                && let Some(app) = state.as_mut()
            {
                app.in_modal = true;
            }
        });
        tell(&e);
        APP.with(|slot| {
            if let Ok(mut state) = slot.try_borrow_mut()
                && let Some(app) = state.as_mut()
            {
                app.in_modal = false;
            }
        });
    }
    invalidate(hwnd);
}

// Modal Windows calls run outside the APP RefCell borrow so WM_PAINT and
// WM_CTLCOLOREDIT stay live while menus, file pickers, or confirmations open.
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_ERASEBKGND {
        return 1;
    }
    if msg == WM_CTLCOLOREDIT || msg == WM_CTLCOLORSTATIC {
        let brush = ENTRY_BRUSH.with(Cell::get);
        if !brush.is_null() {
            unsafe {
                let hdc = wp as HDC;
                SetTextColor(hdc, draw::colorref(draw::PAPER));
                SetBkColor(hdc, draw::colorref(draw::ENTRY_BG));
            }
            return brush as isize;
        }
    }
    if msg == WM_PAINT {
        let mut paint = PAINTSTRUCT::default();
        let mut missed = false;
        unsafe {
            let dc = BeginPaint(hwnd, &mut paint);
            APP.with(|slot| match slot.try_borrow() {
                Ok(state) => {
                    if let Some(app) = state.as_ref() {
                        let dirty = Area::new(
                            paint.rcPaint.left,
                            paint.rcPaint.top,
                            (paint.rcPaint.right - paint.rcPaint.left).max(0),
                            (paint.rcPaint.bottom - paint.rcPaint.top).max(0),
                        );
                        app.present(hwnd, dc, dirty);
                    }
                }
                Err(_) => missed = true,
            });
            EndPaint(hwnd, &paint);
            if missed {
                InvalidateRect(hwnd, null(), 0);
            }
        }
        return 0;
    }
    let (result, mut pending_modal) = APP.with(|slot| {
        let Ok(mut state) = slot.try_borrow_mut() else {
            return (Ok(false), None);
        };
        let Some(app) = state.as_mut() else {
            return (Ok(false), None);
        };
        if app.in_modal {
            if hwnd == app.hwnd {
                if msg != 0 && msg == app.tray.restart {
                    app.pending_tray_restore = true;
                    app.restore_tray();
                    return (Ok(true), None);
                }
                if msg == WM_DISPLAYCHANGE {
                    app.pending_display_change = true;
                    return (Ok(true), None);
                }
                if (msg == WM_POWERBROADCAST && wp == PBT_APMSUSPEND as usize)
                    || (msg == WM_WTSSESSION_CHANGE
                        && matches!(
                            wp as u32,
                            WTS_SESSION_LOCK | WTS_REMOTE_DISCONNECT | WTS_CONSOLE_DISCONNECT
                        ))
                {
                    app.pending_suspend = true;
                    app.stop_capture();
                    return (Ok(true), None);
                }
            }
            let swallow = matches!(
                msg,
                WM_CLOSE
                    | WM_HOTKEY
                    | WM_TIMER
                    | tray::EVENT
                    | WM_KEYDOWN
                    | WM_LBUTTONDOWN
                    | WM_LBUTTONUP
                    | WM_RBUTTONUP
                    | WM_MOUSEWHEEL
                    | WM_MBUTTONDOWN
                    | WM_MBUTTONUP
                    | WM_LBUTTONDBLCLK
            );
            return (Ok(swallow), None);
        }
        let res = if hwnd != app.hwnd {
            app.pin_event(hwnd, msg, wp, lp)
        } else {
            app.handle(msg, wp, lp)
        };
        let modal = app.pending_modal.take();
        (res, modal)
    });
    let handled = match result {
        Ok(v) => v,
        Err(e) => {
            report_window_error(hwnd, e);
            return 0;
        }
    };
    while let Some(modal) = pending_modal {
        APP.with(|slot| {
            if let Ok(mut state) = slot.try_borrow_mut()
                && let Some(app) = state.as_mut()
            {
                app.in_modal = true;
            }
        });
        let modal_res = run_modal(modal);
        let (finish_res, next) = APP.with(|slot| {
            let Ok(mut state) = slot.try_borrow_mut() else {
                return (Ok(()), None);
            };
            let Some(app) = state.as_mut() else {
                return (Ok(()), None);
            };
            app.in_modal = false;
            let res = modal_res.and_then(|outcome| app.finish_modal(outcome));
            if std::mem::take(&mut app.pending_tray_restore) {
                app.restore_tray();
            }
            if std::mem::take(&mut app.pending_display_change) {
                app.handle_display_change();
            }
            if std::mem::take(&mut app.pending_suspend) {
                app.handle_suspend();
            }
            let next = app.pending_modal.take();
            (res, next)
        });
        pending_modal = next;
        if let Err(e) = finish_res {
            report_window_error(hwnd, e);
            break;
        }
    }
    if handled {
        if msg == WM_SETCURSOR { 1 } else { 0 }
    } else if msg == WM_CLOSE {
        0
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }
}

pub fn run() {
    let _process_runtime = native::ProcessRuntime::start();
    match ici::launch::parse_args(std::env::args_os().skip(1)) {
        ici::launch::LaunchMode::SelfTest(path) => {
            let Some(path) = path else {
                std::process::exit(2)
            };
            if smoke::check(&path).is_err() {
                std::process::exit(1)
            }
        }
        ici::launch::LaunchMode::ExportIcons(dir) => {
            let Some(dir) = dir else {
                std::process::exit(2)
            };
            if export_msix_icons(&dir).is_err() {
                std::process::exit(1)
            }
        }
        ici::launch::LaunchMode::Normal(req) => {
            let files: Vec<PathBuf> = req.files.into_iter().filter(|p| p.is_file()).collect();
            if let Err(e) = launch(req.demo, files, req.options) {
                tell(&e);
                std::process::exit(1)
            }
        }
    }
}

fn export_msix_icons(dir: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("아이콘 폴더 생성 실패: {e}"))?;
    for (name, size) in [("store.png", 50u32), ("small.png", 44), ("square.png", 150)] {
        let pixels = ici::canvas::render_brand_icon(size);
        let mut rgba = Vec::with_capacity(pixels.len() * 4);
        for p in pixels {
            rgba.push(((p >> 16) & 0xff) as u8);
            rgba.push(((p >> 8) & 0xff) as u8);
            rgba.push((p & 0xff) as u8);
            rgba.push(((p >> 24) & 0xff) as u8);
        }
        ici::save::write_atomic(&dir.join(name), |out| {
            let mut enc = png::Encoder::new(out, size, size);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().map_err(|e| e.to_string())?;
            writer.write_image_data(&rgba).map_err(|e| e.to_string())
        })?;
    }
    Ok(())
}

fn create_app() -> Result<App, String> {
    unsafe {
        let module = GetModuleHandleW(null());
        let class = wide("IciPoint");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            hIcon: LoadIconW(module, 101usize as _),
            lpfnWndProc: Some(proc),
            hInstance: module,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err("창 클래스 등록 오류".into());
        }
        struct ClassRollback {
            module: HMODULE,
            armed: bool,
        }
        impl Drop for ClassRollback {
            fn drop(&mut self) {
                if self.armed {
                    unsafe {
                        UnregisterClassW(wide("IciPoint").as_ptr(), self.module);
                    }
                }
            }
        }
        let mut class_guard = ClassRollback {
            module,
            armed: true,
        };
        let window = |name: &str| {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                wide(name).as_ptr(),
                WS_POPUP | WS_CLIPCHILDREN,
                0,
                0,
                10,
                10,
                null_mut(),
                null_mut(),
                module,
                null(),
            )
        };
        let hwnd = window("ici. Just point.");
        if hwnd.is_null() {
            return Err("창 생성 오류".into());
        }
        DragAcceptFiles(hwnd, 1);
        let entry = CreateWindowExW(
            0,
            wide("EDIT").as_ptr(),
            null(),
            WS_CHILD
                | WS_VSCROLL
                | (ES_LEFT | ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32,
            0,
            0,
            0,
            0,
            hwnd,
            null_mut(),
            module,
            null(),
        );
        if entry.is_null() {
            DestroyWindow(hwnd);
            return Err("창 생성 오류".into());
        }
        let prev_proc = SetWindowLongPtrW(entry, GWLP_WNDPROC, entry_proc as *const () as isize);
        if prev_proc != 0 {
            let orig: WNDPROC = std::mem::transmute::<
                isize,
                Option<unsafe extern "system" fn(HWND, u32, usize, isize) -> isize>,
            >(prev_proc);
            ORIG_ENTRY_PROC.with(|c| c.set(orig));
        }
        draw::apply_dark_scrollbar(entry);
        const EC_LEFTMARGIN: usize = 1;
        const EC_RIGHTMARGIN: usize = 2;
        let margin_px = 6usize;
        SendMessageW(
            entry,
            EM_SETMARGINS,
            EC_LEFTMARGIN | EC_RIGHTMARGIN,
            ((margin_px << 16) | margin_px) as isize,
        );
        let tab_stop = 32u32;
        SendMessageW(entry, EM_SETTABSTOPS, 1, (&raw const tab_stop) as isize);
        let entry_bg_brush = CreateSolidBrush(draw::colorref(draw::ENTRY_BG));
        ENTRY_BRUSH.with(|c| c.set(entry_bg_brush));
        let config = if cfg!(test) {
            ici::config::Config::default()
        } else {
            ici::config::Config::load_default()
        };
        let wts_registered =
            !cfg!(test) && WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) != 0;
        let mut tray = tray::Tray::new(hwnd, &config);
        let start_msg = if tray.has_key() {
            format!(
                "{} 로 화면을 선택하세요. 오른쪽 클릭으로 단축키 변경과 종료가 가능합니다.",
                tray.shortcut()
            )
        } else {
            "기본 단축키가 다른 앱과 겹쳐 트레이 아이콘 클릭으로 시작합니다. 오른쪽 클릭으로 단축키를 고를 수 있습니다.".into()
        };
        if !tray.update(true, false, &start_msg) {
            drop(tray);
            if wts_registered {
                let _ = WTSUnRegisterSessionNotification(hwnd);
            }
            DestroyWindow(entry);
            if !entry_bg_brush.is_null() {
                ENTRY_BRUSH.with(|c| c.set(null_mut()));
                DeleteObject(entry_bg_brush);
            }
            DestroyWindow(hwnd);
            return Err("트레이 아이콘 등록 실패".into());
        }
        class_guard.armed = false;
        let mcp = if !cfg!(test) && config.is_mcp_enabled() {
            ipc::McpServer::start(hwnd).ok()
        } else {
            None
        };
        let mut app = App {
            hwnd,
            pins: vec![],
            pins_hidden: false,
            editing_pin: None,
            countdown_hwnd: null_mut(),
            countdown_secs: 0,
            entry,
            entry_font: null_mut(),
            entry_bg_brush,
            tray,
            config,
            s: Session::default(),
            previous: null_mut(),
            paint_buffer: RefCell::new(None),
            frame: None,
            uia_task: None,
            uia_stage2_task: None,
            ai_task: None,
            mcp,
            active_point_req: None,
            stitcher: None,
            loop_buf: ici::loop_buf::LoopBuffer::default(),
            loop_origin: None,
            capture_purpose: CapturePurpose::Normal,
            pending_windows: vec![],
            pending_quick: None,
            text: None,
            decode: None,
            pending_launch: None,
            ocr_boosted: false,
            ocr_sub_offset: None,
            delay: None,
            toast_until: None,
            timer_active: false,
            practice: false,
            back: Page::Edit,
            swatch: None,
            pressed: None,
            mouse_select_drag: false,
            select_pan_mouse: None,
            in_modal: false,
            pending_modal: None,
            pending_tray_restore: false,
            pending_display_change: false,
            pending_suspend: false,
            tray_restore_retries: 0,
            wts_registered,
            capture_origin: CaptureOrigin::None,
            last_region: None,
            demo_last_crop: None,
        };
        app.apply_preferences();
        Ok(app)
    }
}

fn destroy_app(app: App) {
    unsafe {
        let hwnd = app.hwnd;
        drop(app);
        if !hwnd.is_null() && IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
        UnregisterClassW(wide("IciPoint").as_ptr(), GetModuleHandleW(null()));
    }
}

struct MutexGuard(HANDLE);
impl Drop for MutexGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

fn forward_files_to_running_instance(
    files: &[PathBuf],
    options: &ici::launch::LaunchOptions,
) -> bool {
    if files.is_empty() {
        return false;
    }
    let resolved: Vec<PathBuf> = files
        .iter()
        .take(2)
        .map(|p| p.canonicalize().unwrap_or_else(|_| p.clone()))
        .collect();
    let (magic, payload) = if !options.is_default() {
        let Some(bytes) = ici::launch::encode_copydata_v2(&resolved, options) else {
            return false;
        };
        (ici::launch::COPYDATA_MAGIC_V2, bytes)
    } else {
        let Some(bytes) = ici::launch::encode_copydata_v1(&resolved) else {
            return false;
        };
        (ici::launch::COPYDATA_MAGIC_V1, bytes)
    };
    unsafe {
        let target = FindWindowW(wide("IciPoint").as_ptr(), wide("ici. Just point.").as_ptr());
        if target.is_null() {
            return false;
        }
        let cds = windows_sys::Win32::System::DataExchange::COPYDATASTRUCT {
            dwData: magic,
            cbData: payload.len() as u32,
            lpData: payload.as_ptr() as *mut _,
        };
        SendMessageW(target, WM_COPYDATA, 0, (&raw const cds) as isize);
        true
    }
}

fn launch(
    demo: bool,
    files: Vec<PathBuf>,
    options: ici::launch::LaunchOptions,
) -> Result<(), String> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let lock = CreateMutexW(null(), 0, wide("Local\\ici.point.desktop").as_ptr());
        if lock.is_null() {
            if GetLastError() == ERROR_ACCESS_DENIED {
                if !forward_files_to_running_instance(&files, &options) {
                    tell("ici가 이미 실행 중입니다(관리자 권한). 트레이에서 단축키를 확인하세요.");
                }
                return Ok(());
            }
            return Err("ici 시작 실패".into());
        }
        let _lock = MutexGuard(lock);
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if !forward_files_to_running_instance(&files, &options) {
                tell("ici가 이미 실행 중입니다. 트레이에서 단축키를 확인하세요.");
            }
            return Ok(());
        }
        let mut app = create_app()?;
        let hwnd = app.hwnd;
        let entry = app.entry;
        if !files.is_empty() {
            let opt = (!options.is_default()).then_some(options);
            if let Err(e) = app.open_files_async_with_options(files, opt) {
                destroy_app(app);
                return Err(e);
            }
        } else if demo && let Err(e) = app.call(Source::Sample) {
            destroy_app(app);
            return Err(e);
        }
        APP.with(|a| a.replace(Some(app)));
        invalidate(hwnd);
        let mut m = MSG::default();
        let mut loop_err: Option<String> = None;
        loop {
            match GetMessageW(&mut m, null_mut(), 0, 0) {
                -1 => {
                    loop_err = Some("메시지 처리 오류".into());
                    break;
                }
                0 => break,
                _ => {}
            }
            if m.hwnd == entry && m.message == WM_KEYDOWN {
                let ctrl = GetKeyState(VK_CONTROL as _) < 0;
                let shift = GetKeyState(VK_SHIFT as _) < 0;
                if ctrl && m.wParam == 0x41 {
                    SendMessageW(entry, windows_sys::Win32::UI::Controls::EM_SETSEL, 0, -1);
                    continue;
                }
                if m.wParam == VK_RETURN as usize && !shift && CALLOUT_PLAIN_ENTER.with(Cell::get) {
                    SendMessageW(hwnd, WM_KEYDOWN, m.wParam, m.lParam);
                    continue;
                }
                if m.wParam == VK_ESCAPE as usize
                    || m.wParam == VK_F1 as usize
                    || ctrl
                        && matches!(
                            m.wParam as u16,
                            VK_RETURN | 0x31..=0x35 | 0x42 | 0x49 | 0x4c
                        )
                {
                    SendMessageW(hwnd, WM_KEYDOWN, m.wParam, m.lParam);
                    continue;
                }
            }
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        if let Some(app) = APP.with(|s| s.take()) {
            destroy_app(app);
        }
        task::drain_all(Duration::from_millis(300));
        if let Some(e) = loop_err {
            return Err(e);
        }
    }
    Ok(())
}
