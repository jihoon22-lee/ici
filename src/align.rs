//! Fast multi-scale box-pyramid pixel offset alignment for A/B comparison.
//! Operates strictly on the two already-cropped selections.
use crate::image::{Image, luma};

pub(crate) fn luma_full(img: &Image) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    out.try_reserve_exact(img.pixels.len()).ok()?;
    out.extend(img.pixels.iter().map(|&p| luma(p)));
    Some(out)
}

pub(crate) fn downsample_2x(src: &[u8], w: i32, h: i32) -> Option<(i32, i32, Vec<u8>)> {
    let dw = (w / 2).max(1);
    let dh = (h / 2).max(1);
    let mut out = Vec::new();
    out.try_reserve_exact((dw as usize).checked_mul(dh as usize)?)
        .ok()?;
    let wu = w as usize;
    let pairs = wu / 2;
    for y in 0..dh as usize {
        let r0 = &src[y * 2 * wu..y * 2 * wu + wu];
        let y1 = (y * 2 + 1).min(h as usize - 1);
        let r1 = &src[y1 * wu..y1 * wu + wu];
        if pairs == dw as usize {
            for (p0, p1) in r0.as_chunks::<2>().0.iter().zip(r1.as_chunks::<2>().0) {
                let sum = u32::from(p0[0]) + u32::from(p0[1]) + u32::from(p1[0]) + u32::from(p1[1]);
                out.push(((sum + 2) >> 2) as u8);
            }
        } else {
            for x in 0..dw as usize {
                let x0 = x * 2;
                let x1 = (x0 + 1).min(wu - 1);
                let sum =
                    u32::from(r0[x0]) + u32::from(r0[x1]) + u32::from(r1[x0]) + u32::from(r1[x1]);
                out.push(((sum + 2) >> 2) as u8);
            }
        }
    }
    Some((dw, dh, out))
}

/// Evaluate every candidate `(dx, dy)` in `[-limit..=limit]` over the exact same
/// fixed interior ROI `[limit..w-limit] x [limit..h-limit]` of `a` and the same
/// row phase, with branch-and-bound early cutoff once cumulative SAD exceeds `max_score`.
#[allow(clippy::too_many_arguments)]
fn mean_abs_diff(
    a: &[u8],
    b: &[u8],
    w: i32,
    h: i32,
    dx: i32,
    dy: i32,
    limit: i32,
    row_step: i32,
    max_score: u64,
) -> Option<u64> {
    let (x0, x1, y0, y1) = if w > 2 * limit && h > 2 * limit {
        (limit, w - limit, limit, h - limit)
    } else {
        (dx.max(0), (w + dx).min(w), dy.max(0), (h + dy).min(h))
    };
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let span = (x1 - x0) as usize;
    let step = row_step.max(1) as usize;
    let total_rows = ((y1 - y0 - 1) as usize) / step + 1;
    let total_count = (span as u64) * (total_rows as u64);
    let max_sum = if max_score == u64::MAX {
        u64::MAX
    } else {
        // Keep exact tie scores alive so distance tie-breaking still works.
        ((u128::from(max_score) + 1) * u128::from(total_count) / 256).min(u128::from(u64::MAX))
            as u64
    };
    let wu = w as usize;
    let mut sum = 0u64;
    for y in (y0..y1).step_by(step) {
        let row_a = y as usize * wu + x0 as usize;
        let row_b = (y - dy) as usize * wu + (x0 - dx) as usize;
        let sa = &a[row_a..row_a + span];
        let sb = &b[row_b..row_b + span];
        let mut row_sum = 0u32;
        for (&va, &vb) in sa.iter().zip(sb) {
            row_sum += u32::from(va.abs_diff(vb));
        }
        sum += u64::from(row_sum);
        if sum > max_sum {
            return None;
        }
    }
    Some((sum * 256) / total_count.max(1))
}

#[allow(clippy::too_many_arguments)]
fn search_window(
    a: &[u8],
    b: &[u8],
    w: i32,
    h: i32,
    center: (i32, i32),
    radius: i32,
    limit: i32,
    row_step: i32,
) -> (i32, i32) {
    let mut best = (0i32, 0i32);
    let mut best_score = u64::MAX;
    let mut eval = |dx: i32, dy: i32| -> bool {
        if dx.abs() > limit || dy.abs() > limit {
            return false;
        }
        let Some(score) = mean_abs_diff(a, b, w, h, dx, dy, limit, row_step, best_score) else {
            return false;
        };
        let dist = dx.abs() + dy.abs();
        let best_dist = best.0.abs() + best.1.abs();
        if score < best_score || (score == best_score && dist < best_dist) {
            best_score = score;
            best = (dx, dy);
        }
        best_score == 0
    };
    // Always evaluate origin so identical frames tie-break to (0, 0) immediately.
    if eval(0, 0) {
        return (0, 0);
    }
    if center != (0, 0) {
        let _ = eval(center.0, center.1);
    }
    for dy in (center.1 - radius)..=(center.1 + radius) {
        for dx in (center.0 - radius)..=(center.0 + radius) {
            if (dx, dy) != (0, 0) && (dx, dy) != center {
                let _ = eval(dx, dy);
            }
        }
    }
    best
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

    let (Some(la1), Some(lb1)) = (luma_full(a), luma_full(b)) else {
        return (0, 0);
    };
    let row_step_full = (a.h / 270).max(1);

    if a.w.min(a.h) >= 96 && a.w.max(a.h) >= 480 && limit >= 6 {
        let (Some((w2, h2, la2)), Some((_, _, lb2))) =
            (downsample_2x(&la1, a.w, a.h), downsample_2x(&lb1, b.w, b.h))
        else {
            return (0, 0);
        };
        let (Some((w4, h4, la4)), Some((_, _, lb4))) =
            (downsample_2x(&la2, w2, h2), downsample_2x(&lb2, w2, h2))
        else {
            return (0, 0);
        };

        let lim4 = (limit + 3) / 4;
        let step4 = (h4 / 160).max(1);
        let best4 = search_window(&la4, &lb4, w4, h4, (0, 0), lim4, lim4, step4);

        let lim2 = (limit + 1) / 2;
        let step2 = (h2 / 240).max(1);
        let best2 = search_window(
            &la2,
            &lb2,
            w2,
            h2,
            (best4.0 * 2, best4.1 * 2),
            2,
            lim2,
            step2,
        );
        return search_window(
            &la1,
            &lb1,
            a.w,
            a.h,
            (best2.0 * 2, best2.1 * 2),
            2,
            limit,
            row_step_full,
        );
    }

    if a.w >= 64 && a.h >= 64 && limit >= 3 {
        let (Some((w2, h2, la2)), Some((_, _, lb2))) =
            (downsample_2x(&la1, a.w, a.h), downsample_2x(&lb1, b.w, b.h))
        else {
            return (0, 0);
        };
        let lim2 = (limit + 1) / 2;
        let best2 = search_window(&la2, &lb2, w2, h2, (0, 0), lim2, lim2, 1);
        return search_window(
            &la1,
            &lb1,
            a.w,
            a.h,
            (best2.0 * 2, best2.1 * 2),
            2,
            limit,
            row_step_full,
        );
    }

    search_window(&la1, &lb1, a.w, a.h, (0, 0), limit, limit, 1)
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

        // Verify 3-level pyramid path (>= 480px) recovers exact pixel offset.
        let big_a = pattern(640, 480, (0, 0));
        let big_b = pattern(640, 480, (-13, 9));
        assert_eq!(auto_align(&big_a, &big_b, 16), (13, -9));
    }

    #[test]
    fn fixed_roi_prevents_border_change_drift_and_thin_banner_works() {
        // An aligned image whose top 14px toolbar completely changed color must stay at (0, 0).
        let a = pattern(240, 200, (0, 0));
        let mut b = a.clone();
        b.fill(Area::new(0, 0, 240, 14), 0x101010);
        assert_eq!(auto_align(&a, &b, 16), (0, 0));

        // Thin horizontal banner (600x28) must avoid degenerate 3-level pyramid collapse.
        let mut thin_a = Image::new(600, 28, 0xf2f4f8).unwrap();
        thin_a.fill(Area::new(120, 10, 80, 8), 0x334455);
        let mut thin_b = Image::new(600, 28, 0xf2f4f8).unwrap();
        thin_b.fill(Area::new(115, 12, 80, 8), 0x334455);
        assert_eq!(auto_align(&thin_a, &thin_b, 16), (5, -2));
    }
}
