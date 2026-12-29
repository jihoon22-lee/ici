//! Topmost references are temporary and individually owned. Only a direct
//! user action creates a pin. Never evict an existing reference silently.
use super::*;
use ici::pin_math::{
    pin_anchor as anchor, pin_clamp_to_area as clamp_to_area, pin_fits_budget, pin_size as size,
};

use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};

const PIN_COPY: u32 = 201;
const PIN_SAVE: u32 = 202;
const PIN_OCR: u32 = 203;
const PIN_EDIT: u32 = 204;
const PIN_THROUGH: u32 = 205;
const PIN_COLLAPSE: u32 = 206;
const PIN_RESET: u32 = 209;
const PIN_COMPARE_B: u32 = 210;
const PIN_CLOSE: u32 = 207;
const PIN_CLOSE_ALL: u32 = 208;

use std::sync::Arc;

pub struct Pin {
    pub hwnd: HWND,
    pub image: Arc<Image>,
    pub label: String,
    zoom: f64,
    alpha: u8,
    pub click_through: bool,
    pub collapsed: bool,
    saved_size: Option<(i32, i32)>,
    cache: RefCell<Option<draw::Surface>>,
}

impl Drop for Pin {
    fn drop(&mut self) {
        if !self.hwnd.is_null() {
            unsafe {
                if IsWindow(self.hwnd) != 0 {
                    DestroyWindow(self.hwnd);
                }
            }
        }
    }
}

impl Pin {
    fn own_monitor(&self) -> Option<(Area, u32)> {
        unsafe {
            let h = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as _,
                ..Default::default()
            };
            if GetMonitorInfoW(h, &mut info) == 0 {
                return None;
            }
            let r = info.rcMonitor;
            let (w, h_px) = (r.right - r.left, r.bottom - r.top);
            if w <= 0 || h_px <= 0 {
                return None;
            }
            let (mut dx, mut dy) = (96, 96);
            let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            Some((Area::new(r.left, r.top, w, h_px), dx.max(96)))
        }
    }

    fn place(&self, rect: Area) -> Result<(), String> {
        unsafe {
            if SetLayeredWindowAttributes(self.hwnd, 0, self.alpha, LWA_ALPHA) == 0
                || SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    SWP_SHOWWINDOW | SWP_NOACTIVATE,
                ) == 0
            {
                return Err("고정 창 표시 오류".into());
            }
        }
        invalidate(self.hwnd);
        Ok(())
    }

    pub fn paint(&self, dc: HDC, w: i32, h: i32) {
        let mut slot = self.cache.borrow_mut();
        if slot.as_ref().is_none_or(|old| old.w != w || old.h != h) {
            let Some(buf) = draw::Surface::new(w, h) else {
                return;
            };
            let dpi = self.own_monitor().map_or(96, |(_, d)| d);
            let dpx = |n: i32| ((n as f64 * dpi as f64) / 96.0).round() as i32;
            let accent = if self.click_through {
                draw::CLICK_THROUGH_ACCENT
            } else {
                draw::MINT
            };
            let r = Area::new(0, 0, w, h);
            if self.collapsed {
                buf.rect(r, draw::DOCK, 0);
                let thumb_sz = dpx(24).min((h - dpx(8)).max(12));
                let thumb_r = Area::new(dpx(7), (h - thumb_sz) / 2, thumb_sz, thumb_sz);
                buf.blit(&self.image, thumb_r.fit(self.image.w, self.image.h, 1.0));
                buf.canvas(|c| {
                    c.stroke_rounded_rect(r, dpx(6) as f32, 1.5, accent, 235);
                    c.stroke_rounded_rect(thumb_r, dpx(4) as f32, 1.0, draw::DOCK_BORDER, 220);
                });
                let text_x = thumb_r.right() + dpx(8);
                buf.text(
                    Area::new(text_x, 0, (w - text_x - dpx(8)).max(1), h),
                    &self.label,
                    dpx(12),
                    true,
                    draw::PAPER,
                    draw::LEFT,
                );
            } else {
                buf.rect(r, draw::BG, 0);
                buf.blit(
                    &self.image,
                    r.fit(self.image.w, self.image.h, self.zoom.max(1.)),
                );
                buf.canvas(|c| {
                    c.stroke_dual_rect(
                        Area::new(1, 1, (w - 2).max(1), (h - 2).max(1)),
                        2.0,
                        1.5,
                        draw::INK,
                        accent,
                    );
                });
            }
            *slot = Some(buf);
        }
        if let Some(buf) = slot.as_ref() {
            buf.present(dc);
        }
    }

    pub fn set_click_through(&mut self, enable: bool) {
        if self.click_through == enable {
            return;
        }
        self.click_through = enable;
        if enable && self.alpha == 255 {
            self.alpha = 185;
        } else if !enable && self.alpha == 185 {
            self.alpha = 255;
        }
        *self.cache.borrow_mut() = None;
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let next = if enable {
                ex | WS_EX_TRANSPARENT as isize
            } else {
                ex & !(WS_EX_TRANSPARENT as isize)
            };
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, next);
            SetLayeredWindowAttributes(self.hwnd, 0, self.alpha, LWA_ALPHA);
        }
        invalidate(self.hwnd);
    }

    pub fn toggle_collapse(&mut self) -> Result<(), String> {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut rect) } == 0 {
            return Ok(());
        }
        let cur = Area::new(
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        );
        let (screen, dpi) = self
            .own_monitor()
            .or_else(|| monitor().ok().map(|m| (m.area, m.dpi)))
            .ok_or("모니터 정보를 읽지 못했습니다.")?;
        let dpx = |n: i32| ((n as f64 * dpi as f64) / 96.0).round() as i32;
        *self.cache.borrow_mut() = None;
        if !self.collapsed {
            self.saved_size = Some((cur.w, cur.h));
            self.collapsed = true;
            let chip = clamp_to_area(Area::new(cur.x, cur.y, dpx(216), dpx(36)), screen);
            self.place(chip)
        } else {
            self.collapsed = false;
            let (w, h) = self.saved_size.take().unwrap_or_else(|| {
                let s = size(&self.image, screen, self.zoom);
                (s.w, s.h)
            });
            let restored = clamp_to_area(Area::new(cur.x, cur.y, w, h), screen);
            self.place(restored)
        }
    }

    pub fn set_visible(&self, visible: bool) {
        unsafe {
            ShowWindow(self.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }

    pub fn nudge(&mut self, dx: i32, dy: i32) -> Result<(), String> {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut rect) } == 0 {
            return Ok(());
        }
        let screen = self
            .own_monitor()
            .map(|(area, _)| area)
            .or_else(|| monitor().ok().map(|m| m.area))
            .ok_or("모니터 정보를 읽지 못했습니다.")?;
        let next = clamp_to_area(
            Area::new(
                rect.left + dx,
                rect.top + dy,
                rect.right - rect.left,
                rect.bottom - rect.top,
            ),
            screen,
        );
        self.place(next)
    }

    pub fn snap_100(&mut self) -> Result<(), String> {
        if self.collapsed {
            return Ok(());
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut rect) } == 0 {
            return Ok(());
        }
        let screen = self
            .own_monitor()
            .map(|(area, _)| area)
            .or_else(|| monitor().ok().map(|m| m.area))
            .ok_or("모니터 정보를 읽지 못했습니다.")?;
        self.zoom = 1.0;
        *self.cache.borrow_mut() = None;
        let target = size(&self.image, screen, 1.0);
        let placed = clamp_to_area(Area::new(rect.left, rect.top, target.w, target.h), screen);
        self.place(placed)
    }

    pub fn clamp_to_display(&mut self) -> Result<(), String> {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut rect) } == 0 {
            return Ok(());
        }
        let Some((screen, _)) = self.own_monitor() else {
            return Ok(());
        };
        let current = Area::new(
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        );
        let next = clamp_to_area(current, screen);
        if next != current {
            if next.w != current.w || next.h != current.h {
                *self.cache.borrow_mut() = None;
            }
            self.place(next)?;
        }
        Ok(())
    }

    fn adjust(&mut self, delta: i32, control: bool) -> Result<(), String> {
        if self.collapsed {
            return Ok(());
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut rect) } == 0 {
            return Err("고정 창 크기 오류".into());
        }
        let old = Area::new(
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        );
        let screen = self
            .own_monitor()
            .map(|(area, _)| area)
            .or_else(|| monitor().ok().map(|m| m.area))
            .ok_or("모니터 정보를 읽지 못했습니다.")?;
        if delta == 0 {
            self.zoom = 1.;
            self.alpha = 255;
            *self.cache.borrow_mut() = None;
        } else if control {
            self.alpha = (i32::from(self.alpha) + delta.signum() * 24).clamp(63, 255) as u8;
            unsafe {
                SetLayeredWindowAttributes(self.hwnd, 0, self.alpha, LWA_ALPHA);
            }
            return Ok(());
        } else {
            let max = (screen.w as f64 / self.image.w as f64)
                .min(screen.h as f64 / self.image.h as f64)
                .min(32.);
            let min = (32. / self.image.w.max(self.image.h) as f64)
                .min(1.)
                .min(max);
            self.zoom = (self.zoom.min(max) * 1.15f64.powi(delta.signum())).clamp(min, max);
            *self.cache.borrow_mut() = None;
        }
        let p = cursor();
        self.place(anchor(
            old,
            Point::new(p.x, p.y),
            size(&self.image, screen, self.zoom),
            screen,
        ))
    }

    fn sample_cursor_rgb(&self) -> Option<u32> {
        if self.collapsed {
            return None;
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut rect) } == 0 {
            return None;
        }
        let p = cursor();
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        let view = Area::new(0, 0, w, h).fit(self.image.w, self.image.h, self.zoom.max(1.));
        let local = Point::new(p.x - rect.left, p.y - rect.top);
        if !view.contains(local) {
            return None;
        }
        self.image
            .pixel(view.map(local, self.image.w, self.image.h))
    }
}

pub fn popup_menu(hwnd: HWND, collapsed: bool, total_pins: usize) -> u32 {
    if cfg!(test) {
        return 0;
    }
    unsafe {
        let h = CreatePopupMenu();
        if h.is_null() {
            return 0;
        }
        let append = |id: u32, s: &str, flags: u32| {
            AppendMenuW(h, flags, id as usize, wide(s).as_ptr());
        };
        append(PIN_COPY, "원본 해상도로 복사\tCtrl+C", 0);
        append(PIN_SAVE, "PNG 저장…\tCtrl+S", 0);
        append(PIN_OCR, "글자 읽기 (OCR)\tT", 0);
        append(PIN_EDIT, "다시 편집\tE", 0);
        append(PIN_COMPARE_B, "참고 화면(B)으로 대조\tF", 0);
        append(0, "", MF_SEPARATOR);
        append(PIN_RESET, "배율·투명도 초기화 (100%)\t1 / 중클릭", 0);
        append(PIN_THROUGH, "클릭 투과 켜기 (트레이에서 해제)", 0);
        append(
            PIN_COLLAPSE,
            if collapsed {
                "펼치기\t더블클릭"
            } else {
                "접기\t더블클릭"
            },
            0,
        );
        append(0, "", MF_SEPARATOR);
        append(PIN_CLOSE, "이 고정 창 닫기\tEsc", 0);
        if total_pins > 1 {
            append(PIN_CLOSE_ALL, &format!("모두 닫기 ({total_pins})"), 0);
        }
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

impl App {
    pub(super) fn add_pin(&mut self) -> Result<(), String> {
        let image = self.s.output_arc()?;
        let label = self
            .s
            .active_shot()
            .map(|s| s.note.trim())
            .filter(|n| !n.is_empty())
            .map(|n| n.chars().take(16).collect::<String>())
            .unwrap_or_else(|| format!("{}×{} px", image.w, image.h));
        // In-place update when re-editing an existing pin (avoids creating duplicate windows).
        if let Some(target_hwnd) = self.editing_pin.take()
            && let Some(idx) = self.pins.iter().position(|p| p.hwnd == target_hwnd)
        {
            let other_pixels: usize = self
                .pins
                .iter()
                .enumerate()
                .filter(|&(i, _)| i != idx)
                .map(|(_, p)| p.image.pixels.len())
                .sum();
            if other_pixels.saturating_add(image.pixels.len()) <= ici::pin_math::PIN_TOTAL_PIXELS {
                let pin = &mut self.pins[idx];
                pin.image = image;
                pin.label = label;
                *pin.cache.borrow_mut() = None;
                if !pin.collapsed {
                    let _ = pin.clamp_to_display();
                }
                invalidate(pin.hwnd);
                self.finish();
                self.tray
                    .update(false, false, "기존 고정 창을 편집 내용으로 갱신했습니다.");
                return Ok(());
            }
        }
        let count = self.pins.len();
        let current_pixels = self
            .pins
            .iter()
            .map(|p| p.image.pixels.len())
            .sum::<usize>();
        if !pin_fits_budget(count, current_pixels, image.pixels.len()) {
            return Err("고정 한도는 6장, 전체 4천만 픽셀입니다. 기존 고정 창을 닫거나 이 이미지를 더 작게 잘라 주세요.".into());
        }
        let r = self.s.screen;
        let zoom = (r.w as f64 * 0.65 / image.w as f64)
            .min(r.h as f64 * 0.65 / image.h as f64)
            .min(1.);
        let mut dst = size(&image, r, zoom);
        let offset = 28 + 28 * count as i32;
        dst.x = r.x + offset.min((r.w - dst.w).max(0));
        dst.y = r.y + (offset + 20).min((r.h - dst.h).max(0));
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                wide("IciPoint").as_ptr(),
                wide("ici. 고정").as_ptr(),
                WS_POPUP,
                dst.x,
                dst.y,
                dst.w,
                dst.h,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            )
        };
        if hwnd.is_null() {
            return Err("고정 창 생성 오류".into());
        }
        unsafe {
            let pref = DWMWCP_ROUND as u32;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&raw const pref).cast(),
                size_of::<u32>() as u32,
            );
        }
        let pin = Pin {
            hwnd,
            image,
            label,
            zoom,
            alpha: 255,
            click_through: false,
            collapsed: false,
            saved_size: None,
            cache: RefCell::new(None),
        };
        self.pins_hidden = false;
        self.pins.push(pin);
        if let Err(e) = self.pins.last().expect("just pushed").place(dst) {
            self.pins.pop();
            return Err(e);
        }
        self.finish();
        invalidate(hwnd);
        self.tray.update(
            false,
            false,
            "휠·± 확대 · 방향키 이동 · 1 원본크기 · 더블클릭 접기 · 우클릭 메뉴 · Esc 닫기",
        );
        Ok(())
    }

    pub(super) fn pin_action_by_hwnd(&mut self, hwnd: HWND, cmd: u32) -> Result<(), String> {
        let Some(idx) = self.pins.iter().position(|p| p.hwnd == hwnd) else {
            return Ok(());
        };
        match cmd {
            PIN_COPY => {
                output::copy_image(self.hwnd, &self.pins[idx].image)?;
                self.tray
                    .update(false, self.s.pending(), "고정 이미지를 복사했습니다.");
            }
            PIN_SAVE => {
                self.pending_modal = Some(Modal::SaveFile {
                    owner: hwnd,
                    prefix: "ici-pin",
                    pin_hwnd: Some(hwnd),
                    keep_open: false,
                });
            }
            PIN_OCR => {
                let img = self.pins[idx].image.clone();
                self.open_image_arc_directly(img, true, true)?;
            }
            PIN_EDIT => {
                let img = self.pins[idx].image.clone();
                self.open_image_arc_directly(img, false, true)?;
                self.editing_pin = Some(hwnd);
            }
            PIN_COMPARE_B => {
                let img = self.pins[idx].image.clone();
                if self.s.shots.len() == 1 {
                    self.open_image_arc_directly(img, false, false)?;
                    if self.s.shots.len() == 2 {
                        self.s.show(Page::Pair)?;
                    }
                } else {
                    self.open_image_arc_directly(img, false, true)?;
                    self.act(Action::Reference)?;
                }
            }
            PIN_RESET => {
                self.pins[idx].adjust(0, false)?;
            }
            PIN_THROUGH => {
                self.pins[idx].set_click_through(true);
                self.tray.update(
                    false,
                    self.s.pending(),
                    "고정 창 클릭 투과 켜짐 · 트레이 메뉴에서 해제할 수 있습니다.",
                );
            }
            PIN_COLLAPSE => {
                self.pins[idx].toggle_collapse()?;
            }
            PIN_CLOSE => {
                if self.editing_pin == Some(hwnd) {
                    self.editing_pin = None;
                }
                self.pins.remove(idx);
            }
            PIN_CLOSE_ALL => {
                self.editing_pin = None;
                self.pins_hidden = false;
                self.pins.clear();
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn pin_event(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wp: usize,
        lp: isize,
    ) -> Result<bool, String> {
        let Some(idx) = self.pins.iter().position(|p| p.hwnd == hwnd) else {
            return Ok(false);
        };
        let control = unsafe { GetKeyState(VK_CONTROL as _) < 0 };
        let shift = unsafe { GetKeyState(VK_SHIFT as _) < 0 };
        match msg {
            WM_NCDESTROY => {
                if self.editing_pin == Some(hwnd) {
                    self.editing_pin = None;
                }
                let mut removed = self.pins.remove(idx);
                removed.hwnd = null_mut();
                return Ok(false);
            }
            WM_DPICHANGED => {
                *self.pins[idx].cache.borrow_mut() = None;
                invalidate(hwnd);
            }
            WM_CLOSE => {
                if self.editing_pin == Some(hwnd) {
                    self.editing_pin = None;
                }
                self.pins.remove(idx);
            }
            WM_RBUTTONUP => {
                self.pending_modal = Some(Modal::PinMenu {
                    hwnd,
                    collapsed: self.pins[idx].collapsed,
                    total_pins: self.pins.len(),
                });
            }
            WM_LBUTTONDBLCLK => {
                self.pins[idx].toggle_collapse()?;
            }
            WM_KEYDOWN => {
                let is_arrow = (VK_LEFT..=VK_DOWN).contains(&(wp as u16));
                if lp & (1 << 30) != 0 && !is_arrow {
                    return Ok(true);
                }
                match wp as u16 {
                    VK_ESCAPE => {
                        if self.editing_pin == Some(hwnd) {
                            self.editing_pin = None;
                        }
                        self.pins.remove(idx);
                    }
                    VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
                        let step = if shift { 10 } else { 1 };
                        let (dx, dy) = match wp as u16 {
                            VK_LEFT => (-step, 0),
                            VK_RIGHT => (step, 0),
                            VK_UP => (0, -step),
                            _ => (0, step),
                        };
                        self.pins[idx].nudge(dx, dy)?;
                    }
                    0x31 | VK_NUMPAD1 if !control => {
                        self.pins[idx].snap_100()?;
                    }
                    VK_OEM_PLUS | VK_ADD if !control => {
                        self.pins[idx].adjust(120, false)?;
                    }
                    VK_OEM_MINUS | VK_SUBTRACT if !control => {
                        self.pins[idx].adjust(-120, false)?;
                    }
                    0x53 if control => self.pin_action_by_hwnd(hwnd, PIN_SAVE)?,
                    0x43 if control => self.pin_action_by_hwnd(hwnd, PIN_COPY)?,
                    0x54 if !control => self.pin_action_by_hwnd(hwnd, PIN_OCR)?,
                    0x45 if !control => self.pin_action_by_hwnd(hwnd, PIN_EDIT)?,
                    0x46 if !control => self.pin_action_by_hwnd(hwnd, PIN_COMPARE_B)?,
                    0x43 if !control => {
                        if let Some(rgb) = self.pins[idx].sample_cursor_rgb() {
                            let fmt = if shift {
                                ici::config::ColorFormat::Rgb
                            } else {
                                self.config.color_format.unwrap_or_default()
                            };
                            let text = fmt.format(rgb);
                            output::copy_text(self.hwnd, &text)?;
                            self.tray.update(
                                false,
                                self.s.pending(),
                                &format!("{text} 색상을 복사했습니다."),
                            );
                        }
                    }
                    _ => return Ok(false),
                }
            }
            WM_LBUTTONDOWN if control => {
                self.pin_action_by_hwnd(hwnd, PIN_COPY)?;
            }
            WM_LBUTTONDOWN => unsafe {
                let p = cursor();
                PostMessageW(
                    hwnd,
                    WM_NCLBUTTONDOWN,
                    HTCAPTION as usize,
                    ((p.x & 65535) | (p.y << 16)) as isize,
                );
            },
            WM_MBUTTONUP => self.pins[idx].adjust(0, false)?,
            WM_MOUSEWHEEL => self.pins[idx].adjust((wp >> 16) as i16 as i32, control)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zoom_anchors_cursor_on_negative_origin_desktops() {
        let display = Area::new(-1920, -80, 1920, 1080);
        let old = Area::new(-1024, 300, 400, 200);
        let large = Area::new(0, 0, 800, 400);
        assert_eq!(
            anchor(old, Point::new(-824, 400), large, display),
            Area::new(-1224, 200, 800, 400)
        );
        assert_eq!(
            anchor(old, Point::new(-900, 350), display, display),
            display
        );
    }
    #[test]
    fn small_pins_remain_clickable_and_large_pins_stay_on_screen() {
        let display = Area::new(0, 0, 1280, 720);
        assert_eq!(
            size(&Image::new(1, 1, 0).unwrap(), display, 1.),
            Area::new(0, 0, 42, 30)
        );
        assert_eq!(
            size(&Image::new(3000, 100, 0).unwrap(), display, 5.),
            Area::new(0, 0, 1280, 43)
        );
    }

    #[test]
    fn display_change_clamps_offscreen_and_oversized_pins() {
        let display = Area::new(0, 0, 1920, 1080);
        assert_eq!(
            clamp_to_area(Area::new(2500, 1400, 300, 200), display),
            Area::new(1620, 880, 300, 200)
        );
        assert_eq!(
            clamp_to_area(Area::new(-500, -100, 2400, 1400), display),
            display
        );
    }
}
