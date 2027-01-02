//! Live selection overlay renderer (dimmed backdrop, pre-drag guides, quick mode chips,
//! dual-contrast selection/window-snap outlines, 11×11 grid lens, dynamic status pill).
use super::super::session::{Quick, Session};
use super::{
    BG, BTN, BTN_HOVER, CENTER, DOCK, DOCK_BORDER, INK, LEFT, MINT, MUTED, PAPER, Surface,
};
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
        let snap_info = self.hovered_snap();
        let snapped_window = snap_info.map(|(r, _)| r);
        let snapped_kind_label = snap_info.and_then(|(_, lbl)| lbl);
        let is_active_box = self.match_size || self.down.is_some();
        let region = if is_active_box {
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
                // Fast single-pass dim straight from captured pixels.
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

        let show_chips = self.shots.is_empty() && self.down.is_none() && !self.match_size;
        let chips_dock = show_chips.then(|| {
            let first = self.select_chips[0].0;
            let last = self.select_chips[3].0;
            let pad = px(5);
            Area::new(
                (first.x - pad).max(px(8)),
                first.y - pad,
                (last.right() - first.x + pad * 2).min(s.w - px(16)),
                first.h + pad * 2,
            )
        });

        let mon_note = if self.monitor_count > 1 {
            "  ·  M 모니터"
        } else {
            ""
        };
        let mut label = if let Some(banner) = &self.mcp_banner {
            banner.clone()
        } else if !self.hint.is_empty() {
            self.hint.clone()
        } else if self.shots.is_empty() {
            let snap_note = if self.snap_mode != ici::uia::SnapMode::Off
                || !self.windows.is_empty()
                || self.uia_snapshot.is_some()
            {
                match self.snap_mode {
                    ici::uia::SnapMode::Off => "  ·  W 스냅 끔",
                    ici::uia::SnapMode::Window => "  ·  W 창 스냅",
                    ici::uia::SnapMode::Element => "  ·  W 요소 스냅",
                }
            } else {
                ""
            };
            let same_note = if self.same_rect.is_some() {
                "  ·  G 같은 위치"
            } else {
                ""
            };
            format!(
                "L 확대  ·  C 색상{same_note}{snap_note}{mon_note}  ·  Enter 전체  ·  F1 안내  ·  Esc 취소"
            )
        } else if self.same_rect.is_some() {
            format!(
                "B 참고할 곳  ·  G 같은 위치  ·  Q 같은 크기{mon_note}  ·  L 확대  ·  Esc 돌아가기"
            )
        } else {
            format!("B 참고할 곳  ·  Q 같은 크기{mon_note}  ·  L 확대  ·  Esc 돌아가기")
        };

        let mut is_drag_badge = false;
        let mut panel = if let Some(rect) = region
            && let Some(r) = self.selection()
        {
            is_drag_badge = true;
            label = if self.match_size {
                format!("{} × {} px  ·  클릭 확정  ·  Q 해제", r.w, r.h)
            } else {
                format!(
                    "{} × {} px  ·  {}  ·  Space 이동",
                    r.w,
                    r.h,
                    self.quick.label()
                )
            };
            let measured = s.measure_line(&label, px(13), true) + px(28);
            let pw = measured.clamp(px(180), (s.w - px(24)).max(px(180)));
            let ph = px(34);
            let px_pos = if self.match_size {
                (rect.x + (rect.w - pw) / 2).clamp(px(12), (s.w - pw - px(12)).max(px(12)))
            } else {
                (rect.x).clamp(px(12), (s.w - pw - px(12)).max(px(12)))
            };
            let py_pos = if rect.y >= ph + px(14) {
                rect.y - ph - px(10)
            } else if rect.bottom() + ph + px(14) <= s.h {
                rect.bottom() + px(10)
            } else {
                (rect.y + px(10)).min(s.h - ph - px(10))
            };
            Area::new(px_pos, py_pos, pw, ph)
        } else {
            if let Some(win) = snapped_window {
                label = format!(
                    "창 클릭 선택  {} × {} px  ·  드래그 자유 선택  ·  W 스냅 끄기",
                    win.w, win.h
                );
            }
            let measured = s.measure_line(&label, px(13), true) + px(34);
            let pw = measured.clamp(px(240), (s.w - px(24)).max(px(240)));
            let ph = px(38);
            let top_y = if show_chips { px(64) } else { px(18) };
            let mut p = Area::new((s.w - pw) / 2, top_y, pw, ph);
            if p.contains(self.cursor)
                || chips_dock.is_some_and(|d| d.contains(self.cursor) && top_y < px(80))
            {
                p.y = s.h - ph - px(20);
            }
            p
        };

        let lens_box = if self.lens && self.view.contains(self.cursor) {
            let cell = px(10).max(3);
            let side = cell * 11;
            let gap = px(10);
            let width = side + gap * 2;
            let height = width + px(44);
            // 4-quadrant placement avoiding screen edges and status panel.
            let candidates = [
                (self.cursor.x + px(28), self.cursor.y - height / 2),
                (self.cursor.x - width - px(28), self.cursor.y - height / 2),
                (self.cursor.x + px(28), self.cursor.y + px(28)),
                (
                    self.cursor.x - width - px(28),
                    self.cursor.y - height - px(28),
                ),
            ];
            let mut chosen = Area::new(
                candidates[0].0.clamp(0, (s.w - width).max(0)),
                candidates[0].1.clamp(0, (s.h - height).max(0)),
                width,
                height,
            );
            for (cx, cy) in candidates {
                let b = Area::new(cx, cy, width, height);
                if b.x >= 0
                    && b.y >= 0
                    && b.right() <= s.w
                    && b.bottom() <= s.h
                    && b.clip(panel).is_none()
                    && chips_dock.is_none_or(|d| b.clip(d).is_none())
                {
                    chosen = b;
                    break;
                }
            }
            if panel.clip(chosen).is_some() {
                if chosen.x >= panel.w + gap {
                    panel.x = chosen.x - panel.w - gap;
                } else if chosen.right() + gap + panel.w <= s.w {
                    panel.x = chosen.right() + gap;
                } else if chosen.y >= panel.h + gap {
                    panel.y = chosen.y - panel.h - gap;
                } else {
                    panel.y = (chosen.bottom() + gap).min(s.h - panel.h);
                }
            }
            Some((chosen, cell, gap, side))
        } else {
            None
        };

        let sample_pt = lens_box.map(|_| self.view.map(self.cursor, img.w, img.h));
        let sample_rgb = sample_pt.and_then(|p| img.pixel(p));

        s.canvas(|c| {
            // Subtle full-screen alignment crosshair before drag begins.
            if !is_active_box && !self.show_help && self.view.contains(self.cursor) {
                let cx = self.cursor.x;
                let cy = self.cursor.y;
                c.fill_rect(Area::new(self.view.x, cy - 1, self.view.w, 3), 0x000000, 38);
                c.fill_rect(Area::new(cx - 1, self.view.y, 3, self.view.h), 0x000000, 38);
                c.fill_rect(Area::new(self.view.x, cy, self.view.w, 1), 0xffffff, 70);
                c.fill_rect(Area::new(cx, self.view.y, 1, self.view.h), 0xffffff, 70);
            }

            if let Some(rect) = region {
                let t = px(2).max(1);
                let outer = Area::new(rect.x - t, rect.y - t, rect.w + t * 2, rect.h + t * 2);
                if is_active_box {
                    c.stroke_dual_rect(outer, 3.0, t as f32, INK, MINT);
                    let dot_r = (px(3) as f32).max(2.5);
                    for (cx, cy) in [
                        (rect.x as f32, rect.y as f32),
                        (rect.right() as f32, rect.y as f32),
                        (rect.x as f32, rect.bottom() as f32),
                        (rect.right() as f32, rect.bottom() as f32),
                    ] {
                        c.fill_circle(cx, cy, dot_r + 1.2, INK, 230);
                        c.fill_circle(cx, cy, dot_r, MINT, 255);
                    }
                } else {
                    // Distinct window-snap highlight: subtle inner tint + dual outline, no corner dots.
                    c.fill_rect(rect, MINT, 18);
                    c.stroke_dual_rect(outer, 4.0, t as f32, INK, MINT);
                }
            }

            if let Some(dock) = chips_dock {
                let rad = px(12) as f32;
                c.soft_shadow(dock, rad, px(10).max(4), px(3), 120);
                c.fill_rounded_rect(dock, rad, DOCK, 245);
                c.stroke_rounded_rect(dock, rad, 1.0, DOCK_BORDER, 255);
                c.fill_rect(
                    Area::new(dock.x + px(10), dock.y + 1, (dock.w - px(20)).max(0), 1),
                    0xffffff,
                    18,
                );
                for (area, mode) in self.select_chips {
                    let active = self.quick == mode;
                    let hovered = !self.show_help && area.contains(self.cursor);
                    let bg = if active {
                        MINT
                    } else if hovered {
                        BTN_HOVER
                    } else {
                        BTN
                    };
                    c.fill_rounded_rect(area, px(8) as f32, bg, 255);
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
                        let color = img.pixel(sample).unwrap_or(if (row + col) % 2 == 0 {
                            0x232834
                        } else {
                            0x181c26
                        });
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
                if cell >= 8 {
                    for i in 1..11 {
                        c.fill_rect(
                            Area::new(box_r.x + gap + i * cell, box_r.y + gap, 1, side),
                            0x000000,
                            36,
                        );
                        c.fill_rect(
                            Area::new(box_r.x + gap, box_r.y + gap + i * cell, side, 1),
                            0x000000,
                            36,
                        );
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

            let rad = px(if is_drag_badge { 10 } else { 14 }) as f32;
            c.soft_shadow(panel, rad, px(10).max(4), px(3), 120);
            c.fill_rounded_rect(panel, rad, DOCK, 245);
            c.stroke_rounded_rect(panel, rad, 1.0, MINT, 185);
            c.fill_rect(
                Area::new(panel.x + px(10), panel.y + 1, (panel.w - px(20)).max(0), 1),
                0xffffff,
                18,
            );
        });

        if let Some(rect) = region
            && !is_active_box
            && let Some(kind_lbl) = snapped_kind_label
        {
            let bw = s.measure_line(kind_lbl, px(11), true) + px(14);
            let bh = px(20);
            let bx = rect.x.clamp(px(6), (s.w - bw - px(6)).max(px(6)));
            let by = if rect.y >= bh + px(8) {
                rect.y - bh - px(4)
            } else {
                (rect.y + px(4)).min(s.h - bh - px(4))
            };
            let badge = Area::new(bx, by, bw, bh);
            s.canvas(|c| {
                c.fill_rounded_rect(badge, px(5) as f32, DOCK, 240);
                c.stroke_rounded_rect(badge, px(5) as f32, 1.0, MINT, 220);
            });
            s.text(badge, kind_lbl, px(11), true, MINT, CENTER);
        }

        if show_chips {
            const LABELS: [(Quick, &str); 4] = [
                (Quick::Edit, "1 편집"),
                (Quick::Copy, "2 복사"),
                (Quick::Text, "3 글자"),
                (Quick::Pin, "4 고정"),
            ];
            for ((area, mode), (_, title)) in self.select_chips.into_iter().zip(LABELS) {
                let active = self.quick == mode;
                s.text(
                    area,
                    title,
                    px(13),
                    true,
                    if active { INK } else { PAPER },
                    CENTER,
                );
            }
        }

        if let Some((box_r, _, gap, side)) = lens_box
            && let Some(p) = sample_pt
        {
            if let Some(rgb) = sample_rgb {
                s.mono_text(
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
            s.mono_text(
                Area::new(
                    box_r.x + gap,
                    box_r.y + side + gap + px(24),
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
        if is_drag_badge {
            s.mono_text(panel, &label, px(13), true, PAPER, CENTER);
        } else {
            s.text(panel, &label, px(13), true, PAPER, CENTER);
        }
        if self.show_help {
            self.paint_help_card(s);
        }
    }
}
