use crate::image::{Area, Image, Point};
use crate::marks::{Ink, badge};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Arrow,
    Highlight,
    Mask,
    Number,
    Trim,
}
#[derive(Clone, Copy)]
pub struct Mark {
    pub tool: Tool,
    pub a: Point,
    pub b: Point,
}
impl Mark {
    pub fn draw(self, img: &mut Image) {
        self.styled(img, Ink::default(), 1)
    }
    pub fn styled(self, img: &mut Image, ink: Ink, number: usize) {
        self.at_scale(img, ink, number, img.w.max(img.h), 1.)
    }
    /// Scale ink from the source, even when viewing a zoomed-in crop.
    pub fn at_scale(self, img: &mut Image, ink: Ink, number: usize, source_edge: i32, scale: f64) {
        let r = Area::span(self.a, self.b);
        let scaled = |n: i32| ((n as f64 * scale).round() as i32).clamp(1, 1024);
        let stroke = scaled(((source_edge + 180) / 220).clamp(3, 14) * ink.weight.clamp(1, 3));

        match self.tool {
            Tool::Mask => img.fill(r, 0x151925),
            Tool::Number => badge(
                img,
                self.a,
                number,
                ink.color,
                scaled(((source_edge + 500) / 550).clamp(2, 8)),
            ),
            Tool::Highlight | Tool::Trim => {
                for part in [
                    Area::new(r.x, r.y, r.w, stroke),
                    Area::new(r.x, r.bottom() - stroke, r.w, stroke),
                    Area::new(r.x, r.y, stroke, r.h),
                    Area::new(r.right() - stroke, r.y, stroke, r.h),
                ] {
                    img.fill(part, ink.color)
                }
            }
            Tool::Arrow => {
                let dx = (self.b.x - self.a.x) as f64;
                let dy = (self.b.y - self.a.y) as f64;
                let length = dx.hypot(dy).max(1.);
                let factor = (stroke as f64 * 5.5 / length).min(0.42);
                let head = |side: f64| {
                    Point::new(
                        self.b.x - ((dx + side * dy) * factor) as i32,
                        self.b.y - ((dy - side * dx) * factor) as i32,
                    )
                };
                for (size, c) in [(stroke + scaled(3), 0xffffff), (stroke, ink.color)] {
                    for p in [self.a, head(0.62), head(-0.62)] {
                        line(img, p, self.b, size, c)
                    }
                }
            }
        }
    }
}

fn line(img: &mut Image, a: Point, b: Point, size: i32, color: u32) {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let n = dx.abs().max(dy.abs()).max(1);
    let (x0, y0) = (a.x - size / 2, a.y - size / 2);
    img.fill(Area::new(x0, y0, size, size), color);
    let (mut last_x, mut last_y) = (x0, y0);
    // Each step moves at most one pixel on each axis. Paint only the
    // uncovered edges of the square brush, especially at high zoom.
    for i in 1..=n {
        let (x, y) = (x0 + dx * i / n, y0 + dy * i / n);
        if x != last_x {
            let edge = if x > last_x { x + size - 1 } else { x };
            img.fill(Area::new(edge, y, 1, size), color);
        }
        if y != last_y {
            let edge = if y > last_y { y + size - 1 } else { y };
            img.fill(Area::new(x, edge, size, 1), color);
        }
        (last_x, last_y) = (x, y);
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

#[derive(Clone, Copy)]
struct Edit {
    mark: Mark,
    ink: Ink,
}

pub struct Shot {
    src: Rc<Image>,
    marks: Vec<Edit>,
    redo: Vec<Edit>,
    visible: Option<Rc<Image>>,
    pub note: String,
}
impl Shot {
    pub fn new(src: Image) -> Self {
        Self {
            src: Rc::new(src),
            marks: Vec::new(),
            redo: Vec::new(),
            visible: None,
            note: String::new(),
        }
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
        self.marks.len()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn add(&mut self, mark: Mark) {
        self.commit(mark, Ink::default());
    }
    pub fn commit(&mut self, mark: Mark, ink: Ink) -> bool {
        let r = Area::span(mark.a, mark.b);
        let valid = match mark.tool {
            Tool::Arrow => r.w.max(r.h) > 2,
            Tool::Number => self.next_number() <= 99,
            Tool::Trim => self.visible().bounds().clip(r).is_some() && r != self.visible().bounds(),
            _ => r.w > 0 && r.h > 0,
        };
        if !valid || self.marks.len() >= 300 {
            return false;
        }
        if !self.apply(Edit { mark, ink }) {
            return false;
        }
        self.redo.clear();
        true
    }
    fn apply(&mut self, edit: Edit) -> bool {
        // Work on the last flattened selection. Undo replays the small command
        // list from the selected source, never from an uncropped desktop frame.
        let mut next = self.visible.take().unwrap_or_else(|| self.src.clone());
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
            edit.mark
                .styled(Rc::make_mut(&mut next), edit.ink, self.next_number());
        }
        self.visible = Some(next);
        self.marks.push(edit);
        true
    }
    pub fn undo(&mut self) -> bool {
        let Some((&last, rest)) = self.marks.split_last() else {
            return false;
        };
        // A failed crop during replay must never move later masks to the
        // wrong origin. Keep the last good raster and history until success.
        let mut replay = Self {
            src: self.src.clone(),
            marks: Vec::with_capacity(rest.len()),
            redo: vec![],
            visible: None,
            note: String::new(),
        };
        for &edit in rest {
            if !replay.apply(edit) {
                return false;
            }
        }
        self.visible = replay.visible;
        self.marks.pop();
        self.redo.push(last);
        true
    }
    pub fn redo(&mut self) -> bool {
        if let Some(&e) = self.redo.last()
            && self.apply(e)
        {
            self.redo.pop();
            return true;
        }
        false
    }
    pub fn visible(&self) -> Rc<Image> {
        self.visible.as_ref().unwrap_or(&self.src).clone()
    }
    pub fn render(&self, drag: Option<Mark>) -> Image {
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
    fn brush_edges_match_full_stamps_in_all_directions() {
        for dx in [-23, -7, 0, 7, 23] {
            for dy in [-23, -7, 0, 7, 23] {
                for width in [1, 3, 8, 28] {
                    let mut expected = Image::new(39, 39, 0).unwrap();
                    let mut actual = expected.clone();
                    let a = Point::new(19, 19);
                    let b = Point::new(19 + dx, 19 + dy);
                    let n = dx.abs().max(dy.abs()).max(1);
                    for i in 0..=n {
                        expected.fill(
                            Area::new(
                                a.x + dx * i / n - width / 2,
                                a.y + dy * i / n - width / 2,
                                width,
                                width,
                            ),
                            0xabcdef,
                        );
                    }
                    line(&mut actual, a, b, width, 0xabcdef);
                    assert!(
                        actual.pixels == expected.pixels,
                        "offset {dx}/{dy}, width {width}"
                    );
                }
            }
        }
    }
    #[test]
    fn mask_is_flattened_before_encoding() {
        let mut shot = Shot::new(Image::new(50, 20, 0x00aa00).unwrap());
        shot.add(Mark {
            tool: Tool::Mask,
            a: Point::new(40, 10),
            b: Point::new(3, 4),
        });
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
        for tool in [Tool::Arrow, Tool::Highlight] {
            let img = shot.render(Some(Mark {
                tool,
                a: Point::new(0, 0),
                b: Point::new(50, 20),
            }));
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
}

#[cfg(test)]
mod history_tests {
    use super::*;
    fn mark(tool: Tool, a: i32, b: i32) -> Mark {
        Mark {
            tool,
            a: Point::new(a, a),
            b: Point::new(b, b),
        }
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
        assert_eq!(first.pixel(Point::new(1, 1)), Some(0x005500));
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
