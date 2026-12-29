//! Live selection overlay renderer (dimmed backdrop, window snap outline, 11×11 lens, status pill).
use super::super::session::Session;
use super::{BG, CENTER, DOCK, DOCK_BORDER, INK, LEFT, MINT, MUTED, PAPER, Surface};
use ici::image::{Area, Point};
use windows_sys::Win32::Graphics::Gdi::{
    BLENDFUNCTION, GdiAlphaBlend, IntersectClipRect, RestoreDC, SaveDC,
};

impl Session {
    pub(super) fn paint_select(&self, s: &Surface) {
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
            if self.view == Area::new(0, 0, s.w, s.h) && img.w == s.w && img.h == s.h {
                // Fast single-pass dim straight from captured pixels (skips BG fill + SetDIBits + GdiAlphaBlend).
                base.edit_pixels(|dst, _, _| {
                    const A: u32 = 105;
                    const INV: u32 = 255 - A;
                    const SR: u32 = 0x0b * A + 128;
                    const SG: u32 = 0x0e * A + 128;
                    const SB: u32 = 0x18 * A + 128;
                    for (d, &src) in dst.iter_mut().zip(&img.pixels) {
                        let tr = SR + ((src >> 16) & 0xff) * INV;
                        let tg = SG + ((src >> 8) & 0xff) * INV;
                        let tb = SB + (src & 0xff) * INV;
                        let r = (tr + (tr >> 8)) >> 8;
                        let g = (tg + (tg >> 8)) >> 8;
                        let b = (tb + (tb >> 8)) >> 8;
                        *d = 0xff000000 | (r << 16) | (g << 8) | b;
                    }
                });
            } else {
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
