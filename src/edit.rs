use crate::canvas::Canvas;
use crate::image::{Area, Image, Point};
use crate::marks::Ink;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Move,
    Arrow,
    Highlight,
    Marker,
    Mask,
    Number,
    Callout,
    Ruler,
    Trim,
}

/// Pre-rasterized ARGB (0xAARRGGBB) label stamp for `Tool::Callout` so Korean
/// ClearType text composites identically across preview, undo/redo, move, and PNG.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub w: i32,
    pub h: i32,
    pub pixels: Vec<u32>,
}

#[derive(Clone)]
pub struct Mark {
    pub tool: Tool,
    pub a: Point,
    pub b: Point,
    pub label: Option<Rc<str>>,
    pub stamp: Option<Rc<Stamp>>,
}

impl Mark {
    pub fn simple(tool: Tool, a: Point, b: Point) -> Self {
        Self {
            tool,
            a,
            b,
            label: None,
            stamp: None,
        }
    }

    pub fn callout(at: Point, label: impl Into<Rc<str>>, stamp: Option<Rc<Stamp>>) -> Self {
        Self {
            tool: Tool::Callout,
            a: at,
            b: at,
            label: Some(label.into()),
            stamp,
        }
    }

    pub fn translate(&mut self, dx: i32, dy: i32) {
        self.a.x += dx;
        self.a.y += dy;
        self.b.x += dx;
        self.b.y += dy;
    }

    pub fn bounds(&self, source_edge: i32) -> Area {
        let unit = ((source_edge + 500) / 550).clamp(2, 8);
        match self.tool {
            Tool::Number => {
                let rad = (unit * 8).max(8) + 2;
                Area::new(self.a.x - rad, self.a.y - rad, rad * 2, rad * 2)
            }
            Tool::Callout => {
                if let Some(st) = &self.stamp {
                    Area::new(self.a.x, self.a.y, st.w, st.h)
                } else {
                    let w = (self.label.as_deref().map_or(4, str::len) as i32 * 10 + 24).max(48);
                    Area::new(self.a.x, self.a.y, w, 30)
                }
            }
            _ => {
                let r = Area::span(self.a, self.b);
                Area::new(r.x, r.y, r.w.max(1), r.h.max(1))
            }
        }
    }

    pub fn hit_test(&self, p: Point, source_edge: i32, tolerance: i32) -> bool {
        let tol = tolerance.max(6);
        match self.tool {
            Tool::Arrow | Tool::Marker | Tool::Ruler => {
                let dist = point_to_segment_dist(p, self.a, self.b);
                dist <= (tol as f64 + 6.0)
            }
            Tool::Number => {
                let unit = ((source_edge + 500) / 550).clamp(2, 8);
                let rad = (unit * 8).max(8) as f64;
                let dx = (p.x - self.a.x) as f64;
                let dy = (p.y - self.a.y) as f64;
                dx.hypot(dy) <= rad + tol as f64
            }
            Tool::Callout | Tool::Mask => {
                let b = self.bounds(source_edge);
                let expanded = Area::new(b.x - tol, b.y - tol, b.w + tol * 2, b.h + tol * 2);
                expanded.contains(p)
            }
            Tool::Highlight => {
                let r = Area::span(self.a, self.b);
                let outer = Area::new(r.x - tol, r.y - tol, r.w + tol * 2, r.h + tol * 2);
                if !outer.contains(p) {
                    return false;
                }
                if r.w > tol * 4 && r.h > tol * 4 {
                    let inner = Area::new(r.x + tol, r.y + tol, r.w - tol * 2, r.h - tol * 2);
                    !inner.contains(p)
                } else {
                    true
                }
            }
            Tool::Move | Tool::Trim => false,
        }
    }

    pub fn draw(&self, img: &mut Image) {
        self.styled(img, Ink::default(), 1)
    }

    pub fn styled(&self, img: &mut Image, ink: Ink, number: usize) {
        self.at_scale(img, ink, number, img.w.max(img.h), 1.)
    }

    /// Scale ink from the source, even when viewing a zoomed-in crop.
    pub fn at_scale(&self, img: &mut Image, ink: Ink, number: usize, source_edge: i32, scale: f64) {
        let r = Area::span(self.a, self.b);
        let scaled = |n: i32| ((n as f64 * scale).round() as i32).clamp(1, 1024);
        let stroke = scaled(((source_edge + 180) / 220).clamp(3, 14) * ink.weight.clamp(1, 3));

        match self.tool {
            Tool::Move => {}
            Tool::Mask => img.fill(r, 0x151925),
            Tool::Number => {
                let unit = scaled(((source_edge + 500) / 550).clamp(2, 8)) as f32;
                Canvas::from_image(img).draw_badge(self.a, number, ink.color, unit);
            }
            Tool::Highlight | Tool::Trim => {
                let mut c = Canvas::from_image(img);
                let radius = (stroke as f32 * 0.9).min(r.w.min(r.h) as f32 * 0.25);
                c.stroke_rounded_rect(r, radius, stroke as f32, ink.color, 255);
            }
            Tool::Marker => {
                let rad = (stroke as f32 * 1.45).max(5.0);
                Canvas::from_image(img).stroke_marker(
                    (self.a.x as f32 + 0.5, self.a.y as f32 + 0.5),
                    (self.b.x as f32 + 0.5, self.b.y as f32 + 0.5),
                    rad,
                    ink.color,
                );
            }
            Tool::Arrow => {
                Canvas::from_image(img).draw_arrow(
                    self.a,
                    self.b,
                    stroke as f32,
                    ink.color,
                    0xffffff,
                );
            }
            Tool::Ruler => {
                let label = self
                    .label
                    .as_deref()
                    .map(str::to_string)
                    .unwrap_or_else(|| ruler_label(self.a, self.b));
                let ruler_scale = ((source_edge as f64 / 900.0) * scale).clamp(0.85, 3.0) as f32;
                Canvas::from_image(img).draw_ruler(self.a, self.b, &label, ink.color, ruler_scale);
            }
            Tool::Callout => {
                let mut c = Canvas::from_image(img);
                if let Some(st) = &self.stamp {
                    if (scale - 1.0).abs() < 0.05 {
                        c.blit_argb(self.a, st.w, st.h, &st.pixels);
                    } else {
                        let dst_w = ((st.w as f64 * scale).round() as i32).max(1);
                        let dst_h = ((st.h as f64 * scale).round() as i32).max(1);
                        let scaled_px = resize_argb_nn(&st.pixels, st.w, st.h, dst_w, dst_h);
                        c.blit_argb(self.a, dst_w, dst_h, &scaled_px);
                    }
                } else {
                    let b = self.bounds(source_edge);
                    let w = ((b.w as f64 * scale).round() as i32).max(16);
                    let h = ((b.h as f64 * scale).round() as i32).max(14);
                    let rect = Area::new(self.a.x, self.a.y, w, h);
                    c.fill_rounded_rect(rect, 8.0, ink.color, 240);
                    c.stroke_rounded_rect(rect, 8.0, 1.5, 0xffffff, 220);
                }
            }
        }
    }
}

fn resize_argb_nn(src: &[u32], sw: i32, sh: i32, dw: i32, dh: i32) -> Vec<u32> {
    let mut out = vec![0u32; (dw * dh) as usize];
    for y in 0..dh {
        let sy = ((y as i64 * sh as i64) / dh.max(1) as i64).clamp(0, (sh - 1) as i64) as usize;
        for x in 0..dw {
            let sx = ((x as i64 * sw as i64) / dw.max(1) as i64).clamp(0, (sw - 1) as i64) as usize;
            out[(y * dw + x) as usize] = src[sy * sw as usize + sx];
        }
    }
    out
}

fn point_to_segment_dist(p: Point, a: Point, b: Point) -> f64 {
    let abx = (b.x - a.x) as f64;
    let aby = (b.y - a.y) as f64;
    let len2 = abx * abx + aby * aby;
    let t = if len2 > 1e-6 {
        (((p.x - a.x) as f64 * abx + (p.y - a.y) as f64 * aby) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = (p.x - a.x) as f64 - abx * t;
    let dy = (p.y - a.y) as f64 - aby * t;
    dx.hypot(dy)
}

/// Apply Shift constraint to drag endpoint `b` relative to `a`.
pub fn constrain_drag(tool: Tool, a: Point, b: Point) -> Point {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    match tool {
        Tool::Arrow => {
            let angle = (dy as f64).atan2(dx as f64);
            let snapped =
                (angle / std::f64::consts::FRAC_PI_4).round() * std::f64::consts::FRAC_PI_4;
            let len = (dx as f64).hypot(dy as f64);
            Point::new(
                a.x + (len * snapped.cos()).round() as i32,
                a.y + (len * snapped.sin()).round() as i32,
            )
        }
        Tool::Marker | Tool::Ruler => {
            if dx.abs() >= dy.abs() {
                Point::new(b.x, a.y)
            } else {
                Point::new(a.x, b.y)
            }
        }
        Tool::Highlight | Tool::Mask | Tool::Trim => {
            let side = dx.abs().max(dy.abs());
            Point::new(
                a.x + if dx >= 0 { side } else { -side },
                a.y + if dy >= 0 { side } else { -side },
            )
        }
        _ => b,
    }
}

pub fn ruler_label(a: Point, b: Point) -> String {
    let dx = (b.x - a.x).abs();
    let dy = (b.y - a.y).abs();
    if dx == 0 {
        format!("{dy}px")
    } else if dy == 0 {
        format!("{dx}px")
    } else {
        format!("{dx}×{dy}px")
    }
}

pub fn ruler_summary(a: Point, b: Point) -> String {
    let dx = (b.x - a.x).abs();
    let dy = (b.y - a.y).abs();
    let dist = (dx as f64).hypot(dy as f64);
    if dx == 0 || dy == 0 {
        format!("측정 {} px", dx.max(dy))
    } else {
        format!("측정 {dx} × {dy} px (직선 {dist:.1} px)")
    }
}

/// Scan horizontally and vertically from `at` until a color edge (>24 RGB delta)
/// is hit, returning the tighter snapped ruler segment `(a, b)` for UI spacing checks.
pub fn smart_measure_span(img: &Image, at: Point) -> Option<(Point, Point)> {
    let seed = img.pixel(at)?;
    let differs = |rgb: u32| {
        let [_, sr, sg, sb] = seed.to_be_bytes();
        let [_, rr, rg, rb] = rgb.to_be_bytes();
        sr.abs_diff(rr).max(sg.abs_diff(rg)).max(sb.abs_diff(rb)) > 24
    };
    let scan = |dx: i32, dy: i32| -> (i32, bool) {
        let mut step = 1;
        while step < 2000 {
            let p = Point::new(at.x + dx * step, at.y + dy * step);
            let Some(rgb) = img.pixel(p) else {
                return (step - 1, false);
            };
            if differs(rgb) {
                return (step - 1, true);
            }
            step += 1;
        }
        (step - 1, false)
    };
    let (left, hit_l) = scan(-1, 0);
    let (right, hit_r) = scan(1, 0);
    let (up, hit_u) = scan(0, -1);
    let (down, hit_d) = scan(0, 1);
    let h_span = left + right + 1;
    let v_span = up + down + 1;
    if h_span < 3 && v_span < 3 {
        return None;
    }
    let h_edges = u8::from(hit_l) + u8::from(hit_r);
    let v_edges = u8::from(hit_u) + u8::from(hit_d);
    let choose_v =
        v_span >= 3 && (h_span < 3 || v_edges > h_edges || (v_edges == h_edges && v_span < h_span));
    if choose_v {
        Some((
            Point::new(at.x, at.y - up),
            Point::new(at.x, at.y + down + 1),
        ))
    } else {
        Some((
            Point::new(at.x - left, at.y),
            Point::new(at.x + right + 1, at.y),
        ))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Intent {
    #[default]
    Layout,
    Color,
    Spacing,
    Compare,
    Custom,
}
impl Intent {
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::Layout, "배치만"),
        (Self::Color, "색상만"),
        (Self::Spacing, "간격만"),
        (Self::Compare, "비교"),
        (Self::Custom, "직접 쓰기"),
    ];
    pub fn text(self) -> &'static str {
        match self {
            Self::Layout => "A의 배치를 B처럼 바꿔 주세요. A의 색상과 문구는 유지해 주세요.",
            Self::Color => "A의 색상을 B처럼 바꿔 주세요. A의 배치와 문구는 유지해 주세요.",
            Self::Spacing => "A의 간격을 B에 맞춰 주세요. A의 내용과 순서는 유지해 주세요.",
            Self::Compare => "A와 B에서 달라진 점을 비교해 주세요.",
            Self::Custom => "",
        }
    }
}

#[derive(Clone)]
struct Edit {
    mark: Mark,
    ink: Ink,
}

#[derive(Clone)]
enum HistoryOp {
    Push(Edit),
    Move { idx: usize, dx: i32, dy: i32 },
    Delete { idx: usize, edit: Edit },
}

const CHECKPOINT_STRIDE: usize = 16;

pub struct Shot {
    src: Rc<Image>,
    marks: Vec<Edit>,
    history: Vec<HistoryOp>,
    redo: Vec<HistoryOp>,
    visible: Option<Rc<Image>>,
    checkpoints: Vec<(usize, Rc<Image>)>,
    selected: Option<usize>,
    pub note: String,
}

impl Shot {
    pub fn new(src: Image) -> Self {
        Self {
            src: Rc::new(src),
            marks: Vec::new(),
            history: Vec::new(),
            redo: Vec::new(),
            visible: None,
            checkpoints: Vec::new(),
            selected: None,
            note: String::new(),
        }
    }

    fn max_checkpoints(&self) -> usize {
        if self.src.pixels.len() > 2_500_000 {
            2
        } else {
            6
        }
    }

    fn record_checkpoint(&mut self, len: usize, img: Rc<Image>) {
        if len == 0 || !len.is_multiple_of(CHECKPOINT_STRIDE) {
            return;
        }
        if let Some(existing) = self.checkpoints.iter_mut().find(|(l, _)| *l == len) {
            existing.1 = img;
            return;
        }
        let max = self.max_checkpoints();
        if self.checkpoints.len() >= max {
            self.checkpoints.remove(0);
        }
        self.checkpoints.push((len, img));
    }

    pub fn size(&self) -> (i32, i32) {
        let i = self.visible();
        (i.w, i.h)
    }

    pub fn next_number(&self) -> usize {
        1 + self
            .marks
            .iter()
            .filter(|m| m.mark.tool == Tool::Number)
            .count()
    }

    pub fn count(&self) -> usize {
        self.history.len()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected.filter(|&i| i < self.marks.len())
    }

    pub fn select(&mut self, idx: Option<usize>) {
        self.selected = idx.filter(|&i| i >= self.editable_start() && i < self.marks.len());
    }

    pub fn selected_bounds(&self) -> Option<Area> {
        let idx = self.selected()?;
        let (w, h) = self.size();
        Some(self.marks[idx].mark.bounds(w.max(h)))
    }

    fn editable_start(&self) -> usize {
        self.marks
            .iter()
            .rposition(|e| e.mark.tool == Tool::Trim)
            .map_or(0, |i| i + 1)
    }

    pub fn hit_mark(&self, p: Point, tolerance: i32) -> Option<usize> {
        let (w, h) = self.size();
        let edge = w.max(h);
        let start = self.editable_start();
        (start..self.marks.len())
            .rev()
            .find(|&idx| self.marks[idx].mark.hit_test(p, edge, tolerance))
    }

    pub fn add(&mut self, mark: Mark) {
        self.commit(mark, Ink::default());
    }

    pub fn commit(&mut self, mark: Mark, ink: Ink) -> bool {
        let r = Area::span(mark.a, mark.b);
        let valid = match mark.tool {
            Tool::Move => false,
            Tool::Arrow | Tool::Marker | Tool::Ruler => r.w.max(r.h) > 2,
            Tool::Number => self.next_number() <= 99,
            Tool::Callout => mark.label.as_deref().is_some_and(|s| !s.trim().is_empty()),
            Tool::Trim => self.visible().bounds().clip(r).is_some() && r != self.visible().bounds(),
            _ => r.w > 0 && r.h > 0,
        };
        if !valid || self.history.len() >= 300 || self.marks.len() >= 300 {
            return false;
        }
        let edit = Edit { mark, ink };
        if !self.apply_edit(edit.clone()) {
            return false;
        }
        self.history.push(HistoryOp::Push(edit));
        self.redo.clear();
        self.selected = None;
        true
    }

    pub fn move_selected(&mut self, dx: i32, dy: i32) -> bool {
        if dx == 0 && dy == 0 {
            return false;
        }
        let Some(idx) = self.selected() else {
            return false;
        };
        let can_coalesce = self.redo.is_empty()
            && matches!(
                self.history.last(),
                Some(HistoryOp::Move { idx: last, .. }) if *last == idx
            );
        if idx < self.editable_start() || (!can_coalesce && self.history.len() >= 300) {
            return false;
        }
        self.marks[idx].mark.translate(dx, dy);
        if self.rebuild_from(idx).is_err() {
            self.marks[idx].mark.translate(-dx, -dy);
            return false;
        }
        if can_coalesce
            && let Some(HistoryOp::Move {
                dx: prev_dx,
                dy: prev_dy,
                ..
            }) = self.history.last_mut()
        {
            *prev_dx += dx;
            *prev_dy += dy;
            if *prev_dx == 0 && *prev_dy == 0 {
                self.history.pop();
            }
        } else {
            self.history.push(HistoryOp::Move { idx, dx, dy });
            self.redo.clear();
        }
        true
    }

    pub fn delete_selected(&mut self) -> bool {
        let Some(idx) = self.selected() else {
            return false;
        };
        if idx < self.editable_start() || self.history.len() >= 300 {
            return false;
        }
        let removed = self.marks.remove(idx);
        if self.rebuild_from(idx).is_err() {
            self.marks.insert(idx, removed);
            return false;
        }
        self.history.push(HistoryOp::Delete { idx, edit: removed });
        self.redo.clear();
        self.selected = None;
        true
    }

    fn apply_edit(&mut self, edit: Edit) -> bool {
        // Work on the last flattened selection. Undo replays from the selected
        // source or checkpoint, never from an uncropped desktop frame.
        let mut next = self.visible.take().unwrap_or_else(|| self.src.clone());
        let number = self.next_number();
        if edit.mark.tool == Tool::Trim {
            let Some(crop) = next.crop(Area::span(edit.mark.a, edit.mark.b)) else {
                self.visible = Some(next);
                return false;
            };
            next = Rc::new(crop);
        } else {
            if Rc::get_mut(&mut next).is_none() {
                let Some(copy) = next.crop(next.bounds()) else {
                    self.visible = Some(next);
                    return false;
                };
                next = Rc::new(copy);
            }
            edit.mark.styled(Rc::make_mut(&mut next), edit.ink, number);
        }
        self.marks.push(edit);
        let len = self.marks.len();
        self.record_checkpoint(len, next.clone());
        self.visible = Some(next);
        true
    }

    fn rebuild_from(&mut self, changed_idx: usize) -> Result<(), ()> {
        let use_cp = self
            .checkpoints
            .iter()
            .rev()
            .find(|(len, _)| *len <= changed_idx && *len <= self.marks.len())
            .cloned();
        let (start, base_img) = match use_cp {
            Some((len, img)) => (len, img),
            None => (0, self.src.clone()),
        };
        let mut number_count = self.marks[..start]
            .iter()
            .filter(|e| e.mark.tool == Tool::Number)
            .count();
        let mut current = base_img;
        let save_cps = self.marks.len() - start >= CHECKPOINT_STRIDE * 2;
        let mut rebuilt_cps: Vec<(usize, Rc<Image>)> = Vec::new();
        for (offset, edit) in self.marks[start..].iter().enumerate() {
            if edit.mark.tool == Tool::Trim {
                let Some(crop) = current.crop(Area::span(edit.mark.a, edit.mark.b)) else {
                    return Err(());
                };
                current = Rc::new(crop);
            } else {
                if Rc::get_mut(&mut current).is_none() {
                    let Some(copy) = current.crop(current.bounds()) else {
                        return Err(());
                    };
                    current = Rc::new(copy);
                }
                if edit.mark.tool == Tool::Number {
                    number_count += 1;
                }
                edit.mark
                    .styled(Rc::make_mut(&mut current), edit.ink, number_count);
            }
            let len = start + offset + 1;
            if save_cps && len.is_multiple_of(CHECKPOINT_STRIDE) && len < self.marks.len() {
                rebuilt_cps.push((len, current.clone()));
            }
        }
        self.visible = if self.marks.is_empty() {
            None
        } else {
            Some(current)
        };
        self.checkpoints.retain(|(len, _)| *len <= changed_idx);
        for (len, img) in rebuilt_cps {
            self.record_checkpoint(len, img);
        }
        Ok(())
    }

    pub fn undo(&mut self) -> bool {
        let Some(op) = self.history.pop() else {
            return false;
        };
        // A failed replay must never drop or shift an opaque mask.
        let mut next_marks = self.marks.clone();
        let changed_idx = match &op {
            HistoryOp::Push(_) => {
                next_marks.pop();
                next_marks.len()
            }
            HistoryOp::Move { idx, dx, dy } => {
                if *idx >= next_marks.len() {
                    self.history.push(op);
                    return false;
                }
                next_marks[*idx].mark.translate(-*dx, -*dy);
                *idx
            }
            HistoryOp::Delete { idx, edit } => {
                if *idx > next_marks.len() {
                    self.history.push(op);
                    return false;
                }
                next_marks.insert(*idx, edit.clone());
                *idx
            }
        };
        let old_marks = std::mem::replace(&mut self.marks, next_marks);
        if self.rebuild_from(changed_idx).is_err() {
            self.marks = old_marks;
            self.history.push(op);
            return false;
        }
        self.redo.push(op);
        self.selected = None;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(op) = self.redo.pop() else {
            return false;
        };
        match op.clone() {
            HistoryOp::Push(edit) => {
                if !self.apply_edit(edit) {
                    self.redo.push(op);
                    return false;
                }
            }
            HistoryOp::Move { idx, dx, dy } => {
                if idx >= self.marks.len() {
                    self.redo.push(op);
                    return false;
                }
                self.marks[idx].mark.translate(dx, dy);
                if self.rebuild_from(idx).is_err() {
                    self.marks[idx].mark.translate(-dx, -dy);
                    self.redo.push(op);
                    return false;
                }
            }
            HistoryOp::Delete { idx, .. } => {
                if idx >= self.marks.len() {
                    self.redo.push(op);
                    return false;
                }
                let removed = self.marks.remove(idx);
                if self.rebuild_from(idx).is_err() {
                    self.marks.insert(idx, removed);
                    self.redo.push(op);
                    return false;
                }
            }
        }
        self.history.push(op);
        self.selected = None;
        true
    }

    pub fn visible(&self) -> Rc<Image> {
        self.visible.as_ref().unwrap_or(&self.src).clone()
    }

    pub fn render(&self, drag: Option<&Mark>) -> Image {
        let mut out = self.visible().as_ref().clone();
        if let Some(mark) = drag {
            mark.styled(&mut out, Ink::default(), self.next_number())
        }
        out
    }

    pub fn request(&self, intent: Option<Intent>) -> String {
        [
            intent.map(Intent::text).unwrap_or_default(),
            self.note.trim(),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anti_aliased_arrows_cover_endpoints_in_all_directions() {
        for dx in [-23, -7, 0, 7, 23] {
            for dy in [-23, -7, 0, 7, 23] {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let mut img = Image::new(64, 64, 0).unwrap();
                let a = Point::new(32, 32);
                let b = Point::new(32 + dx, 32 + dy);
                Mark::simple(Tool::Arrow, a, b).styled(
                    &mut img,
                    Ink {
                        color: 0xabcdef,
                        weight: 2,
                    },
                    1,
                );
                assert_eq!(img.pixel(a), Some(0xabcdef), "start {dx}/{dy}");
                assert_eq!(img.pixel(b), Some(0xabcdef), "end {dx}/{dy}");
            }
        }
    }

    #[test]
    fn mask_is_flattened_before_encoding() {
        let mut shot = Shot::new(Image::new(50, 20, 0x00aa00).unwrap());
        shot.add(Mark::simple(
            Tool::Mask,
            Point::new(40, 10),
            Point::new(3, 4),
        ));
        let png = shot.render(None).png().unwrap();
        let img = Image::read_png(std::io::Cursor::new(png)).unwrap();
        assert_eq!(img.pixel(Point::new(3, 4)), Some(0x151925));
        assert_eq!(img.pixel(Point::new(39, 9)), Some(0x151925));
        shot.undo();
        assert_eq!(shot.render(None).pixel(Point::new(4, 6)), Some(0x00aa00));
    }

    #[test]
    fn drag_does_not_change_the_original() {
        let shot = Shot::new(Image::new(50, 20, 0).unwrap());
        for tool in [Tool::Arrow, Tool::Highlight, Tool::Marker, Tool::Ruler] {
            let m = Mark::simple(tool, Point::new(0, 0), Point::new(50, 20));
            let img = shot.render(Some(&m));
            assert_ne!(img.pixels, shot.render(None).pixels)
        }
    }

    #[test]
    fn keep_the_note_separate_from_the_preset() {
        let mut shot = Shot::new(Image::new(1, 1, 0).unwrap());
        shot.note = "확인".into();
        assert_eq!(shot.request(None), "확인");
        assert_eq!(shot.request(Some(Intent::Custom)), "확인");
        assert!(
            shot.request(Some(Intent::Layout))
                .ends_with("유지해 주세요.\n확인")
        );
    }

    #[test]
    fn shift_constraints_and_smart_edge_ruler() {
        assert_eq!(
            constrain_drag(Tool::Marker, Point::new(10, 20), Point::new(60, 28)),
            Point::new(60, 20)
        );
        assert_eq!(
            constrain_drag(Tool::Highlight, Point::new(10, 10), Point::new(40, 25)),
            Point::new(40, 40)
        );
        let mut img = Image::new(100, 40, 0xffffff).unwrap();
        img.fill(Area::new(0, 0, 20, 40), 0x111111);
        img.fill(Area::new(60, 0, 40, 40), 0x111111);
        let (a, b) = smart_measure_span(&img, Point::new(35, 20)).unwrap();
        assert_eq!(ruler_label(a, b), "40px");
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;
    fn mark(tool: Tool, a: i32, b: i32) -> Mark {
        Mark::simple(tool, Point::new(a, a), Point::new(b, b))
    }

    #[test]
    fn undo_trim_and_redo_retain_the_opaque_mask() {
        let mut s = Shot::new(Image::new(80, 80, 0xabcdef).unwrap());
        s.add(mark(Tool::Mask, 20, 40));
        let masked = s.visible();
        s.add(mark(Tool::Trim, 60, 10));
        assert_eq!(s.size(), (50, 50));
        let trimmed = s.visible();
        assert_eq!(trimmed.pixel(Point::new(10, 10)), Some(0x151925));
        s.undo();
        s.undo();
        assert_eq!(s.size(), (80, 80));
        s.redo();
        assert_eq!(s.visible().pixels, masked.pixels);
        s.redo();
        assert_eq!(s.visible().pixels, trimmed.pixels);
        s.undo();
        s.add(mark(Tool::Number, 37, 37));
        assert!(!s.can_redo());
        assert_eq!(s.next_number(), 2);
        assert_ne!(s.visible().pixels, masked.pixels);
    }

    #[test]
    fn select_move_and_delete_individual_marks_with_undo_redo() {
        let mut s = Shot::new(Image::new(120, 120, 0xf0f0f0).unwrap());
        s.add(mark(Tool::Mask, 10, 30));
        s.add(mark(Tool::Number, 70, 70));
        assert_eq!(s.hit_mark(Point::new(70, 70), 8), Some(1));
        assert_eq!(s.hit_mark(Point::new(20, 20), 8), Some(0));

        // Move the opaque mask right by 40px and verify original pixels return.
        s.select(Some(0));
        assert!(s.move_selected(40, 0));
        assert_eq!(s.visible().pixel(Point::new(20, 20)), Some(0xf0f0f0));
        assert_eq!(s.visible().pixel(Point::new(60, 20)), Some(0x151925));

        // Undo restores the mask at its original position.
        assert!(s.undo());
        assert_eq!(s.visible().pixel(Point::new(20, 20)), Some(0x151925));
        assert_eq!(s.visible().pixel(Point::new(60, 20)), Some(0xf0f0f0));

        // Consecutive 1px nudges coalesce into a single undoable move.
        s.select(Some(0));
        let before = s.count();
        for _ in 0..10 {
            assert!(s.move_selected(2, 0));
        }
        assert_eq!(s.count(), before + 1);
        assert_eq!(s.visible().pixel(Point::new(40, 20)), Some(0x151925));
        assert!(s.undo());
        assert_eq!(s.visible().pixel(Point::new(20, 20)), Some(0x151925));
        assert_eq!(s.visible().pixel(Point::new(40, 20)), Some(0xf0f0f0));

        // Redo moves it again, then delete only the number badge.
        assert!(s.redo());
        assert_eq!(s.visible().pixel(Point::new(40, 20)), Some(0x151925));
        s.select(Some(1));
        assert!(s.delete_selected());
        assert_eq!(s.next_number(), 1);
        assert!(s.undo());
        assert_eq!(s.next_number(), 2);
    }

    #[test]
    fn callout_stamp_moves_and_renders_cleanly() {
        let stamp = Rc::new(Stamp {
            w: 10,
            h: 6,
            pixels: vec![0xff008844; 60],
        });
        let mut s = Shot::new(Image::new(60, 40, 0xffffff).unwrap());
        assert!(s.commit(
            Mark::callout(Point::new(5, 5), "수정", Some(stamp)),
            Ink::default()
        ));
        assert_eq!(s.visible().pixel(Point::new(8, 8)), Some(0x008844));
        s.select(s.hit_mark(Point::new(8, 8), 4));
        assert!(s.move_selected(20, 10));
        assert_eq!(s.visible().pixel(Point::new(8, 8)), Some(0xffffff));
        assert_eq!(s.visible().pixel(Point::new(28, 18)), Some(0x008844));
    }

    #[test]
    fn history_keeps_ink_and_reuses_unchanged_pixels() {
        let mut s = Shot::new(Image::new(80, 80, 0x111111).unwrap());
        assert!(Rc::ptr_eq(&s.visible(), &s.visible()));
        s.commit(
            mark(Tool::Highlight, 0, 65),
            Ink {
                color: 0x005500,
                weight: 2,
            },
        );
        let first = s.visible();
        assert_eq!(first.pixel(Point::new(32, 2)), Some(0x005500));
        s.undo();
        s.redo();
        assert_eq!(s.visible().pixels, first.pixels);
        assert!(!s.commit(mark(Tool::Trim, 20, 20), Ink::default()));
        assert_eq!(s.count(), 1);
    }

    #[test]
    fn repeated_edits_are_bounded() {
        let mut s = Shot::new(Image::new(30, 30, 0x111111).unwrap());
        for _ in 0..500 {
            s.add(mark(Tool::Mask, 1, 11))
        }
        assert_eq!(s.count(), 300);
        for _ in 0..300 {
            assert!(s.undo());
        }
        assert_eq!(s.count(), 0);
        for _ in 0..300 {
            assert!(s.redo());
        }
        assert_eq!(s.count(), 300);
        for _ in 0..10 {
            s.commit(mark(Tool::Trim, 5, 10), Ink::default());
        }
        assert_eq!(s.size(), (30, 30));
    }

    #[test]
    fn failed_replay_does_not_drop_or_move_a_mask() {
        let mut s = Shot::new(Image::new(60, 60, 0x118822).unwrap());
        s.add(mark(Tool::Trim, 10, 50));
        s.add(mark(Tool::Mask, 1, 30));
        s.add(mark(Tool::Number, 35, 35));
        let good = s.visible();
        // Force the same failure path as a crop allocation that didn't succeed.
        s.marks[0].mark = mark(Tool::Trim, 61, 80);
        assert!(!s.undo());
        assert!(Rc::ptr_eq(&good, &s.visible()));
        assert_eq!(s.count(), 3);
        assert!(!s.can_redo());
    }
}
