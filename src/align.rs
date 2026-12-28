//! Fast 2-stage coarse-to-fine pixel offset alignment for A/B comparison.
//! Operates strictly on the two already-cropped selections.
use crate::image::Image;

fn luma_plane(img: &Image, step: i32) -> (i32, i32, Vec<u8>) {
    let sw = (img.w + step - 1) / step;
    let sh = (img.h + step - 1) / step;
    let mut out = Vec::with_capacity((sw * sh) as usize);
    for y in (0..img.h).step_by(step as usize) {
        let row = (y * img.w) as usize;
        for x in (0..img.w).step_by(step as usize) {
            let p = img.pixels[row + x as usize];
            let r = (p >> 16) & 0xff;
            let g = (p >> 8) & 0xff;
            let b = p & 0xff;
            out.push(((77 * r + 150 * g + 29 * b) >> 8) as u8);
        }
    }
    (sw, sh, out)
}

fn mean_abs_diff(a: &[u8], b: &[u8], w: i32, h: i32, dx: i32, dy: i32) -> Option<u64> {
    let x0 = dx.max(0);
    let x1 = (w + dx).min(w);
    let y0 = dy.max(0);
    let y1 = (h + dy).min(h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let span = (x1 - x0) as usize;
    let mut sum = 0u64;
    for y in y0..y1 {
        let row_a = (y * w + x0) as usize;
        let row_b = ((y - dy) * w + (x0 - dx)) as usize;
        let sa = &a[row_a..row_a + span];
        let sb = &b[row_b..row_b + span];
        for (&va, &vb) in sa.iter().zip(sb) {
            sum += u64::from(va.abs_diff(vb));
        }
    }
    let count = (span as u64) * ((y1 - y0) as u64);
    Some((sum * 256) / count.max(1))
}

/// Find integer shift `(dx, dy)` within `[-max_shift..=max_shift]` that aligns
/// `b` onto `a` (shifting `b` right by `dx`, down by `dy`). Returns `(0, 0)` on ties.
pub fn auto_align(a: &Image, b: &Image, max_shift: i32) -> (i32, i32) {
    if a.w != b.w || a.h != b.h || max_shift <= 0 {
        return (0, 0);
    }
    let limit = max_shift.min(a.w / 4).min(a.h / 4);
    if limit <= 0 {
        return (0, 0);
    }

    // Stage 1: coarse search on strided luma grid.
    let coarse_step = (a.w.max(a.h) / 180).clamp(2, 8);
    let (cw, ch, la) = luma_plane(a, coarse_step);
    let (_, _, lb) = luma_plane(b, coarse_step);
    let c_lim = (limit + coarse_step - 1) / coarse_step;

    let mut best_c = (0i32, 0i32);
    let mut best_score = u64::MAX;
    for dy in -c_lim..=c_lim {
        for dx in -c_lim..=c_lim {
            let Some(score) = mean_abs_diff(&la, &lb, cw, ch, dx, dy) else {
                continue;
            };
            let dist = dx.abs() + dy.abs();
            let best_dist = best_c.0.abs() + best_c.1.abs();
            if score < best_score || (score == best_score && dist < best_dist) {
                best_score = score;
                best_c = (dx, dy);
            }
        }
    }

    // Stage 2: exact 1px refinement around the coarse winner (plus origin).
    let fine_step = (a.w.max(a.h) / 720).max(1);
    let (fw, fh, fa) = if fine_step == 1 {
        luma_plane(a, 1)
    } else {
        luma_plane(a, fine_step)
    };
    let (_, _, fb) = luma_plane(b, fine_step);

    let cx = best_c.0 * coarse_step;
    let cy = best_c.1 * coarse_step;
    let radius = coarse_step + 1;

    let mut best = (0i32, 0i32);
    let mut best_fine = u64::MAX;
    let eval = |dx: i32, dy: i32, best: &mut (i32, i32), best_fine: &mut u64| {
        if dx.abs() > limit || dy.abs() > limit {
            return;
        }
        let sdx = dx / fine_step;
        let sdy = dy / fine_step;
        let score = if fine_step == 1 {
            mean_abs_diff(&fa, &fb, fw, fh, dx, dy)
        } else {
            // Evaluate exact 1px shift directly on original image with stride.
            exact_strided_sad(a, b, dx, dy, fine_step)
        };
        let _ = (sdx, sdy);
        let Some(score) = score else {
            return;
        };
        let dist = dx.abs() + dy.abs();
        let bdist = best.0.abs() + best.1.abs();
        if score < *best_fine || (score == *best_fine && dist < bdist) {
            *best_fine = score;
            *best = (dx, dy);
        }
    };

    // Always include (0, 0) as baseline so identical frames stay at origin.
    eval(0, 0, &mut best, &mut best_fine);
    for dy in (cy - radius)..=(cy + radius) {
        for dx in (cx - radius)..=(cx + radius) {
            eval(dx, dy, &mut best, &mut best_fine);
        }
    }
    best
}

fn exact_strided_sad(a: &Image, b: &Image, dx: i32, dy: i32, step: i32) -> Option<u64> {
    let x0 = dx.max(0);
    let x1 = (a.w + dx).min(a.w);
    let y0 = dy.max(0);
    let y1 = (a.h + dy).min(a.h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut sum = 0u64;
    let mut count = 0u64;
    let mut y = y0;
    while y < y1 {
        let row_a = (y * a.w) as usize;
        let row_b = ((y - dy) * b.w) as usize;
        let mut x = x0;
        while x < x1 {
            let pa = a.pixels[row_a + x as usize];
            let pb = b.pixels[row_b + (x - dx) as usize];
            let la = (77 * ((pa >> 16) & 0xff) + 150 * ((pa >> 8) & 0xff) + 29 * (pa & 0xff)) >> 8;
            let lb = (77 * ((pb >> 16) & 0xff) + 150 * ((pb >> 8) & 0xff) + 29 * (pb & 0xff)) >> 8;
            sum += u64::from(la.abs_diff(lb));
            count += 1;
            x += step;
        }
        y += step;
    }
    Some((sum * 256) / count.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Area;

    fn pattern(w: i32, h: i32, shift: (i32, i32)) -> Image {
        let mut img = Image::new(w, h, 0xf2f4f8).unwrap();
        let (sx, sy) = shift;
        img.fill(Area::new(30 + sx, 24 + sy, 70, 26), 0x223344);
        img.fill(Area::new(115 + sx, 68 + sy, 52, 40), 0x5943dd);
        img.fill(Area::new(40 + sx, 118 + sy, 120, 14), 0x008758);
        img
    }

    #[test]
    fn recovers_known_pixel_offsets_within_range() {
        let a = pattern(220, 180, (0, 0));
        assert_eq!(auto_align(&a, &a, 16), (0, 0));

        // B is shifted (-7, 5) relative to A, so aligning B onto A needs (+7, -5).
        let b = pattern(220, 180, (-7, 5));
        assert_eq!(auto_align(&a, &b, 16), (7, -5));

        let b2 = pattern(220, 180, (11, -9));
        assert_eq!(auto_align(&a, &b2, 16), (-11, 9));
    }
}
