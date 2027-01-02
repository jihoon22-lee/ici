//! Live overlay renderer for Edit, Pair, Inspect, OCR, Note, Callout, and contextual F1 help.
use super::super::session::{Action, Page, Session};
use super::{
    ACCENT_A, ACCENT_B, BG, BORDER_STRONG, BTN, BTN_ACTIVE, BTN_ACTIVE_BORDER, BTN_DISABLED,
    BTN_HOVER, CENTER, DANGER, DANGER_TEXT, DISABLED_FG, DOCK, DOCK_BORDER, ENTRY_BG, INK,
    KEYCAP_ACTIVE_BG, KEYCAP_ACTIVE_FG, KEYCAP_BG, KEYCAP_FG, KEYCAP_PRIMARY_BG, LEFT, MINT,
    MINT_DARK, MINT_HOVER, MUTED, PAPER, RIGHT, Surface,
};
use ici::{
    image::{Area, Image, Point},
    inspect::InspectMode,
    keymap::{self, PageKind},
};
use windows_sys::Win32::Graphics::Gdi::{IntersectClipRect, RestoreDC, SaveDC};

/// Resample `src_rect` into a reusable `Option<Image>` slot with zero heap
/// allocations when viewport dimensions are unchanged.
fn ensure_resampled(
    slot: &std::cell::RefCell<Option<Image>>,
    src: &Image,
    src_rect: Area,
    w: i32,
    h: i32,
    dirty: bool,
) -> bool {
    let mut guard = slot.borrow_mut();
    let need_alloc = guard.as_ref().is_none_or(|b| b.w != w || b.h != h);
    if !dirty && !need_alloc {
        return true;
    }
    if need_alloc {
        let Ok(buf) = Image::new(w, h, 0) else {
            return false;
        };
        *guard = Some(buf);
    }
    if let Some(dst) = guard.as_mut() {
        src.resample_into(src_rect, dst);
        true
    } else {
        false
    }
}

fn page_kind_for(page: Page) -> PageKind {
    match page {
        Page::Select => PageKind::Select,
        Page::Edit => PageKind::Edit,
        Page::Pair => PageKind::Pair,
        Page::Inspect => PageKind::Inspect,
        Page::Ocr => PageKind::Ocr,
        Page::Note => PageKind::Note,
        Page::Callout => PageKind::Callout,
        Page::Hidden => PageKind::Select,
    }
}

impl Session {
    pub fn paint(&self, s: &Surface) {
        let px = |i| self.px(i);
        if self.page == Page::Select {
            self.paint_select(s);
            return;
        }
        s.rect(Area::new(0, 0, s.w, s.h), BG, 0);
        let Some(img) = &self.preview else { return };
        // Subtle elevation shadow under the working canvas before blitting.
        s.canvas(|c| {
            c.soft_shadow(self.view, px(4) as f32, px(16).max(6), px(5), 95);
        });
        // Never allocate a full source-sized copy while zooming, panning, or dragging.
        let source = self.zoom.source(img.bounds());
        let vw = self.view.w;
        let vh = self.view.h;
        let scaled_ok = if let Some(state) = &self.inspect {
            let slot = match state.mode {
                InspectMode::Diff => &state.diff_preview,
                InspectMode::Flicker if state.flicker_b => &state.right_preview,
                _ => &state.left_preview,
            };
            let need = slot
                .borrow()
                .as_ref()
                .is_none_or(|b| b.w != vw || b.h != vh);
            let ok = ensure_resampled(slot, img, source, vw, vh, need);
            if matches!(state.mode, InspectMode::Split | InspectMode::Onion) {
                let need_r = state
                    .right_preview
                    .borrow()
                    .as_ref()
                    .is_none_or(|b| b.w != vw || b.h != vh);
                let _ = ensure_resampled(
                    &state.right_preview,
                    &state.right_aligned,
                    source,
                    vw,
                    vh,
                    need_r,
                );
            }
            ok
        } else {
            let dirty = self.scaled_dirty.replace(false);
            ensure_resampled(&self.scaled, img, source, vw, vh, dirty)
        };
        let mut blitted = false;
        let mut trim_preview: Option<(Area, i32, i32)> = None;
        if scaled_ok {
            if let Some(state) = &self.inspect {
                let slot = match state.mode {
                    InspectMode::Diff => &state.diff_preview,
                    InspectMode::Flicker if state.flicker_b => &state.right_preview,
                    _ => &state.left_preview,
                };
                if let Some(display) = slot.borrow().as_ref() {
                    if state.mode == InspectMode::Onion {
                        if let Some(rhs) = state.right_preview.borrow().as_ref()
                            && rhs.w == display.w
                            && rhs.h == display.h
                        {
                            let mut dslot = self.drag_buf.borrow_mut();
                            let scratch = match dslot.as_mut() {
                                Some(buf) if buf.w == display.w && buf.h == display.h => buf,
                                _ => dslot.insert(display.clone()),
                            };
                            ici::compare::blend_into(display, rhs, state.onion_alpha, scratch);
                            s.blit(scratch, self.view);
                        } else {
                            s.blit(display, self.view);
                        }
                    } else {
                        s.blit(display, self.view);
                    }
                    blitted = true;
                }
            } else if let Some(display) = self.scaled.borrow().as_ref() {
                if self.page == Page::Edit
                    && let Some(mut mark) = self.drag_mark()
                {
                    if mark.tool == ici::edit::Tool::Trim {
                        // Trim uses a 4-band dark dim crop overlay instead of opaque ink box.
                        let src_crop = Area::span(mark.a, mark.b);
                        let p0 = source.map(mark.a, self.view.w, self.view.h);
                        let p1 = source.map(mark.b, self.view.w, self.view.h);
                        let vr = Area::span(
                            Point::new(self.view.x + p0.x, self.view.y + p0.y),
                            Point::new(self.view.x + p1.x, self.view.y + p1.y),
                        );
                        if let Some(clipped) = vr.clip(self.view) {
                            trim_preview = Some((clipped, src_crop.w, src_crop.h));
                        }
                        s.blit(display, self.view);
                    } else {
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
                            self.active_shot().map_or(1, ici::edit::Shot::next_number),
                            img.w.max(img.h),
                            self.view.w.max(self.view.h) as f64 / source.w.max(source.h) as f64,
                        );
                        s.blit(scratch, self.view);
                    }
                } else {
                    s.blit(display, self.view);
                }
                blitted = true;
            }
        }
        if !blitted {
            if self.zoom.level == 0 {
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
                        let rhs_guard = state.right_preview.borrow();
                        s.blit(rhs_guard.as_ref().unwrap_or(&state.right_aligned), v);
                        RestoreDC(s.dc, saved);
                    }
                }
                let kw = px(44);
                let kh = px(30);
                let knob = if state.horizontal {
                    let ky = (pos - kh / 2).clamp(v.y, (v.bottom() - kh).max(v.y));
                    Area::new(v.x + (v.w - kw) / 2, ky, kw, kh)
                } else {
                    let kx = (pos - kw / 2).clamp(v.x, (v.right() - kw).max(v.x));
                    Area::new(kx, v.y + (v.h - kh) / 2, kw, kh)
                };
                Some((pos, state.horizontal, knob))
            } else {
                let on_b_side = if state.horizontal {
                    source.y >= state.split
                } else {
                    source.x >= state.split
                };
                if on_b_side {
                    let rhs_guard = state.right_preview.borrow();
                    s.blit(rhs_guard.as_ref().unwrap_or(&state.right_aligned), v);
                }
                None
            }
        } else {
            None
        };

        // Toast floats cleanly above the bottom dock so it never covers the top of screenshots.
        let top_dock_y = self.docks.iter().map(|d| d.y).min().unwrap_or(s.h - px(96));
        let toast_box = self.toast.as_ref().map(|(msg, _)| {
            let max_w = (s.w - px(48)).max(px(160)).min(px(620));
            let measured = s.measure_line(msg, px(13), true) + px(54);
            let tw = measured.clamp(px(180).min(max_w), max_w);
            let th = px(36);
            let ty = (top_dock_y - th - px(12)).max(px(66));
            Area::new((s.w - tw) / 2, ty, tw, th)
        });

        // Precompute inspect live canvas HUD pills (never included in exported output).
        let inspect_offset_pill = self.inspect.as_ref().and_then(|st| {
            (st.offset != (0, 0)).then(|| {
                let label = format!("정렬 {:+}, {:+} px", st.offset.0, st.offset.1);
                let pw = s.measure_line(&label, px(12), true) + px(20);
                let ph = px(24);
                let r = Area::new(
                    self.view.x + (self.view.w - pw) / 2,
                    self.view.y + px(10),
                    pw,
                    ph,
                );
                (r, label)
            })
        });
        let inspect_diff_legend = self.inspect.as_ref().and_then(|st| {
            st.is_diff().then(|| {
                let pw = px(152);
                let ph = px(24);
                Area::new(
                    (self.view.right() - pw - px(10)).max(self.view.x + px(6)),
                    self.view.y + px(10),
                    pw,
                    ph,
                )
            })
        });
        let inspect_onion_bar = self.inspect.as_ref().and_then(|st| {
            (st.mode == InspectMode::Onion && self.view.w >= px(240)).then(|| {
                let bw = px(220).min(self.view.w - px(24));
                let bh = px(28);
                let r = Area::new(
                    self.view.x + (self.view.w - bw) / 2,
                    (self.view.bottom() - bh - px(10)).max(self.view.y + px(6)),
                    bw,
                    bh,
                );
                (r, st.onion_alpha)
            })
        });

        // Batched single-flush anti-aliased UI chrome pass.
        s.canvas(|c| {
            let frame = Area::new(
                self.view.x - 1,
                self.view.y - 1,
                self.view.w + 2,
                self.view.h + 2,
            );
            c.stroke_rounded_rect(frame, 2.0, 1.0, DOCK_BORDER, 220);

            // 4-band dark dim crop overlay with corner L-brackets for Tool::Trim.
            if let Some((crop, _, _)) = trim_preview {
                let v = self.view;
                if crop.y > v.y {
                    c.fill_rect(Area::new(v.x, v.y, v.w, crop.y - v.y), 0x080a0f, 155);
                }
                if crop.bottom() < v.bottom() {
                    c.fill_rect(
                        Area::new(v.x, crop.bottom(), v.w, v.bottom() - crop.bottom()),
                        0x080a0f,
                        155,
                    );
                }
                if crop.x > v.x {
                    c.fill_rect(Area::new(v.x, crop.y, crop.x - v.x, crop.h), 0x080a0f, 155);
                }
                if crop.right() < v.right() {
                    c.fill_rect(
                        Area::new(crop.right(), crop.y, v.right() - crop.right(), crop.h),
                        0x080a0f,
                        155,
                    );
                }
                c.stroke_dual_rect(crop, 2.0, 1.5, INK, MINT);
                let arm = px(12).min(crop.w / 2).min(crop.h / 2).max(4);
                let thick = px(3).max(2);
                // 4 corner L-brackets
                c.fill_rect(Area::new(crop.x, crop.y, arm, thick), 0xffffff, 245);
                c.fill_rect(Area::new(crop.x, crop.y, thick, arm), 0xffffff, 245);
                c.fill_rect(
                    Area::new(crop.right() - arm, crop.y, arm, thick),
                    0xffffff,
                    245,
                );
                c.fill_rect(
                    Area::new(crop.right() - thick, crop.y, thick, arm),
                    0xffffff,
                    245,
                );
                c.fill_rect(
                    Area::new(crop.x, crop.bottom() - thick, arm, thick),
                    0xffffff,
                    245,
                );
                c.fill_rect(
                    Area::new(crop.x, crop.bottom() - arm, thick, arm),
                    0xffffff,
                    245,
                );
                c.fill_rect(
                    Area::new(crop.right() - arm, crop.bottom() - thick, arm, thick),
                    0xffffff,
                    245,
                );
                c.fill_rect(
                    Area::new(crop.right() - thick, crop.bottom() - arm, thick, arm),
                    0xffffff,
                    245,
                );
            }

            // Dual-contrast highlight, resize handles, and Decision #4 Mask badge in E mode.
            if self.page == Page::Edit
                && let Some((sel_mark, _)) =
                    self.active_shot().and_then(ici::edit::Shot::selected_mark)
            {
                let mut preview_mark = sel_mark.clone();
                if self.tool == ici::edit::Tool::Move {
                    if let Some(handle) = self.active_handle {
                        let cur = self.zoom.map(self.view, img.bounds(), self.cursor);
                        preview_mark.apply_handle(handle, cur, self.shift_held);
                    } else if let Some(origin) = self.move_origin {
                        let cur = self.zoom.map(self.view, img.bounds(), self.cursor);
                        preview_mark.translate(cur.x - origin.x, cur.y - origin.y);
                    }
                }
                let map_pt = |pt: Point| {
                    let p = source.map(pt, self.view.w, self.view.h);
                    Point::new(self.view.x + p.x, self.view.y + p.y)
                };
                let bounds = preview_mark.bounds(img.w.max(img.h));
                if let Some(vis) = bounds.clip(source) {
                    let a = map_pt(Point::new(vis.x, vis.y));
                    let b = map_pt(Point::new(vis.right(), vis.bottom()));
                    let sel = Area::new(
                        a.x - 4,
                        a.y - 4,
                        (b.x - a.x).max(8) + 8,
                        (b.y - a.y).max(8) + 8,
                    );
                    let border_col = if preview_mark.tool == ici::edit::Tool::Mask {
                        super::CLICK_THROUGH_ACCENT
                    } else {
                        MINT
                    };
                    c.stroke_dual_rect(sel, 5.0, 2.0, INK, border_col);
                }
                // Endpoint / corner / tail resize handles in E mode.
                if self.tool == ici::edit::Tool::Move {
                    let hr = (px(5) as f32).max(4.5);
                    for (_, hpt) in preview_mark.handles(img.w.max(img.h)) {
                        if source.contains(hpt)
                            || (hpt.x >= source.x
                                && hpt.x <= source.right()
                                && hpt.y >= source.y
                                && hpt.y <= source.bottom())
                        {
                            let vp = map_pt(hpt);
                            c.fill_circle(vp.x as f32, vp.y as f32, hr + 1.5, INK, 240);
                            c.fill_circle(vp.x as f32, vp.y as f32, hr, 0xffffff, 255);
                            c.fill_circle(vp.x as f32, vp.y as f32, hr - 2.0, MINT, 255);
                        }
                    }
                }
            }

            // Target pin + leader preview for Callout drag (K) and typing (Page::Callout).
            if self.page == Page::Edit
                && self.tool == ici::edit::Tool::Callout
                && let Some(down_pt) = self.down
            {
                let dx = (self.cursor.x - down_pt.x) as f32;
                let dy = (self.cursor.y - down_pt.y) as f32;
                let outline = ici::marks::outline_for(self.ink.color);
                if dx.hypot(dy) >= 10.0 {
                    c.stroke_capsule(
                        (down_pt.x as f32, down_pt.y as f32),
                        (self.cursor.x as f32, self.cursor.y as f32),
                        3.0,
                        outline,
                        220,
                    );
                    c.stroke_capsule(
                        (down_pt.x as f32, down_pt.y as f32),
                        (self.cursor.x as f32, self.cursor.y as f32),
                        1.8,
                        self.ink.color,
                        255,
                    );
                }
                c.fill_circle(down_pt.x as f32, down_pt.y as f32, 6.5, outline, 240);
                c.fill_circle(down_pt.x as f32, down_pt.y as f32, 4.8, self.ink.color, 255);
            } else if self.page == Page::Callout
                && let Some(at) = self.callout_at
            {
                let map_pt = |pt: Point| {
                    let p = source.map(pt, self.view.w, self.view.h);
                    Point::new(self.view.x + p.x, self.view.y + p.y)
                };
                let vp = map_pt(at);
                let outline = ici::marks::outline_for(self.ink.color);
                if let Some(tail) = self.callout_tail {
                    let vt = map_pt(tail);
                    c.stroke_capsule(
                        (vt.x as f32, vt.y as f32),
                        (vp.x as f32, vp.y as f32),
                        3.0,
                        outline,
                        220,
                    );
                    c.stroke_capsule(
                        (vt.x as f32, vt.y as f32),
                        (vp.x as f32, vp.y as f32),
                        1.8,
                        self.ink.color,
                        255,
                    );
                    c.fill_circle(vt.x as f32, vt.y as f32, 6.5, outline, 240);
                    c.fill_circle(vt.x as f32, vt.y as f32, 4.8, self.ink.color, 255);
                }
                c.stroke_circle(vp.x as f32, vp.y as f32, 9.0, 2.0, MINT, 240);
                c.fill_circle(vp.x as f32, vp.y as f32, 4.5, self.ink.color, 255);
            }

            // Adaptive-luminance zoom-aware OCR word underlines + selected word / drag box.
            if self.page == Page::Ocr && !self.ocr_words.is_empty() {
                for (w_idx, word) in self.ocr_words.iter().enumerate() {
                    if let Some(vis) = word.bounds.clip(source) {
                        let sample_pt = Point::new(
                            (vis.x + vis.w / 2).clamp(0, img.w - 1),
                            (vis.bottom() - 1).clamp(0, img.h - 1),
                        );
                        let lum = img.pixel(sample_pt).map_or(128, ici::image::luma);
                        let selected = self.ocr_selected_word == Some(w_idx);
                        let (line_col, tint_alpha) = if selected {
                            (super::ACCENT_A, 64)
                        } else if lum >= 145 {
                            (MINT_DARK, 28)
                        } else {
                            (MINT, 24)
                        };
                        let a = source.map(Point::new(vis.x, vis.y), self.view.w, self.view.h);
                        let b = source.map(
                            Point::new(vis.right(), vis.bottom()),
                            self.view.w,
                            self.view.h,
                        );
                        let w_px = (b.x - a.x).max(2);
                        let h_px = (b.y - a.y).max(2);
                        let word_r = Area::new(self.view.x + a.x, self.view.y + a.y, w_px, h_px);
                        c.fill_rect(word_r, line_col, tint_alpha);
                        if selected {
                            c.stroke_rounded_rect(word_r, 3.0, 1.5, MINT, 245);
                        } else {
                            c.fill_rect(
                                Area::new(
                                    self.view.x + a.x,
                                    (self.view.y + b.y).min(self.view.bottom() - 2),
                                    w_px,
                                    2,
                                ),
                                line_col,
                                200,
                            );
                        }
                    }
                }
            }
            if self.page == Page::Ocr
                && let Some(drag) = self.ocr_drag_rect
                && let Some(vis) = drag.clip(source)
            {
                let a = source.map(Point::new(vis.x, vis.y), self.view.w, self.view.h);
                let b = source.map(
                    Point::new(vis.right(), vis.bottom()),
                    self.view.w,
                    self.view.h,
                );
                let r = Area::new(
                    self.view.x + a.x,
                    self.view.y + a.y,
                    (b.x - a.x).max(2),
                    (b.y - a.y).max(2),
                );
                c.fill_rect(r, MINT, 28);
                c.stroke_dual_rect(r, 3.0, 1.5, INK, MINT);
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
                c.stroke_rounded_rect(knob, px(15) as f32, 1.0, 0xffffff, 120);
            }

            // Inspect live A/B corner badges, Onion opacity track, Diff legend & alignment chip.
            if let Some(state) = &self.inspect {
                let v = self.view;
                let badge_w = px(28);
                let badge_h = px(24);
                let inset = px(10);
                match state.mode {
                    InspectMode::Split => {
                        let a_r = Area::new(v.x + inset, v.y + inset, badge_w, badge_h);
                        let b_r = if state.horizontal {
                            Area::new(
                                v.x + inset,
                                (v.bottom() - badge_h - inset).max(v.y + inset),
                                badge_w,
                                badge_h,
                            )
                        } else {
                            Area::new(
                                (v.right() - badge_w - inset).max(v.x + inset),
                                v.y + inset,
                                badge_w,
                                badge_h,
                            )
                        };
                        c.fill_rounded_rect(a_r, px(6) as f32, ACCENT_A, 235);
                        c.stroke_rounded_rect(a_r, px(6) as f32, 1.0, 0xffffff, 120);
                        c.fill_rounded_rect(b_r, px(6) as f32, ACCENT_B, 235);
                        c.stroke_rounded_rect(b_r, px(6) as f32, 1.0, 0xffffff, 120);
                    }
                    InspectMode::Flicker => {
                        let badge = Area::new(v.x + inset, v.y + inset, px(54), badge_h);
                        let accent = if state.flicker_b { ACCENT_B } else { ACCENT_A };
                        c.fill_rounded_rect(badge, px(6) as f32, accent, 240);
                        c.stroke_rounded_rect(badge, px(6) as f32, 1.0, 0xffffff, 140);
                    }
                    InspectMode::Diff => {
                        let regions = state.diff_regions();
                        if regions.len() > 1 {
                            for (r_idx, reg) in regions.iter().enumerate() {
                                if let Some(vis) = reg.clip(source) {
                                    let a = source.map(Point::new(vis.x, vis.y), v.w, v.h);
                                    let b =
                                        source.map(Point::new(vis.right(), vis.bottom()), v.w, v.h);
                                    let box_r = Area::new(
                                        v.x + a.x - 2,
                                        v.y + a.y - 2,
                                        (b.x - a.x).max(4) + 4,
                                        (b.y - a.y).max(4) + 4,
                                    );
                                    let active = state.active_region == Some(r_idx);
                                    let col = if active {
                                        MINT
                                    } else {
                                        super::CLICK_THROUGH_ACCENT
                                    };
                                    c.stroke_dual_rect(
                                        box_r,
                                        4.0,
                                        if active { 2.2 } else { 1.3 },
                                        INK,
                                        col,
                                    );
                                    let tag = Area::new(
                                        box_r.x.max(v.x + 2),
                                        (box_r.y - px(18)).max(v.y + 2),
                                        px(20),
                                        px(16),
                                    );
                                    c.fill_rounded_rect(tag, px(4) as f32, col, 240);
                                }
                            }
                        } else if let Some(bounds) = state.diff_bounds()
                            && let Some(vis) = bounds.clip(source)
                        {
                            let a = source.map(Point::new(vis.x, vis.y), v.w, v.h);
                            let b = source.map(Point::new(vis.right(), vis.bottom()), v.w, v.h);
                            let box_r = Area::new(
                                v.x + a.x - 2,
                                v.y + a.y - 2,
                                (b.x - a.x).max(4) + 4,
                                (b.y - a.y).max(4) + 4,
                            );
                            c.stroke_dual_rect(box_r, 4.0, 1.8, INK, MINT);
                        }
                        if let Some(leg) = inspect_diff_legend {
                            c.fill_rounded_rect(leg, px(8) as f32, DOCK, 235);
                            c.stroke_rounded_rect(leg, px(8) as f32, 1.0, DOCK_BORDER, 220);
                            let cy = leg.y as f32 + leg.h as f32 * 0.5;
                            let r = (px(4) as f32).max(3.0);
                            c.fill_circle(leg.x as f32 + px(14) as f32, cy, r, 0xf2c94c, 255);
                            c.fill_circle(leg.x as f32 + px(74) as f32, cy, r, 0xf21c86, 255);
                        }
                    }
                    InspectMode::Onion => {
                        if let Some((bar, alpha)) = inspect_onion_bar {
                            c.fill_rounded_rect(bar, px(10) as f32, DOCK, 235);
                            c.stroke_rounded_rect(bar, px(10) as f32, 1.0, DOCK_BORDER, 220);
                            let track_x = bar.x + px(30);
                            let track_w = (bar.w - px(92)).max(px(40));
                            let track_y = bar.y + bar.h / 2 - px(2);
                            let track_h = px(4).max(3);
                            c.fill_rounded_rect(
                                Area::new(track_x, track_y, track_w, track_h),
                                2.0,
                                BTN,
                                255,
                            );
                            let fill_w = (track_w * i32::from(alpha)) / 255;
                            if fill_w > 0 {
                                c.fill_rounded_rect(
                                    Area::new(track_x, track_y, fill_w, track_h),
                                    2.0,
                                    MINT,
                                    255,
                                );
                            }
                            let thumb_x = (track_x + fill_w) as f32;
                            c.fill_circle(
                                thumb_x,
                                (bar.y + bar.h / 2) as f32,
                                (px(5) as f32).max(4.0),
                                0xffffff,
                                255,
                            );
                        }
                    }
                }
                if let Some((pill, _)) = &inspect_offset_pill {
                    c.fill_rounded_rect(*pill, px(8) as f32, DOCK, 235);
                    c.stroke_rounded_rect(*pill, px(8) as f32, 1.0, MINT, 180);
                }
            }

            if self.is_input() && self.entry_frame.w > 0 {
                let rad = px(12) as f32;
                c.soft_shadow(self.entry_frame, rad, px(12).max(4), px(3), 85);
                c.fill_rounded_rect(self.entry_frame, rad, ENTRY_BG, 255);
                c.stroke_rounded_rect(self.entry_frame, rad, 1.5, MINT, 180);
                c.fill_rect(
                    Area::new(
                        self.entry_frame.x + px(12),
                        self.entry_frame.y + 1,
                        (self.entry_frame.w - px(24)).max(0),
                        1,
                    ),
                    0xffffff,
                    18,
                );
            }

            // Floating docks with subtle 1px top specular highlight.
            for &dock in &self.docks {
                let rad = px(14) as f32;
                c.soft_shadow(dock, rad, px(12).max(5), px(4), 100);
                c.fill_rounded_rect(dock, rad, DOCK, 255);
                c.stroke_rounded_rect(dock, rad, 1.0, DOCK_BORDER, 255);
                c.fill_rect(
                    Area::new(dock.x + px(12), dock.y + 1, (dock.w - px(24)).max(0), 1),
                    0xffffff,
                    18,
                );
            }

            // Vertical dock dividers for Edit tool/style and action/history groups.
            if self.page == Page::Edit {
                for b in &self.buttons {
                    if matches!(b.action, Action::InkColor | Action::Undo) && b.area.y >= px(60) {
                        let sep_x = b.area.x - px(7);
                        c.fill_rect(
                            Area::new(sep_x, b.area.y + px(6), 1, (b.area.h - px(12)).max(6)),
                            BORDER_STRONG,
                            180,
                        );
                    }
                }
            }

            // Buttons with icons, swatches, weight preview, keycaps, active indicator & Tab focus ring.
            for (btn_idx, b) in self.buttons.iter().enumerate() {
                let enabled = self.is_enabled(b.action);
                let on = self.is_active(b.action);
                let primary = matches!(b.action, Action::Copy | Action::Accept);
                let hovered = enabled && !self.show_help && b.area.contains(self.cursor);
                let focused = enabled && !self.show_help && self.focused_btn == Some(btn_idx);
                let (bg, border, fg) = if !enabled {
                    (BTN_DISABLED, DOCK_BORDER, DISABLED_FG)
                } else if primary {
                    (if hovered { MINT_HOVER } else { MINT }, MINT, INK)
                } else if on {
                    (BTN_ACTIVE, BTN_ACTIVE_BORDER, 0xffffff)
                } else if hovered {
                    (BTN_HOVER, BORDER_STRONG, 0xffffff)
                } else {
                    (BTN, DOCK_BORDER, PAPER)
                };
                let rad = px(9) as f32;
                c.fill_rounded_rect(b.area, rad, bg, 255);
                c.stroke_rounded_rect(b.area, rad, 1.0, border, if enabled { 220 } else { 110 });
                if on && !primary {
                    let bar_w = (b.area.w / 2).clamp(px(14), px(28));
                    c.fill_rounded_rect(
                        Area::new(
                            b.area.x + (b.area.w - bar_w) / 2,
                            b.area.bottom() - px(3).max(2),
                            bar_w,
                            px(2).max(2),
                        ),
                        1.0,
                        MINT,
                        235,
                    );
                }
                if focused {
                    c.stroke_rounded_rect(
                        Area::new(b.area.x - 1, b.area.y - 1, b.area.w + 2, b.area.h + 2),
                        rad + 1.0,
                        2.0,
                        MINT,
                        255,
                    );
                }

                match b.action {
                    Action::InkColor => {
                        let r = (px(6) as f32).max(4.0);
                        let cx = b.area.x as f32 + px(15) as f32;
                        let cy = b.area.y as f32 + b.area.h as f32 * 0.5;
                        c.fill_circle(
                            cx,
                            cy,
                            r + 1.5,
                            ici::marks::outline_for(self.ink.color),
                            235,
                        );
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

                let show_keycap = show_button_keycap(b.area, b.shortcut, self.scale);
                if show_keycap {
                    let cap = keycap_rect(b.area, b.shortcut, self.scale);
                    let cap_bg = if primary {
                        KEYCAP_PRIMARY_BG
                    } else if on {
                        KEYCAP_ACTIVE_BG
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
                let cx = tb.x as f32 + px(18) as f32;
                let cy = tb.y as f32 + tb.h as f32 * 0.5;
                let r = (px(8) as f32).max(6.0);
                c.fill_circle(cx, cy, r, accent, 42);
                if *is_err {
                    // Exclamation mark (!)
                    c.stroke_capsule((cx, cy - r * 0.52), (cx, cy + r * 0.12), 1.3, accent, 255);
                    c.fill_circle(cx, cy + r * 0.48, 1.4, accent, 255);
                } else {
                    // Crisp check mark (✓)
                    c.stroke_capsule(
                        (cx - r * 0.48, cy + r * 0.02),
                        (cx - r * 0.1, cy + r * 0.42),
                        1.4,
                        accent,
                        255,
                    );
                    c.stroke_capsule(
                        (cx - r * 0.1, cy + r * 0.42),
                        (cx + r * 0.52, cy - r * 0.36),
                        1.4,
                        accent,
                        255,
                    );
                }
            }
        });

        // Decision #4: Display a clear redaction badge whenever a Mask is selected in E mode.
        if self.page == Page::Edit
            && self
                .active_shot()
                .is_some_and(ici::edit::Shot::selected_is_mask)
        {
            let badge_txt = "가림 영역 선택됨 · 모서리 크기 조절 · Del 삭제";
            let bw =
                (s.measure_line(badge_txt, px(12), true) + px(28)).min(self.view.w.max(px(180)));
            let bh = px(26);
            let badge = Area::new(
                self.view.x + (self.view.w - bw) / 2,
                self.view.y + px(10),
                bw,
                bh,
            );
            s.canvas(|c| {
                c.fill_rounded_rect(badge, px(8) as f32, DOCK, 240);
                c.stroke_rounded_rect(badge, px(8) as f32, 1.5, super::CLICK_THROUGH_ACCENT, 245);
                c.fill_circle(
                    badge.x as f32 + px(12) as f32,
                    badge.y as f32 + badge.h as f32 * 0.5,
                    (px(4) as f32).max(3.0),
                    super::CLICK_THROUGH_ACCENT,
                    255,
                );
            });
            s.text(
                Area::new(
                    badge.x + px(20),
                    badge.y,
                    (badge.w - px(26)).max(1),
                    badge.h,
                ),
                badge_txt,
                px(12),
                true,
                PAPER,
                LEFT,
            );
        }

        // Crisp ClearType + monospaced text pass.
        if let Some((crop, cw, ch)) = trim_preview {
            let dim = format!("{cw} × {ch} px");
            let pw = s.measure_line(&dim, px(12), true) + px(18);
            let ph = px(24);
            let px_x = (crop.x + (crop.w - pw) / 2).clamp(
                self.view.x + 4,
                (self.view.right() - pw - 4).max(self.view.x + 4),
            );
            let px_y = if crop.y >= self.view.y + ph + 8 {
                crop.y - ph - 6
            } else {
                (crop.y + 8).min(self.view.bottom() - ph - 4)
            };
            let pill = Area::new(px_x, px_y, pw, ph);
            s.canvas(|c| {
                c.fill_rounded_rect(pill, px(7) as f32, DOCK, 235);
                c.stroke_rounded_rect(pill, px(7) as f32, 1.0, MINT, 210);
            });
            s.mono_text(pill, &dim, px(12), true, PAPER, CENTER);
        }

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
        if let Some(state) = &self.inspect {
            let v = self.view;
            let badge_w = px(28);
            let badge_h = px(24);
            let inset = px(10);
            match state.mode {
                InspectMode::Split => {
                    let a_r = Area::new(v.x + inset, v.y + inset, badge_w, badge_h);
                    let b_r = if state.horizontal {
                        Area::new(
                            v.x + inset,
                            (v.bottom() - badge_h - inset).max(v.y + inset),
                            badge_w,
                            badge_h,
                        )
                    } else {
                        Area::new(
                            (v.right() - badge_w - inset).max(v.x + inset),
                            v.y + inset,
                            badge_w,
                            badge_h,
                        )
                    };
                    s.text(a_r, "A", px(13), true, 0xffffff, CENTER);
                    s.text(b_r, "B", px(13), true, 0xffffff, CENTER);
                }
                InspectMode::Flicker => {
                    let badge = Area::new(v.x + inset, v.y + inset, px(54), badge_h);
                    s.text(
                        badge,
                        if state.flicker_b {
                            "B 참고"
                        } else {
                            "A 대상"
                        },
                        px(12),
                        true,
                        0xffffff,
                        CENTER,
                    );
                }
                InspectMode::Diff => {
                    let regions = state.diff_regions();
                    if regions.len() > 1 {
                        for (r_idx, reg) in regions.iter().enumerate() {
                            if let Some(vis) = reg.clip(source) {
                                let a = source.map(Point::new(vis.x, vis.y), v.w, v.h);
                                let tag = Area::new(
                                    (v.x + a.x - 2).max(v.x + 2),
                                    (v.y + a.y - 2 - px(18)).max(v.y + 2),
                                    px(20),
                                    px(16),
                                );
                                s.mono_text(
                                    tag,
                                    &format!("{}", r_idx + 1),
                                    px(10),
                                    true,
                                    INK,
                                    CENTER,
                                );
                            }
                        }
                    }
                    if let Some(leg) = inspect_diff_legend {
                        s.text(
                            Area::new(leg.x + px(22), leg.y, px(44), leg.h),
                            "미세",
                            px(11),
                            true,
                            PAPER,
                            LEFT,
                        );
                        s.text(
                            Area::new(leg.x + px(82), leg.y, px(66), leg.h),
                            "큰 변화",
                            px(11),
                            true,
                            PAPER,
                            LEFT,
                        );
                    }
                }
                InspectMode::Onion => {
                    if let Some((bar, alpha)) = inspect_onion_bar {
                        let pct = ((u32::from(alpha) * 100) + 127) / 255;
                        s.text(
                            Area::new(bar.x + px(8), bar.y, px(18), bar.h),
                            "A",
                            px(12),
                            true,
                            PAPER,
                            CENTER,
                        );
                        s.mono_text(
                            Area::new(bar.right() - px(58), bar.y, px(50), bar.h),
                            &format!("B {pct}%"),
                            px(11),
                            true,
                            MINT,
                            RIGHT,
                        );
                    }
                }
            }
            if let Some((pill, label)) = &inspect_offset_pill {
                s.mono_text(*pill, label, px(12), true, MINT, CENTER);
            }
        }

        self.redact_chips.set(None);
        if self.page == Page::Edit
            && let Some(shot) = self.active_shot()
            && !shot.redact_dismissed
            && !shot.redact_hints.is_empty()
            && !self.show_help
        {
            let masks: Vec<Area> = shot
                .editable_marks()
                .filter(|(m, _)| m.tool == ici::edit::Tool::Mask)
                .map(|(m, _)| Area::span(m.a, m.b))
                .collect();
            let pending: Vec<&ici::uia::RedactSuggestion> = shot
                .redact_hints
                .iter()
                .filter(|h| masks.iter().all(|m| m.clip(h.bounds).is_none()))
                .collect();
            if !pending.is_empty() {
                let v = self.view;
                s.canvas(|c| {
                    for hint in &pending {
                        if let Some(vis) = hint.bounds.clip(source) {
                            let a = source.map(Point::new(vis.x, vis.y), v.w, v.h);
                            let b = source.map(Point::new(vis.right(), vis.bottom()), v.w, v.h);
                            let r = Area::new(
                                v.x + a.x - 2,
                                v.y + a.y - 2,
                                (b.x - a.x).max(4) + 4,
                                (b.y - a.y).max(4) + 4,
                            );
                            // Dashed amber outline strictly signaling an opt-in suggestion.
                            c.fill_rect(r, super::CLICK_THROUGH_ACCENT, 24);
                            let dash = px(6).max(4);
                            let gap = px(4).max(3);
                            let step = dash + gap;
                            let mut x = r.x;
                            while x < r.right() {
                                let w = dash.min(r.right() - x);
                                c.fill_rect(
                                    Area::new(x, r.y, w, 2),
                                    super::CLICK_THROUGH_ACCENT,
                                    235,
                                );
                                c.fill_rect(
                                    Area::new(x, r.bottom() - 2, w, 2),
                                    super::CLICK_THROUGH_ACCENT,
                                    235,
                                );
                                x += step;
                            }
                            let mut y = r.y;
                            while y < r.bottom() {
                                let hh = dash.min(r.bottom() - y);
                                c.fill_rect(
                                    Area::new(r.x, y, 2, hh),
                                    super::CLICK_THROUGH_ACCENT,
                                    235,
                                );
                                c.fill_rect(
                                    Area::new(r.right() - 2, y, 2, hh),
                                    super::CLICK_THROUGH_ACCENT,
                                    235,
                                );
                                y += step;
                            }
                        }
                    }
                });
                let prompt = format!("가림 제안 {}곳", pending.len());
                let apply_lbl = "모두 가리기";
                let dismiss_lbl = "무시";
                let pw = s.measure_line(&prompt, px(12), true) + px(16);
                let aw = s.measure_line(apply_lbl, px(12), true) + px(18);
                let dw = s.measure_line(dismiss_lbl, px(12), true) + px(16);
                let bar_h = px(30);
                let total_w = (pw + aw + dw + px(18)).min(v.w.max(px(220)));
                let bar = Area::new(v.x + (v.w - total_w) / 2, v.y + px(10), total_w, bar_h);
                let apply_r = Area::new(bar.x + pw + px(6), bar.y + px(3), aw, bar_h - px(6));
                let dismiss_r =
                    Area::new(apply_r.right() + px(6), bar.y + px(3), dw, bar_h - px(6));
                self.redact_chips.set(Some((apply_r, dismiss_r)));
                s.canvas(|c| {
                    c.fill_rounded_rect(bar, px(8) as f32, DOCK, 245);
                    c.stroke_rounded_rect(bar, px(8) as f32, 1.2, super::CLICK_THROUGH_ACCENT, 235);
                    c.fill_rounded_rect(apply_r, px(6) as f32, super::CLICK_THROUGH_ACCENT, 245);
                    c.fill_rounded_rect(dismiss_r, px(6) as f32, BTN, 245);
                });
                s.text(
                    Area::new(bar.x + px(8), bar.y, pw, bar_h),
                    &prompt,
                    px(12),
                    true,
                    super::CLICK_THROUGH_ACCENT,
                    LEFT,
                );
                s.text(apply_r, apply_lbl, px(12), true, INK, CENTER);
                s.text(dismiss_r, dismiss_lbl, px(12), true, PAPER, CENTER);
            }
        }

        if self.page == Page::Ocr
            && !self.ocr_loading
            && !self.ocr_source_label.is_empty()
            && self.entry_frame.w > 0
        {
            let is_uia = self.ocr_source_label == "UIA 원본";
            let is_ai = self.ocr_source_label.starts_with("AI 추정");
            let bw = s.measure_line(self.ocr_source_label, px(11), true) + px(16);
            let bh = px(22);
            let bx = self.entry_frame.right() - bw - px(6);
            let by = (self.entry_frame.y - bh - px(6)).max(px(6));
            let badge = Area::new(bx, by, bw, bh);
            let accent = if is_ai {
                super::CLICK_THROUGH_ACCENT
            } else if is_uia {
                MINT
            } else {
                MUTED
            };
            s.canvas(|c| {
                c.fill_rounded_rect(badge, px(6) as f32, DOCK, 240);
                c.stroke_rounded_rect(badge, px(6) as f32, 1.0, accent, 220);
            });
            s.text(badge, self.ocr_source_label, px(11), true, accent, CENTER);
        }

        if self.page == Page::Ocr && self.ocr_loading && self.entry_frame.w > 0 {
            s.text(
                self.entry_frame,
                "기기에서 글자를 읽고 있습니다…",
                px(16),
                true,
                MINT,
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
            Page::Edit if self.shots.len() == 2 && self.active_idx == 0 => {
                "A  바꿀 곳  ·  편집 후 Enter로 나란히 돌아가세요"
            }
            Page::Edit if self.shots.len() == 2 => {
                "B  참고할 곳  ·  필요하면 가린 뒤 Enter로 나란히 보세요"
            }
            Page::Edit => "A  바꿀 곳  ·  드래그해서 표시하세요",
            Page::Pair => "여기를, 이렇게.  ·  A / B 클릭·키로 바로 편집",
            Page::Inspect => "A / B  ·  화면 대조",
            Page::Ocr => "글자 복사  ·  원본과 대조하고 고치세요",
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
            let show_keycap = show_button_keycap(b.area, b.shortcut, self.scale);
            let right_pad = if show_keycap {
                keycap_rect(b.area, b.shortcut, self.scale).w + px(10)
            } else {
                px(8)
            };
            let dynamic_label;
            let use_mono_label = matches!(b.action, Action::ZoomCycle)
                || (b.action == Action::Color && self.swatch.is_some());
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
                Action::Tolerance => {
                    let tol = self.inspect.as_ref().map_or(0, |v| v.tolerance);
                    dynamic_label = format!("허용차 {tol}");
                    dynamic_label.as_str()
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
                let font_sz = px(if b.area.y < px(60) { 13 } else { 14 });
                if use_mono_label {
                    s.mono_text(text_area, text_str, font_sz, true, fg, align);
                } else {
                    s.text(text_area, text_str, font_sz, true, fg, align);
                }
            }
            if show_keycap {
                let cap = keycap_rect(b.area, b.shortcut, self.scale);
                let cap_fg = if !enabled {
                    DISABLED_FG
                } else if primary {
                    INK
                } else if on {
                    KEYCAP_ACTIVE_FG
                } else {
                    KEYCAP_FG
                };
                s.mono_text(cap, b.shortcut, px(11), true, cap_fg, CENTER);
            }
        }
        let note = if !self.hint.is_empty() {
            self.hint.clone()
        } else if let Some(view) = &self.inspect {
            view.caption()
        } else if self.page == Page::Edit
            && let Some(shot) = self.active_shot()
        {
            let note = &shot.note;
            if self.zoom.level > 0 {
                format!(
                    "보기 {}×    ·    가운데 드래그 이동    ·    0 전체 보기    ·    전체 선택을 내보냅니다",
                    1 << self.zoom.level
                )
            } else if self.tool == ici::edit::Tool::Move {
                if shot.selected().is_some() {
                    "드래그·모서리 조절·방향키 이동  ·  V/W 색·굵기  ·  Ctrl+D 복제  ·  Del 삭제"
                        .into()
                } else {
                    "표시를 클릭해 선택 · 더블클릭 말풍선 재편집 · Ctrl+D 복제".into()
                }
            } else if self.tool == ici::edit::Tool::Mask {
                if self.mask_match_bg {
                    "가림(배경색 맞춤)  ·  R 다시 누르면 진한 단색  ·  내부 픽셀 완전 제거".into()
                } else {
                    "가림(진한 단색)  ·  R 다시 누르면 주변 배경색 맞춤  ·  Alt+드래그 즉석 전환"
                        .into()
                }
            } else if self.tool == ici::edit::Tool::Highlight {
                if self.highlight_spotlight {
                    "강조(주변 어둡게)  ·  B 다시 누르면 테두리 강조  ·  Shift 정사각형".into()
                } else {
                    "강조(테두리)  ·  B 다시 누르면 스포트라이트  ·  Alt+드래그 즉석 전환".into()
                }
            } else if self.tool == ici::edit::Tool::Callout {
                "클릭해 말풍선 배치  ·  대상에서 드래그하면 지시선 말풍선".into()
            } else if self.tool == ici::edit::Tool::Ruler {
                if let Some(mark) = self.drag_mark() {
                    ici::edit::ruler_summary(mark.a, mark.b)
                } else {
                    "드래그(대각선 L자 치수)  ·  클릭 자동 간격(Alt+클릭 축 전환)  ·  Shift 직선"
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
                    "{} × {} px    ·    휠 확대    ·    Tab 포커스    ·    F1 단축키 안내",
                    img.w, img.h
                )
            }
        } else if self.page == Page::Callout {
            "Enter 말풍선 배치    ·    Esc 돌아가기".into()
        } else if self.is_input() {
            "Ctrl + Enter 확인    ·    Esc 돌아가기".into()
        } else {
            "A / B 클릭 또는 A·B 키로 바로 편집  ·  D 대조  ·  X 순서 변경  ·  L 배치".into()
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
                Area::new(tb.x + px(34), tb.y, tb.w - px(46), tb.h),
                msg,
                px(13),
                true,
                if *is_err { DANGER_TEXT } else { PAPER },
                LEFT,
            );
        }

        if self.show_help {
            self.paint_help_card(s);
        }
    }

    pub(super) fn paint_help_card(&self, s: &Surface) {
        let px = |i| self.px(i);
        let current_kind = page_kind_for(self.page);
        let mut ordered: Vec<&keymap::HelpEntry> = keymap::HELP_ENTRIES
            .iter()
            .filter(|e| e.page == current_kind)
            .collect();
        let current_count = ordered.len();
        ordered.extend(
            keymap::HELP_ENTRIES
                .iter()
                .filter(|e| e.page != current_kind),
        );

        let two_cols = s.w >= px(760);
        let max_items = if two_cols { 20 } else { 12 };
        ordered.truncate(max_items);

        let cw = if two_cols {
            px(760).min(s.w - px(36))
        } else {
            px(460).min(s.w - px(28))
        };
        let rows_per_col = if two_cols {
            ordered.len().div_ceil(2).max(1) as i32
        } else {
            ordered.len().max(1) as i32
        };
        let desired_h = px(78) + rows_per_col * px(34) + px(18);
        let ch = desired_h.min(s.h - px(36));
        let card_r = Area::new((s.w - cw) / 2, (s.h - ch) / 2, cw, ch);
        let close_btn = Area::new(card_r.right() - px(44), card_r.y + px(14), px(28), px(28));
        let row_h = ((card_r.h - px(82)) / rows_per_col).clamp(px(24), px(34));
        let col_w = if two_cols {
            (card_r.w - px(64)) / 2
        } else {
            card_r.w - px(48)
        };
        let cap_w = px(94).min(col_w / 3);

        s.canvas(|c| {
            c.fill_rect(Area::new(0, 0, s.w, s.h), 0x080a0f, 185);
            let rad = px(16) as f32;
            c.soft_shadow(card_r, rad, px(24).max(10), px(8), 165);
            c.fill_rounded_rect(card_r, rad, DOCK, 255);
            c.stroke_rounded_rect(card_r, rad, 1.5, DOCK_BORDER, 255);
            c.fill_rect(
                Area::new(
                    card_r.x + px(16),
                    card_r.y + 1,
                    (card_r.w - px(32)).max(0),
                    1,
                ),
                0xffffff,
                20,
            );
            c.fill_rect(
                Area::new(card_r.x + px(24), card_r.y + px(54), card_r.w - px(48), 1),
                DOCK_BORDER,
                255,
            );
            let close_hover = close_btn.contains(self.cursor);
            c.fill_rounded_rect(
                close_btn,
                px(7) as f32,
                if close_hover { BTN_HOVER } else { BTN },
                255,
            );
            c.stroke_rounded_rect(close_btn, px(7) as f32, 1.0, DOCK_BORDER, 200);

            for (idx, _) in ordered.iter().enumerate() {
                let (col, row) = if two_cols {
                    ((idx as i32) / rows_per_col, (idx as i32) % rows_per_col)
                } else {
                    (0, idx as i32)
                };
                let gx = card_r.x + px(24) + col * (col_w + px(16));
                let ry = card_r.y + px(66) + row * row_h;
                let cap = Area::new(gx, ry + px(3), cap_w, row_h - px(7));
                let is_ctx = idx < current_count;
                c.fill_rounded_rect(
                    cap,
                    px(6) as f32,
                    if is_ctx { BTN_ACTIVE } else { KEYCAP_BG },
                    255,
                );
                c.stroke_rounded_rect(
                    cap,
                    px(6) as f32,
                    1.0,
                    if is_ctx {
                        BTN_ACTIVE_BORDER
                    } else {
                        DOCK_BORDER
                    },
                    200,
                );
            }
        });

        s.text(
            Area::new(card_r.x + px(24), card_r.y + px(14), px(260), px(32)),
            "ici.  단축키 안내",
            px(19),
            true,
            MINT,
            LEFT,
        );
        s.text(
            Area::new(card_r.right() - px(260), card_r.y + px(16), px(208), px(28)),
            concat!("v", env!("CARGO_PKG_VERSION"), "  ·  Esc / F1 닫기"),
            px(12),
            false,
            MUTED,
            RIGHT,
        );
        s.text(close_btn, "×", px(16), true, PAPER, CENTER);
        for (idx, entry) in ordered.iter().enumerate() {
            let (col, row) = if two_cols {
                ((idx as i32) / rows_per_col, (idx as i32) % rows_per_col)
            } else {
                (0, idx as i32)
            };
            let gx = card_r.x + px(24) + col * (col_w + px(16));
            let ry = card_r.y + px(66) + row * row_h;
            let cap = Area::new(gx, ry + px(3), cap_w, row_h - px(7));
            let is_ctx = idx < current_count;
            s.mono_text(
                cap,
                entry.keycap,
                px(11),
                true,
                if is_ctx { 0xffffff } else { MINT },
                CENTER,
            );
            s.text(
                Area::new(
                    gx + cap_w + px(10),
                    ry,
                    (col_w - cap_w - px(12)).max(20),
                    row_h,
                ),
                entry.desc,
                px(13),
                is_ctx,
                if is_ctx { 0xffffff } else { PAPER },
                LEFT,
            );
        }
    }

    fn is_active(&self, action: Action) -> bool {
        match action {
            Action::Mark(tool) => self.tool == tool,
            Action::Format(i) => self.ocr_format == i,
            Action::Boost => self.ocr_boosted,
            Action::OcrAuto => self.language.is_empty(),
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
            Action::CommonCrop => self.inspect.as_ref().is_some_and(|v| v.common_crop),
            Action::ZoomCycle => self.zoom.level > 0,
            Action::Help => self.show_help,
            _ => false,
        }
    }
}

fn show_button_keycap(area: Area, shortcut: &str, scale: f64) -> bool {
    if shortcut.is_empty() {
        return false;
    }
    let px = |n: i32| (n as f64 * scale).round() as i32;
    area.y < px(60) || area.w >= px(76)
}

fn keycap_rect(btn: Area, shortcut: &str, scale: f64) -> Area {
    let px = |n: i32| (n as f64 * scale).round() as i32;
    let chars = shortcut.chars().count() as i32;
    let kw = (chars * px(7) + px(10)).clamp(px(19), px(44));
    let kh = px(19).min(btn.h - px(8)).max(12);
    Area::new(btn.right() - kw - px(6), btn.y + (btn.h - kh) / 2, kw, kh)
}
