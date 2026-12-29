//! Owned 32-bit DIB surface with cached ClearType/monospaced GDI fonts and fast SDF pixel access.
use super::super::wide;
use super::{colorref, font, font_antialiased, info, mono_font};
use ici::{
    canvas::Canvas,
    image::{Area, Image},
};
use std::{
    cell::Cell,
    ptr::{copy_nonoverlapping, null_mut},
};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};

#[derive(Clone, Copy, PartialEq, Eq)]
enum FontKind {
    Normal,
    Bold,
    Mono,
    MonoBold,
    AntiAliasedBold,
}

/// Owns one top-down, 32-bit bitmap and its memory DC. No stock object is freed.
pub struct Surface {
    pub(super) dc: HDC,
    bmp: HBITMAP,
    prev: HGDIOBJ,
    bits: *mut u32,
    editing: Cell<bool>,
    fonts: std::cell::RefCell<Vec<(i32, FontKind, HFONT)>>,
    pub w: i32,
    pub h: i32,
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.prev);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
            for (_, _, font) in self.fonts.get_mut().drain(..) {
                DeleteObject(font);
            }
        }
    }
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Option<Self> {
        if w <= 0 || h <= 0 || w > 32768 || h > 32768 || w as i64 * h as i64 > 36_000_000 {
            return None;
        }
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &info(w, h), DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bmp.is_null() || bits.is_null() {
                if !bmp.is_null() {
                    DeleteObject(bmp);
                }
                DeleteDC(dc);
                return None;
            }
            let prev = SelectObject(dc, bmp);
            if prev.is_null() || prev as isize == -1 {
                DeleteObject(bmp);
                DeleteDC(dc);
                return None;
            }
            SetBkMode(dc, TRANSPARENT as _);
            SetStretchBltMode(dc, HALFTONE);
            SetBrushOrgEx(dc, 0, 0, null_mut());
            Some(Self {
                dc,
                bmp,
                prev,
                bits: bits.cast(),
                editing: Cell::new(false),
                fonts: Default::default(),
                w,
                h,
            })
        }
    }

    pub fn present(&self, dest: HDC) {
        self.present_rect(dest, Area::new(0, 0, self.w, self.h));
    }

    pub fn present_rect(&self, dest: HDC, r: Area) {
        assert!(
            !self.editing.get(),
            "Surface cannot be presented while pixel buffer is mutably borrowed"
        );
        let Some(clip) = Area::new(0, 0, self.w, self.h).clip(r) else {
            return;
        };
        unsafe {
            BitBlt(
                dest, clip.x, clip.y, clip.w, clip.h, self.dc, clip.x, clip.y, SRCCOPY,
            );
        }
    }

    pub fn edit_pixels(&self, f: impl FnOnce(&mut [u32], i32, i32)) {
        assert!(
            !self.editing.replace(true),
            "re-entrant Surface::edit_pixels borrow detected"
        );
        struct Reset<'a>(&'a Cell<bool>);
        impl Drop for Reset<'_> {
            fn drop(&mut self) {
                self.0.set(false);
            }
        }
        let _guard = Reset(&self.editing);
        unsafe {
            GdiFlush();
            let pixels = std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize);
            f(pixels, self.w, self.h);
        }
    }

    pub fn canvas(&self, f: impl FnOnce(&mut Canvas<'_>)) {
        self.edit_pixels(|pixels, w, h| {
            let mut c = Canvas::new(pixels, w, h);
            f(&mut c);
        });
    }

    pub fn image(&self) -> Result<Image, String> {
        let mut img = Image::new(self.w, self.h, 0)?;
        unsafe {
            GdiFlush();
            copy_nonoverlapping(self.bits, img.pixels.as_mut_ptr(), img.pixels.len())
        }
        for p in &mut img.pixels {
            *p |= 0xff000000
        }
        Ok(img)
    }

    pub fn rect(&self, a: Area, rgb: u32, r: i32) {
        if r > 0 {
            self.canvas(|c| c.fill_rounded_rect(a, r as f32, rgb, 255));
            return;
        }
        unsafe {
            let brush = GetStockObject(DC_BRUSH);
            SetDCBrushColor(self.dc, colorref(rgb));
            FillRect(
                self.dc,
                &RECT {
                    left: a.x,
                    top: a.y,
                    right: a.right(),
                    bottom: a.bottom(),
                },
                brush as HBRUSH,
            );
        }
    }

    fn cached_font(&self, size: i32, kind: FontKind) -> HFONT {
        let mut fonts = self.fonts.borrow_mut();
        if let Some((_, _, handle)) = fonts
            .iter()
            .find(|(height, k, _)| *height == size && *k == kind)
        {
            *handle
        } else {
            let handle = match kind {
                FontKind::Normal => font(size, false),
                FontKind::Bold => font(size, true),
                FontKind::Mono => mono_font(size, false),
                FontKind::MonoBold => mono_font(size, true),
                FontKind::AntiAliasedBold => font_antialiased(size, true),
            };
            if !handle.is_null() {
                fonts.push((size, kind, handle));
            }
            handle
        }
    }

    pub fn measure_text(&self, s: &str, size: i32, bold: bool, max_w: i32) -> (i32, i32) {
        let kind = if bold {
            FontKind::Bold
        } else {
            FontKind::Normal
        };
        unsafe {
            let old = SelectObject(self.dc, self.cached_font(size, kind));
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: max_w.max(32),
                bottom: 4000,
            };
            DrawTextW(
                self.dc,
                wide(s).as_ptr(),
                -1,
                &mut rect,
                DT_WORDBREAK | DT_EDITCONTROL | DT_CALCRECT | DT_NOPREFIX,
            );
            SelectObject(self.dc, old);
            (
                (rect.right - rect.left).max(8),
                (rect.bottom - rect.top).max(size),
            )
        }
    }

    pub fn measure_line(&self, s: &str, size: i32, bold: bool) -> i32 {
        let kind = if bold {
            FontKind::Bold
        } else {
            FontKind::Normal
        };
        unsafe {
            let old = SelectObject(self.dc, self.cached_font(size, kind));
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 8000,
                bottom: size * 2,
            };
            DrawTextW(
                self.dc,
                wide(s).as_ptr(),
                -1,
                &mut rect,
                DT_SINGLELINE | DT_CALCRECT | DT_NOPREFIX,
            );
            SelectObject(self.dc, old);
            (rect.right - rect.left).max(8)
        }
    }

    fn draw_text_with(
        &self,
        a: Area,
        s: &str,
        size: i32,
        kind: FontKind,
        rgb: u32,
        align: u32,
    ) -> i32 {
        unsafe {
            let old = SelectObject(self.dc, self.cached_font(size, kind));
            SetTextColor(self.dc, colorref(rgb));
            let mut rect = RECT {
                left: a.x,
                top: a.y,
                right: a.right(),
                bottom: a.bottom(),
            };
            let mut stack = [0u16; 128];
            let mut len = 0usize;
            let mut fits = true;
            for u in s.encode_utf16() {
                if len + 1 >= stack.len() {
                    fits = false;
                    break;
                }
                stack[len] = u;
                len += 1;
            }
            let n = if fits {
                stack[len] = 0;
                DrawTextW(
                    self.dc,
                    stack.as_ptr(),
                    len as i32,
                    &mut rect,
                    align | DT_NOPREFIX,
                )
            } else {
                let w = wide(s);
                DrawTextW(self.dc, w.as_ptr(), -1, &mut rect, align | DT_NOPREFIX)
            };
            SelectObject(self.dc, old);
            n
        }
    }

    pub fn text(&self, a: Area, s: &str, size: i32, bold: bool, rgb: u32, align: u32) -> i32 {
        self.draw_text_with(
            a,
            s,
            size,
            if bold {
                FontKind::Bold
            } else {
                FontKind::Normal
            },
            rgb,
            align,
        )
    }

    pub fn mono_text(&self, a: Area, s: &str, size: i32, bold: bool, rgb: u32, align: u32) -> i32 {
        self.draw_text_with(
            a,
            s,
            size,
            if bold {
                FontKind::MonoBold
            } else {
                FontKind::Mono
            },
            rgb,
            align,
        )
    }

    pub fn text_aa(&self, a: Area, s: &str, size: i32, rgb: u32, align: u32) -> i32 {
        self.draw_text_with(a, s, size, FontKind::AntiAliasedBold, rgb, align)
    }

    pub fn blit(&self, img: &Image, a: Area) {
        assert!(
            !self.editing.get(),
            "Surface cannot blit while pixel buffer is mutably borrowed"
        );
        if a.w <= 0 || a.h <= 0 || img.w <= 0 || img.h <= 0 {
            return;
        }
        unsafe {
            if a.w == img.w && a.h == img.h {
                SetDIBitsToDevice(
                    self.dc,
                    a.x,
                    a.y,
                    a.w as _,
                    a.h as _,
                    0,
                    0,
                    0,
                    a.h as _,
                    img.pixels.as_ptr().cast(),
                    &info(img.w, img.h),
                    DIB_RGB_COLORS,
                );
                return;
            }
            StretchDIBits(
                self.dc,
                a.x,
                a.y,
                a.w,
                a.h,
                0,
                0,
                img.w,
                img.h,
                img.pixels.as_ptr().cast(),
                &info(img.w, img.h),
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    }
}

pub(super) fn resize(img: &Image, w: i32, h: i32) -> Result<Image, String> {
    let surface = Surface::new(w, h).ok_or("미리보기 메모리 부족")?;
    surface.blit(img, Area::new(0, 0, w, h));
    surface.image()
}

// Scale each large reference once while keeping wide banners crisp for vertical layout.
pub fn thumbnail(img: &Image) -> Result<Image, String> {
    let fit = Area::new(0, 0, 1320, 1250).fit(img.w, img.h, 1.);
    if (fit.w, fit.h) == (img.w, img.h) {
        return Ok(img.clone());
    }
    resize(img, fit.w, fit.h)
}

#[cfg(test)]
mod tests {
    use super::super::{CENTER, INK};
    use super::*;
    use ici::image::Point;

    #[test]
    fn one_to_one_blit_honours_clipping_and_orientation() {
        let buf = Surface::new(15, 9).unwrap();
        let mut img = Image::new(5, 4, 0xabcdef).unwrap();
        img.fill(Area::new(0, 0, 5, 1), 0xfedcba);
        buf.rect(Area::new(0, 0, 15, 9), 0, 0);
        unsafe {
            let saved = SaveDC(buf.dc);
            assert_ne!(saved, 0);
            IntersectClipRect(buf.dc, 5, 2, 8, 6);
            buf.blit(&img, Area::new(3, 2, 5, 4));
            RestoreDC(buf.dc, saved);
        }
        let dest = buf.image().unwrap();
        for y in 0..9 {
            for x in 0..15 {
                let val = if (5..8).contains(&x) && (2..6).contains(&y) {
                    if y == 2 { 0xfedcba } else { 0xabcdef }
                } else {
                    0
                };
                assert_eq!(dest.pixel(Point::new(x, y)), Some(val), "pixel {x}/{y}");
            }
        }
    }

    #[test]
    fn repaint_reuses_native_fonts() {
        let buf = Surface::new(128, 72).unwrap();
        for _ in 0..100 {
            for bold in [false, true] {
                buf.text(Area::new(0, 0, 128, 72), "여기 2026", 16, bold, INK, CENTER);
            }
        }
        assert_eq!(buf.fonts.borrow().len(), 2);
    }
}
