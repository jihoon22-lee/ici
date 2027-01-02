use super::mark::{Handle, Intent, Mark, Tool};
use crate::image::{Area, Image, Point};
use crate::marks::Ink;
use std::sync::Arc;

#[derive(Clone)]
struct Edit {
    mark: Mark,
    ink: Ink,
}

#[derive(Clone)]
enum HistoryOp {
    Push(Edit),
    Move {
        idx: usize,
        dx: i32,
        dy: i32,
    },
    Modify {
        idx: usize,
        before: Edit,
        after: Edit,
    },
    Delete {
        idx: usize,
        edit: Edit,
    },
}

const CHECKPOINT_STRIDE: usize = 16;

pub struct Shot {
    src: Arc<Image>,
    marks: Vec<Edit>,
    history: Vec<HistoryOp>,
    redo: Vec<HistoryOp>,
    visible: Option<Arc<Image>>,
    checkpoints: Vec<(usize, Arc<Image>)>,
    selected: Option<usize>,
    pub note: String,
    /// Ephemeral post-crop UIA snapshot (cleared on finish/teardown).
    pub uia: Option<crate::uia::UiaSnapshot>,
    /// Non-destructive privacy redaction suggestions (never auto-applied).
    pub redact_hints: Vec<crate::uia::RedactSuggestion>,
    pub redact_dismissed: bool,
}

impl Shot {
    pub fn new(src: Image) -> Self {
        Self::from_arc(Arc::new(src))
    }

    pub fn from_arc(src: Arc<Image>) -> Self {
        Self {
            src,
            marks: Vec::new(),
            history: Vec::new(),
            redo: Vec::new(),
            visible: None,
            checkpoints: Vec::new(),
            selected: None,
            note: String::new(),
            uia: None,
            redact_hints: Vec::new(),
            redact_dismissed: false,
        }
    }

    pub fn clear_sensitive_metadata(&mut self) {
        self.uia = None;
        self.redact_hints.clear();
        self.redact_dismissed = false;
    }

    pub fn unapplied_redact_count(&self) -> usize {
        if self.redact_dismissed {
            return 0;
        }
        let masks: Vec<Area> = self
            .editable_marks()
            .filter(|(m, _)| m.tool == Tool::Mask)
            .map(|(m, _)| Area::span(m.a, m.b))
            .collect();
        self.redact_hints
            .iter()
            .filter(|h| masks.iter().all(|m| m.clip(h.bounds).is_none()))
            .count()
    }

    /// Release intermediate undo checkpoints (e.g. when entering Pair/Inspect)
    /// to cut peak memory footprint on 4K/36MP captures in half.
    pub fn clear_checkpoints(&mut self) {
        self.checkpoints.clear();
    }

    fn max_checkpoints(&self) -> usize {
        // Cap checkpoint RAM per shot to <= 64 MiB (16M pixels).
        let px = self.src.pixels.len().max(1);
        (16_000_000 / px).clamp(0, 6)
    }

    fn record_checkpoint(&mut self, len: usize, img: Arc<Image>) {
        let max = self.max_checkpoints();
        if max == 0 || len == 0 || !len.is_multiple_of(CHECKPOINT_STRIDE) {
            return;
        }
        if let Some(existing) = self.checkpoints.iter_mut().find(|(l, _)| *l == len) {
            existing.1 = img;
            return;
        }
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

    pub fn selected_mark(&self) -> Option<(&Mark, Ink)> {
        let idx = self.selected()?;
        let edit = &self.marks[idx];
        Some((&edit.mark, edit.ink))
    }

    pub fn selected_is_mask(&self) -> bool {
        self.selected_mark()
            .is_some_and(|(m, _)| m.tool == Tool::Mask)
    }

    pub fn selected_handles(&self) -> Vec<(Handle, Point)> {
        let Some((m, _)) = self.selected_mark() else {
            return vec![];
        };
        let (w, h) = self.size();
        m.handles(w.max(h))
    }

    pub fn hit_selected_handle(&self, p: Point, tolerance: i32) -> Option<Handle> {
        let tol = tolerance.max(8) as f64;
        self.selected_handles()
            .into_iter()
            .find(|&(_, pt)| ((p.x - pt.x) as f64).hypot((p.y - pt.y) as f64) <= tol)
            .map(|(h, _)| h)
    }

    fn editable_start(&self) -> usize {
        self.marks
            .iter()
            .rposition(|e| e.mark.tool == Tool::Trim)
            .map_or(0, |i| i + 1)
    }

    /// Read-only view of marks strictly after the last `Tool::Trim`
    /// (pre-trim frozen marks are never exposed for export or serialization).
    pub fn editable_marks(&self) -> impl Iterator<Item = (&Mark, Ink)> {
        self.marks[self.editable_start()..]
            .iter()
            .map(|e| (&e.mark, e.ink))
    }

    pub fn has_pre_trim_marks(&self) -> bool {
        self.editable_start() > 0
    }

    pub fn hit_mark(&self, p: Point, tolerance: i32) -> Option<usize> {
        let (w, h) = self.size();
        let edge = w.max(h);
        let start = self.editable_start();
        (start..self.marks.len()).rev().find(|&idx| {
            let e = &self.marks[idx];
            e.mark.hit_test_styled(p, edge, tolerance, e.ink.weight)
        })
    }

    /// Detects clicks on marks drawn prior to a Trim (which are frozen in pre-crop coordinates).
    pub fn hit_pre_trim_mark(&self, p: Point, tolerance: i32) -> bool {
        let start = self.editable_start();
        if start == 0 {
            return false;
        }
        // Accumulate total crop offset across all trims to map current coords into source space.
        let (mut ox, mut oy) = (0i32, 0i32);
        for edit in &self.marks[..start] {
            if edit.mark.tool == Tool::Trim {
                let r = Area::span(edit.mark.a, edit.mark.b);
                ox += r.x;
                oy += r.y;
            }
        }
        let mapped = Point::new(p.x + ox, p.y + oy);
        let edge = self.src.w.max(self.src.h);
        self.marks[..start].iter().any(|e| {
            e.mark.tool != Tool::Trim
                && e.mark
                    .hit_test_styled(mapped, edge, tolerance, e.ink.weight)
        })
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
        self.move_selected_with_coalesce(dx, dy, true)
    }

    pub fn move_selected_with_coalesce(&mut self, dx: i32, dy: i32, coalesce: bool) -> bool {
        if dx == 0 && dy == 0 {
            return false;
        }
        let Some(idx) = self.selected() else {
            return false;
        };
        let can_coalesce = coalesce
            && self.redo.is_empty()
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

    pub fn modify_selected(&mut self, f: impl FnOnce(&mut Mark, &mut Ink) -> bool) -> bool {
        let Some(idx) = self.selected() else {
            return false;
        };
        if idx < self.editable_start() || self.history.len() >= 300 {
            return false;
        }
        let before = self.marks[idx].clone();
        let mut after = before.clone();
        if !f(&mut after.mark, &mut after.ink) {
            return false;
        }
        let r = Area::span(after.mark.a, after.mark.b);
        let valid = match after.mark.tool {
            Tool::Arrow | Tool::Marker | Tool::Ruler => r.w.max(r.h) > 2,
            Tool::Highlight | Tool::Mask => r.w > 0 && r.h > 0,
            Tool::Callout => after
                .mark
                .label
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty()),
            _ => true,
        };
        if !valid {
            return false;
        }
        self.marks[idx] = after.clone();
        if self.rebuild_from(idx).is_err() {
            self.marks[idx] = before;
            return false;
        }
        self.history.push(HistoryOp::Modify { idx, before, after });
        self.redo.clear();
        true
    }

    pub fn duplicate_selected(&mut self, dx: i32, dy: i32) -> bool {
        let Some(idx) = self.selected() else {
            return false;
        };
        if idx < self.editable_start() || self.history.len() >= 300 || self.marks.len() >= 300 {
            return false;
        }
        let mut copy = self.marks[idx].clone();
        if copy.mark.tool == Tool::Number && self.next_number() > 99 {
            return false;
        }
        copy.mark.translate(dx, dy);
        if !self.apply_edit(copy.clone()) {
            return false;
        }
        self.history.push(HistoryOp::Push(copy));
        self.redo.clear();
        self.selected = Some(self.marks.len() - 1);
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
            next = Arc::new(crop);
        } else {
            if Arc::get_mut(&mut next).is_none() {
                let Some(copy) = next.crop(next.bounds()) else {
                    self.visible = Some(next);
                    return false;
                };
                next = Arc::new(copy);
            }
            edit.mark.styled(Arc::make_mut(&mut next), edit.ink, number);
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
        let save_cps =
            self.max_checkpoints() > 0 && self.marks.len() - start >= CHECKPOINT_STRIDE * 2;
        let mut rebuilt_cps: Vec<(usize, Arc<Image>)> = Vec::new();
        for (offset, edit) in self.marks[start..].iter().enumerate() {
            if edit.mark.tool == Tool::Trim {
                let Some(crop) = current.crop(Area::span(edit.mark.a, edit.mark.b)) else {
                    return Err(());
                };
                current = Arc::new(crop);
            } else {
                if Arc::get_mut(&mut current).is_none() {
                    let Some(copy) = current.crop(current.bounds()) else {
                        return Err(());
                    };
                    current = Arc::new(copy);
                }
                if edit.mark.tool == Tool::Number {
                    number_count += 1;
                }
                edit.mark
                    .styled(Arc::make_mut(&mut current), edit.ink, number_count);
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
            HistoryOp::Modify { idx, before, .. } => {
                if *idx >= next_marks.len() {
                    self.history.push(op);
                    return false;
                }
                next_marks[*idx] = before.clone();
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
            HistoryOp::Modify { idx, before, after } => {
                if idx >= self.marks.len() {
                    self.redo.push(op);
                    return false;
                }
                self.marks[idx] = after;
                if self.rebuild_from(idx).is_err() {
                    self.marks[idx] = before;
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

    pub fn visible(&self) -> Arc<Image> {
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
    use super::super::mark::Stamp;
    use super::super::measure::{constrain_drag, ruler_label, smart_measure_span};
    use super::*;
    use crate::marks::PALETTE;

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

        s.select(Some(0));
        assert!(s.move_selected(40, 0));
        assert_eq!(s.visible().pixel(Point::new(20, 20)), Some(0xf0f0f0));
        assert_eq!(s.visible().pixel(Point::new(60, 20)), Some(0x151925));

        assert!(s.undo());
        assert_eq!(s.visible().pixel(Point::new(20, 20)), Some(0x151925));
        assert_eq!(s.visible().pixel(Point::new(60, 20)), Some(0xf0f0f0));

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
        let stamp = Arc::new(Stamp {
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
        assert!(Arc::ptr_eq(&s.visible(), &s.visible()));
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
        s.marks[0].mark = mark(Tool::Trim, 61, 80);
        assert!(!s.undo());
        assert!(Arc::ptr_eq(&good, &s.visible()));
        assert_eq!(s.count(), 3);
        assert!(!s.can_redo());
    }

    #[test]
    fn modify_duplicate_smart_mask_spotlight_tail_and_axis_flip_work() {
        use super::super::measure::smart_measure_span_axis;

        // 1. Smart Solid Mask computes border median strictly outside interior.
        let mut base = Image::new(80, 80, 0xd8e2ec).unwrap();
        base.fill(Area::new(20, 20, 30, 30), 0xff0000); // secret red interior
        let mut shot = Shot::new(base);
        let mut mask = Mark::simple(Tool::Mask, Point::new(20, 20), Point::new(50, 50));
        mask.match_bg = true;
        assert!(shot.commit(mask, Ink::default()));
        // Interior is completely replaced by border color 0xd8e2ec (0 bits of red remain).
        assert_eq!(shot.visible().pixel(Point::new(35, 35)), Some(0xd8e2ec));
        shot.select(Some(0));
        assert!(shot.selected_is_mask());
        // Resize handle + undo/redo.
        assert!(shot.modify_selected(|m, _| {
            m.apply_handle(Handle::BottomRight, Point::new(60, 60), false);
            true
        }));
        assert_eq!(shot.selected_bounds(), Some(Area::new(20, 20, 40, 40)));
        assert!(shot.undo());
        assert_eq!(shot.selected_bounds(), None);
        assert!(shot.redo());
        shot.select(Some(0));
        assert_eq!(shot.selected_bounds(), Some(Area::new(20, 20, 40, 40)));

        // 2. Duplicate selected & ink modify.
        assert!(shot.duplicate_selected(10, 10));
        assert_eq!(shot.selected(), Some(1));
        assert!(shot.modify_selected(|_, ink| {
            ink.color = PALETTE[2];
            ink.weight = 3;
            true
        }));
        assert_eq!(shot.selected_mark().unwrap().1.color, PALETTE[2]);

        // 3. Spotlight highlight dims pixels outside the highlight box.
        let mut sp = Shot::new(Image::new(80, 80, 0xf0f0f0).unwrap());
        let mut hl = Mark::simple(Tool::Highlight, Point::new(25, 25), Point::new(55, 55));
        hl.spotlight = true;
        assert!(sp.commit(hl, Ink::default()));
        assert_eq!(sp.visible().pixel(Point::new(40, 40)), Some(0xf0f0f0));
        let outer = sp.visible().pixel(Point::new(5, 5)).unwrap();
        assert!(crate::image::luma(outer) < 160);

        // 4. Callout drag-tail renders leader line and moves tail handle.
        let stamp = Arc::new(Stamp {
            w: 16,
            h: 10,
            pixels: vec![0xff006cca; 160],
        });
        let mut cs = Shot::new(Image::new(100, 80, 0xffffff).unwrap());
        assert!(cs.commit(
            Mark::callout_with_tail(
                Point::new(60, 40),
                Some(Point::new(15, 15)),
                "확인",
                Some(stamp)
            ),
            Ink::default()
        ));
        assert_ne!(cs.visible().pixel(Point::new(15, 15)), Some(0xffffff));
        cs.select(Some(0));
        assert_eq!(
            cs.hit_selected_handle(Point::new(15, 15), 8),
            Some(Handle::Tail)
        );

        // 5. Smart ruler axis flip & pre-trim hit detection.
        let mut grid = Image::new(100, 80, 0xffffff).unwrap();
        grid.fill(Area::new(0, 0, 10, 80), 0x111111);
        grid.fill(Area::new(90, 0, 10, 80), 0x111111);
        grid.fill(Area::new(0, 0, 100, 15), 0x111111);
        grid.fill(Area::new(0, 65, 100, 15), 0x111111);
        let (ha, hb) = smart_measure_span_axis(&grid, Point::new(50, 40), Some(false)).unwrap();
        let (va, vb) = smart_measure_span_axis(&grid, Point::new(50, 40), Some(true)).unwrap();
        assert_eq!(ruler_label(ha, hb), "80px");
        assert_eq!(ruler_label(va, vb), "50px");

        let mut trimmed = Shot::new(Image::new(100, 100, 0xffffff).unwrap());
        trimmed.add(Mark::simple(
            Tool::Mask,
            Point::new(30, 30),
            Point::new(50, 50),
        ));
        trimmed.add(Mark::simple(
            Tool::Trim,
            Point::new(10, 10),
            Point::new(90, 90),
        ));
        assert_eq!(trimmed.hit_mark(Point::new(30, 30), 8), None);
        assert!(trimmed.hit_pre_trim_mark(Point::new(30, 30), 8));
    }

    #[test]
    fn checkpoint_oracle_matches_from_scratch_replay_over_500_random_ops() {
        let base = Image::new(96, 72, 0xe8eef4).unwrap();
        let mut shot = Shot::new(base.clone());
        let mut seed = 0x9e3779b97f4a7c15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let tools = [
            Tool::Arrow,
            Tool::Highlight,
            Tool::Marker,
            Tool::Mask,
            Tool::Number,
            Tool::Ruler,
        ];
        for step in 0..500 {
            let (w, h) = shot.size();
            match next() % 10 {
                0..=5 => {
                    let tool = tools[(next() as usize) % tools.len()];
                    let ax = (next() % w.max(1) as u64) as i32;
                    let ay = (next() % h.max(1) as u64) as i32;
                    let bx = (next() % w.max(1) as u64) as i32;
                    let by = (next() % h.max(1) as u64) as i32;
                    let ink = Ink {
                        color: PALETTE[(next() as usize) % PALETTE.len()],
                        weight: (next() % 3) as i32 + 1,
                    };
                    shot.commit(
                        Mark::simple(tool, Point::new(ax, ay), Point::new(bx, by)),
                        ink,
                    );
                }
                6 => {
                    if !shot.marks.is_empty() {
                        let start = shot.editable_start();
                        if start < shot.marks.len() {
                            let idx = start + (next() as usize) % (shot.marks.len() - start);
                            shot.select(Some(idx));
                            let dx = (next() % 9) as i32 - 4;
                            let dy = (next() % 9) as i32 - 4;
                            let coalesce = (next() & 1) == 0;
                            let _ = shot.move_selected_with_coalesce(dx, dy, coalesce);
                        }
                    }
                }
                7 => {
                    if !shot.marks.is_empty() {
                        let start = shot.editable_start();
                        if start < shot.marks.len() {
                            let idx = start + (next() as usize) % (shot.marks.len() - start);
                            shot.select(Some(idx));
                            let _ = shot.delete_selected();
                        }
                    }
                }
                8 => {
                    let _ = shot.undo();
                }
                _ => {
                    let _ = shot.redo();
                }
            }
            // Occasionally verify bit-exact equivalence against full from-scratch replay.
            if step % 17 == 0 || step == 499 {
                let mut oracle = base.clone();
                let mut num = 0usize;
                for edit in &shot.marks {
                    if edit.mark.tool == Tool::Trim {
                        oracle = oracle.crop(Area::span(edit.mark.a, edit.mark.b)).unwrap();
                    } else {
                        if edit.mark.tool == Tool::Number {
                            num += 1;
                        }
                        edit.mark.styled(&mut oracle, edit.ink, num);
                    }
                }
                let actual = shot.visible();
                assert_eq!(actual.bounds(), oracle.bounds(), "step {step} bounds");
                assert_eq!(actual.pixels, oracle.pixels, "step {step} pixels");
            }
        }
    }
}
