use crate::image::{Area, Image, Point};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Arrow,
    Highlight,
    Mask,
}
#[derive(Clone, Copy)]
pub struct Mark {
    pub tool: Tool,
    pub a: Point,
    pub b: Point,
}
impl Mark {
    pub fn draw(self, img: &mut Image) {
        let r = Area::span(self.a, self.b);
        let stroke = ((img.w.max(img.h) + 180) / 220).clamp(3, 14);
        const ORANGE: u32 = 0xff4d20;
        match self.tool {
            Tool::Mask => img.fill(r, 0x151925),
            Tool::Highlight => {
                for part in [
                    Area::new(r.x, r.y, r.w, stroke),
                    Area::new(r.x, r.bottom() - stroke, r.w, stroke),
                    Area::new(r.x, r.y, stroke, r.h),
                    Area::new(r.right() - stroke, r.y, stroke, r.h),
                ] {
                    img.fill(part, ORANGE)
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
                for (size, c) in [(stroke + 3, 0xffffff), (stroke, ORANGE)] {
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
    for i in 0..=n {
        img.fill(
            Area::new(
                a.x + dx * i / n - size / 2,
                a.y + dy * i / n - size / 2,
                size,
                size,
            ),
            color,
        )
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

pub struct Shot {
    src: Image,
    marks: Vec<Mark>,
    pub note: String,
}
impl Shot {
    pub fn new(src: Image) -> Self {
        Self {
            src,
            marks: Vec::new(),
            note: String::new(),
        }
    }
    pub fn size(&self) -> (i32, i32) {
        (self.src.w, self.src.h)
    }
    pub fn add(&mut self, m: Mark) {
        let r = Area::span(m.a, m.b);
        if (m.tool == Tool::Arrow && r.w.max(r.h) > 2) || (r.w > 0 && r.h > 0) {
            self.marks.push(m)
        }
    }
    pub fn undo(&mut self) {
        self.marks.pop();
    }
    pub fn render(&self, drag: Option<Mark>) -> Image {
        let mut out = self.src.clone();
        for m in self.marks.iter().copied().chain(drag) {
            m.draw(&mut out)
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
