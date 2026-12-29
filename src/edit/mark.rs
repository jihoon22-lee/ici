use super::measure::{constrain_drag, ruler_label};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Start,
    End,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Tail,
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
    /// Optional target anchor point for drag-tail callouts (pointer from `tail` to pill `a`).
    pub tail: Option<Point>,
    /// Smart Solid Mask: fills interior with a single opaque constant computed strictly
    /// from the 1px outer border median (0 bits of interior pixels ever retained).
    pub match_bg: bool,
    /// Spotlight Focus Dim for `Tool::Highlight`: dims area outside the highlight box.
    pub spotlight: bool,
}

/// Sample the 1px perimeter strictly outside `r` and compute channel-wise median RGB.
/// Never reads a single pixel inside `r`, keeping redaction mathematically irreversible.
pub fn compute_border_median(img: &Image, r: Area) -> u32 {
    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    let mut push = |x: i32, y: i32| {
        if let Some(rgb) = img.pixel(Point::new(x, y)) {
            rs.push(((rgb >> 16) & 0xff) as u8);
            gs.push(((rgb >> 8) & 0xff) as u8);
            bs.push((rgb & 0xff) as u8);
        }
    };
    let step_x = (r.w / 48).max(1);
    let step_y = (r.h / 48).max(1);
    let top_y = r.y - 1;
    let bot_y = r.bottom();
    for x in (r.x..r.right()).step_by(step_x as usize) {
        if top_y >= 0 {
            push(x, top_y);
        }
        if bot_y < img.h {
            push(x, bot_y);
        }
    }
    let left_x = r.x - 1;
    let right_x = r.right();
    for y in (r.y..r.bottom()).step_by(step_y as usize) {
        if left_x >= 0 {
            push(left_x, y);
        }
        if right_x < img.w {
            push(right_x, y);
        }
    }
    if rs.is_empty() {
        return crate::theme::MASK_DARK;
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    (u32::from(rs[mid]) << 16) | (u32::from(gs[mid]) << 8) | u32::from(bs[mid])
}

impl Mark {
    pub fn simple(tool: Tool, a: Point, b: Point) -> Self {
        Self {
            tool,
            a,
            b,
            label: None,
            stamp: None,
            tail: None,
            match_bg: false,
            spotlight: false,
        }
    }

    pub fn callout(at: Point, label: impl Into<Arc<str>>, stamp: Option<Arc<Stamp>>) -> Self {
        Self {
            tool: Tool::Callout,
            a: at,
            b: at,
            label: Some(label.into()),
            stamp,
            tail: None,
            match_bg: false,
            spotlight: false,
        }
    }

    pub fn callout_with_tail(
        at: Point,
        tail: Option<Point>,
        label: impl Into<Arc<str>>,
        stamp: Option<Arc<Stamp>>,
    ) -> Self {
        Self {
            tool: Tool::Callout,
            a: at,
            b: at,
            label: Some(label.into()),
            stamp,
            tail,
            match_bg: false,
            spotlight: false,
        }
    }

    pub fn translate(&mut self, dx: i32, dy: i32) {
        self.a.x += dx;
        self.a.y += dy;
        self.b.x += dx;
        self.b.y += dy;
        if let Some(t) = &mut self.tail {
            t.x += dx;
            t.y += dy;
        }
    }

    pub fn pill_rect(&self, source_edge: i32) -> Area {
        let _ = source_edge;
        if let Some(st) = &self.stamp {
            Area::new(self.a.x, self.a.y, st.w, st.h)
        } else {
            let w = (self.label.as_deref().map_or(4, str::len) as i32 * 10 + 24).max(48);
            Area::new(self.a.x, self.a.y, w, 30)
        }
    }

    pub fn bounds(&self, source_edge: i32) -> Area {
        let unit = ((source_edge + 500) / 550).clamp(2, 8);
        match self.tool {
            Tool::Number => {
                let rad = (unit * 8).max(8) + 2;
                Area::new(self.a.x - rad, self.a.y - rad, rad * 2, rad * 2)
            }
            Tool::Callout => {
                let pill = self.pill_rect(source_edge);
                if let Some(t) = self.tail {
                    let x0 = pill.x.min(t.x);
                    let y0 = pill.y.min(t.y);
                    let x1 = pill.right().max(t.x + 1);
                    let y1 = pill.bottom().max(t.y + 1);
                    Area::new(x0, y0, (x1 - x0).max(1), (y1 - y0).max(1))
                } else {
                    pill
                }
            }
            _ => {
                let r = Area::span(self.a, self.b);
                Area::new(r.x, r.y, r.w.max(1), r.h.max(1))
            }
        }
    }

    pub fn handles(&self, _source_edge: i32) -> Vec<(Handle, Point)> {
        match self.tool {
            Tool::Arrow | Tool::Marker | Tool::Ruler => {
                vec![(Handle::Start, self.a), (Handle::End, self.b)]
            }
            Tool::Highlight | Tool::Mask => {
                let r = Area::span(self.a, self.b);
                vec![
                    (Handle::TopLeft, Point::new(r.x, r.y)),
                    (Handle::TopRight, Point::new(r.right(), r.y)),
                    (Handle::BottomLeft, Point::new(r.x, r.bottom())),
                    (Handle::BottomRight, Point::new(r.right(), r.bottom())),
                ]
            }
            Tool::Callout => self
                .tail
                .map(|t| vec![(Handle::Tail, t)])
                .unwrap_or_default(),
            _ => vec![],
        }
    }

    pub fn apply_handle(&mut self, handle: Handle, p: Point, shift: bool) {
        match (self.tool, handle) {
            (Tool::Arrow | Tool::Marker | Tool::Ruler, Handle::Start) => {
                self.a = if shift {
                    constrain_drag(self.tool, self.b, p)
                } else {
                    p
                };
            }
            (Tool::Arrow | Tool::Marker | Tool::Ruler, Handle::End) => {
                self.b = if shift {
                    constrain_drag(self.tool, self.a, p)
                } else {
                    p
                };
            }
            (Tool::Highlight | Tool::Mask, h) => {
                let r = Area::span(self.a, self.b);
                let anchor = match h {
                    Handle::TopLeft => Point::new(r.right(), r.bottom()),
                    Handle::TopRight => Point::new(r.x, r.bottom()),
                    Handle::BottomLeft => Point::new(r.right(), r.y),
                    Handle::BottomRight => Point::new(r.x, r.y),
                    _ => return,
                };
                let target = if shift {
                    constrain_drag(self.tool, anchor, p)
                } else {
                    p
                };
                self.a = anchor;
                self.b = target;
            }
            (Tool::Callout, Handle::Tail) => {
                self.tail = Some(p);
            }
            _ => {}
        }
    }

    pub fn hit_test(&self, p: Point, source_edge: i32, tolerance: i32) -> bool {
        self.hit_test_styled(p, source_edge, tolerance, 1)
    }

    pub fn hit_test_styled(
        &self,
        p: Point,
        source_edge: i32,
        tolerance: i32,
        ink_weight: i32,
    ) -> bool {
        let stroke = ((source_edge + 180) / 220).clamp(3, 14) * ink_weight.clamp(1, 3);
        let tol = tolerance.max(6) + stroke / 2;
        match self.tool {
            Tool::Arrow | Tool::Marker | Tool::Ruler => {
                let extra = if self.tool == Tool::Marker {
                    (stroke as f64) * 1.1
                } else {
                    6.0
                };
                point_to_segment_dist(p, self.a, self.b) <= (tol as f64 + extra)
            }
            Tool::Number => {
                let unit = ((source_edge + 500) / 550).clamp(2, 8);
                let rad = (unit * 8).max(8) as f64;
                let dx = (p.x - self.a.x) as f64;
                let dy = (p.y - self.a.y) as f64;
                dx.hypot(dy) <= rad + tol as f64
            }
            Tool::Callout => {
                let pill = self.pill_rect(source_edge);
                let expanded = Area::new(
                    pill.x - tol,
                    pill.y - tol,
                    pill.w + tol * 2,
                    pill.h + tol * 2,
                );
                if expanded.contains(p) {
                    return true;
                }
                if let Some(t) = self.tail {
                    let cx = Point::new(pill.x + pill.w / 2, pill.y + pill.h / 2);
                    return point_to_segment_dist(p, t, cx) <= (tol as f64 + 6.0);
                }
                false
            }
            Tool::Mask => {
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
            Tool::Mask => {
                let fill = if self.match_bg {
                    compute_border_median(img, r)
                } else {
                    crate::theme::MASK_DARK
                };
                img.fill(r, fill);
            }
            Tool::Number => {
                let unit = scaled(((source_edge + 500) / 550).clamp(2, 8)) as f32;
                Canvas::from_image(img).draw_badge(self.a, number, ink.color, unit);
            }
            Tool::Highlight | Tool::Trim => {
                let mut c = Canvas::from_image(img);
                if self.tool == Tool::Highlight && self.spotlight {
                    c.fill_outside_dim(r, 115);
                }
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
                let ruler_scale = ((source_edge as f64 / 900.0) * scale).clamp(0.85, 3.0) as f32;
                let dx = (self.b.x - self.a.x).abs();
                let dy = (self.b.y - self.a.y).abs();
                if self.label.is_none() && dx > 8 && dy > 8 {
                    Canvas::from_image(img).draw_orthogonal_ruler(
                        self.a,
                        self.b,
                        ink.color,
                        ruler_scale,
                    );
                } else {
                    let label = self
                        .label
                        .as_deref()
                        .map(str::to_string)
                        .unwrap_or_else(|| ruler_label(self.a, self.b));
                    Canvas::from_image(img).draw_ruler(
                        self.a,
                        self.b,
                        &label,
                        ink.color,
                        ruler_scale,
                    );
                }
            }
            Tool::Callout => {
                let mut c = Canvas::from_image(img);
                let pill_rect = if let Some(st) = &self.stamp {
                    let dst_w = if (scale - 1.0).abs() < 0.05 {
                        st.w
                    } else {
                        (st.w as f64 * scale).round().clamp(1.0, 32768.0) as i32
                    };
                    let dst_h = if (scale - 1.0).abs() < 0.05 {
                        st.h
                    } else {
                        (st.h as f64 * scale).round().clamp(1.0, 32768.0) as i32
                    };
                    Area::new(self.a.x, self.a.y, dst_w, dst_h)
                } else {
                    let b = self.pill_rect(source_edge);
                    let w = ((b.w as f64 * scale).round() as i32).max(16);
                    let h = ((b.h as f64 * scale).round() as i32).max(14);
                    Area::new(self.a.x, self.a.y, w, h)
                };
                if let Some(target) = self.tail {
                    let outline = crate::marks::outline_for(ink.color);
                    c.draw_callout_tail(target, pill_rect, stroke as f32, ink.color, outline);
                }
                if let Some(st) = &self.stamp {
                    if (scale - 1.0).abs() < 0.05 {
                        c.blit_argb(self.a, st.w, st.h, &st.pixels);
                    } else if scale.is_finite() && scale > 0.0 {
                        c.blit_argb_scaled(
                            self.a,
                            st.w,
                            st.h,
                            &st.pixels,
                            pill_rect.w,
                            pill_rect.h,
                        );
                    }
                } else {
                    c.fill_rounded_rect(pill_rect, 8.0, ink.color, 240);
                    c.stroke_rounded_rect(
                        pill_rect,
                        8.0,
                        1.5,
                        crate::marks::outline_for(ink.color),
                        220,
                    );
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
