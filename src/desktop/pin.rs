//! Topmost references are temporary and individually owned. Only a direct
//! user action creates a pin. Never evict an existing reference silently.
use super::*;
pub const LIMIT: usize = 6;
const TOTAL_PIXELS: usize = 40_000_000;

pub struct Pin {
    pub hwnd: HWND,
    pub image: Image,
    zoom: f64,
    alpha: u8,
    cache: RefCell<Option<draw::Surface>>,
}

impl Drop for Pin {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

fn size(img: &Image, screen: Area, zoom: f64) -> Area {
    let fit = Area::new(0, 0, screen.w, screen.h).fit(img.w, img.h, zoom);
    Area::new(0, 0, fit.w.max(42), fit.h.max(30))
}

fn anchor(old: Area, mouse: Point, new: Area, screen: Area) -> Area {
    let adjust = |origin: i32, source: i32, dest: i32, at: i32, start: i32, length: i32| {
        let edge = at
            - ((at - origin).clamp(0, source) as i64 * dest as i64 / source.max(1) as i64) as i32;
        edge.clamp(start, start + (length - dest).max(0))
    };
    Area::new(
        adjust(old.x, old.w, new.w, mouse.x, screen.x, screen.w),
        adjust(old.y, old.h, new.h, mouse.y, screen.y, screen.h),
        new.w,
        new.h,
    )
}

fn clamp_to_area(rect: Area, screen: Area) -> Area {
    let w = rect.w.min(screen.w).max(1);
    let h = rect.h.min(screen.h).max(1);
    let x = rect.x.clamp(screen.x, screen.x + (screen.w - w).max(0));
    let y = rect.y.clamp(screen.y, screen.y + (screen.h - h).max(0));
    Area::new(x, y, w, h)
}

impl Pin {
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
            let r = Area::new(0, 0, w, h);
            buf.rect(r, draw::BG, 0);
            buf.blit(
                &self.image,
                r.fit(self.image.w, self.image.h, self.zoom.max(1.)),
            );
            buf.frame(Area::new(1, 1, w - 2, h - 2), draw::MINT, 1);
            *slot = Some(buf);
        }
        if let Some(buf) = slot.as_ref() {
            buf.present(dc);
        }
    }

    pub fn clamp_to_display(&mut self) -> Result<(), String> {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut rect) } == 0 {
            return Ok(());
        }
        let h = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(h, &mut info) } == 0 {
            return Ok(());
        }
        let r = info.rcMonitor;
        let screen = Area::new(r.left, r.top, r.right - r.left, r.bottom - r.top);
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
        let screen = monitor()?.area;
        if delta == 0 {
            self.zoom = 1.;
            self.alpha = 255;
            *self.cache.borrow_mut() = None;
        } else if control {
            self.alpha = (i32::from(self.alpha) + delta.signum() * 24).clamp(63, 255) as u8;
            return self.place(old);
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
}

impl App {
    pub(super) fn add_pin(&mut self) -> Result<(), String> {
        let count = self.pins.len();
        let output = self.s.output()?;
        let total = self
            .pins
            .iter()
            .map(|p| p.image.pixels.len())
            .sum::<usize>()
            + output.pixels.len();
        if count >= LIMIT || total > TOTAL_PIXELS {
            return Err("고정 한도는 6장, 전체 4천만 픽셀입니다. 기존 고정 창을 우클릭해 닫거나 이 이미지를 더 작게 잘라 주세요.".into());
        }
        let r = self.s.screen;
        let zoom = (r.w as f64 * 0.65 / output.w as f64)
            .min(r.h as f64 * 0.65 / output.h as f64)
            .min(1.);
        let mut dst = size(&output, r, zoom);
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
        let pin = Pin {
            hwnd,
            image: output.into_owned(),
            zoom,
            alpha: 255,
            cache: RefCell::new(None),
        };
        pin.place(dst)?;
        self.pins.push(pin);
        self.finish();
        invalidate(hwnd);
        self.tray.update(
            false,
            false,
            "휠 확대   ·   Ctrl+휠 투명도   ·   Ctrl+클릭 복사   ·   우클릭 닫기",
        );
        Ok(())
    }
    pub(super) fn pin_event(&mut self, hwnd: HWND, msg: u32, wp: usize) -> Result<bool, String> {
        let Some(idx) = self.pins.iter().position(|p| p.hwnd == hwnd) else {
            return Ok(false);
        };
        let control = unsafe { GetKeyState(VK_CONTROL as _) < 0 };
        match msg {
            WM_CLOSE | WM_RBUTTONUP => {
                self.pins.remove(idx);
            }
            WM_KEYDOWN if wp == VK_ESCAPE as usize => {
                self.pins.remove(idx);
            }
            WM_LBUTTONDOWN if control => {
                output::copy_image(self.hwnd, &self.pins[idx].image)?;
                self.tray
                    .update(false, self.s.pending(), "고정 이미지를 복사했습니다.");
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
