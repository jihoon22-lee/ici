//! Fast, zero-dependency anti-aliased 2D SDF renderer over opaque 0xffRRGGBB buffers.
//! Shared by exported annotations (Image) and the live overlay chrome (Surface).
mod glyphs;
mod icons;

use crate::image::{Area, Image, Point};
use glyphs::{draw_vector_char, draw_vector_digit};

pub use crate::brand_icon::render_brand_icon;
pub use icons::Icon;

pub struct Canvas<'a> {
    pub pixels: &'a mut [u32],
    pub w: i32,
    pub h: i32,
}

#[inline(always)]
fn div255(t: u32) -> u32 {
    (t + 128 + ((t + 128) >> 8)) >> 8
}

#[inline(always)]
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
    let r = div255(sr * a + dr * inv);
    let g = div255(sg * a + dg * inv);
    let b = div255(sb * a + db * inv);
    0xff000000 | (r << 16) | (g << 8) | b
}

#[inline]
pub fn blend_span_const(span: &mut [u32], rgb: u32, alpha: u8) {
    if alpha == 0 || span.is_empty() {
        return;
    }
    if alpha == 255 {
        span.fill(0xff000000 | (rgb & 0xffffff));
        return;
    }
    let a = u32::from(alpha);
    let inv = 255 - a;
    let sr_a = ((rgb >> 16) & 0xff) * a + 128;
    let sg_a = ((rgb >> 8) & 0xff) * a + 128;
    let sb_a = (rgb & 0xff) * a + 128;
    for p in span {
        let dst = *p;
        let tr = sr_a + ((dst >> 16) & 0xff) * inv;
        let tg = sg_a + ((dst >> 8) & 0xff) * inv;
        let tb = sb_a + (dst & 0xff) * inv;
        let r = (tr + (tr >> 8)) >> 8;
        let g = (tg + (tg >> 8)) >> 8;
        let b = (tb + (tb >> 8)) >> 8;
        *p = 0xff000000 | (r << 16) | (g << 8) | b;
    }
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
    // Smoothstep transition across luma [72..128] prevents harsh ringing around
    // anti-aliased glyphs while keeping dark text crisp on light UIs and glowing on dark UIs.
    let luma = (77 * dr + 150 * dg + 29 * db) >> 8;
    let w_light = if luma <= 72 {
        0u32
    } else if luma >= 128 {
        255u32
    } else {
        let t = (luma - 72) * 255 / 56;
        (t * t * (765 - 2 * t)) / (255 * 255)
    };
    let w_dark = 255 - w_light;
    let alpha_dark = (s * 2) / 5;
    let inv_dark = 255 - alpha_dark;
    let mix = |d: u32, c: u32| {
        let light_v = div255(div255(d * c) * s + d * inv);
        let dark_v = div255(c * alpha_dark + d * inv_dark);
        div255(light_v * w_light + dark_v * w_dark)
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
                blend_span_const(&mut self.pixels[at..at + r.w as usize], rgb, alpha);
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
                blend_span_const(&mut self.pixels[at..at + clip.w as usize], rgb, alpha);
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
                blend_span_const(span, rgb, alpha);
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
        let _ = solid;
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

        // Precompute 1D alpha along straight left/right vertical sides to avoid per-pixel sqrt.
        let mut left_side = [0u8; 64];
        let mut right_side = [0u8; 64];
        let left_len = (side_x0 - clip.x).clamp(0, 64) as usize;
        let right_len = (clip.right() - side_x1).clamp(0, 64) as usize;
        let can_lut_sides =
            (side_x0 - clip.x) <= 64 && (clip.right() - side_x1) <= 64 && side_x0 < side_x1;
        if can_lut_sides {
            for (i, slot) in left_side[..left_len].iter_mut().enumerate() {
                let x = clip.x + i as i32;
                let d = ((x as f32 + 0.5 - cx).abs() - hx).abs() - half_t;
                *slot = cov_alpha(d, alpha);
            }
            for (i, slot) in right_side[..right_len].iter_mut().enumerate() {
                let x = side_x1 + i as i32;
                let d = ((x as f32 + 0.5 - cx).abs() - hx).abs() - half_t;
                *slot = cov_alpha(d, alpha);
            }
        }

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
                if can_lut_sides {
                    for (i, &a_px) in left_side[..left_len].iter().enumerate() {
                        if a_px != 0 {
                            let idx = (clip.x + i as i32) as usize;
                            row_px[idx] = blend_px(row_px[idx], rgb, a_px);
                        }
                    }
                    for (i, &a_px) in right_side[..right_len].iter().enumerate() {
                        if a_px != 0 {
                            let idx = (side_x1 + i as i32) as usize;
                            row_px[idx] = blend_px(row_px[idx], rgb, a_px);
                        }
                    }
                } else {
                    for x in clip.x..side_x0 {
                        paint_x(row_px, x);
                    }
                    for x in side_x1..clip.right() {
                        paint_x(row_px, x);
                    }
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
                    if a_row != 0 {
                        blend_span_const(
                            &mut row_px[span_x0 as usize..span_x1 as usize],
                            rgb,
                            a_row,
                        );
                    }
                }
                let right_start = span_x1.max(span_x0);
                for x in right_start..clip.right() {
                    paint_x(row_px, x);
                }
            }
        }
        let _ = solid;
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

        // Precompute 1D vertical-band shadow alpha LUTs (zero sqrt along straight left/right sides).
        let straight_y0 = target.y + ri;
        let straight_y1 = target.bottom() - ri;
        let left_w = (occ_x0 - clip.x).max(0) as usize;
        let right_w = (clip.right() - occ_x1).max(0) as usize;
        let can_lut = left_w <= 96 && right_w <= 96 && occ_x0 < occ_x1;
        let mut left_lut = [0u8; 96];
        let mut right_lut = [0u8; 96];
        if can_lut {
            for (i, slot) in left_lut[..left_w].iter_mut().enumerate() {
                let d = ((clip.x + i as i32) as f32 + 0.5 - cx).abs() - hx;
                if d < spread_f {
                    let t = (1.0 - (d.max(0.0) * inv)).clamp(0.0, 1.0);
                    *slot = (t * t * max_a + 0.5) as u8;
                }
            }
            for (i, slot) in right_lut[..right_w].iter_mut().enumerate() {
                let d = ((occ_x1 + i as i32) as f32 + 0.5 - cx).abs() - hx;
                if d < spread_f {
                    let t = (1.0 - (d.max(0.0) * inv)).clamp(0.0, 1.0);
                    *slot = (t * t * max_a + 0.5) as u8;
                }
            }
        }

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
                if can_lut && y >= straight_y0 && y < straight_y1 {
                    for (i, &alpha) in left_lut[..left_w].iter().enumerate() {
                        if alpha != 0 {
                            let idx = (clip.x + i as i32) as usize;
                            row_px[idx] = blend_px(row_px[idx], 0x05070c, alpha);
                        }
                    }
                    for (i, &alpha) in right_lut[..right_w].iter().enumerate() {
                        if alpha != 0 {
                            let idx = (occ_x1 + i as i32) as usize;
                            row_px[idx] = blend_px(row_px[idx], 0x05070c, alpha);
                        }
                    }
                } else {
                    for x in clip.x..occ_x0 {
                        paint_x(row_px, x);
                    }
                    for x in occ_x1..clip.right() {
                        paint_x(row_px, x);
                    }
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
                        blend_span_const(
                            &mut row_px[occ_x0 as usize..occ_x1 as usize],
                            0x05070c,
                            alpha,
                        );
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
        let r_out = radius + 0.6;
        let r_in = (radius - 0.6).max(0.0);
        let r_out2 = r_out * r_out;
        let r_in2 = r_in * r_in;
        for y in y0..y1 {
            let dy = (y as f32 + 0.5) - cy;
            let dy2 = dy * dy;
            if dy2 >= r_out2 {
                continue;
            }
            let row = (y * self.w) as usize;
            let dx_out = (r_out2 - dy2).sqrt();
            let rx0 = ((cx - dx_out).floor() as i32).max(x0);
            let rx1 = ((cx + dx_out).ceil() as i32).min(x1);
            if dy2 < r_in2 && r_in > 0.5 {
                let dx_in = (r_in2 - dy2).sqrt();
                let ix0 = ((cx - dx_in).ceil() as i32).clamp(rx0, rx1);
                let ix1 = ((cx + dx_in).floor() as i32).clamp(ix0, rx1);
                for x in rx0..ix0 {
                    let a_px = cov_alpha(len2d((x as f32 + 0.5) - cx, dy) - radius, alpha);
                    if a_px != 0 {
                        self.pixels[row + x as usize] =
                            blend_px(self.pixels[row + x as usize], rgb, a_px);
                    }
                }
                if ix0 < ix1 {
                    blend_span_const(
                        &mut self.pixels[row + ix0 as usize..row + ix1 as usize],
                        rgb,
                        alpha,
                    );
                }
                for x in ix1..rx1 {
                    let a_px = cov_alpha(len2d((x as f32 + 0.5) - cx, dy) - radius, alpha);
                    if a_px != 0 {
                        self.pixels[row + x as usize] =
                            blend_px(self.pixels[row + x as usize], rgb, a_px);
                    }
                }
            } else {
                for x in rx0..rx1 {
                    let a_px = cov_alpha(len2d((x as f32 + 0.5) - cx, dy) - radius, alpha);
                    if a_px != 0 {
                        self.pixels[row + x as usize] =
                            blend_px(self.pixels[row + x as usize], rgb, a_px);
                    }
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
        self.blit_argb_scaled(at, sw, sh, src, sw, sh);
    }

    /// Composite a scaled ARGB (0xAARRGGBB) stamp directly into the clipped destination
    /// using premultiplied bilinear filtering without intermediate allocations.
    pub fn blit_argb_scaled(
        &mut self,
        at: Point,
        sw: i32,
        sh: i32,
        src: &[u32],
        dst_w: i32,
        dst_h: i32,
    ) {
        if sw <= 0 || sh <= 0 || dst_w <= 0 || dst_h <= 0 {
            return;
        }
        let Some(src_len) = (sw as usize).checked_mul(sh as usize) else {
            return;
        };
        if src.len() < src_len {
            return;
        }
        let dst_rect = Area::new(at.x, at.y, dst_w, dst_h);
        let Some(clip) = self.bounds().clip(dst_rect) else {
            return;
        };
        if sw == dst_w && sh == dst_h {
            for y in clip.y..clip.bottom() {
                let sy = (y - at.y) as usize * sw as usize;
                let dy = (y * self.w) as usize;
                for x in clip.x..clip.right() {
                    let sp = src[sy + (x - at.x) as usize];
                    let a = (sp >> 24) as u8;
                    if a != 0 {
                        let idx = dy + x as usize;
                        self.pixels[idx] = blend_px(self.pixels[idx], sp, a);
                    }
                }
            }
            return;
        }
        let sw_u = sw as usize;
        let max_sx = (sw - 1) as f32;
        let max_sy = (sh - 1) as f32;
        let scale_x = sw as f32 / dst_w as f32;
        let scale_y = sh as f32 / dst_h as f32;
        for y in clip.y..clip.bottom() {
            let fy = (((y - at.y) as f32 + 0.5) * scale_y - 0.5).clamp(0.0, max_sy);
            let y0 = fy.floor() as usize;
            let y1 = (y0 + 1).min(sh as usize - 1);
            let wy = fy - y0 as f32;
            let wy0 = 1.0 - wy;
            let row0 = y0 * sw_u;
            let row1 = y1 * sw_u;
            let dy = (y * self.w) as usize;
            for x in clip.x..clip.right() {
                let fx = (((x - at.x) as f32 + 0.5) * scale_x - 0.5).clamp(0.0, max_sx);
                let x0 = fx.floor() as usize;
                let x1 = (x0 + 1).min(sw_u - 1);
                let wx = fx - x0 as f32;
                let wx0 = 1.0 - wx;
                let p00 = src[row0 + x0];
                let p10 = src[row0 + x1];
                let p01 = src[row1 + x0];
                let p11 = src[row1 + x1];
                let a00 = (p00 >> 24) as f32;
                let a10 = (p10 >> 24) as f32;
                let a01 = (p01 >> 24) as f32;
                let a11 = (p11 >> 24) as f32;
                let w00 = wx0 * wy0;
                let w10 = wx * wy0;
                let w01 = wx0 * wy;
                let w11 = wx * wy;
                let a = w00 * a00 + w10 * a10 + w01 * a01 + w11 * a11;
                if a < 1.0 {
                    continue;
                }
                let inv_a = 1.0 / a;
                let premul = |shift: u32| -> u32 {
                    let c00 = ((p00 >> shift) & 0xff) as f32 * a00;
                    let c10 = ((p10 >> shift) & 0xff) as f32 * a10;
                    let c01 = ((p01 >> shift) & 0xff) as f32 * a01;
                    let c11 = ((p11 >> shift) & 0xff) as f32 * a11;
                    ((w00 * c00 + w10 * c10 + w01 * c01 + w11 * c11) * inv_a + 0.5)
                        .clamp(0.0, 255.0) as u32
                };
                let rgb = (premul(16) << 16) | (premul(8) << 8) | premul(0);
                let alpha = (a + 0.5).clamp(0.0, 255.0) as u8;
                let idx = dy + x as usize;
                self.pixels[idx] = blend_px(self.pixels[idx], rgb, alpha);
            }
        }
    }

    /// Dim everything outside `focus` with a dark translucent veil for Spotlight highlights.
    pub fn fill_outside_dim(&mut self, focus: Area, alpha: u8) {
        let b = self.bounds();
        let Some(f) = b.clip(focus) else {
            self.fill_rect(b, 0x080a0f, alpha);
            return;
        };
        if f.y > b.y {
            self.fill_rect(Area::new(b.x, b.y, b.w, f.y - b.y), 0x080a0f, alpha);
        }
        if f.bottom() < b.bottom() {
            self.fill_rect(
                Area::new(b.x, f.bottom(), b.w, b.bottom() - f.bottom()),
                0x080a0f,
                alpha,
            );
        }
        if f.x > b.x {
            self.fill_rect(Area::new(b.x, f.y, f.x - b.x, f.h), 0x080a0f, alpha);
        }
        if f.right() < b.right() {
            self.fill_rect(
                Area::new(f.right(), f.y, b.right() - f.right(), f.h),
                0x080a0f,
                alpha,
            );
        }
    }

    /// Draw a leader line + target dot from `target` to the closest edge of `box_r`.
    pub fn draw_callout_tail(
        &mut self,
        target: Point,
        box_r: Area,
        stroke: f32,
        color: u32,
        outline: u32,
    ) {
        let anchor_x = target
            .x
            .clamp(box_r.x + 4, (box_r.right() - 4).max(box_r.x + 4)) as f32;
        let anchor_y = target
            .y
            .clamp(box_r.y + 4, (box_r.bottom() - 4).max(box_r.y + 4))
            as f32;
        let tx = target.x as f32 + 0.5;
        let ty = target.y as f32 + 0.5;
        if len2d(tx - anchor_x, ty - anchor_y) < 3.0 {
            return;
        }
        let r = (stroke * 0.45).clamp(1.3, 4.5);
        let dot_r = (r * 2.2).clamp(3.2, 8.5);
        self.stroke_capsule((tx, ty), (anchor_x, anchor_y), r + 1.4, outline, 230);
        self.stroke_capsule((tx, ty), (anchor_x, anchor_y), r, color, 255);
        self.fill_circle(tx, ty, dot_r + 1.4, outline, 235);
        self.fill_circle(tx, ty, dot_r, color, 255);
    }

    /// Orthogonal L-shaped horizontal + vertical rulers for diagonal spacing drags.
    pub fn draw_orthogonal_ruler(&mut self, a: Point, b: Point, color: u32, scale: f32) {
        let corner = Point::new(b.x, a.y);
        let w_label = format!("{}px", (b.x - a.x).abs());
        let h_label = format!("{}px", (b.y - a.y).abs());
        self.draw_ruler(a, corner, &w_label, color, scale);
        self.draw_ruler(corner, b, &h_label, color, scale);
    }

    /// Dual-contrast rounded outline (dark halo + bright core) so selection,
    /// move boxes, and diff frames remain crisp on both `#FFFFFF` and dark UIs.
    pub fn stroke_dual_rect(&mut self, a: Area, radius: f32, inner_t: f32, dark: u32, light: u32) {
        let pad = 1;
        let outer = Area::new(a.x - pad, a.y - pad, a.w + pad * 2, a.h + pad * 2);
        self.stroke_rounded_rect(outer, radius + 1.0, inner_t + 2.0, dark, 215);
        self.stroke_rounded_rect(a, radius, inner_t, light, 255);
    }

    /// Draw a technical dimension ruler line with perpendicular end ticks and crisp label pill.
    pub fn draw_ruler(&mut self, a: Point, b: Point, label: &str, color: u32, scale: f32) {
        let ax = a.x as f32 + 0.5;
        let ay = a.y as f32 + 0.5;
        let bx = b.x as f32 + 0.5;
        let by = b.y as f32 + 0.5;
        let dx = bx - ax;
        let dy = by - ay;
        let len = len2d(dx, dy).max(1.0);
        let (nx, ny) = (-dy / len, dx / len);
        let line_r = (scale * 1.1).clamp(1.0, 4.0);
        let tick = (scale * 7.5).clamp(6.0, 24.0);
        let outline = crate::marks::outline_for(color);
        for (rad, rgb) in [(line_r + 1.2, outline), (line_r, color)] {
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
        // Crisp compact ASCII badge at midpoint; offset along normal when segment is short
        // so tiny UI gaps (12-48px) remain completely unobstructed.
        let glyph_h = (scale * 11.0).clamp(9.0, 28.0);
        let glyph_w = glyph_h * 0.54;
        let gap = glyph_w * 0.30;
        let count = label.chars().count().max(1) as f32;
        let text_w = count * glyph_w + (count - 1.0) * gap;
        let pad_x = (scale * 7.0).clamp(6.0, 18.0);
        let pad_y = (scale * 4.5).clamp(4.0, 12.0);
        let pw = (text_w + pad_x * 2.0).round() as i32;
        let ph = (glyph_h + pad_y * 2.0).round() as i32;
        let mut mx = (ax + bx) * 0.5;
        let mut my = (ay + by) * 0.5;
        if len < pw as f32 + 18.0 {
            let offset = (ph as f32 * 0.5) + tick + 6.0;
            let cand_x = mx + nx * offset;
            let cand_y = my + ny * offset;
            if cand_x - pw as f32 * 0.5 >= 2.0
                && cand_x + pw as f32 * 0.5 <= self.w as f32 - 2.0
                && cand_y - ph as f32 * 0.5 >= 2.0
                && cand_y + ph as f32 * 0.5 <= self.h as f32 - 2.0
            {
                mx = cand_x;
                my = cand_y;
            } else {
                mx -= nx * offset;
                my -= ny * offset;
            }
        }
        let pill_x = (mx.round() as i32 - pw / 2).clamp(2, (self.w - pw - 2).max(2));
        let pill_y = (my.round() as i32 - ph / 2).clamp(2, (self.h - ph - 2).max(2));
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
        let length = len2d(dx, dy).max(1.0);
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
        let ink = crate::marks::text_on(color);
        let two_digit = digits.len() >= 2;
        let glyph_h = radius * if two_digit { 0.74 } else { 0.94 };
        let glyph_w = glyph_h * 0.54;
        let gap = glyph_w * if two_digit { 0.22 } else { 0.30 };
        let total_w = digits.len() as f32 * glyph_w + (digits.len().saturating_sub(1)) as f32 * gap;
        let start_x = cx - total_w * 0.5;
        let top_y = cy - glyph_h * 0.5;
        let stroke_r = (unit * if two_digit { 0.56 } else { 0.68 }).clamp(0.85, 4.2);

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

    #[test]
    fn all_icons_ruler_badges_and_off_canvas_clipping_stay_opaque_and_safe() {
        let icons = [
            Icon::Move,
            Icon::Arrow,
            Icon::Highlight,
            Icon::Marker,
            Icon::Mask,
            Icon::Number,
            Icon::Callout,
            Icon::Ruler,
            Icon::Trim,
            Icon::Copy,
            Icon::Ocr,
            Icon::Pin,
            Icon::Note,
            Icon::Reference,
            Icon::Save,
            Icon::Undo,
            Icon::Redo,
            Icon::Inspect,
            Icon::Split,
            Icon::Diff,
            Icon::Onion,
            Icon::Flicker,
            Icon::Align,
            Icon::StackLayout,
            Icon::Tolerance,
            Icon::Text,
            Icon::Swap,
            Icon::Back,
            Icon::Accept,
            Icon::Pipette,
            Icon::Zoom,
            Icon::Boost,
            Icon::Close,
            Icon::Help,
        ];
        let mut img = Image::new(40, 40, 0x14171e).unwrap();
        for icon in icons {
            img.fill(img.bounds(), 0x14171e);
            Canvas::from_image(&mut img).draw_icon(icon, Area::new(8, 8, 24, 24), 0x92f1bf);
            assert!(
                img.pixels.iter().any(|&p| p != 0xff14171e),
                "icon {icon:?} drew nothing"
            );
            assert!(
                img.pixels.iter().all(|&p| (p >> 24) == 0xff),
                "icon {icon:?} broke opaque alpha"
            );
        }
        let mut canvas_img = Image::new(96, 64, 0xf8f9fb).unwrap();
        {
            let mut c = Canvas::from_image(&mut canvas_img);
            for n in [1, 9, 10, 42, 99] {
                c.draw_badge(Point::new(20, 20), n, 0xff4d20, 2.0);
            }
            c.draw_ruler(
                Point::new(-20, 30),
                Point::new(140, 30),
                "160px",
                0x5943dd,
                1.5,
            );
            c.blit_argb_scaled(Point::new(-5, -5), 0, 0, &[], 10, 10);
        }
        assert!(canvas_img.pixels.iter().all(|&p| (p >> 24) == 0xff));
    }
}
