use super::wide;
use ici::image::{Area, Image, Point};
use std::ptr::{copy_nonoverlapping, null_mut};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};

pub const BG: u32 = 0x191c23;
pub const PAPER: u32 = 0xf4f5f1;
pub const MUTED: u32 = 0xc7ccd6;
pub const MINT: u32 = 0x92f1bf;
pub const INK: u32 = 0x17251e;
pub const CENTER: u32 = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
pub const LEFT: u32 = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;

fn color(rgb: u32) -> u32 {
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
            ANTIALIASED_QUALITY as _,
            0,
            wide("Malgun Gothic").as_ptr(),
        )
    }
}

/// Owns one top-down, 32-bit bitmap and its memory DC. No stock object is freed.
pub struct Surface {
    dc: HDC,
    bmp: HBITMAP,
    prev: HGDIOBJ,
    bits: *mut u32,
    fonts: std::cell::RefCell<Vec<(i32, bool, HFONT)>>,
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
        if w <= 0 || h <= 0 || w as i64 * h as i64 > 36_000_000 {
            return None;
        }
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &info(w, h), DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bmp.is_null() {
                DeleteDC(dc);
                return None;
            }
            let prev = SelectObject(dc, bmp);
            SetBkMode(dc, TRANSPARENT as _);
            SetStretchBltMode(dc, HALFTONE);
            SetBrushOrgEx(dc, 0, 0, null_mut());
            Some(Self {
                dc,
                bmp,
                prev,
                bits: bits.cast(),
                fonts: Default::default(),
                w,
                h,
            })
        }
    }
    pub fn present(&self, dest: HDC) {
        unsafe {
            BitBlt(dest, 0, 0, self.w, self.h, self.dc, 0, 0, SRCCOPY);
        }
    }
    pub fn edit_pixels(&self, f: impl FnOnce(&mut [u32], i32, i32)) {
        unsafe {
            GdiFlush();
            let pixels = std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize);
            f(pixels, self.w, self.h);
        }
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
        unsafe {
            let brush = CreateSolidBrush(color(rgb));
            if r == 0 {
                FillRect(
                    self.dc,
                    &RECT {
                        left: a.x,
                        top: a.y,
                        right: a.right(),
                        bottom: a.bottom(),
                    },
                    brush,
                );
                DeleteObject(brush);
                return;
            }
            let old = SelectObject(self.dc, brush);
            let pen = SelectObject(self.dc, GetStockObject(NULL_PEN));
            RoundRect(
                self.dc,
                a.x,
                a.y,
                a.right() + 1,
                a.bottom() + 1,
                r * 2,
                r * 2,
            );
            SelectObject(self.dc, pen);
            SelectObject(self.dc, old);
            DeleteObject(brush);
        }
    }
    pub fn frame(&self, a: Area, c: u32, t: i32) {
        self.rect(Area::new(a.x - t, a.y - t, a.w + 2 * t, t), c, 0);
        self.rect(Area::new(a.x - t, a.bottom(), a.w + 2 * t, t), c, 0);
        self.rect(Area::new(a.x - t, a.y, t, a.h), c, 0);
        self.rect(Area::new(a.right(), a.y, t, a.h), c, 0);
    }
    pub fn text(&self, a: Area, s: &str, size: i32, bold: bool, rgb: u32, align: u32) -> i32 {
        unsafe {
            let mut fonts = self.fonts.borrow_mut();
            let font = if let Some((_, _, handle)) = fonts
                .iter()
                .find(|(height, weight, _)| *height == size && *weight == bold)
            {
                *handle
            } else {
                let handle = font(size, bold);
                if !handle.is_null() {
                    fonts.push((size, bold, handle));
                }
                handle
            };
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, color(rgb));
            let mut rect = RECT {
                left: a.x,
                top: a.y,
                right: a.right(),
                bottom: a.bottom(),
            };
            let n = DrawTextW(
                self.dc,
                wide(s).as_ptr(),
                -1,
                &mut rect,
                align | DT_NOPREFIX,
            );
            SelectObject(self.dc, old);
            n
        }
    }
    pub fn blit(&self, img: &Image, a: Area) {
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

fn resize(img: &Image, w: i32, h: i32) -> Result<Image, String> {
    let surface = Surface::new(w, h).ok_or("미리보기 메모리 부족")?;
    surface.blit(img, Area::new(0, 0, w, h));
    surface.image()
}

// Scale each large reference once. A preset change never resamples a 4K capture.
pub fn thumbnail(img: &Image) -> Result<Image, String> {
    let fit = Area::new(0, 0, 720, 1250).fit(img.w, img.h, 1.);
    if (fit.w, fit.h) == (img.w, img.h) {
        return Ok(img.clone());
    }
    resize(img, fit.w, fit.h)
}

/// The preview, clipboard and file all consume the same flattened image.
pub fn card(a: &Image, b: Option<&Image>, request: &str) -> Result<Image, String> {
    let pair = b.is_some();
    let col = if pair { 720 } else { 1440 };
    let w = if pair { 1560 } else { 1520 };
    let media_h = |i: &Image| (i.h as f64 * col as f64 / i.w as f64).round() as i32;
    let h = media_h(a).max(b.map_or(0, media_h)).clamp(210, 1250);
    let style = DT_WORDBREAK | DT_EDITCONTROL;
    let text_box = Area::new(40, h + 126, w - 80, 5000);
    let err = "이미지 생성에 필요한 메모리가 부족합니다.";
    let text_h =
        Surface::new(1, 1)
            .ok_or(err)?
            .text(text_box, request, 35, true, INK, style | DT_CALCRECT);
    let surface = Surface::new(w, h + 162 + text_h).ok_or(err)?;
    surface.rect(Area::new(0, 0, w, surface.h), PAPER, 0);
    for (index, img) in std::iter::once(a).chain(b).enumerate() {
        let x = 40 + index as i32 * (col + 40);
        let badge = Area::new(x, 25, 48, 48);
        surface.rect(badge, if index == 0 { 0x5943dd } else { 0x00775e }, 12);
        surface.text(
            badge,
            if index == 0 { "A" } else { "B" },
            28,
            true,
            0xffffff,
            CENTER,
        );
        surface.text(
            Area::new(x + 64, 25, col - 170, 48),
            if index == 0 {
                "대상 화면"
            } else {
                "참고 화면"
            },
            27,
            true,
            INK,
            LEFT,
        );
        let frame = Area::new(x, 96, col, h);
        surface.rect(frame, 0xffffff, 12);
        surface.blit(img, frame.fit(img.w, img.h, 2.0));
    }
    surface.text(
        Area::new(w - 128, 20, 88, 51),
        "ici.",
        38,
        true,
        INK,
        CENTER,
    );
    surface.text(text_box, request, 35, true, INK, style);
    surface.image()
}

use super::session::{Action, Page, Session};
impl Session {
    pub fn paint(&self, s: &Surface) {
        let px = |i| self.px(i);
        s.rect(Area::new(0, 0, s.w, s.h), BG, 0);
        if self.page == Page::Select {
            let Some(img) = &self.input else { return };
            let region = if self.match_size {
                self.selection().map(|r| {
                    let to_view = |x, y| {
                        let p = img.bounds().map(Point::new(x, y), self.view.w, self.view.h);
                        Point::new(p.x + self.view.x, p.y + self.view.y)
                    };
                    Area::span(to_view(r.x, r.y), to_view(r.right(), r.bottom()))
                })
            } else {
                self.down.map(|p| Area::span(p, self.cursor))
            };
            // Cache a single dimmed backdrop only while selecting. The active
            // region is always drawn from the immutable original.
            if self.shade.get().is_none()
                && let Some(base) = Surface::new(s.w, s.h)
            {
                base.rect(Area::new(0, 0, s.w, s.h), BG, 0);
                base.blit(img, self.view);
                if let Some(shade) = Surface::new(1, 1) {
                    shade.rect(Area::new(0, 0, 1, 1), 0x101424, 0);
                    unsafe {
                        GdiAlphaBlend(
                            base.dc,
                            0,
                            0,
                            s.w,
                            s.h,
                            shade.dc,
                            0,
                            0,
                            1,
                            1,
                            BLENDFUNCTION {
                                SourceConstantAlpha: 90,
                                ..Default::default()
                            },
                        );
                    }
                }
                let _ = self.shade.set(base);
            }
            if let Some(base) = self.shade.get() {
                base.present(s.dc);
                if let Some(r) = region {
                    unsafe {
                        let save = SaveDC(s.dc);
                        if save != 0 {
                            IntersectClipRect(s.dc, r.x, r.y, r.right(), r.bottom());
                            s.blit(img, self.view);
                            RestoreDC(s.dc, save);
                        }
                    }
                }
            } else {
                s.blit(img, self.view);
            }
            let mut label = if !self.hint.is_empty() {
                self.hint.clone()
            } else if self.shots.is_empty() {
                format!(
                    "{}    ·    Tab 전환    ·    L 확대    ·    C 색상    ·    Enter 전체    ·    Esc 취소",
                    self.quick.label()
                )
            } else {
                "B 참고할 곳    ·    Q로 A 크기에 맞추기    ·    L 확대    ·    Esc 돌아가기"
                    .to_string()
            };
            let mut panel = Area::new((s.w - px(620)) / 2, px(18), px(620), px(44));
            if let Some(rect) = region {
                s.frame(rect, MINT, px(2).max(1));
                if let Some(r) = self.selection() {
                    label = if self.match_size {
                        format!("{} × {} px   ·   클릭 확정   ·   Q 해제", r.w, r.h)
                    } else {
                        format!("{} × {} px   ·   {}", r.w, r.h, self.quick.label())
                    };
                    panel.w = px(if self.match_size { 320 } else { 238 }).min(s.w);
                    panel.x = self.cursor.x.clamp(0, s.w - panel.w);
                    panel.y = if self.match_size {
                        if rect.y > px(66) {
                            rect.y - px(58)
                        } else {
                            (rect.bottom() + px(10)).min(s.h - px(56))
                        }
                    } else if self.cursor.y + px(63) < s.h {
                        self.cursor.y + px(18)
                    } else {
                        self.cursor.y - px(57)
                    };
                }
            } else if panel.contains(self.cursor) {
                panel.y = s.h - px(65);
            }
            if self.lens && self.view.contains(self.cursor) {
                let cell = px(10).max(3);
                let side = cell * 11;
                let gap = px(10);
                let width = side + gap * 2;
                let height = width + px(31);
                let x = if self.cursor.x + width + px(28) < s.w {
                    self.cursor.x + px(28)
                } else {
                    (self.cursor.x - width - px(28)).max(0)
                };
                let y = (self.cursor.y - height / 2).clamp(0, (s.h - height).max(0));
                if panel.clip(Area::new(x, y, width, height)).is_some() {
                    if x >= panel.w + gap {
                        panel.x = x - panel.w - gap;
                    } else if x + width + gap + panel.w <= s.w {
                        panel.x = x + width + gap;
                    } else if y >= panel.h + gap {
                        panel.y = y - panel.h - gap;
                    } else {
                        panel.y = (y + height + gap).min(s.h - panel.h);
                    }
                }
                let p = self.view.map(self.cursor, img.w, img.h);
                s.rect(Area::new(x, y, width, height), BG, px(10));
                let focus = Area::new(x + gap + 5 * cell, y + gap + 5 * cell, cell, cell);
                s.edit_pixels(|pixels, sw, sh| {
                    let bounds = Area::new(0, 0, sw, sh);
                    let mut fill = |r: Area, rgb: u32| {
                        if let Some(r) = bounds.clip(r) {
                            let val = 0xff000000 | (rgb & 0xffffff);
                            for yy in r.y..r.bottom() {
                                let at = (yy * sw + r.x) as usize;
                                pixels[at..at + r.w as usize].fill(val);
                            }
                        }
                    };
                    for row in 0..11 {
                        for col in 0..11 {
                            let sample = ici::image::Point::new(p.x + col - 5, p.y + row - 5);
                            if let Some(color) = img.pixel(sample) {
                                fill(
                                    Area::new(
                                        x + gap + col * cell,
                                        y + gap + row * cell,
                                        cell,
                                        cell,
                                    ),
                                    color,
                                );
                            }
                        }
                    }
                    let mut border = |a: Area, c: u32, t: i32| {
                        fill(Area::new(a.x - t, a.y - t, a.w + 2 * t, t), c);
                        fill(Area::new(a.x - t, a.bottom(), a.w + 2 * t, t), c);
                        fill(Area::new(a.x - t, a.y, t, a.h), c);
                        fill(Area::new(a.right(), a.y, t, a.h), c);
                    };
                    border(focus, 0xffffff, 3);
                    border(focus, 0, 1);
                });
                if let Some(rgb) = img.pixel(p) {
                    s.text(
                        Area::new(x, y + side + gap, width, px(33)),
                        &format!("#{rgb:06X}"),
                        px(16),
                        true,
                        MINT,
                        CENTER,
                    );
                }
            }
            s.rect(panel, INK, px(13));
            s.text(panel, &label, px(15), true, MINT, CENTER);
            return;
        }
        let Some(img) = &self.preview else { return };
        // Never allocate a full source-sized copy while the pointer moves.
        let source = self.zoom.source(img.bounds());
        if self.scaled.get().is_none() {
            let scaled = if source == img.bounds() {
                resize(img, self.view.w, self.view.h)
            } else {
                img.crop(source)
                    .ok_or_else(|| "확대 메모리 부족".to_string())
                    .and_then(|area| resize(&area, self.view.w, self.view.h))
            };
            if let Ok(scaled) = scaled {
                let _ = self.scaled.set(scaled);
            }
        }
        if let Some(display) = self.scaled.get() {
            if self.page == Page::Edit
                && let Some(mut mark) = self.drag_mark()
            {
                let mut slot = self.drag_buf.borrow_mut();
                let scratch = match slot.as_mut() {
                    Some(buf) if buf.w == display.w && buf.h == display.h => {
                        buf.pixels.copy_from_slice(&display.pixels);
                        buf
                    }
                    _ => slot.insert(display.clone()),
                };
                let project = |p| source.map(p, self.view.w, self.view.h);
                mark.a = project(mark.a);
                mark.b = project(mark.b);
                mark.at_scale(
                    scratch,
                    self.ink,
                    self.shots.last().unwrap().next_number(),
                    img.w.max(img.h),
                    self.view.w.max(self.view.h) as f64 / source.w.max(source.h) as f64,
                );
                s.blit(scratch, self.view)
            } else {
                s.blit(display, self.view)
            }
        } else if self.zoom.level == 0 {
            s.blit(img, self.view)
        } else {
            s.text(
                self.view,
                "확대 메모리 부족   ·   0 전체 보기",
                px(17),
                true,
                MINT,
                CENTER,
            );
        }
        if let Some(state) = &self.inspect
            && !state.highlights
        {
            let v = self.view;
            if state.right_preview.get().is_none()
                && let Ok(img) = resize(&state.right, v.w, v.h)
            {
                let _ = state.right_preview.set(img);
            }
            let x = state.boundary(v);
            unsafe {
                let saved = SaveDC(s.dc);
                if saved != 0 {
                    IntersectClipRect(s.dc, x, v.y, v.right(), v.bottom());
                    s.blit(state.right_preview.get().unwrap_or(&state.right), v);
                    RestoreDC(s.dc, saved);
                }
            }
            s.rect(Area::new(x - px(2), v.y, px(4), v.h), INK, 0);
            s.rect(Area::new(x - px(1), v.y, px(2), v.h), MINT, 0);
            let knob = Area::new(x - px(21), v.y + v.h / 2 - px(15), px(42), px(30));
            s.rect(knob, MINT, px(15));
            s.text(knob, "↔", px(19), true, INK, CENTER);
        }
        s.text(
            Area::new(px(25), px(9), px(55), px(46)),
            "ici.",
            px(30),
            true,
            MINT,
            LEFT,
        );
        let title = match self.page {
            Page::Edit if self.shots.len() == 2 => {
                "B    참고할 곳  /  필요하면 가린 다음 나란히 보세요."
            }
            Page::Edit => "A    바꿀 곳  /  드래그해서 표시하세요.",
            Page::Pair => "여기를, 이렇게.   /   전달할 한 장",
            Page::Inspect => "A  /  B     ·     화면 대조",
            Page::Ocr => "글자 복사   /   원본과 비교하고 아래에서 수정하세요.",
            Page::Note => "메모   /   전달할 내용을 입력하세요.",
            _ => "",
        };
        s.text(
            Area::new(
                px(85),
                px(12),
                s.w - px(if self.page == Page::Edit { 465 } else { 215 }),
                px(44),
            ),
            title,
            px(16),
            true,
            PAPER,
            LEFT,
        );
        for b in &self.buttons {
            let on = match b.action {
                Action::Mark(tool) => self.tool == tool,
                Action::Format(i) => self.ocr_format == i,
                Action::Ocr(lang) => !lang.is_empty() && self.language == lang,
                Action::Preset(intent) => self.intent == intent,
                Action::Split => self.inspect.as_ref().is_some_and(|v| !v.highlights),
                Action::Highlight => self.inspect.as_ref().is_some_and(|v| v.highlights),
                _ => false,
            };
            let primary = matches!(b.action, Action::Copy | Action::Accept);
            let (bg, fg) = if primary {
                (MINT, INK)
            } else if on {
                (0x6551df, 0xffffff)
            } else if b.area.contains(self.cursor) {
                (0x495265, 0xffffff)
            } else {
                (0x2b303c, PAPER)
            };
            s.rect(b.area, bg, px(10));
            match b.action {
                Action::InkColor | Action::Weight => {
                    let thick = b.action == Action::Weight;
                    let ht = if thick {
                        px(self.ink.weight * 2)
                    } else {
                        px(13)
                    };
                    s.rect(
                        Area::new(b.area.x + px(8), b.area.y + (b.area.h - ht) / 2, px(14), ht),
                        if thick { MINT } else { self.ink.color },
                        ht / 2,
                    );
                    s.text(
                        Area::new(b.area.x + px(21), b.area.y, b.area.w - px(21), b.area.h),
                        b.label,
                        px(13),
                        true,
                        fg,
                        CENTER,
                    );
                }
                _ => {
                    s.text(b.area, b.label, px(14), true, fg, CENTER);
                }
            }
        }
        let note = if !self.hint.is_empty() {
            self.hint.clone()
        } else if let Some(view) = &self.inspect {
            view.caption()
        } else if self.page == Page::Edit {
            let shot = self.shots.last().unwrap();
            let note = &shot.note;
            if self.zoom.level > 0 {
                format!(
                    "보기 {}×    ·    가운데 드래그 이동    ·    0 전체 보기    ·    전체 선택을 내보냅니다",
                    1 << self.zoom.level
                )
            } else if self.tool == ici::edit::Tool::Trim {
                "남길 부분을 드래그하세요.  ·  Z로 되돌리기".into()
            } else if self.tool == ici::edit::Tool::Number {
                format!("클릭해서 {}번 표시  ·  V로 색 전환", shot.next_number())
            } else if !note.is_empty() {
                format!("메모   ·   {note}")
            } else {
                format!(
                    "{} × {} px    ·    휠 확대    ·    Ctrl + Z 되돌리기    ·    F1 사용법",
                    img.w, img.h
                )
            }
        } else if self.is_input() {
            "Ctrl + Enter 확인    ·    Esc 돌아가기".into()
        } else {
            "A 바꿀 곳    /    B 참고할 곳    ·    이미지에 표시된 내용만 전달합니다.".into()
        };
        s.text(
            Area::new(px(20), s.h - px(45), s.w - px(40), px(36)),
            &note,
            px(14),
            false,
            if self.hint.is_empty() { MUTED } else { MINT },
            CENTER,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
