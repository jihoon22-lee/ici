//! Minimal anti-aliased 14-18px UI glyph icons for floating toolbar buttons.
use super::Canvas;
use crate::image::Area;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Move,
    Arrow,
    Highlight,
    Marker,
    Mask,
    Number,
    Callout,
    Ruler,
    Trim,
    Undo,
    Redo,
    Copy,
    Ocr,
    Pin,
    Note,
    Reference,
    Save,
    Inspect,
    Swap,
    Close,
    Back,
    Accept,
    Split,
    Onion,
    Flicker,
    Align,
    StackLayout,
    Diff,
    Tolerance,
    Text,
    Boost,
    Zoom,
    Pipette,
    Help,
}

impl<'a> Canvas<'a> {
    /// Minimal anti-aliased 14-18px UI glyph icons for floating toolbar buttons.
    pub fn draw_icon(&mut self, icon: Icon, area: Area, rgb: u32) {
        let s = area.w.min(area.h) as f32;
        if s < 6.0 {
            return;
        }
        let ox = area.x as f32 + (area.w as f32 - s) * 0.5;
        let oy = area.y as f32 + (area.h as f32 - s) * 0.5;
        let pt = |u: f32, v: f32| (ox + u * s, oy + v * s);
        let r = (s * 0.052).clamp(0.65, 1.4);
        let stroke_w = (r * 2.0).max(1.25);
        let seg = |c: &mut Self, u0: f32, v0: f32, u1: f32, v1: f32| {
            c.stroke_capsule(pt(u0, v0), pt(u1, v1), r, rgb, 255);
        };
        match icon {
            Icon::Move => {
                seg(self, 0.22, 0.16, 0.28, 0.78);
                seg(self, 0.22, 0.16, 0.74, 0.52);
                seg(self, 0.74, 0.52, 0.46, 0.56);
                seg(self, 0.46, 0.56, 0.28, 0.78);
                seg(self, 0.48, 0.58, 0.68, 0.84);
            }
            Icon::Arrow => {
                seg(self, 0.20, 0.80, 0.80, 0.20);
                seg(self, 0.42, 0.20, 0.80, 0.20);
                seg(self, 0.80, 0.20, 0.80, 0.58);
            }
            Icon::Marker => {
                seg(self, 0.20, 0.76, 0.64, 0.22);
                seg(self, 0.36, 0.78, 0.80, 0.26);
                seg(self, 0.20, 0.76, 0.36, 0.78);
                seg(self, 0.64, 0.22, 0.80, 0.26);
                seg(self, 0.16, 0.86, 0.54, 0.86);
            }
            Icon::Callout => {
                // Open-bottom speech bubble with integrated pointer tail.
                seg(self, 0.20, 0.18, 0.80, 0.18);
                seg(self, 0.80, 0.18, 0.80, 0.64);
                seg(self, 0.80, 0.64, 0.46, 0.64);
                seg(self, 0.46, 0.64, 0.24, 0.84);
                seg(self, 0.24, 0.84, 0.28, 0.64);
                seg(self, 0.28, 0.64, 0.20, 0.64);
                seg(self, 0.20, 0.64, 0.20, 0.18);
                seg(self, 0.34, 0.41, 0.66, 0.41);
            }
            Icon::Ruler => {
                seg(self, 0.18, 0.78, 0.82, 0.18);
                seg(self, 0.14, 0.68, 0.28, 0.82);
                seg(self, 0.72, 0.14, 0.86, 0.28);
                seg(self, 0.44, 0.46, 0.52, 0.54);
            }
            Icon::Highlight => {
                let inset = (s * 0.16).round() as i32;
                let box_r = Area::new(
                    ox.round() as i32 + inset,
                    oy.round() as i32 + inset,
                    (s.round() as i32 - inset * 2).max(4),
                    (s.round() as i32 - inset * 2).max(4),
                );
                self.stroke_rounded_rect(box_r, s * 0.15, stroke_w, rgb, 255);
            }
            Icon::Mask => {
                // Hatched redaction box (clearly reads as redact/conceal rather than solid square).
                let inset = (s * 0.16).round() as i32;
                let box_r = Area::new(
                    ox.round() as i32 + inset,
                    oy.round() as i32 + inset,
                    (s.round() as i32 - inset * 2).max(4),
                    (s.round() as i32 - inset * 2).max(4),
                );
                self.stroke_rounded_rect(box_r, s * 0.14, stroke_w, rgb, 255);
                seg(self, 0.24, 0.56, 0.56, 0.24);
                seg(self, 0.26, 0.76, 0.76, 0.26);
                seg(self, 0.46, 0.76, 0.76, 0.46);
            }
            Icon::Number => {
                let c = pt(0.50, 0.50);
                self.stroke_circle(c.0, c.1, s * 0.36, stroke_w, rgb, 255);
                seg(self, 0.50, 0.33, 0.50, 0.67);
                seg(self, 0.41, 0.41, 0.50, 0.33);
            }
            Icon::Trim => {
                seg(self, 0.30, 0.15, 0.30, 0.70);
                seg(self, 0.30, 0.70, 0.85, 0.70);
                seg(self, 0.15, 0.30, 0.70, 0.30);
                seg(self, 0.70, 0.30, 0.70, 0.85);
            }
            Icon::Undo => {
                seg(self, 0.24, 0.42, 0.68, 0.42);
                seg(self, 0.24, 0.42, 0.42, 0.24);
                seg(self, 0.24, 0.42, 0.42, 0.60);
                seg(self, 0.68, 0.42, 0.78, 0.55);
                seg(self, 0.78, 0.55, 0.68, 0.72);
                seg(self, 0.68, 0.72, 0.46, 0.72);
            }
            Icon::Redo => {
                seg(self, 0.76, 0.42, 0.32, 0.42);
                seg(self, 0.76, 0.42, 0.58, 0.24);
                seg(self, 0.76, 0.42, 0.58, 0.60);
                seg(self, 0.32, 0.42, 0.22, 0.55);
                seg(self, 0.22, 0.55, 0.32, 0.72);
                seg(self, 0.32, 0.72, 0.54, 0.72);
            }
            Icon::Copy => {
                let b1 = Area::new(
                    (ox + s * 0.34).round() as i32,
                    (oy + s * 0.30).round() as i32,
                    (s * 0.48).round().max(4.0) as i32,
                    (s * 0.54).round().max(4.0) as i32,
                );
                self.stroke_rounded_rect(b1, s * 0.10, stroke_w, rgb, 255);
                seg(self, 0.20, 0.66, 0.20, 0.20);
                seg(self, 0.20, 0.20, 0.62, 0.20);
            }
            Icon::Ocr => {
                seg(self, 0.22, 0.26, 0.78, 0.26);
                seg(self, 0.50, 0.26, 0.50, 0.78);
                seg(self, 0.36, 0.78, 0.64, 0.78);
            }
            Icon::Pin => {
                seg(self, 0.34, 0.22, 0.66, 0.22);
                seg(self, 0.40, 0.22, 0.36, 0.52);
                seg(self, 0.60, 0.22, 0.64, 0.52);
                seg(self, 0.26, 0.54, 0.74, 0.54);
                seg(self, 0.50, 0.54, 0.50, 0.84);
            }
            Icon::Note => {
                let box_r = Area::new(
                    (ox + s * 0.16).round() as i32,
                    (oy + s * 0.16).round() as i32,
                    (s * 0.68).round().max(5.0) as i32,
                    (s * 0.68).round().max(5.0) as i32,
                );
                self.stroke_rounded_rect(box_r, s * 0.12, stroke_w, rgb, 255);
                seg(self, 0.32, 0.38, 0.68, 0.38);
                seg(self, 0.32, 0.60, 0.58, 0.60);
            }
            Icon::Reference => {
                seg(self, 0.20, 0.24, 0.46, 0.24);
                seg(self, 0.20, 0.24, 0.20, 0.76);
                seg(self, 0.20, 0.76, 0.46, 0.76);
                seg(self, 0.46, 0.24, 0.46, 0.76);
                seg(self, 0.70, 0.34, 0.70, 0.66);
                seg(self, 0.54, 0.50, 0.86, 0.50);
            }
            Icon::Save => {
                seg(self, 0.50, 0.20, 0.50, 0.62);
                seg(self, 0.33, 0.46, 0.50, 0.64);
                seg(self, 0.67, 0.46, 0.50, 0.64);
                seg(self, 0.22, 0.78, 0.78, 0.78);
            }
            Icon::Inspect | Icon::Split => {
                seg(self, 0.50, 0.14, 0.50, 0.86);
                seg(self, 0.34, 0.38, 0.20, 0.50);
                seg(self, 0.20, 0.50, 0.34, 0.62);
                seg(self, 0.66, 0.38, 0.80, 0.50);
                seg(self, 0.80, 0.50, 0.66, 0.62);
            }
            Icon::Swap => {
                seg(self, 0.22, 0.36, 0.76, 0.36);
                seg(self, 0.60, 0.22, 0.76, 0.36);
                seg(self, 0.78, 0.64, 0.24, 0.64);
                seg(self, 0.40, 0.78, 0.24, 0.64);
            }
            Icon::Close => {
                seg(self, 0.26, 0.26, 0.74, 0.74);
                seg(self, 0.74, 0.26, 0.26, 0.74);
            }
            Icon::Back => {
                seg(self, 0.76, 0.50, 0.26, 0.50);
                seg(self, 0.46, 0.30, 0.26, 0.50);
                seg(self, 0.46, 0.70, 0.26, 0.50);
            }
            Icon::Accept => {
                seg(self, 0.22, 0.52, 0.42, 0.72);
                seg(self, 0.42, 0.72, 0.78, 0.28);
            }
            Icon::Onion => {
                let c1 = pt(0.38, 0.44);
                let c2 = pt(0.62, 0.56);
                self.stroke_circle(c1.0, c1.1, s * 0.24, stroke_w, rgb, 255);
                self.stroke_circle(c2.0, c2.1, s * 0.24, stroke_w, rgb, 255);
            }
            Icon::Flicker => {
                seg(self, 0.20, 0.30, 0.62, 0.30);
                seg(self, 0.20, 0.30, 0.20, 0.72);
                seg(self, 0.20, 0.72, 0.62, 0.72);
                seg(self, 0.62, 0.30, 0.62, 0.72);
                seg(self, 0.40, 0.18, 0.82, 0.18);
                seg(self, 0.82, 0.18, 0.82, 0.60);
            }
            Icon::Align => {
                seg(self, 0.50, 0.14, 0.50, 0.86);
                seg(self, 0.14, 0.50, 0.86, 0.50);
                let c = pt(0.50, 0.50);
                self.stroke_circle(c.0, c.1, s * 0.20, stroke_w, rgb, 255);
            }
            Icon::StackLayout => {
                let b1 = Area::new(
                    (ox + s * 0.14).round() as i32,
                    (oy + s * 0.12).round() as i32,
                    (s * 0.72).round().max(5.0) as i32,
                    (s * 0.34).round().max(5.0) as i32,
                );
                let b2 = Area::new(
                    (ox + s * 0.14).round() as i32,
                    (oy + s * 0.54).round() as i32,
                    (s * 0.72).round().max(5.0) as i32,
                    (s * 0.34).round().max(5.0) as i32,
                );
                self.stroke_rounded_rect(b1, s * 0.08, stroke_w, rgb, 255);
                self.stroke_rounded_rect(b2, s * 0.08, stroke_w, rgb, 255);
            }
            Icon::Diff => {
                let c = pt(0.50, 0.50);
                self.stroke_circle(c.0, c.1, s * 0.32, stroke_w, rgb, 255);
                self.fill_circle(c.0, c.1, s * 0.13, rgb, 255);
            }
            Icon::Tolerance => {
                seg(self, 0.20, 0.36, 0.80, 0.36);
                seg(self, 0.20, 0.64, 0.80, 0.64);
                let c1 = pt(0.38, 0.36);
                let c2 = pt(0.64, 0.64);
                self.fill_circle(c1.0, c1.1, s * 0.11, rgb, 255);
                self.fill_circle(c2.0, c2.1, s * 0.11, rgb, 255);
            }
            Icon::Text => {
                seg(self, 0.22, 0.30, 0.78, 0.30);
                seg(self, 0.22, 0.50, 0.72, 0.50);
                seg(self, 0.22, 0.70, 0.56, 0.70);
            }
            Icon::Boost => {
                // Four-point crisp sparkle for 2x enhance.
                seg(self, 0.50, 0.16, 0.50, 0.84);
                seg(self, 0.16, 0.50, 0.84, 0.50);
                seg(self, 0.50, 0.34, 0.66, 0.50);
                seg(self, 0.66, 0.50, 0.50, 0.66);
                seg(self, 0.50, 0.66, 0.34, 0.50);
                seg(self, 0.34, 0.50, 0.50, 0.34);
            }
            Icon::Zoom => {
                let c = pt(0.44, 0.44);
                self.stroke_circle(c.0, c.1, s * 0.24, stroke_w, rgb, 255);
                seg(self, 0.62, 0.62, 0.82, 0.82);
            }
            Icon::Pipette => {
                seg(self, 0.24, 0.76, 0.64, 0.36);
                seg(self, 0.56, 0.28, 0.72, 0.44);
                seg(self, 0.64, 0.36, 0.76, 0.24);
            }
            Icon::Help => {
                let c = pt(0.50, 0.50);
                self.stroke_circle(c.0, c.1, s * 0.38, stroke_w, rgb, 255);
                seg(self, 0.40, 0.36, 0.46, 0.30);
                seg(self, 0.46, 0.30, 0.56, 0.30);
                seg(self, 0.56, 0.30, 0.60, 0.38);
                seg(self, 0.60, 0.38, 0.50, 0.48);
                seg(self, 0.50, 0.48, 0.50, 0.55);
                let dot = pt(0.50, 0.68);
                self.fill_circle(dot.0, dot.1, r * 1.15, rgb, 255);
            }
        }
    }
}
