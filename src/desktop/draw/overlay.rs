//! Live overlay renderer for Edit, Pair, Inspect, OCR, Note, Callout, and inline F1 help.
use super::super::session::{Action, Page, Session};
use super::{
    BG, BTN, BTN_ACTIVE, BTN_DISABLED, BTN_HOVER, CENTER, DANGER, DISABLED_FG, DOCK, DOCK_BORDER,
    ENTRY_BG, INK, KEYCAP_BG, KEYCAP_FG, LEFT, MINT, MINT_HOVER, MUTED, PAPER, RIGHT, Surface,
};
use ici::{
    image::{Area, Image, Point},
    inspect::InspectMode,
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
                    let rhs_guard = state.right_preview.borrow();
                    s.blit(rhs_guard.as_ref().unwrap_or(&state.right_aligned), v);
                }
                None
            }
        } else {
            None
        };

        let toast_box = self.toast.as_ref().map(|(msg, _)| {
            let max_w = (s.w - px(80)).max(px(120)).min(px(560));
            let min_w = px(200).min(max_w);
            let tw = (msg.chars().count() as i32 * px(12) + px(52)).clamp(min_w, max_w);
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
                && let Some(bounds) = self
                    .active_shot()
                    .and_then(ici::edit::Shot::selected_bounds)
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
}

fn keycap_rect(btn: Area, shortcut: &str, scale: f64) -> Area {
    let px = |n: i32| (n as f64 * scale).round() as i32;
    let chars = shortcut.chars().count() as i32;
    let kw = (chars * px(7) + px(10)).clamp(px(19), px(44));
    let kh = px(19).min(btn.h - px(8)).max(12);
    Area::new(btn.right() - kw - px(6), btn.y + (btn.h - kh) / 2, kw, kh)
}
