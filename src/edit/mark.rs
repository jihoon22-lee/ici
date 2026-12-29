use super::measure::ruler_label;
use crate::canvas::Canvas;
use crate::image::{Area, Image, Point};
use crate::marks::Ink;
use std::sync::Arc;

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
/// text composites identically across preview, undo/redo, move, and PNG.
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
    pub label: Option<Arc<str>>,
    pub stamp: Option<Arc<Stamp>>,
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

    pub fn callout(at: Point, label: impl Into<Arc<str>>, stamp: Option<Arc<Stamp>>) -> Self {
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
                if self.tool == Tool::Highlight {
                    let outline = crate::marks::outline_for(ink.color);
                    let outer = Area::new(r.x - 1, r.y - 1, r.w + 2, r.h + 2);
                    c.stroke_rounded_rect(outer, radius + 1.0, stroke as f32 + 2.4, outline, 230);
                }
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
                let outline = crate::marks::outline_for(ink.color);
                Canvas::from_image(img).draw_arrow(
                    self.a,
                    self.b,
                    stroke as f32,
                    ink.color,
                    outline,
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
                    } else if scale.is_finite() && scale > 0.0 {
                        let dst_w = (st.w as f64 * scale).round().clamp(1.0, 32768.0) as i32;
                        let dst_h = (st.h as f64 * scale).round().clamp(1.0, 32768.0) as i32;
                        c.blit_argb_scaled(self.a, st.w, st.h, &st.pixels, dst_w, dst_h);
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
