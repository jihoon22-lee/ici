//! Fast multi-scale box-pyramid pixel offset alignment for A/B comparison.
//! Operates strictly on the two already-cropped selections.
use crate::image::Image;

fn luma_full(img: &Image) -> Vec<u8> {
    img.pixels
        .iter()
        .map(|&p| {
            ((77 * ((p >> 16) & 0xff) + 150 * ((p >> 8) & 0xff) + 29 * (p & 0xff)) >> 8) as u8
        })
        .collect()
}

fn downsample_2x(src: &[u8], w: i32, h: i32) -> (i32, i32, Vec<u8>) {
    let dw = (w / 2).max(1);
    let dh = (h / 2).max(1);
    let mut out = Vec::with_capacity((dw * dh) as usize);
    let wu = w as usize;
    for y in 0..dh as usize {
        let r0 = &src[y * 2 * wu..y * 2 * wu + wu];
        let y1 = (y * 2 + 1).min(h as usize - 1);
        let r1 = &src[y1 * wu..y1 * wu + wu];
        for x in 0..dw as usize {
            let x0 = x * 2;
            let x1 = (x0 + 1).min(wu - 1);
            let sum = u32::from(r0[x0]) + u32::from(r0[x1]) + u32::from(r1[x0]) + u32::from(r1[x1]);
            out.push(((sum + 2) >> 2) as u8);
        }
    }
    (dw, dh, out)
}

fn mean_abs_diff(
    a: &[u8],
    b: &[u8],
    w: i32,
    h: i32,
    dx: i32,
    dy: i32,
    row_step: i32,
) -> Option<u64> {
    let x0 = dx.max(0);
    let x1 = (w + dx).min(w);
    let y0 = dy.max(0);
    let y1 = (h + dy).min(h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let span = (x1 - x0) as usize;
    let step = row_step.max(1) as usize;
    let wu = w as usize;
    let mut sum = 0u64;
    let mut rows = 0u64;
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
        rows += 1;
    }
    let count = (span as u64) * rows;
    Some((sum * 256) / count.max(1))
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
    let mut eval = |dx: i32, dy: i32| {
        if dx.abs() > limit || dy.abs() > limit {
            return;
        }
        let Some(score) = mean_abs_diff(a, b, w, h, dx, dy, row_step) else {
            return;
        };
        let dist = dx.abs() + dy.abs();
        let best_dist = best.0.abs() + best.1.abs();
        if score < best_score || (score == best_score && dist < best_dist) {
            best_score = score;
            best = (dx, dy);
        }
    };
    // Always evaluate origin so identical frames tie-break to (0, 0).
    eval(0, 0);
    for dy in (center.1 - radius)..=(center.1 + radius) {
        for dx in (center.0 - radius)..=(center.0 + radius) {
            eval(dx, dy);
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

    let la1 = luma_full(a);
    let lb1 = luma_full(b);
    let row_step_full = (a.h / 270).max(1);

    if a.w.max(a.h) >= 480 && limit >= 6 {
        let (w2, h2, la2) = downsample_2x(&la1, a.w, a.h);
        let (_, _, lb2) = downsample_2x(&lb1, b.w, b.h);
        let (w4, h4, la4) = downsample_2x(&la2, w2, h2);
        let (_, _, lb4) = downsample_2x(&lb2, w2, h2);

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
        let (w2, h2, la2) = downsample_2x(&la1, a.w, a.h);
        let (_, _, lb2) = downsample_2x(&lb1, b.w, b.h);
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
}
