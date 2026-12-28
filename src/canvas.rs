//! Fast, zero-dependency anti-aliased 2D SDF renderer over opaque 0xffRRGGBB buffers.
//! Shared by exported annotations (Image) and the live overlay chrome (Surface).
use crate::image::{Area, Image, Point};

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

pub struct Canvas<'a> {
    pub pixels: &'a mut [u32],
    pub w: i32,
    pub h: i32,
}

#[inline]
pub fn blend_px(dst: u32, src: u32, alpha: u8) -> u32 {
    if alpha == 0 {
        return dst;
    }
    if alpha == 255 {
        return 0xff000000 | (src & 0xffffff);
    }
    let a = u32::from(alpha);
    let inv = 255 - a;
    let sr = (src >> 16) & 0xff;
    let sg = (src >> 8) & 0xff;
    let sb = src & 0xff;
    let dr = (dst >> 16) & 0xff;
    let dg = (dst >> 8) & 0xff;
    let db = dst & 0xff;
    let r = (sr * a + dr * inv + 127) / 255;
    let g = (sg * a + dg * inv + 127) / 255;
    let b = (sb * a + db * inv + 127) / 255;
    0xff000000 | (r << 16) | (g << 8) | b
}

#[inline]
pub fn multiply_tint_px(dst: u32, src: u32, strength: u8) -> u32 {
    let s = u32::from(strength);
    let inv = 255 - s;
    let sr = (src >> 16) & 0xff;
    let sg = (src >> 8) & 0xff;
    let sb = src & 0xff;
    let dr = (dst >> 16) & 0xff;
    let dg = (dst >> 8) & 0xff;
    let db = dst & 0xff;
    // Multiply keeps dark text crisp on light backgrounds; slight additive lift
    // keeps highlights visible on dark themes too.
    let luma = (77 * dr + 150 * dg + 29 * db) >> 8;
    let mix = |d: u32, c: u32| {
        if luma >= 96 {
            let mul = (d * c) / 255;
            (mul * s + d * inv + 127) / 255
        } else {
            let alpha = (s * 2) / 5;
            (c * alpha + d * (255 - alpha) + 127) / 255
        }
    };
    0xff000000 | (mix(dr, sr) << 16) | (mix(dg, sg) << 8) | mix(db, sb)
}

#[inline]
fn cov_alpha(dist: f32, max_alpha: u8) -> u8 {
    let cov = (0.5 - dist).clamp(0.0, 1.0);
    if cov <= 0.0 {
        0
    } else if cov >= 1.0 {
        max_alpha
    } else {
        (cov * f32::from(max_alpha) + 0.5) as u8
    }
}

#[inline(always)]
fn len2d(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

#[inline]
fn rrect_sdf(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    len2d(qx.max(0.0), qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

impl<'a> Canvas<'a> {
    pub fn new(pixels: &'a mut [u32], w: i32, h: i32) -> Self {
        Self { pixels, w, h }
    }

    pub fn from_image(img: &'a mut Image) -> Self {
        Self {
            pixels: &mut img.pixels,
            w: img.w,
            h: img.h,
        }
    }

    #[inline]
    pub fn bounds(&self) -> Area {
        Area::new(0, 0, self.w, self.h)
    }

    #[inline]
    pub fn blend_at(&mut self, x: i32, y: i32, rgb: u32, alpha: u8) {
        if alpha == 0 || x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let idx = (y * self.w + x) as usize;
        self.pixels[idx] = blend_px(self.pixels[idx], rgb, alpha);
    }

    pub fn fill_rect(&mut self, a: Area, rgb: u32, alpha: u8) {
        if alpha == 0 {
            return;
        }
        let Some(r) = self.bounds().clip(a) else {
            return;
        };
        if alpha == 255 {
            let val = 0xff000000 | (rgb & 0xffffff);
            for y in r.y..r.bottom() {
                let at = (y * self.w + r.x) as usize;
                self.pixels[at..at + r.w as usize].fill(val);
            }
        } else {
            for y in r.y..r.bottom() {
                let at = (y * self.w + r.x) as usize;
                for p in &mut self.pixels[at..at + r.w as usize] {
                    *p = blend_px(*p, rgb, alpha);
                }
            }
        }
    }

    /// Anti-aliased rounded rectangle with a fast solid-span interior path.
    pub fn fill_rounded_rect(&mut self, a: Area, radius: f32, rgb: u32, alpha: u8) {
        if alpha == 0 || a.w <= 0 || a.h <= 0 {
            return;
        }
        let r = radius.clamp(0.0, (a.w.min(a.h) as f32) * 0.5);
        if r < 0.5 {
            self.fill_rect(a, rgb, alpha);
            return;
        }
        let Some(clip) = self.bounds().clip(a) else {
            return;
        };
        let cx = a.x as f32 + a.w as f32 * 0.5;
        let cy = a.y as f32 + a.h as f32 * 0.5;
        let hx = a.w as f32 * 0.5;
        let hy = a.h as f32 * 0.5;
        let ri = r.ceil() as i32 + 1;
        let inner_y0 = a.y + ri;
        let inner_y1 = a.bottom() - ri;
        let inner_x0 = (a.x + ri).max(clip.x);
        let inner_x1 = (a.right() - ri).min(clip.right());
        let solid = 0xff000000 | (rgb & 0xffffff);

        for y in clip.y..clip.bottom() {
            if y >= inner_y0 && y < inner_y1 {
                let at = (y * self.w + clip.x) as usize;
                if alpha == 255 {
                    self.pixels[at..at + clip.w as usize].fill(solid);
                } else {
                    for p in &mut self.pixels[at..at + clip.w as usize] {
                        *p = blend_px(*p, rgb, alpha);
                    }
                }
                continue;
            }
            let py = y as f32 + 0.5;
            let row = (y * self.w) as usize;
            let left_end = inner_x0.min(clip.right());
            for x in clip.x..left_end {
                let d = rrect_sdf(x as f32 + 0.5, py, cx, cy, hx, hy, r);
                let a_px = cov_alpha(d, alpha);
                if a_px != 0 {
                    self.pixels[row + x as usize] =
                        blend_px(self.pixels[row + x as usize], rgb, a_px);
                }
            }
            if inner_x0 < inner_x1 {
                let span = &mut self.pixels[row + inner_x0 as usize..row + inner_x1 as usize];
                if alpha == 255 {
                    span.fill(solid);
                } else {
                    for p in span {
                        *p = blend_px(*p, rgb, alpha);
                    }
                }
            }
            let right_start = inner_x1.max(left_end);
            for x in right_start..clip.right() {
                let d = rrect_sdf(x as f32 + 0.5, py, cx, cy, hx, hy, r);
                let a_px = cov_alpha(d, alpha);
                if a_px != 0 {
                    self.pixels[row + x as usize] =
                        blend_px(self.pixels[row + x as usize], rgb, a_px);
                }
            }
        }
    }

    /// Anti-aliased rounded rectangle outline (centered on the inside edge of `a`).
    pub fn stroke_rounded_rect(
        &mut self,
        a: Area,
        radius: f32,
        thickness: f32,
        rgb: u32,
        alpha: u8,
    ) {
        if alpha == 0 || a.w <= 0 || a.h <= 0 || thickness <= 0.0 {
            return;
        }
        let Some(clip) = self.bounds().clip(a) else {
            return;
        };
        let r = radius.clamp(0.0, (a.w.min(a.h) as f32) * 0.5);
        let half_t = thickness * 0.5;
        let cx = a.x as f32 + a.w as f32 * 0.5;
        let cy = a.y as f32 + a.h as f32 * 0.5;
        let hx = (a.w as f32 * 0.5 - half_t).max(0.0);
        let hy = (a.h as f32 * 0.5 - half_t).max(0.0);
        let inner_r = (r - half_t).max(0.0);
        let pad = (thickness.ceil() as i32 + 2).max(2);
        let corner = (r.ceil() as i32 + 1).max(pad);
        let side_x0 = (a.x + pad).min(clip.right());
        let side_x1 = (a.right() - pad).max(clip.x);
        let corner_x0 = (a.x + corner).min(clip.right());
        let corner_x1 = (a.right() - corner).max(clip.x);
        let inner_y0 = a.y + pad;
        let inner_y1 = a.bottom() - pad;
        let mid_y0 = a.y + corner;
        let mid_y1 = a.bottom() - corner;
        let solid = 0xff000000 | (rgb & 0xffffff);

        for y in clip.y..clip.bottom() {
            let py = y as f32 + 0.5;
            let row = (y * self.w) as usize;
            let row_px = &mut self.pixels[row..row + self.w as usize];
            let paint_x = |row_px: &mut [u32], x: i32| {
                let d = rrect_sdf(x as f32 + 0.5, py, cx, cy, hx, hy, inner_r).abs() - half_t;
                let a_px = cov_alpha(d, alpha);
                if a_px != 0 {
                    row_px[x as usize] = blend_px(row_px[x as usize], rgb, a_px);
                }
            };
            if y >= mid_y0 && y < mid_y1 && side_x0 < side_x1 {
                for x in clip.x..side_x0 {
                    paint_x(row_px, x);
                }
                for x in side_x1..clip.right() {
                    paint_x(row_px, x);
                }
            } else if y >= inner_y0 && y < inner_y1 && corner_x0 < corner_x1 {
                for x in clip.x..corner_x0 {
                    paint_x(row_px, x);
                }
                for x in corner_x1..clip.right() {
                    paint_x(row_px, x);
                }
            } else {
                let span_x0 = corner_x0.max(clip.x);
                let span_x1 = corner_x1.min(clip.right());
                for x in clip.x..span_x0 {
                    paint_x(row_px, x);
                }
                if span_x0 < span_x1 {
                    let d_row = ((py - cy).abs() - hy).abs() - half_t;
                    let a_row = cov_alpha(d_row, alpha);
                    if a_row == 255 {
                        row_px[span_x0 as usize..span_x1 as usize].fill(solid);
                    } else if a_row != 0 {
                        for p in &mut row_px[span_x0 as usize..span_x1 as usize] {
                            *p = blend_px(*p, rgb, a_row);
                        }
                    }
                }
                let right_start = span_x1.max(span_x0);
                for x in right_start..clip.right() {
                    paint_x(row_px, x);
                }
            }
        }
    }

    /// Subtle drop shadow drawn only in the perimeter ring outside `a`.
    pub fn soft_shadow(&mut self, a: Area, radius: f32, spread: i32, offset_y: i32, max_alpha: u8) {
        if max_alpha == 0 || spread <= 0 || a.w <= 0 || a.h <= 0 {
            return;
        }
        let target = Area::new(a.x, a.y + offset_y, a.w, a.h);
        let outer = Area::new(
            target.x - spread,
            target.y - spread,
            target.w + spread * 2,
            target.h + spread * 2,
        );
        let Some(clip) = self.bounds().clip(outer) else {
            return;
        };
        let r = radius.clamp(0.0, (target.w.min(target.h) as f32) * 0.5);
        let cx = target.x as f32 + target.w as f32 * 0.5;
        let cy = target.y as f32 + target.h as f32 * 0.5;
        let hx = target.w as f32 * 0.5;
        let hy = target.h as f32 * 0.5;
        let inv = 1.0 / spread as f32;
        let ri = r.ceil() as i32 + 1;
        let occ_x0 = (a.x + ri).max(clip.x);
        let occ_x1 = (a.right() - ri).min(clip.right());
        let occ_y0 = a.y + ri;
        let occ_y1 = a.bottom() - ri;
        let spread_f = spread as f32;
        let max_a = f32::from(max_alpha);

        for y in clip.y..clip.bottom() {
            let py = y as f32 + 0.5;
            let row = (y * self.w) as usize;
            let row_px = &mut self.pixels[row..row + self.w as usize];
            let skip_mid = y >= occ_y0 && y < occ_y1 && occ_x0 < occ_x1;
            let paint_x = |row_px: &mut [u32], x: i32| {
                let d = rrect_sdf(x as f32 + 0.5, py, cx, cy, hx, hy, r);
                if d < spread_f {
                    let t = (1.0 - (d.max(0.0) * inv)).clamp(0.0, 1.0);
                    let alpha = (t * t * max_a + 0.5) as u8;
                    if alpha != 0 {
                        row_px[x as usize] = blend_px(row_px[x as usize], 0x05070c, alpha);
                    }
                }
            };
            if skip_mid {
                for x in clip.x..occ_x0 {
                    paint_x(row_px, x);
                }
                for x in occ_x1..clip.right() {
                    paint_x(row_px, x);
                }
            } else if occ_x0 < occ_x1 {
                for x in clip.x..occ_x0 {
                    paint_x(row_px, x);
                }
                // Straight horizontal shadow band: distance depends only on `py`.
                let d_row = (py - cy).abs() - hy;
                if d_row < spread_f {
                    let t = (1.0 - (d_row.max(0.0) * inv)).clamp(0.0, 1.0);
                    let alpha = (t * t * max_a + 0.5) as u8;
                    if alpha != 0 {
                        for p in &mut row_px[occ_x0 as usize..occ_x1 as usize] {
                            *p = blend_px(*p, 0x05070c, alpha);
                        }
                    }
                }
                for x in occ_x1..clip.right() {
                    paint_x(row_px, x);
                }
            } else {
                for x in clip.x..clip.right() {
                    paint_x(row_px, x);
                }
            }
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, rgb: u32, alpha: u8) {
        if alpha == 0 || radius <= 0.0 {
            return;
        }
        let x0 = ((cx - radius - 1.5).floor() as i32).max(0);
        let y0 = ((cy - radius - 1.5).floor() as i32).max(0);
        let x1 = ((cx + radius + 1.5).ceil() as i32).min(self.w);
        let y1 = ((cy + radius + 1.5).ceil() as i32).min(self.h);
        for y in y0..y1 {
            let dy = (y as f32 + 0.5) - cy;
            let row = (y * self.w) as usize;
            for x in x0..x1 {
                let dx = (x as f32 + 0.5) - cx;
                let d = len2d(dx, dy) - radius;
                let a_px = cov_alpha(d, alpha);
                if a_px != 0 {
                    self.pixels[row + x as usize] =
                        blend_px(self.pixels[row + x as usize], rgb, a_px);
                }
            }
        }
    }

    pub fn stroke_circle(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        thickness: f32,
        rgb: u32,
        alpha: u8,
    ) {
        if alpha == 0 || radius <= 0.0 || thickness <= 0.0 {
            return;
        }
        let half_t = thickness * 0.5;
        let reach = radius + half_t + 1.5;
        let x0 = ((cx - reach).floor() as i32).max(0);
        let y0 = ((cy - reach).floor() as i32).max(0);
        let x1 = ((cx + reach).ceil() as i32).min(self.w);
        let y1 = ((cy + reach).ceil() as i32).min(self.h);
        for y in y0..y1 {
            let dy = (y as f32 + 0.5) - cy;
            let row = (y * self.w) as usize;
            for x in x0..x1 {
                let dx = (x as f32 + 0.5) - cx;
                let d = (len2d(dx, dy) - radius).abs() - half_t;
                let a_px = cov_alpha(d, alpha);
                if a_px != 0 {
                    self.pixels[row + x as usize] =
                        blend_px(self.pixels[row + x as usize], rgb, a_px);
                }
            }
        }
    }

    /// Anti-aliased line segment with rounded caps via exact scanline-clipped SDF.
    pub fn stroke_capsule(
        &mut self,
        a: (f32, f32),
        b: (f32, f32),
        radius: f32,
        rgb: u32,
        alpha: u8,
    ) {
        if alpha == 0 || radius <= 0.0 {
            return;
        }
        let pad = radius + 1.5;
        let x0 = ((a.0.min(b.0) - pad).floor() as i32).max(0);
        let y0 = ((a.1.min(b.1) - pad).floor() as i32).max(0);
        let x1 = ((a.0.max(b.0) + pad).ceil() as i32).min(self.w);
        let y1 = ((a.1.max(b.1) + pad).ceil() as i32).min(self.h);
        let abx = b.0 - a.0;
        let aby = b.1 - a.1;
        let ab_len2 = abx * abx + aby * aby;
        let inv_len2 = if ab_len2 > 1e-6 { 1.0 / ab_len2 } else { 0.0 };
        let inv_aby = (aby.abs() > 1e-3).then(|| 1.0 / aby);
        let outer2 = (radius + 0.5) * (radius + 0.5);
        let inner = (radius - 0.5).max(0.0);
        let inner2 = inner * inner;
        let solid = 0xff000000 | (rgb & 0xffffff);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let (rx0, rx1) = if let Some(inv_y) = inv_aby {
                let t0 = ((py - pad - a.1) * inv_y).clamp(0.0, 1.0);
                let t1 = ((py + pad - a.1) * inv_y).clamp(0.0, 1.0);
                let xa = a.0 + abx * t0;
                let xb = a.0 + abx * t1;
                (
                    ((xa.min(xb) - pad).floor() as i32).max(x0),
                    ((xa.max(xb) + pad).ceil() as i32).min(x1),
                )
            } else {
                (x0, x1)
            };
            let apy = py - a.1;
            let row = (y * self.w) as usize;
            let row_px = &mut self.pixels[row..row + self.w as usize];
            for x in rx0..rx1 {
                let apx = (x as f32 + 0.5) - a.0;
                let t = ((apx * abx + apy * aby) * inv_len2).clamp(0.0, 1.0);
                let dx = apx - abx * t;
                let dy = apy - aby * t;
                let d2 = dx * dx + dy * dy;
                if d2 >= outer2 {
                    continue;
                }
                if d2 <= inner2 {
                    row_px[x as usize] = if alpha == 255 {
                        solid
                    } else {
                        blend_px(row_px[x as usize], rgb, alpha)
                    };
                } else {
                    let a_px = cov_alpha(d2.sqrt() - radius, alpha);
                    if a_px != 0 {
                        row_px[x as usize] = blend_px(row_px[x as usize], rgb, a_px);
                    }
                }
            }
        }
    }

    /// Semi-transparent highlighter stroke that preserves text legibility on both light and dark UIs.
    pub fn stroke_marker(&mut self, a: (f32, f32), b: (f32, f32), radius: f32, rgb: u32) {
        if radius <= 0.0 {
            return;
        }
        let pad = radius + 1.5;
        let x0 = ((a.0.min(b.0) - pad).floor() as i32).max(0);
        let y0 = ((a.1.min(b.1) - pad).floor() as i32).max(0);
        let x1 = ((a.0.max(b.0) + pad).ceil() as i32).min(self.w);
        let y1 = ((a.1.max(b.1) + pad).ceil() as i32).min(self.h);
        let abx = b.0 - a.0;
        let aby = b.1 - a.1;
        let ab_len2 = abx * abx + aby * aby;
        let inv_len2 = if ab_len2 > 1e-6 { 1.0 / ab_len2 } else { 0.0 };
        let inv_aby = (aby.abs() > 1e-3).then(|| 1.0 / aby);
        let outer2 = (radius + 0.5) * (radius + 0.5);
        let inner = (radius - 0.5).max(0.0);
        let inner2 = inner * inner;
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let (rx0, rx1) = if let Some(inv_y) = inv_aby {
                let t0 = ((py - pad - a.1) * inv_y).clamp(0.0, 1.0);
                let t1 = ((py + pad - a.1) * inv_y).clamp(0.0, 1.0);
                let xa = a.0 + abx * t0;
                let xb = a.0 + abx * t1;
                (
                    ((xa.min(xb) - pad).floor() as i32).max(x0),
                    ((xa.max(xb) + pad).ceil() as i32).min(x1),
                )
            } else {
                (x0, x1)
            };
            let apy = py - a.1;
            let row = (y * self.w) as usize;
            let row_px = &mut self.pixels[row..row + self.w as usize];
            for x in rx0..rx1 {
                let apx = (x as f32 + 0.5) - a.0;
                let t = ((apx * abx + apy * aby) * inv_len2).clamp(0.0, 1.0);
                let dx = apx - abx * t;
                let dy = apy - aby * t;
                let d2 = dx * dx + dy * dy;
                if d2 >= outer2 {
                    continue;
                }
                let strength = if d2 <= inner2 {
                    190
                } else {
                    cov_alpha(d2.sqrt() - radius, 190)
                };
                if strength != 0 {
                    let dst = row_px[x as usize];
                    row_px[x as usize] = multiply_tint_px(dst, rgb, strength);
                }
            }
        }
    }

    /// Composite an ARGB (0xAARRGGBB) stamp at top-left `at`.
    pub fn blit_argb(&mut self, at: Point, sw: i32, sh: i32, src: &[u32]) {
        if sw <= 0 || sh <= 0 || src.len() < (sw * sh) as usize {
            return;
        }
        let dst_rect = Area::new(at.x, at.y, sw, sh);
        let Some(clip) = self.bounds().clip(dst_rect) else {
            return;
        };
        for y in clip.y..clip.bottom() {
            let sy = (y - at.y) * sw;
            let dy = y * self.w;
            for x in clip.x..clip.right() {
                let sp = src[(sy + (x - at.x)) as usize];
                let a = (sp >> 24) as u8;
                if a != 0 {
                    let idx = (dy + x) as usize;
                    self.pixels[idx] = blend_px(self.pixels[idx], sp, a);
                }
            }
        }
    }

    /// Draw a technical dimension ruler line with perpendicular end ticks and crisp label pill.
    pub fn draw_ruler(&mut self, a: Point, b: Point, label: &str, color: u32, scale: f32) {
        let ax = a.x as f32 + 0.5;
        let ay = a.y as f32 + 0.5;
        let bx = b.x as f32 + 0.5;
        let by = b.y as f32 + 0.5;
        let dx = bx - ax;
        let dy = by - ay;
        let len = dx.hypot(dy).max(1.0);
        let (nx, ny) = (-dy / len, dx / len);
        let line_r = (scale * 1.1).clamp(1.0, 4.0);
        let tick = (scale * 7.5).clamp(6.0, 24.0);
        // White halo + colored dimension line & end ticks.
        for (rad, rgb) in [(line_r + 1.2, 0xffffff), (line_r, color)] {
            self.stroke_capsule((ax, ay), (bx, by), rad, rgb, 255);
            self.stroke_capsule(
                (ax - nx * tick, ay - ny * tick),
                (ax + nx * tick, ay + ny * tick),
                rad,
                rgb,
                255,
            );
            self.stroke_capsule(
                (bx - nx * tick, by - ny * tick),
                (bx + nx * tick, by + ny * tick),
                rad,
                rgb,
                255,
            );
        }
        // Crisp compact ASCII badge at midpoint (digits, 'x', 'p', '.').
        let glyph_h = (scale * 11.0).clamp(9.0, 28.0);
        let glyph_w = glyph_h * 0.54;
        let gap = glyph_w * 0.30;
        let count = label.chars().count().max(1) as f32;
        let text_w = count * glyph_w + (count - 1.0) * gap;
        let pad_x = (scale * 7.0).clamp(6.0, 18.0);
        let pad_y = (scale * 4.5).clamp(4.0, 12.0);
        let pw = (text_w + pad_x * 2.0).round() as i32;
        let ph = (glyph_h + pad_y * 2.0).round() as i32;
        let mx = ((ax + bx) * 0.5).round() as i32;
        let my = ((ay + by) * 0.5).round() as i32;
        let pill_x = (mx - pw / 2).clamp(2, (self.w - pw - 2).max(2));
        let pill_y = (my - ph / 2).clamp(2, (self.h - ph - 2).max(2));
        let pill = Area::new(pill_x, pill_y, pw, ph);
        let rad = (ph as f32 * 0.45).min(12.0);
        self.soft_shadow(pill, rad, 4, 2, 95);
        self.fill_rounded_rect(pill, rad, 0x14171e, 240);
        self.stroke_rounded_rect(pill, rad, 1.3, color, 255);
        let sx = pill.x as f32 + (pill.w as f32 - text_w) * 0.5;
        let sy = pill.y as f32 + (pill.h as f32 - glyph_h) * 0.5;
        let stroke_r = (glyph_h * 0.085).clamp(0.85, 2.6);
        for (i, ch) in label.chars().enumerate() {
            let ox = sx + i as f32 * (glyph_w + gap);
            draw_vector_char(self, ch, (ox, sy, glyph_w, glyph_h), stroke_r, 0xf4f5f1);
        }
    }

    pub fn draw_arrow(&mut self, a: Point, b: Point, stroke: f32, color: u32, outline: u32) {
        let ax = a.x as f32 + 0.5;
        let ay = a.y as f32 + 0.5;
        let bx = b.x as f32 + 0.5;
        let by = b.y as f32 + 0.5;
        let dx = bx - ax;
        let dy = by - ay;
        let length = dx.hypot(dy).max(1.0);
        let factor = (stroke * 4.4 / length).min(0.42);
        let head = |side: f32| {
            (
                bx - (dx + side * dy) * factor,
                by - (dy - side * dx) * factor,
            )
        };
        let left = head(0.58);
        let right = head(-0.58);
        let r_inner = (stroke * 0.5).max(1.0);
        let r_outer = r_inner + (stroke * 0.28).clamp(1.2, 4.0);
        for (rad, c) in [(r_outer, outline), (r_inner, color)] {
            self.stroke_capsule((ax, ay), (bx, by), rad, c, 255);
            self.stroke_capsule(left, (bx, by), rad, c, 255);
            self.stroke_capsule(right, (bx, by), rad, c, 255);
        }
    }

    /// Anti-aliased numbered badge with smooth vector stroke digits (1..=99).
    pub fn draw_badge(&mut self, at: Point, number: usize, color: u32, unit: f32) {
        let radius = (unit * 8.0).max(8.0);
        let cx = at.x as f32 + 0.5;
        let cy = at.y as f32 + 0.5;
        let border = (unit * 1.1).clamp(1.5, 4.0);
        self.fill_circle(
            cx,
            cy + (unit * 0.6).clamp(1.0, 3.0),
            radius + 0.5,
            0x05070c,
            55,
        );
        self.fill_circle(cx, cy, radius, 0xffffff, 255);
        self.fill_circle(cx, cy, (radius - border).max(2.0), color, 255);

        let digits = number.to_string();
        let ink = if color == crate::marks::PALETTE[4] {
            0x14171e
        } else {
            0xffffff
        };
        let glyph_h = radius * 0.96;
        let glyph_w = glyph_h * 0.56;
        let gap = glyph_w * 0.34;
        let total_w = digits.len() as f32 * glyph_w + (digits.len().saturating_sub(1)) as f32 * gap;
        let start_x = cx - total_w * 0.5;
        let top_y = cy - glyph_h * 0.5;
        let stroke_r = (unit * 0.68).clamp(0.95, 4.5);

        for (i, ch) in digits.bytes().enumerate() {
            let ox = start_x + i as f32 * (glyph_w + gap);
            draw_vector_digit(
                self,
                ch - b'0',
                (ox, top_y, glyph_w, glyph_h),
                stroke_r,
                ink,
            );
        }
    }

    /// Minimal anti-aliased 14-18px UI glyph icons for floating toolbar buttons.
    pub fn draw_icon(&mut self, icon: Icon, area: Area, rgb: u32) {
        let s = area.w.min(area.h) as f32;
        if s < 6.0 {
            return;
        }
        let ox = area.x as f32 + (area.w as f32 - s) * 0.5;
        let oy = area.y as f32 + (area.h as f32 - s) * 0.5;
        let pt = |u: f32, v: f32| (ox + u * s, oy + v * s);
        let r = (s * 0.075).clamp(0.75, 1.8);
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
                let box_r = Area::new(
                    (ox + s * 0.14).round() as i32,
                    (oy + s * 0.16).round() as i32,
                    (s * 0.72).round().max(4.0) as i32,
                    (s * 0.52).round().max(4.0) as i32,
                );
                self.stroke_rounded_rect(box_r, s * 0.14, (r * 1.8).max(1.4), rgb, 255);
                seg(self, 0.32, 0.68, 0.24, 0.86);
                seg(self, 0.24, 0.86, 0.50, 0.68);
                seg(self, 0.32, 0.42, 0.68, 0.42);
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
                self.stroke_rounded_rect(box_r, s * 0.15, (r * 2.0).max(1.5), rgb, 255);
            }
            Icon::Mask => {
                let inset = (s * 0.18).round() as i32;
                let box_r = Area::new(
                    ox.round() as i32 + inset,
                    oy.round() as i32 + inset,
                    (s.round() as i32 - inset * 2).max(4),
                    (s.round() as i32 - inset * 2).max(4),
                );
                self.fill_rounded_rect(box_r, s * 0.15, rgb, 235);
            }
            Icon::Number => {
                let c = pt(0.50, 0.50);
                self.stroke_circle(c.0, c.1, s * 0.36, (r * 1.9).max(1.4), rgb, 255);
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
                self.stroke_rounded_rect(b1, s * 0.10, (r * 1.8).max(1.4), rgb, 255);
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
                    (ox + s * 0.18).round() as i32,
                    (oy + s * 0.18).round() as i32,
                    (s * 0.64).round().max(4.0) as i32,
                    (s * 0.64).round().max(4.0) as i32,
                );
                self.stroke_rounded_rect(box_r, s * 0.12, (r * 1.8).max(1.4), rgb, 255);
                seg(self, 0.32, 0.40, 0.68, 0.40);
                seg(self, 0.32, 0.58, 0.58, 0.58);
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
                let box_r = Area::new(
                    (ox + s * 0.16).round() as i32,
                    (oy + s * 0.20).round() as i32,
                    (s * 0.68).round().max(4.0) as i32,
                    (s * 0.60).round().max(4.0) as i32,
                );
                self.stroke_rounded_rect(box_r, s * 0.10, (r * 1.8).max(1.4), rgb, 255);
                seg(self, 0.50, 0.14, 0.50, 0.86);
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
                self.stroke_circle(c1.0, c1.1, s * 0.24, (r * 1.8).max(1.4), rgb, 255);
                self.stroke_circle(c2.0, c2.1, s * 0.24, (r * 1.8).max(1.4), rgb, 255);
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
                self.stroke_circle(c.0, c.1, s * 0.20, (r * 1.8).max(1.4), rgb, 255);
            }
            Icon::StackLayout => {
                let b1 = Area::new(
                    (ox + s * 0.16).round() as i32,
                    (oy + s * 0.16).round() as i32,
                    (s * 0.68).round().max(4.0) as i32,
                    (s * 0.28).round().max(4.0) as i32,
                );
                let b2 = Area::new(
                    (ox + s * 0.16).round() as i32,
                    (oy + s * 0.56).round() as i32,
                    (s * 0.68).round().max(4.0) as i32,
                    (s * 0.28).round().max(4.0) as i32,
                );
                self.stroke_rounded_rect(b1, s * 0.08, (r * 1.7).max(1.3), rgb, 255);
                self.stroke_rounded_rect(b2, s * 0.08, (r * 1.7).max(1.3), rgb, 255);
            }
            Icon::Diff => {
                let c = pt(0.50, 0.50);
                self.stroke_circle(c.0, c.1, s * 0.32, (r * 1.8).max(1.4), rgb, 255);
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
                seg(self, 0.50, 0.18, 0.50, 0.82);
                seg(self, 0.18, 0.50, 0.82, 0.50);
                seg(self, 0.30, 0.30, 0.70, 0.70);
                seg(self, 0.70, 0.30, 0.30, 0.70);
            }
            Icon::Zoom => {
                let c = pt(0.44, 0.44);
                self.stroke_circle(c.0, c.1, s * 0.24, (r * 1.8).max(1.4), rgb, 255);
                seg(self, 0.62, 0.62, 0.82, 0.82);
            }
            Icon::Pipette => {
                seg(self, 0.24, 0.76, 0.64, 0.36);
                seg(self, 0.56, 0.28, 0.72, 0.44);
                seg(self, 0.64, 0.36, 0.76, 0.24);
            }
            Icon::Help => {
                let c = pt(0.50, 0.50);
                self.stroke_circle(c.0, c.1, s * 0.36, (r * 1.8).max(1.4), rgb, 255);
                seg(self, 0.44, 0.36, 0.56, 0.36);
                seg(self, 0.56, 0.36, 0.50, 0.52);
                let dot = pt(0.50, 0.66);
                self.fill_circle(dot.0, dot.1, r * 1.15, rgb, 255);
            }
        }
    }
}

fn draw_vector_char(c: &mut Canvas<'_>, ch: char, rect: (f32, f32, f32, f32), r: f32, rgb: u32) {
    let (ox, oy, w, h) = rect;
    let p = |u: f32, v: f32| (ox + u * w, oy + v * h);
    match ch {
        '0'..='9' => draw_vector_digit(c, ch as u8 - b'0', rect, r, rgb),
        '×' | 'x' | 'X' => {
            c.stroke_capsule(p(0.16, 0.28), p(0.84, 0.82), r, rgb, 255);
            c.stroke_capsule(p(0.84, 0.28), p(0.16, 0.82), r, rgb, 255);
        }
        'p' => {
            c.stroke_capsule(p(0.18, 0.30), p(0.18, 0.98), r, rgb, 255);
            c.stroke_capsule(p(0.18, 0.34), p(0.76, 0.34), r, rgb, 255);
            c.stroke_capsule(p(0.76, 0.34), p(0.86, 0.50), r, rgb, 255);
            c.stroke_capsule(p(0.86, 0.50), p(0.76, 0.68), r, rgb, 255);
            c.stroke_capsule(p(0.76, 0.68), p(0.18, 0.68), r, rgb, 255);
        }
        '.' => {
            let pt = p(0.50, 0.86);
            c.fill_circle(pt.0, pt.1, r * 1.15, rgb, 255);
        }
        _ => {}
    }
}

fn draw_vector_digit(
    c: &mut Canvas<'_>,
    digit: u8,
    (ox, oy, w, h): (f32, f32, f32, f32),
    r: f32,
    rgb: u32,
) {
    let p = |u: f32, v: f32| (ox + u * w, oy + v * h);
    let mut seg = |u0: f32, v0: f32, u1: f32, v1: f32| {
        c.stroke_capsule(p(u0, v0), p(u1, v1), r, rgb, 255);
    };
    match digit {
        0 => {
            seg(0.20, 0.08, 0.80, 0.08);
            seg(0.80, 0.08, 0.92, 0.25);
            seg(0.92, 0.25, 0.92, 0.75);
            seg(0.92, 0.75, 0.80, 0.92);
            seg(0.80, 0.92, 0.20, 0.92);
            seg(0.20, 0.92, 0.08, 0.75);
            seg(0.08, 0.75, 0.08, 0.25);
            seg(0.08, 0.25, 0.20, 0.08);
        }
        1 => {
            seg(0.28, 0.24, 0.56, 0.08);
            seg(0.56, 0.08, 0.56, 0.92);
            seg(0.24, 0.92, 0.86, 0.92);
        }
        2 => {
            seg(0.14, 0.24, 0.30, 0.08);
            seg(0.30, 0.08, 0.76, 0.08);
            seg(0.76, 0.08, 0.90, 0.24);
            seg(0.90, 0.24, 0.86, 0.42);
            seg(0.86, 0.42, 0.12, 0.92);
            seg(0.12, 0.92, 0.92, 0.92);
        }
        3 => {
            seg(0.14, 0.16, 0.30, 0.08);
            seg(0.30, 0.08, 0.78, 0.08);
            seg(0.78, 0.08, 0.90, 0.24);
            seg(0.90, 0.24, 0.76, 0.47);
            seg(0.42, 0.47, 0.76, 0.47);
            seg(0.76, 0.47, 0.92, 0.68);
            seg(0.92, 0.68, 0.78, 0.92);
            seg(0.78, 0.92, 0.28, 0.92);
            seg(0.28, 0.92, 0.12, 0.82);
        }
        4 => {
            seg(0.72, 0.08, 0.10, 0.64);
            seg(0.10, 0.64, 0.94, 0.64);
            seg(0.72, 0.08, 0.72, 0.92);
        }
        5 => {
            seg(0.86, 0.08, 0.18, 0.08);
            seg(0.18, 0.08, 0.14, 0.46);
            seg(0.14, 0.46, 0.74, 0.46);
            seg(0.74, 0.46, 0.90, 0.62);
            seg(0.90, 0.62, 0.90, 0.78);
            seg(0.90, 0.78, 0.74, 0.92);
            seg(0.74, 0.92, 0.24, 0.92);
            seg(0.24, 0.92, 0.12, 0.82);
        }
        6 => {
            seg(0.78, 0.12, 0.34, 0.08);
            seg(0.34, 0.08, 0.10, 0.36);
            seg(0.10, 0.36, 0.10, 0.76);
            seg(0.10, 0.76, 0.26, 0.92);
            seg(0.26, 0.92, 0.76, 0.92);
            seg(0.76, 0.92, 0.90, 0.74);
            seg(0.90, 0.74, 0.90, 0.58);
            seg(0.90, 0.58, 0.74, 0.46);
            seg(0.74, 0.46, 0.14, 0.46);
        }
        7 => {
            seg(0.12, 0.08, 0.90, 0.08);
            seg(0.90, 0.08, 0.36, 0.92);
        }
        8 => {
            seg(0.26, 0.08, 0.74, 0.08);
            seg(0.74, 0.08, 0.88, 0.24);
            seg(0.88, 0.24, 0.74, 0.47);
            seg(0.74, 0.47, 0.26, 0.47);
            seg(0.26, 0.47, 0.12, 0.24);
            seg(0.12, 0.24, 0.26, 0.08);
            seg(0.26, 0.47, 0.10, 0.70);
            seg(0.10, 0.70, 0.26, 0.92);
            seg(0.26, 0.92, 0.74, 0.92);
            seg(0.74, 0.92, 0.90, 0.70);
            seg(0.90, 0.70, 0.74, 0.47);
        }
        9 => {
            seg(0.86, 0.52, 0.26, 0.52);
            seg(0.26, 0.52, 0.10, 0.38);
            seg(0.10, 0.38, 0.10, 0.22);
            seg(0.10, 0.22, 0.26, 0.08);
            seg(0.26, 0.08, 0.74, 0.08);
            seg(0.74, 0.08, 0.90, 0.24);
            seg(0.90, 0.24, 0.90, 0.64);
            seg(0.90, 0.64, 0.68, 0.92);
            seg(0.68, 0.92, 0.24, 0.92);
        }
        _ => {}
    }
}

/// Render a unified anti-aliased `ici` brand icon as ARGB (0xAARRGGBB) pixels.
pub fn render_brand_icon(size: u32) -> Vec<u32> {
    let n = size.clamp(16, 256) as i32;
    let mut pixels = vec![0u32; (n * n) as usize];
    let s = n as f32;
    let cx = s * 0.5;
    let cy = s * 0.5;
    let hx = s * 0.47;
    let hy = s * 0.47;
    let radius = s * 0.24;

    // 1. Mint rounded squircle with subtle edge anti-aliasing in true alpha.
    for y in 0..n {
        let py = y as f32 + 0.5;
        for x in 0..n {
            let px = x as f32 + 0.5;
            let d = rrect_sdf(px, py, cx, cy, hx, hy, radius);
            let a = cov_alpha(d, 255);
            if a != 0 {
                // Subtle top-to-bottom mint gradient for depth.
                let t = (py / s).clamp(0.0, 1.0);
                let r = (158.0 - 20.0 * t) as u32;
                let g = (245.0 - 12.0 * t) as u32;
                let b = (198.0 - 14.0 * t) as u32;
                pixels[(y * n + x) as usize] = (u32::from(a) << 24) | (r << 16) | (g << 8) | b;
            }
        }
    }

    // 2. Crisp `ici` mark inside the squircle (blended onto opaque mint interior).
    let mut fg = Canvas::new(&mut pixels, n, n);
    let ink = 0x15241c;
    let stroke = (s * 0.068).max(1.0);
    let dot_r = (s * 0.072).max(1.1);
    let top_y = s * 0.44;
    let bot_y = s * 0.74;
    let dot_y = s * 0.27;
    let lx = s * 0.22;
    let rx = s * 0.78;

    fg.fill_circle(lx, dot_y, dot_r, ink, 255);
    fg.stroke_capsule((lx, top_y), (lx, bot_y), stroke, ink, 255);
    fg.fill_circle(rx, dot_y, dot_r, ink, 255);
    fg.stroke_capsule((rx, top_y), (rx, bot_y), stroke, ink, 255);

    // Center 'c' arc
    let c_cx = s * 0.52;
    let c_cy = s * 0.59;
    let c_rad = s * 0.145;
    let steps = 16;
    let start_ang = 0.58f32;
    let end_ang = std::f32::consts::TAU - 0.58f32;
    let mut prev = (
        c_cx + c_rad * start_ang.cos(),
        c_cy + c_rad * start_ang.sin(),
    );
    for i in 1..=steps {
        let ang = start_ang + (end_ang - start_ang) * (i as f32 / steps as f32);
        let next = (c_cx + c_rad * ang.cos(), c_cy + c_rad * ang.sin());
        fg.stroke_capsule(prev, next, stroke, ink, 255);
        prev = next;
    }

    // Restore transparent corners so icon mask stays exact.
    for y in 0..n {
        let py = y as f32 + 0.5;
        for x in 0..n {
            let px = x as f32 + 0.5;
            let d = rrect_sdf(px, py, cx, cy, hx, hy, radius);
            let a = cov_alpha(d, 255);
            let p = &mut pixels[(y * n + x) as usize];
            *p = (u32::from(a) << 24) | (*p & 0xffffff);
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_rect_preserves_transparent_corners_and_fills_center() {
        let mut img = Image::new(40, 24, 0x102030).unwrap();
        let mut c = Canvas::from_image(&mut img);
        c.fill_rounded_rect(Area::new(4, 4, 32, 16), 8.0, 0x92f1bf, 255);
        // Outside top-left corner of the rounded rect remains background.
        assert_eq!(img.pixel(Point::new(4, 4)), Some(0x102030));
        // Center is exact mint.
        assert_eq!(img.pixel(Point::new(20, 12)), Some(0x92f1bf));
        // Every pixel keeps opaque alpha byte.
        assert!(img.pixels.iter().all(|p| p >> 24 == 0xff));
    }

    #[test]
    fn capsule_and_arrow_respect_bounds_and_anti_alias_diagonals() {
        let mut img = Image::new(64, 64, 0x14171e).unwrap();
        let mut c = Canvas::from_image(&mut img);
        c.draw_arrow(
            Point::new(10, 50),
            Point::new(50, 10),
            4.0,
            0xff4d20,
            0xffffff,
        );
        assert_eq!(img.pixel(Point::new(30, 30)), Some(0xff4d20));
        assert_eq!(img.pixel(Point::new(0, 0)), Some(0x14171e));
        // Diagonal anti-aliasing produces intermediate blended pixels, not just binary colors.
        let unique: std::collections::HashSet<u32> = img.pixels.iter().copied().collect();
        assert!(unique.len() > 6, "expected anti-aliased edge transitions");
    }

    #[test]
    fn badge_and_brand_icon_render_cleanly_at_all_sizes() {
        let mut img = Image::new(96, 96, 0x202430).unwrap();
        let mut c = Canvas::from_image(&mut img);
        c.draw_badge(Point::new(48, 48), 42, crate::marks::PALETTE[0], 3.0);
        assert_ne!(img.pixel(Point::new(48, 48)), Some(0x202430));

        for size in [16, 24, 32, 48] {
            let icon = render_brand_icon(size);
            assert_eq!(icon.len(), (size * size) as usize);
            // Corner pixel is transparent; center is opaque.
            assert_eq!(icon[0] >> 24, 0);
            assert_eq!(icon[(size * size / 2 + size / 2) as usize] >> 24, 255);
        }
    }

    #[test]
    fn stroke_rounded_rect_covers_large_radius_corners_cleanly() {
        let mut img = Image::new(160, 44, 0x14171e).unwrap();
        let mut c = Canvas::from_image(&mut img);
        c.stroke_rounded_rect(Area::new(4, 4, 152, 36), 18.0, 1.2, 0x92f1bf, 255);
        // All four 45-degree corner arc points on a radius-18 pill must be painted.
        for pt in [
            Point::new(9, 9),
            Point::new(150, 9),
            Point::new(9, 34),
            Point::new(150, 34),
            Point::new(80, 4),
            Point::new(80, 39),
        ] {
            assert_ne!(
                img.pixel(pt),
                Some(0x14171e),
                "corner/edge pixel {:?} was clipped",
                pt
            );
        }
        // Center remains untouched background.
        assert_eq!(img.pixel(Point::new(80, 22)), Some(0x14171e));
    }

    #[test]
    fn scanline_capsule_matches_exact_sdf_across_orientations() {
        let cases = [
            ((8.5, 8.5), (54.5, 52.5), 4.0),
            ((54.5, 10.5), (10.5, 50.5), 3.5),
            ((12.0, 30.0), (52.0, 30.0), 3.0),
            ((30.0, 10.0), (30.0, 54.0), 3.0),
            ((32.0, 32.0), (32.0, 32.0), 5.0),
        ];
        for (a, b, r) in cases {
            let mut fast = Image::new(64, 64, 0x14171e).unwrap();
            Canvas::from_image(&mut fast).stroke_capsule(a, b, r, 0xff4d20, 255);
            let mut brute = Image::new(64, 64, 0x14171e).unwrap();
            let abx = b.0 - a.0;
            let aby = b.1 - a.1;
            let len2 = abx * abx + aby * aby;
            for y in 0..64 {
                for x in 0..64 {
                    let apx = x as f32 + 0.5 - a.0;
                    let apy = y as f32 + 0.5 - a.1;
                    let t = if len2 > 1e-6 {
                        ((apx * abx + apy * aby) / len2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let d = len2d(apx - abx * t, apy - aby * t) - r;
                    let alpha = cov_alpha(d, 255);
                    if alpha != 0 {
                        let idx = (y * 64 + x) as usize;
                        brute.pixels[idx] = blend_px(brute.pixels[idx], 0xff4d20, alpha);
                    }
                }
            }
            assert_eq!(fast.pixels, brute.pixels, "mismatch for {a:?}->{b:?}");
        }
    }
}
