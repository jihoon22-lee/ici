use super::wide;
use ici::{
    canvas::Canvas,
    image::{Area, Image, Point},
};
use std::ptr::{copy_nonoverlapping, null_mut};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};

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
            let brush = CreateSolidBrush(colorref(rgb));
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
        }
    }
    pub fn frame(&self, a: Area, c: u32, t: i32) {
        self.rect(Area::new(a.x - t, a.y - t, a.w + 2 * t, t), c, 0);
        self.rect(Area::new(a.x - t, a.bottom(), a.w + 2 * t, t), c, 0);
        self.rect(Area::new(a.x - t, a.y, t, a.h), c, 0);
        self.rect(Area::new(a.right(), a.y, t, a.h), c, 0);
    }
    pub fn measure_text(&self, s: &str, size: i32, bold: bool, max_w: i32) -> (i32, i32) {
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
            SetTextColor(self.dc, colorref(rgb));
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

// Scale each large reference once while keeping wide banners crisp for vertical layout.
pub fn thumbnail(img: &Image) -> Result<Image, String> {
    let fit = Area::new(0, 0, 1320, 1250).fit(img.w, img.h, 1.);
    if (fit.w, fit.h) == (img.w, img.h) {
        return Ok(img.clone());
    }
    resize(img, fit.w, fit.h)
}

pub fn recommend_vertical(a: &Image, b: &Image) -> bool {
    let ra = a.w as f64 / a.h.max(1) as f64;
    let rb = b.w as f64 / b.h.max(1) as f64;
    (ra >= 2.2 && rb >= 2.2) || (ra + rb) >= 4.8
}

/// The preview, clipboard and file all consume the same flattened image.
pub fn card(a: &Image, b: Option<&Image>, request: &str) -> Result<Image, String> {
    card_with_layout(a, b, request, false)
}

pub fn card_with_layout(
    a: &Image,
    b: Option<&Image>,
    request: &str,
    vertical: bool,
) -> Result<Image, String> {
    let pair = b.is_some();
    let max_scale = |img: &Image| if img.w.max(img.h) < 320 { 1.5 } else { 1.0 };
    let pad = 36;
    let err = "이미지 생성에 필요한 메모리가 부족합니다.";
    let style = DT_WORDBREAK | DT_EDITCONTROL;

    if let Some(b_img) = b
        && vertical
    {
        let col = a.w.max(b_img.w).clamp(640, 1320);
        let w = col + pad * 2;
        let fit_h = |i: &Image| {
            let s = (col as f64 / i.w.max(1) as f64).min(max_scale(i));
            ((i.h as f64 * s).round() as i32).clamp(110, 620)
        };
        let ha = fit_h(a);
        let hb = fit_h(b_img);
        let y_a = 88;
        let y_b_header = y_a + ha + 28;
        let y_b = y_b_header + 54;
        let text_top = y_b + hb + 36;
        let text_box = Area::new(pad, text_top, w - pad * 2, 5000);
        let text_h = if request.trim().is_empty() {
            0
        } else {
            Surface::new(1, 1).ok_or(err)?.text(
                text_box,
                request,
                30,
                true,
                INK,
                style | DT_CALCRECT,
            )
        };
        let total_h = if text_h > 0 {
            text_top + text_h + 34
        } else {
            y_b + hb + 36
        };
        let surface = Surface::new(w, total_h).ok_or(err)?;
        surface.rect(Area::new(0, 0, w, surface.h), PAPER, 0);
        surface.canvas(|c| {
            c.stroke_rounded_rect(Area::new(0, 0, w, surface.h), 0.0, 2.0, 0xd8ddd5, 255);
            for (y_hdr, y_frame, h_frame, idx) in [(24, y_a, ha, 0), (y_b_header, y_b, hb, 1)] {
                let badge = Area::new(pad, y_hdr, 40, 40);
                c.fill_rounded_rect(badge, 10.0, if idx == 0 { 0x5943dd } else { 0x00775e }, 255);
                let frame = Area::new(pad, y_frame, col, h_frame);
                c.fill_rounded_rect(frame, 12.0, 0xffffff, 255);
                c.stroke_rounded_rect(frame, 12.0, 1.5, 0xd8ddd5, 255);
            }
            if text_h > 0 {
                c.fill_rect(Area::new(pad, text_top - 16, w - pad * 2, 1), 0xd8ddd5, 255);
            }
        });
        for (y_hdr, y_frame, h_frame, idx, img) in
            [(24, y_a, ha, 0, a), (y_b_header, y_b, hb, 1, b_img)]
        {
            let badge = Area::new(pad, y_hdr, 40, 40);
            surface.text(
                badge,
                if idx == 0 { "A" } else { "B" },
                24,
                true,
                0xffffff,
                CENTER,
            );
            surface.text(
                Area::new(pad + 54, y_hdr, col - 140, 40),
                if idx == 0 {
                    "대상 화면"
                } else {
                    "참고 화면"
                },
                24,
                true,
                INK,
                LEFT,
            );
            let frame = Area::new(pad + 8, y_frame + 8, col - 16, (h_frame - 16).max(16));
            surface.blit(img, frame.fit(img.w, img.h, max_scale(img)));
        }
        surface.text(
            Area::new(w - pad - 76, 22, 76, 42),
            "ici.",
            28,
            true,
            0x4b5c53,
            RIGHT,
        );
        if text_h > 0 {
            surface.text(text_box, request, 30, true, INK, style);
        }
        return surface.image();
    }

    let col = match b {
        Some(b_img) => a.w.max(b_img.w).clamp(460, 740),
        None => a.w.clamp(640, 1440),
    };
    let gap = 36;
    let w = if pair {
        col * 2 + pad * 2 + gap
    } else {
        col + pad * 2
    };
    let media_h = |i: &Image| {
        let s = (col as f64 / i.w.max(1) as f64).min(max_scale(i));
        (i.h as f64 * s).round() as i32
    };
    let h = media_h(a).max(b.map_or(0, media_h)).clamp(180, 1080);
    let text_top = 88 + h + 36;
    let text_box = Area::new(pad, text_top, w - pad * 2, 5000);
    let text_h = if request.trim().is_empty() {
        0
    } else {
        Surface::new(1, 1)
            .ok_or(err)?
            .text(text_box, request, 31, true, INK, style | DT_CALCRECT)
    };
    let total_h = if text_h > 0 {
        text_top + text_h + 34
    } else {
        88 + h + 36
    };
    let surface = Surface::new(w, total_h).ok_or(err)?;
    surface.rect(Area::new(0, 0, w, surface.h), PAPER, 0);
    surface.canvas(|c| {
        c.stroke_rounded_rect(Area::new(0, 0, w, surface.h), 0.0, 2.0, 0xd8ddd5, 255);
        for index in 0..if pair { 2 } else { 1 } {
            let x = pad + index * (col + gap);
            let badge = Area::new(x, 24, 42, 42);
            c.fill_rounded_rect(
                badge,
                11.0,
                if index == 0 { 0x5943dd } else { 0x00775e },
                255,
            );
            let frame = Area::new(x, 86, col, h);
            c.fill_rounded_rect(frame, 13.0, 0xffffff, 255);
            c.stroke_rounded_rect(frame, 13.0, 1.5, 0xd8ddd5, 255);
        }
        if text_h > 0 {
            c.fill_rect(Area::new(pad, text_top - 16, w - pad * 2, 1), 0xd8ddd5, 255);
        }
    });
    for (index, img) in std::iter::once(a).chain(b).enumerate() {
        let x = pad + index as i32 * (col + gap);
        let badge = Area::new(x, 24, 42, 42);
        surface.text(
            badge,
            if index == 0 { "A" } else { "B" },
            25,
            true,
            0xffffff,
            CENTER,
        );
        surface.text(
            Area::new(x + 56, 24, col - 140, 42),
            if index == 0 {
                "대상 화면"
            } else {
                "참고 화면"
            },
            25,
            true,
            INK,
            LEFT,
        );
        let frame = Area::new(x + 8, 94, col - 16, (h - 16).max(16));
        surface.blit(img, frame.fit(img.w, img.h, max_scale(img)));
    }
    surface.text(
        Area::new(w - pad - 76, 22, 76, 42),
        "ici.",
        29,
        true,
        0x4b5c53,
        RIGHT,
    );
    if text_h > 0 {
        surface.text(text_box, request, 31, true, INK, style);
    }
    surface.image()
}

/// Pre-render an anti-aliased high-contrast callout label stamp with ClearType Korean text.
pub fn render_callout_stamp(
    text: &str,
    ink: ici::marks::Ink,
    source_edge: i32,
) -> Option<ici::edit::Stamp> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let font_px = ((source_edge + 350) / 38).clamp(16, 42) + (ink.weight.clamp(1, 3) - 1) * 4;
    let max_w = (source_edge / 2).clamp(220, 560);
    let (tw, th) = Surface::new(1, 1)?.measure_text(trimmed, font_px, true, max_w);
    let pad_x = (font_px * 7 / 10).max(12);
    let pad_y = (font_px * 4 / 10).max(8);
    let pw = (tw + pad_x * 2 + 4).clamp(40, 1200);
    let ph = (th + pad_y * 2 + 4).clamp(28, 600);
    let surface = Surface::new(pw, ph)?;
    let pill = Area::new(1, 1, pw - 2, ph - 2);
    let radius = (ph as f32 * 0.32).clamp(8.0, 16.0);
    surface.rect(Area::new(0, 0, pw, ph), ink.color, 0);
    let text_color = if ink.color == ici::marks::PALETTE[4] {
        0x14171e
    } else {
        0xffffff
    };
    surface.text(
        Area::new(1 + pad_x, 1 + pad_y, tw + 4, th + 4),
        trimmed,
        font_px,
        true,
        text_color,
        DT_WORDBREAK | DT_EDITCONTROL,
    );
    surface.canvas(|c| {
        c.stroke_rounded_rect(pill, radius, 1.8, 0xffffff, 235);
    });
    let mut img = surface.image().ok()?;
    let cx = pill.x as f32 + pill.w as f32 * 0.5;
    let cy = pill.y as f32 + pill.h as f32 * 0.5;
    let hx = pill.w as f32 * 0.5;
    let hy = pill.h as f32 * 0.5;
    for y in 0..ph {
        let py = y as f32 + 0.5;
        for x in 0..pw {
            let px = x as f32 + 0.5;
            let qx = (px - cx).abs() - (hx - radius);
            let qy = (py - cy).abs() - (hy - radius);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let cov = ((0.5 - d).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            let p = &mut img.pixels[(y * pw + x) as usize];
            *p = (cov << 24) | (*p & 0xffffff);
        }
    }
    Some(ici::edit::Stamp {
        w: pw,
        h: ph,
        pixels: img.pixels,
    })
}

const HELP_LEFT: [(&str, &str); 10] = [
    ("Tab / 1~4", "이번에만 복사 · 글자 · 고정으로 시작"),
    ("W / 클릭", "창 자동 스냅 전환 · 창 클릭 한 번에 선택"),
    ("Space / L", "드래그 중 위치 이동 · 11×11 확대경 · C 색상"),
    ("방향키", "1px 미세 이동 (Shift 10px · 정사각형)"),
    ("Enter", "현재 결과 복사 (선택 전 전체 영역)"),
    ("S / P", "타임스탬프 PNG 저장 · 화면 위 고정"),
    ("휠 / + −", "편집 · 대조 2× · 4× · 8× 확대 (0 전체)"),
    ("Ctrl+V", "클립보드 이미지를 B 참고 화면으로 열기"),
    ("Shift 드래그", "화살표 45° · 정사각형 · 수평/수직 스냅"),
    ("Esc / F1", "이전 단계 또는 닫기 · 단축키 안내"),
];

const HELP_RIGHT: [(&str, &str); 10] = [
    ("E / Del", "표시 선택·드래그/방향키 이동 · 삭제"),
    ("A / B / H", "화살표 · 강조 상자 · 형광펜"),
    ("R / N / K", "불투명 가림 · 순번(1~99) · 텍스트 말풍선"),
    ("G / X", "스마트 픽셀 측정 · 다시 자르기"),
    ("V / W", "잉크 색 전환 · 선 굵기 1~3단계"),
    ("Z / Y", "실행 취소 · 다시 실행 (최대 300회)"),
    ("M / T", "하단 메모 · 로컬 Windows OCR 글자 읽기"),
    ("Ctrl+1~4", "원문 · 한 줄 · 표(TSV) · Markdown 표"),
    ("F / Q / G", "참고 B · 같은 크기(Q) · 같은 위치(G)"),
    ("D / O / F", "대조(분할/겹침/번갈아) · G 자동맞춤 · L 배치"),
];

use super::session::{Action, Page, Session};
impl Session {
    pub fn paint(&self, s: &Surface) {
        let px = |i| self.px(i);
        s.rect(Area::new(0, 0, s.w, s.h), BG, 0);
        if self.page == Page::Select {
            self.paint_select(s);
            return;
        }
        let Some(img) = &self.preview else { return };
        // Subtle elevation shadow under the working canvas before blitting.
        s.canvas(|c| {
            c.soft_shadow(self.view, px(4) as f32, px(16).max(6), px(5), 95);
        });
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
        if let Some(state) = &self.inspect
            && matches!(
                state.mode,
                super::inspect::InspectMode::Split | super::inspect::InspectMode::Onion
            )
            && state.right_preview.get().is_none()
        {
            let v = self.view;
            let rhs = if source == state.right_aligned.bounds() {
                resize(&state.right_aligned, v.w, v.h)
            } else {
                state
                    .right_aligned
                    .crop(source)
                    .ok_or_else(|| "확대 메모리 부족".to_string())
                    .and_then(|area| resize(&area, v.w, v.h))
            };
            if let Ok(img) = rhs {
                let _ = state.right_preview.set(img);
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
            } else if let Some(state) = &self.inspect
                && state.mode == super::inspect::InspectMode::Onion
                && let Some(rhs) = state.right_preview.get()
                && rhs.w == display.w
                && rhs.h == display.h
            {
                let mut slot = self.drag_buf.borrow_mut();
                let scratch = match slot.as_mut() {
                    Some(buf) if buf.w == display.w && buf.h == display.h => buf,
                    _ => slot.insert(display.clone()),
                };
                ici::compare::blend_into(display, rhs, state.onion_alpha, scratch);
                s.blit(scratch, self.view);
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
        let inspect_knob = if let Some(state) = &self.inspect
            && state.is_split()
        {
            let v = self.view;
            if let Some(pos) = state.boundary(v, source) {
                unsafe {
                    let saved = SaveDC(s.dc);
                    if saved != 0 {
                        if state.horizontal {
                            IntersectClipRect(s.dc, v.x, pos, v.right(), v.bottom());
                        } else {
                            IntersectClipRect(s.dc, pos, v.y, v.right(), v.bottom());
                        }
                        s.blit(state.right_preview.get().unwrap_or(&state.right_aligned), v);
                        RestoreDC(s.dc, saved);
                    }
                }
                let knob = if state.horizontal {
                    Area::new(v.x + v.w / 2 - px(22), pos - px(15), px(44), px(30))
                } else {
                    Area::new(pos - px(22), v.y + v.h / 2 - px(15), px(44), px(30))
                };
                Some((pos, state.horizontal, knob))
            } else {
                // Entire zoomed viewport lies on the B side of the split line.
                let on_b_side = if state.horizontal {
                    source.y >= state.split
                } else {
                    source.x >= state.split
                };
                if on_b_side {
                    s.blit(state.right_preview.get().unwrap_or(&state.right_aligned), v);
                }
                None
            }
        } else {
            None
        };

        let toast_box = self.toast.as_ref().map(|(msg, _)| {
            let tw = ((msg.chars().count() as i32 * px(12) + px(52)).clamp(px(200), s.w - px(80)))
                .min(px(560));
            Area::new((s.w - tw) / 2, px(64), tw, px(36))
        });
        let help_card = self.show_help.then(|| {
            let cw = px(720).min(s.w - px(40));
            let ch = px(444).min(s.h - px(40));
            Area::new((s.w - cw) / 2, (s.h - ch) / 2, cw, ch)
        });

        // Batched single-flush anti-aliased UI chrome pass.
        s.canvas(|c| {
            // Crisp hairline around the captured image so dark screenshots stand out from BG.
            let frame = Area::new(
                self.view.x - 1,
                self.view.y - 1,
                self.view.w + 2,
                self.view.h + 2,
            );
            c.stroke_rounded_rect(frame, 2.0, 1.0, DOCK_BORDER, 220);

            // Highlight selected non-destructive mark when Move tool is active.
            if self.page == Page::Edit
                && let Some(bounds) = self.shots.last().and_then(|sh| sh.selected_bounds())
            {
                let map_pt = |pt: Point| {
                    let p = source.map(pt, self.view.w, self.view.h);
                    Point::new(self.view.x + p.x, self.view.y + p.y)
                };
                let (dx, dy) = if self.tool == ici::edit::Tool::Move
                    && let Some(origin) = self.move_origin
                {
                    let cur = self.zoom.map(self.view, img.bounds(), self.cursor);
                    (cur.x - origin.x, cur.y - origin.y)
                } else {
                    (0, 0)
                };
                let shifted = Area::new(bounds.x + dx, bounds.y + dy, bounds.w, bounds.h);
                if let Some(vis) = shifted.clip(source) {
                    let a = map_pt(Point::new(vis.x, vis.y));
                    let b = map_pt(Point::new(vis.right(), vis.bottom()));
                    let sel = Area::new(
                        a.x - 4,
                        a.y - 4,
                        (b.x - a.x).max(8) + 8,
                        (b.y - a.y).max(8) + 8,
                    );
                    c.stroke_rounded_rect(sel, 5.0, 1.8, MINT, 240);
                }
            }

            // Subtle OCR recognized-word underlines on the original image for easy proofreading.
            if self.page == Page::Ocr && !self.ocr_words.is_empty() {
                let bounds = img.bounds();
                for word in &self.ocr_words {
                    if let Some(vis) = word.bounds.clip(bounds) {
                        let a =
                            bounds.map(Point::new(vis.x, vis.bottom()), self.view.w, self.view.h);
                        let b = bounds.map(
                            Point::new(vis.right(), vis.bottom()),
                            self.view.w,
                            self.view.h,
                        );
                        let ul = Area::new(
                            self.view.x + a.x,
                            (self.view.y + a.y).min(self.view.bottom() - 2),
                            (b.x - a.x).max(2),
                            2,
                        );
                        c.fill_rect(ul, MINT, 145);
                    }
                }
            }

            if let Some((pos, horizontal, knob)) = inspect_knob {
                let v = self.view;
                if horizontal {
                    c.fill_rect(Area::new(v.x, pos - px(2), v.w, px(4)), INK, 220);
                    c.fill_rect(Area::new(v.x, pos - px(1), v.w, px(2)), MINT, 255);
                } else {
                    c.fill_rect(Area::new(pos - px(2), v.y, px(4), v.h), INK, 220);
                    c.fill_rect(Area::new(pos - px(1), v.y, px(2), v.h), MINT, 255);
                }
                c.soft_shadow(knob, px(15) as f32, px(8).max(4), px(2), 110);
                c.fill_rounded_rect(knob, px(15) as f32, MINT, 255);
                c.stroke_rounded_rect(knob, px(15) as f32, 1.0, 0xffffff, 90);
            }

            if let Some(state) = &self.inspect
                && state.is_diff()
                && let Some(bounds) = state.diff_bounds()
                && let Some(vis) = bounds.clip(source)
            {
                let a = source.map(Point::new(vis.x, vis.y), self.view.w, self.view.h);
                let b = source.map(
                    Point::new(vis.right(), vis.bottom()),
                    self.view.w,
                    self.view.h,
                );
                let box_r = Area::new(
                    self.view.x + a.x - 2,
                    self.view.y + a.y - 2,
                    (b.x - a.x).max(4) + 4,
                    (b.y - a.y).max(4) + 4,
                );
                c.stroke_rounded_rect(box_r, 4.0, 1.5, MINT, 215);
            }

            if self.is_input() && self.entry_frame.w > 0 {
                let rad = px(12) as f32;
                c.soft_shadow(self.entry_frame, rad, px(12).max(4), px(3), 85);
                c.fill_rounded_rect(self.entry_frame, rad, ENTRY_BG, 255);
                c.stroke_rounded_rect(self.entry_frame, rad, 1.5, MINT, 180);
            }

            // Floating docks behind bottom button rows.
            for &dock in &self.docks {
                let rad = px(14) as f32;
                c.soft_shadow(dock, rad, px(12).max(5), px(4), 100);
                c.fill_rounded_rect(dock, rad, DOCK, 255);
                c.stroke_rounded_rect(dock, rad, 1.0, DOCK_BORDER, 255);
            }

            // Buttons with icons, swatches, weight preview, and keycaps.
            for b in &self.buttons {
                let enabled = self.is_enabled(b.action);
                let on = self.is_active(b.action);
                let primary = matches!(b.action, Action::Copy | Action::Accept);
                let hovered = enabled && !self.show_help && b.area.contains(self.cursor);
                let (bg, border, fg) = if !enabled {
                    (BTN_DISABLED, DOCK_BORDER, DISABLED_FG)
                } else if primary {
                    (if hovered { MINT_HOVER } else { MINT }, MINT, INK)
                } else if on {
                    (BTN_ACTIVE, 0x8072f0, 0xffffff)
                } else if hovered {
                    (BTN_HOVER, 0x4b566e, 0xffffff)
                } else {
                    (BTN, DOCK_BORDER, PAPER)
                };
                let rad = px(9) as f32;
                c.fill_rounded_rect(b.area, rad, bg, 255);
                c.stroke_rounded_rect(b.area, rad, 1.0, border, if enabled { 220 } else { 110 });

                match b.action {
                    Action::InkColor => {
                        let r = (px(6) as f32).max(4.0);
                        let cx = b.area.x as f32 + px(15) as f32;
                        let cy = b.area.y as f32 + b.area.h as f32 * 0.5;
                        c.fill_circle(cx, cy, r + 1.5, 0xffffff, 220);
                        c.fill_circle(cx, cy, r, self.ink.color, 255);
                    }
                    Action::Weight => {
                        let ht = px(self.ink.weight * 2).max(2);
                        let bar =
                            Area::new(b.area.x + px(9), b.area.y + (b.area.h - ht) / 2, px(14), ht);
                        c.fill_rounded_rect(bar, (ht as f32) * 0.5, MINT, 255);
                    }
                    Action::Color => {
                        if let Some(rgb) = self.swatch {
                            let r = (px(6) as f32).max(4.0);
                            let cx = b.area.x as f32 + px(15) as f32;
                            let cy = b.area.y as f32 + b.area.h as f32 * 0.5;
                            c.fill_circle(cx, cy, r + 1.2, 0xffffff, 210);
                            c.fill_circle(cx, cy, r, rgb, 255);
                        } else if let Some(icon) = b.icon {
                            let sz = px(15).max(10);
                            let iy = b.area.y + (b.area.h - sz) / 2;
                            c.draw_icon(icon, Area::new(b.area.x + px(9), iy, sz, sz), fg);
                        }
                    }
                    _ => {
                        if let Some(icon) = b.icon {
                            let sz = px(15).max(10);
                            let ix = if b.label.is_empty() {
                                b.area.x + px(8)
                            } else {
                                b.area.x + px(9)
                            };
                            let iy = b.area.y + (b.area.h - sz) / 2;
                            c.draw_icon(icon, Area::new(ix, iy, sz, sz), fg);
                        }
                    }
                }

                let show_keycap =
                    !b.shortcut.is_empty() && (b.area.y < px(60) || b.area.w >= px(84));
                if show_keycap {
                    let cap = keycap_rect(b.area, b.shortcut, self.scale);
                    let cap_bg = if primary {
                        0x76d6a4
                    } else if on {
                        0x4939c7
                    } else {
                        KEYCAP_BG
                    };
                    c.fill_rounded_rect(cap, px(5) as f32, cap_bg, 255);
                    if !primary && !on {
                        c.stroke_rounded_rect(cap, px(5) as f32, 1.0, DOCK_BORDER, 180);
                    }
                }
            }

            if let Some(tb) = toast_box
                && let Some((_, is_err)) = &self.toast
            {
                let accent = if *is_err { DANGER } else { MINT };
                let rad = px(18) as f32;
                c.soft_shadow(tb, rad, px(12).max(4), px(4), 130);
                c.fill_rounded_rect(tb, rad, DOCK, 255);
                c.stroke_rounded_rect(tb, rad, 1.5, accent, 240);
                let dot_r = (px(4) as f32).max(3.0);
                c.fill_circle(
                    tb.x as f32 + px(18) as f32,
                    tb.y as f32 + tb.h as f32 * 0.5,
                    dot_r,
                    accent,
                    255,
                );
            }

            if let Some(card_r) = help_card {
                c.fill_rect(Area::new(0, 0, s.w, s.h), 0x080a0f, 185);
                let rad = px(16) as f32;
                c.soft_shadow(card_r, rad, px(24).max(10), px(8), 165);
                c.fill_rounded_rect(card_r, rad, DOCK, 255);
                c.stroke_rounded_rect(card_r, rad, 1.5, DOCK_BORDER, 255);
                c.fill_rect(
                    Area::new(card_r.x + px(24), card_r.y + px(54), card_r.w - px(48), 1),
                    DOCK_BORDER,
                    255,
                );
                let col_w = (card_r.w - px(64)) / 2;
                let row_h = ((card_r.h - px(82)) / 10).max(px(26));
                for col in 0..2 {
                    let gx = card_r.x + px(24) + col * (col_w + px(16));
                    let items = if col == 0 { &HELP_LEFT } else { &HELP_RIGHT };
                    for (i, _) in items.iter().enumerate() {
                        let ry = card_r.y + px(68) + i as i32 * row_h;
                        let cap = Area::new(gx, ry + px(3), px(82), row_h - px(7));
                        c.fill_rounded_rect(cap, px(6) as f32, KEYCAP_BG, 255);
                        c.stroke_rounded_rect(cap, px(6) as f32, 1.0, DOCK_BORDER, 200);
                    }
                }
            }
        });

        // Crisp ClearType text pass.
        if let Some((_, horizontal, knob)) = inspect_knob {
            s.text(
                knob,
                if horizontal { "↕" } else { "↔" },
                px(18),
                true,
                INK,
                CENTER,
            );
        }
        s.text(
            Area::new(px(24), px(9), px(55), px(44)),
            "ici.",
            px(29),
            true,
            MINT,
            LEFT,
        );
        let title = match self.page {
            Page::Edit if self.shots.len() == 2 => {
                "B  참고할 곳  ·  필요하면 가린 뒤 나란히 보세요"
            }
            Page::Edit => "A  바꿀 곳  ·  드래그해서 표시하세요",
            Page::Pair => "여기를, 이렇게.  ·  전달할 한 장",
            Page::Inspect => "A / B  ·  화면 대조",
            Page::Ocr => "글자 복사  ·  원본과 대조하고 아래에서 고치세요",
            Page::Note => "메모  ·  전달할 내용을 입력하세요",
            Page::Callout => "말풍선  ·  이미지 위에 올릴 짧은 문구를 입력하세요",
            _ => "",
        };
        let title_right = self
            .buttons
            .iter()
            .filter(|b| b.area.y < px(60))
            .map(|b| b.area.x)
            .min()
            .unwrap_or(s.w - px(20));
        if title_right > px(120) {
            s.text(
                Area::new(px(82), px(12), title_right - px(94), px(40)),
                title,
                px(15),
                true,
                PAPER,
                LEFT,
            );
        }
        for b in &self.buttons {
            let enabled = self.is_enabled(b.action);
            let on = self.is_active(b.action);
            let primary = matches!(b.action, Action::Copy | Action::Accept);
            let hovered = enabled && !self.show_help && b.area.contains(self.cursor);
            let fg = if !enabled {
                DISABLED_FG
            } else if primary {
                INK
            } else if on || hovered {
                0xffffff
            } else {
                PAPER
            };
            let left_pad = match b.action {
                Action::InkColor | Action::Weight => px(26),
                Action::Color if self.swatch.is_some() => px(25),
                _ if b.icon.is_some() => px(27),
                _ => px(8),
            };
            let show_keycap = !b.shortcut.is_empty() && (b.area.y < px(60) || b.area.w >= px(84));
            let right_pad = if show_keycap {
                keycap_rect(b.area, b.shortcut, self.scale).w + px(10)
            } else {
                px(8)
            };
            let dynamic_label;
            let text_str = match b.action {
                Action::ZoomCycle => {
                    dynamic_label = format!("{}%", 100 << self.zoom.level);
                    dynamic_label.as_str()
                }
                Action::Color => {
                    if let Some(rgb) = self.swatch {
                        dynamic_label = format!("#{rgb:06X}");
                        dynamic_label.as_str()
                    } else {
                        b.label
                    }
                }
                Action::OcrLang(idx) => self
                    .ocr_langs
                    .get(idx)
                    .map(|(_, label)| label.as_str())
                    .unwrap_or(""),
                _ => b.label,
            };
            if !text_str.is_empty() {
                let text_area = Area::new(
                    b.area.x + left_pad,
                    b.area.y,
                    (b.area.w - left_pad - right_pad).max(1),
                    b.area.h,
                );
                let align = if b.icon.is_some()
                    || matches!(b.action, Action::InkColor | Action::Weight)
                    || (b.action == Action::Color && self.swatch.is_some())
                {
                    LEFT
                } else {
                    CENTER
                };
                s.text(
                    text_area,
                    text_str,
                    px(if b.area.y < px(60) { 13 } else { 14 }),
                    true,
                    fg,
                    align,
                );
            }
            if show_keycap {
                let cap = keycap_rect(b.area, b.shortcut, self.scale);
                let cap_fg = if !enabled {
                    DISABLED_FG
                } else if primary {
                    INK
                } else if on {
                    0xe7e4ff
                } else {
                    KEYCAP_FG
                };
                s.text(cap, b.shortcut, px(11), true, cap_fg, CENTER);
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
            } else if self.tool == ici::edit::Tool::Move {
                if shot.selected().is_some() {
                    "드래그 또는 방향키로 이동  ·  Delete 삭제  ·  Z 되돌리기".into()
                } else {
                    "이미지의 표시를 클릭해 선택 · 이동 · 삭제하세요.".into()
                }
            } else if self.tool == ici::edit::Tool::Callout {
                "이미지 위 원하는 곳을 클릭해 말풍선 문구를 입력하세요.".into()
            } else if self.tool == ici::edit::Tool::Ruler {
                if let Some(mark) = self.drag_mark() {
                    ici::edit::ruler_summary(mark.a, mark.b)
                } else {
                    "드래그로 거리 측정  ·  빈 공간 클릭으로 자동 간격 측정  ·  Shift 수평/수직"
                        .into()
                }
            } else if self.tool == ici::edit::Tool::Marker {
                "글자 위를 드래그해 형광펜 강조  ·  Shift 수평/수직 직선".into()
            } else if self.tool == ici::edit::Tool::Trim {
                "남길 부분을 드래그하세요.  ·  Z로 되돌리기".into()
            } else if self.tool == ici::edit::Tool::Number {
                format!("클릭해서 {}번 표시  ·  V로 색 전환", shot.next_number())
            } else if !note.is_empty() {
                format!("메모   ·   {note}")
            } else {
                format!(
                    "{} × {} px    ·    휠 확대    ·    Ctrl + Z 되돌리기    ·    F1 단축키 안내",
                    img.w, img.h
                )
            }
        } else if self.is_input() {
            "Ctrl + Enter 확인    ·    Esc 돌아가기".into()
        } else {
            "A 바꿀 곳    /    B 참고할 곳    ·    이미지에 표시된 내용만 전달합니다.".into()
        };
        s.text(
            Area::new(px(20), s.h - px(40), s.w - px(40), px(32)),
            &note,
            px(13),
            false,
            if self.hint.is_empty() { MUTED } else { MINT },
            CENTER,
        );

        if let Some(tb) = toast_box
            && let Some((msg, is_err)) = &self.toast
        {
            s.text(
                Area::new(tb.x + px(30), tb.y, tb.w - px(42), tb.h),
                msg,
                px(13),
                true,
                if *is_err { 0xffd7d4 } else { PAPER },
                LEFT,
            );
        }

        if let Some(card_r) = help_card {
            s.text(
                Area::new(card_r.x + px(24), card_r.y + px(14), px(280), px(32)),
                "ici.  단축키 안내",
                px(19),
                true,
                MINT,
                LEFT,
            );
            s.text(
                Area::new(card_r.right() - px(240), card_r.y + px(16), px(216), px(28)),
                concat!("v", env!("CARGO_PKG_VERSION"), "   ·   Esc / F1 닫기"),
                px(13),
                false,
                MUTED,
                RIGHT,
            );
            let col_w = (card_r.w - px(64)) / 2;
            let row_h = ((card_r.h - px(82)) / 10).max(px(26));
            for col in 0..2 {
                let gx = card_r.x + px(24) + col * (col_w + px(16));
                let items = if col == 0 { &HELP_LEFT } else { &HELP_RIGHT };
                for (i, &(keys, desc)) in items.iter().enumerate() {
                    let ry = card_r.y + px(68) + i as i32 * row_h;
                    let cap = Area::new(gx, ry + px(3), px(82), row_h - px(7));
                    s.text(cap, keys, px(11), true, MINT, CENTER);
                    s.text(
                        Area::new(gx + px(92), ry, col_w - px(94), row_h),
                        desc,
                        px(13),
                        false,
                        PAPER,
                        LEFT,
                    );
                }
            }
        }
    }

    fn is_active(&self, action: Action) -> bool {
        use super::inspect::InspectMode;
        match action {
            Action::Mark(tool) => self.tool == tool,
            Action::Format(i) => self.ocr_format == i,
            Action::OcrLang(idx) => self
                .ocr_langs
                .get(idx)
                .is_some_and(|(tag, _)| !self.language.is_empty() && self.language == *tag),
            Action::Preset(intent) => self.intent == intent,
            Action::PairLayout => self.is_pair_vertical(),
            Action::Split => self
                .inspect
                .as_ref()
                .is_some_and(|v| v.mode == InspectMode::Split),
            Action::Highlight => self
                .inspect
                .as_ref()
                .is_some_and(|v| v.mode == InspectMode::Diff),
            Action::Onion => self
                .inspect
                .as_ref()
                .is_some_and(|v| v.mode == InspectMode::Onion),
            Action::Flicker => self
                .inspect
                .as_ref()
                .is_some_and(|v| v.mode == InspectMode::Flicker),
            Action::SplitAxis => self.inspect.as_ref().is_some_and(|v| v.horizontal),
            Action::AutoAlign => self.inspect.as_ref().is_some_and(|v| v.offset != (0, 0)),
            Action::ZoomCycle => self.zoom.level > 0,
            Action::Help => self.show_help,
            _ => false,
        }
    }

    fn paint_select(&self, s: &Surface) {
        let px = |i| self.px(i);
        let Some(img) = &self.input else { return };
        let to_view_rect = |r: Area| {
            let to_view = |x, y| {
                let p = img.bounds().map(Point::new(x, y), self.view.w, self.view.h);
                Point::new(p.x + self.view.x, p.y + self.view.y)
            };
            Area::span(to_view(r.x, r.y), to_view(r.right(), r.bottom()))
        };
        let snapped_window = self.hovered_window();
        let region = if self.match_size || self.down.is_some() {
            self.selection().map(to_view_rect)
        } else {
            snapped_window.map(to_view_rect)
        };
        // Cache a single dimmed backdrop only while selecting. The active
        // region is always drawn from the immutable original.
        if self.shade.get().is_none()
            && let Some(base) = Surface::new(s.w, s.h)
        {
            base.rect(Area::new(0, 0, s.w, s.h), BG, 0);
            base.blit(img, self.view);
            if let Some(shade) = Surface::new(1, 1) {
                shade.rect(Area::new(0, 0, 1, 1), 0x0b0e18, 0);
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
                            SourceConstantAlpha: 105,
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
            let snap_note = if self.window_snap {
                "  ·  W 창 스냅"
            } else {
                ""
            };
            format!(
                "{}   ·   Tab 전환   ·   L 확대   ·   C 색상{snap_note}   ·   Enter 전체   ·   Esc 취소",
                self.quick.label()
            )
        } else if self.same_rect.is_some() {
            "B 참고할 곳   ·   G A와 같은 위치   ·   Q 같은 크기   ·   L 확대   ·   Esc 돌아가기"
                .to_string()
        } else {
            "B 참고할 곳   ·   Q로 A 크기에 맞추기   ·   L 확대   ·   Esc 돌아가기".to_string()
        };
        let mut panel = Area::new((s.w - px(660)) / 2, px(18), px(660), px(42));
        if let Some(rect) = region {
            if let Some(r) = self.selection() {
                label = if self.match_size {
                    format!("{} × {} px   ·   클릭 확정   ·   Q 해제", r.w, r.h)
                } else {
                    format!(
                        "{} × {} px   ·   {}   ·   Space 이동",
                        r.w,
                        r.h,
                        self.quick.label()
                    )
                };
                panel.w = px(if self.match_size { 320 } else { 300 }).min(s.w);
                panel.x = self.cursor.x.clamp(0, s.w - panel.w);
                panel.y = if self.match_size {
                    if rect.y > px(66) {
                        rect.y - px(56)
                    } else {
                        (rect.bottom() + px(10)).min(s.h - px(54))
                    }
                } else if self.cursor.y + px(63) < s.h {
                    self.cursor.y + px(18)
                } else {
                    self.cursor.y - px(56)
                };
            } else if let Some(win) = snapped_window {
                label = format!(
                    "창 클릭 선택  {} × {} px   ·   드래그 자유 선택   ·   W 스냅 끄기",
                    win.w, win.h
                );
                if panel.contains(self.cursor) {
                    panel.y = s.h - px(64);
                }
            }
        } else if panel.contains(self.cursor) {
            panel.y = s.h - px(64);
        }
        let lens_box = if self.lens && self.view.contains(self.cursor) {
            let cell = px(10).max(3);
            let side = cell * 11;
            let gap = px(10);
            let width = side + gap * 2;
            let height = width + px(42);
            let x = if self.cursor.x + width + px(28) < s.w {
                self.cursor.x + px(28)
            } else {
                (self.cursor.x - width - px(28)).max(0)
            };
            let y = (self.cursor.y - height / 2).clamp(0, (s.h - height).max(0));
            let box_r = Area::new(x, y, width, height);
            if panel.clip(box_r).is_some() {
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
            Some((box_r, cell, gap, side))
        } else {
            None
        };

        let sample_pt = lens_box.map(|_| self.view.map(self.cursor, img.w, img.h));
        let sample_rgb = sample_pt.and_then(|p| img.pixel(p));

        s.canvas(|c| {
            if let Some(rect) = region {
                let t = px(2).max(1);
                let outer = Area::new(rect.x - t, rect.y - t, rect.w + t * 2, rect.h + t * 2);
                c.stroke_rounded_rect(outer, 3.0, t as f32, MINT, 255);
                let dot_r = (px(3) as f32).max(2.5);
                for (cx, cy) in [
                    (rect.x as f32, rect.y as f32),
                    (rect.right() as f32, rect.y as f32),
                    (rect.x as f32, rect.bottom() as f32),
                    (rect.right() as f32, rect.bottom() as f32),
                ] {
                    c.fill_circle(cx, cy, dot_r + 1.0, INK, 220);
                    c.fill_circle(cx, cy, dot_r, MINT, 255);
                }
            }
            if let Some((box_r, cell, gap, side)) = lens_box
                && let Some(p) = sample_pt
            {
                let rad = px(12) as f32;
                c.soft_shadow(box_r, rad, px(12).max(4), px(4), 130);
                c.fill_rounded_rect(box_r, rad, DOCK, 255);
                c.stroke_rounded_rect(box_r, rad, 1.0, DOCK_BORDER, 255);
                for row in 0..11 {
                    for col in 0..11 {
                        let sample = Point::new(p.x + col - 5, p.y + row - 5);
                        if let Some(color) = img.pixel(sample) {
                            c.fill_rect(
                                Area::new(
                                    box_r.x + gap + col * cell,
                                    box_r.y + gap + row * cell,
                                    cell,
                                    cell,
                                ),
                                color,
                                255,
                            );
                        }
                    }
                }
                let focus = Area::new(
                    box_r.x + gap + 5 * cell - 2,
                    box_r.y + gap + 5 * cell - 2,
                    cell + 4,
                    cell + 4,
                );
                c.stroke_rounded_rect(focus, 2.0, 2.0, 0xffffff, 255);
                c.stroke_rounded_rect(
                    Area::new(focus.x + 1, focus.y + 1, focus.w - 2, focus.h - 2),
                    1.0,
                    1.0,
                    0x000000,
                    220,
                );
                if let Some(rgb) = sample_rgb {
                    c.fill_circle(
                        box_r.x as f32 + gap as f32 + px(8) as f32,
                        box_r.y as f32 + (side + gap + px(14)) as f32,
                        (px(5) as f32).max(3.5),
                        rgb,
                        255,
                    );
                }
            }
            let rad = px(14) as f32;
            c.soft_shadow(panel, rad, px(10).max(4), px(3), 120);
            c.fill_rounded_rect(panel, rad, DOCK, 245);
            c.stroke_rounded_rect(panel, rad, 1.0, MINT, 185);
        });

        if let Some((box_r, _, gap, side)) = lens_box
            && let Some(p) = sample_pt
        {
            if let Some(rgb) = sample_rgb {
                s.text(
                    Area::new(
                        box_r.x + gap + px(18),
                        box_r.y + side + gap + px(4),
                        box_r.w - gap * 2 - px(18),
                        px(20),
                    ),
                    &format!("#{rgb:06X}"),
                    px(14),
                    true,
                    MINT,
                    LEFT,
                );
            }
            s.text(
                Area::new(
                    box_r.x + gap,
                    box_r.y + side + gap + px(23),
                    box_r.w - gap * 2,
                    px(16),
                ),
                &format!("{}, {}", p.x, p.y),
                px(11),
                false,
                MUTED,
                CENTER,
            );
        }
        s.text(panel, &label, px(14), true, PAPER, CENTER);
    }
}

fn keycap_rect(btn: Area, shortcut: &str, scale: f64) -> Area {
    let px = |n: i32| (n as f64 * scale).round() as i32;
    let chars = shortcut.chars().count() as i32;
    let kw = (chars * px(7) + px(10)).clamp(px(19), px(44));
    let kh = px(19).min(btn.h - px(8)).max(12);
    Area::new(btn.right() - kw - px(6), btn.y + (btn.h - kh) / 2, kw, kh)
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
