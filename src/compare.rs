//! Pixel comparison uses only the *visible* flattened selections.
//! Layout and display scaling are deliberately outside these calculations.
use crate::image::{Area, Image};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    pub changed: usize,
    pub total: usize,
    pub bounds: Option<Area>,
    /// Connected-component changed regions (up to 32, sorted top-to-bottom, left-to-right).
    pub regions: Vec<Area>,
}

impl Difference {
    pub fn percent(&self) -> f64 {
        if self.total == 0 {
            return 0.0;
        }
        self.changed as f64 * 100.0 / self.total as f64
    }
}

fn same_size(a: &Image, b: &Image) -> Result<(), String> {
    if a.w != b.w || a.h != b.h {
        return Err("픽셀을 대조하려면 A와 B의 크기를 맞춰 주세요.".into());
    }
    Ok(())
}

/// A change exceeds the tolerance in at least one RGB channel. Unchanged pixels
/// become a dim monochrome reference; changed pixels preserve local luminance
/// contrast inside a vivid coral/amber heatmap so text stays readable.
pub fn highlight(a: &Image, b: &Image, tolerance: u8) -> Result<(Image, Difference), String> {
    highlight_offset(a, b, tolerance, (0, 0))
}

pub fn highlight_offset(
    a: &Image,
    b: &Image,
    tolerance: u8,
    offset: (i32, i32),
) -> Result<(Image, Difference), String> {
    same_size(a, b)?;
    let (dx, dy) = offset;
    let mut img = Image::new(a.w, a.h, 0x161a24)?;
    let x0 = dx.max(0);
    let x1 = (a.w + dx).min(a.w);
    let y0 = dy.max(0);
    let y1 = (a.h + dy).min(a.h);
    if x1 <= x0 || y1 <= y0 {
        return Ok((
            img,
            Difference {
                changed: 0,
                total: 0,
                bounds: None,
                regions: Vec::new(),
            },
        ));
    }
    let span = (x1 - x0) as usize;
    let x0u = x0 as usize;
    let bx0 = (x0 - dx) as usize;
    let (mut left, mut right, mut top, mut bottom) = (a.w, 0, a.h, 0);
    let mut changed = 0usize;
    let total = span * (y1 - y0) as usize;
    // 8×8 tile grid for fast O(tiles) connected-component diff clustering.
    const TILE: i32 = 8;
    let tw = ((a.w + TILE - 1) / TILE).max(1) as usize;
    let th = ((a.h + TILE - 1) / TILE).max(1) as usize;
    let mut dirty_tiles = vec![0u8; tw * th];
    for y in y0..y1 {
        let by = y - dy;
        let ty = (y / TILE) as usize * tw;
        let row_a = &a.pixels[(y * a.w) as usize + x0u..(y * a.w) as usize + x0u + span];
        let row_b = &b.pixels[(by * b.w) as usize + bx0..(by * b.w) as usize + bx0 + span];
        let dest = &mut img.pixels[(y * a.w) as usize + x0u..(y * a.w) as usize + x0u + span];
        let mut row_left = a.w;
        let mut row_right = 0;
        for (i, ((&av, &bv), dst)) in row_a.iter().zip(row_b).zip(dest.iter_mut()).enumerate() {
            // Fast path: 85-99% of UI screenshot comparison pixels are byte-identical.
            if (av ^ bv) & 0x00ff_ffff == 0 {
                let ar = (av >> 16) & 0xff;
                let ag = (av >> 8) & 0xff;
                let ab = av & 0xff;
                let v = 24 + ((ar + (ag << 1) + ab) >> 3);
                *dst = 0xff000000 | (v * 0x010101);
                continue;
            }
            let [_, ar, ag, ab] = av.to_be_bytes();
            let [_, br, bg, bb] = bv.to_be_bytes();
            let delta = ar.abs_diff(br).max(ag.abs_diff(bg)).max(ab.abs_diff(bb));
            if delta > tolerance {
                let x = x0 + i as i32;
                changed += 1;
                dirty_tiles[ty + (x / TILE) as usize] = 1;
                if row_right == 0 {
                    row_left = x;
                }
                row_right = x + 1;
                // CVD-safe gold (moderate delta) / magenta (large delta) heatmap with
                // ~31% local luminance preservation so text inside diffs remains legible.
                let luma_a = (u32::from(ar) + (u32::from(ag) << 1) + u32::from(ab)) >> 2;
                let luma_b = (u32::from(br) + (u32::from(bg) << 1) + u32::from(bb)) >> 2;
                let lum = (luma_a + luma_b) >> 1;
                let (hr, hg, hb): (u32, u32, u32) = if delta > 48 {
                    (242, 28, 134)
                } else {
                    (242, 201, 76)
                };
                let r = (hr * 178 + lum * 78) >> 8;
                let g = (hg * 178 + lum * 78) >> 8;
                let bl = (hb * 178 + lum * 78) >> 8;
                *dst = 0xff000000 | (r << 16) | (g << 8) | bl;
            } else {
                let v = 24 + ((u32::from(ar) + (u32::from(ag) << 1) + u32::from(ab)) >> 3);
                *dst = 0xff000000 | (v * 0x010101);
            }
        }
        if row_right > 0 {
            left = left.min(row_left);
            right = right.max(row_right);
            top = top.min(y);
            bottom = bottom.max(y + 1);
        }
    }
    let bounds = (changed != 0).then(|| Area::new(left, top, right - left, bottom - top));
    let regions = if changed != 0 {
        extract_tile_clusters(
            &mut dirty_tiles,
            tw,
            th,
            TILE,
            Area::new(x0, y0, x1 - x0, y1 - y0),
        )
    } else {
        Vec::new()
    };
    Ok((
        img,
        Difference {
            changed,
            total,
            bounds,
            regions,
        },
    ))
}

fn extract_tile_clusters(
    dirty: &mut [u8],
    tw: usize,
    th: usize,
    tile: i32,
    clip: Area,
) -> Vec<Area> {
    let mut regions = Vec::new();
    let mut queue = Vec::new();
    for sy in 0..th {
        for sx in 0..tw {
            let start = sy * tw + sx;
            if dirty[start] == 0 {
                continue;
            }
            dirty[start] = 0;
            queue.clear();
            queue.push((sx, sy));
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (sx, sx, sy, sy);
            let mut head = 0;
            while head < queue.len() {
                let (cx, cy) = queue[head];
                head += 1;
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);
                let y0 = cy.saturating_sub(1);
                let y1 = (cy + 1).min(th - 1);
                let x0 = cx.saturating_sub(1);
                let x1 = (cx + 1).min(tw - 1);
                for ny in y0..=y1 {
                    for nx in x0..=x1 {
                        let idx = ny * tw + nx;
                        if dirty[idx] != 0 {
                            dirty[idx] = 0;
                            queue.push((nx, ny));
                        }
                    }
                }
            }
            let raw = Area::new(
                min_x as i32 * tile,
                min_y as i32 * tile,
                (max_x - min_x + 1) as i32 * tile,
                (max_y - min_y + 1) as i32 * tile,
            );
            if let Some(area) = raw.clip(clip) {
                regions.push(area);
            }
        }
    }
    regions.sort_by_key(|r| (r.y, r.x));
    regions.truncate(32);
    regions
}

/// Shift image `src` by `(dx, dy)` onto a solid background (for Flicker & Split alignment).
pub fn shifted(src: &Image, offset: (i32, i32), bg: u32) -> Result<Image, String> {
    if offset == (0, 0) {
        return Ok(src.clone());
    }
    let (dx, dy) = offset;
    let mut out = Image::new(src.w, src.h, bg)?;
    let x0 = dx.max(0);
    let x1 = (src.w + dx).min(src.w);
    let y0 = dy.max(0);
    let y1 = (src.h + dy).min(src.h);
    if x1 <= x0 || y1 <= y0 {
        return Ok(out);
    }
    let len = (x1 - x0) as usize;
    for y in y0..y1 {
        let s_at = ((y - dy) * src.w + (x0 - dx)) as usize;
        let d_at = (y * out.w + x0) as usize;
        out.pixels[d_at..d_at + len].copy_from_slice(&src.pixels[s_at..s_at + len]);
    }
    Ok(out)
}

#[inline(always)]
fn blend_slice(dst: &mut [u32], sa: &[u32], sb: &[u32], alpha_b: u8) {
    if alpha_b == 0 {
        dst.copy_from_slice(sa);
        return;
    }
    if alpha_b == 255 {
        dst.copy_from_slice(sb);
        return;
    }
    let ab = u32::from(alpha_b);
    let aa = 255 - ab;
    for ((d, &pa), &pb) in dst.iter_mut().zip(sa).zip(sb) {
        let tr = ((pa >> 16) & 0xff) * aa + ((pb >> 16) & 0xff) * ab + 128;
        let tg = ((pa >> 8) & 0xff) * aa + ((pb >> 8) & 0xff) * ab + 128;
        let tb = (pa & 0xff) * aa + (pb & 0xff) * ab + 128;
        let r = (tr + (tr >> 8)) >> 8;
        let g = (tg + (tg >> 8)) >> 8;
        let bl = (tb + (tb >> 8)) >> 8;
        *d = 0xff000000 | (r << 16) | (g << 8) | bl;
    }
}

/// Fast zero-allocation onion-skin blend between two equal-sized buffers (live viewport).
pub fn blend_into(a: &Image, b: &Image, alpha_b: u8, out: &mut Image) {
    if a.w != b.w || a.h != b.h || out.w != a.w || out.h != a.h {
        return;
    }
    blend_slice(&mut out.pixels, &a.pixels, &b.pixels, alpha_b);
}

#[inline(always)]
fn blend_const(dst: &mut [u32], sa: &[u32], pb: u32, alpha_b: u8) {
    let ab = u32::from(alpha_b);
    let aa = 255 - ab;
    let br = ((pb >> 16) & 0xff) * ab + 128;
    let bg = ((pb >> 8) & 0xff) * ab + 128;
    let bb = (pb & 0xff) * ab + 128;
    for (d, &pa) in dst.iter_mut().zip(sa) {
        let tr = ((pa >> 16) & 0xff) * aa + br;
        let tg = ((pa >> 8) & 0xff) * aa + bg;
        let tb = (pa & 0xff) * aa + bb;
        let r = (tr + (tr >> 8)) >> 8;
        let g = (tg + (tg >> 8)) >> 8;
        let bl = (tb + (tb >> 8)) >> 8;
        *d = 0xff000000 | (r << 16) | (g << 8) | bl;
    }
}

/// Onion-skin blend between A (`alpha_b == 0`) and offset-aligned B (`alpha_b == 255`).
/// Non-overlapping strips blend A against `0x161a24` to match live viewport `blend_into`
/// against `shifted(b, offset, 0x161a24)` pixel-for-pixel.
pub fn blend(a: &Image, b: &Image, alpha_b: u8, offset: (i32, i32)) -> Result<Image, String> {
    same_size(a, b)?;
    const BG: u32 = 0xff161a24;
    let (dx, dy) = offset;
    let mut out = Image::new(a.w, a.h, 0x161a24)?;
    if offset == (0, 0) {
        blend_slice(&mut out.pixels, &a.pixels, &b.pixels, alpha_b);
        return Ok(out);
    }
    let w = a.w as usize;
    let x0 = dx.max(0).min(a.w) as usize;
    let x1 = (a.w + dx).clamp(0, a.w) as usize;
    let bx0 = (x0 as i32 - dx) as usize;
    for y in 0..a.h {
        let by = y - dy;
        let row_a = &a.pixels[y as usize * w..(y as usize + 1) * w];
        let dest = &mut out.pixels[y as usize * w..(y as usize + 1) * w];
        if !(0..b.h).contains(&by) || x1 <= x0 {
            blend_const(dest, row_a, BG, alpha_b);
            continue;
        }
        if x0 > 0 {
            blend_const(&mut dest[..x0], &row_a[..x0], BG, alpha_b);
        }
        if x1 < w {
            blend_const(&mut dest[x1..], &row_a[x1..], BG, alpha_b);
        }
        let span = x1 - x0;
        let row_b = &b.pixels[by as usize * w + bx0..by as usize * w + bx0 + span];
        blend_slice(&mut dest[x0..x1], &row_a[x0..x1], row_b, alpha_b);
    }
    Ok(out)
}

/// Export the current vertical wipe without the editor's handle or chrome.
pub fn wipe(a: &Image, b: &Image, split: i32) -> Result<Image, String> {
    wipe_oriented(a, b, split, false, (0, 0))
}

/// Export a vertical (`horizontal == false`) or horizontal (`horizontal == true`) split wipe
/// without allocating a temporary shifted copy of `b`.
pub fn wipe_oriented(
    a: &Image,
    b: &Image,
    split: i32,
    horizontal: bool,
    offset: (i32, i32),
) -> Result<Image, String> {
    same_size(a, b)?;
    const BG: u32 = 0xff161a24;
    let (dx, dy) = offset;
    let w = a.w as usize;
    let mut out = Image::new(a.w, a.h, 0x161a24)?;
    let copy_b_slice = |dst: &mut [u32], y: i32, x_start: usize, x_end: usize| {
        if x_end <= x_start {
            return;
        }
        let by = y - dy;
        if !(0..b.h).contains(&by) {
            dst[x_start..x_end].fill(BG);
            return;
        }
        let bx_lo = (x_start as i32).max(dx);
        let bx_hi = (x_end as i32).min(b.w + dx);
        if bx_hi <= bx_lo {
            dst[x_start..x_end].fill(BG);
            return;
        }
        let lo = bx_lo as usize;
        let hi = bx_hi as usize;
        if lo > x_start {
            dst[x_start..lo].fill(BG);
        }
        if hi < x_end {
            dst[hi..x_end].fill(BG);
        }
        let src_start = (by as usize) * w + (bx_lo - dx) as usize;
        dst[lo..hi].copy_from_slice(&b.pixels[src_start..src_start + (hi - lo)]);
    };
    if horizontal {
        let split_y = split.clamp(0, a.h);
        let top_px = split_y as usize * w;
        out.pixels[..top_px].copy_from_slice(&a.pixels[..top_px]);
        for y in split_y..a.h {
            let row = &mut out.pixels[y as usize * w..(y as usize + 1) * w];
            copy_b_slice(row, y, 0, w);
        }
    } else {
        let split_x = split.clamp(0, a.w) as usize;
        for y in 0..a.h {
            let row_start = y as usize * w;
            let lhs = &a.pixels[row_start..row_start + split_x];
            let dst = &mut out.pixels[row_start..row_start + w];
            dst[..split_x].copy_from_slice(lhs);
            copy_b_slice(dst, y, split_x, w);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_row_and_partial_channel_tolerance() {
        let a = Image::new(6, 4, 0x345678).unwrap();
        let mut b = a.clone();
        b.pixels[0] ^= 0xff000000;
        b.pixels[8] += 8 << 16;
        b.pixels[23] -= 9 << 8;
        let (_, diff) = highlight(&a, &b, 0).unwrap();
        assert_eq!(diff.changed, 2);
        assert_eq!(diff.total, 24);
        assert_eq!(diff.bounds, Some(Area::new(2, 1, 4, 3)));
        let (view, diff) = highlight(&a, &b, 8).unwrap();
        assert_eq!(diff.changed, 1);
        let px = view.pixels[23];
        let (r, g, bl) = ((px >> 16) & 0xff, (px >> 8) & 0xff, px & 0xff);
        assert!(r > 165 && g > 130 && r > bl + 60);
        assert_eq!(diff.bounds, Some(Area::new(5, 3, 1, 1)));
        assert_eq!(highlight(&a, &b, 9).unwrap().1.bounds, None);
    }

    #[test]
    fn diff_preserves_luminance_contrast_inside_changed_region() {
        let mut a = Image::new(4, 2, 0x101010).unwrap();
        a.fill(Area::new(2, 0, 2, 2), 0xf0f0f0);
        let b = Image::new(4, 2, 0x1060e0).unwrap();
        let (view, diff) = highlight(&a, &b, 0).unwrap();
        assert_eq!(diff.changed, 8);
        // Dark-source diff pixel remains noticeably darker than light-source diff pixel.
        assert_ne!(view.pixels[0], view.pixels[2]);
        assert!((view.pixels[2] & 0xff) > (view.pixels[0] & 0xff));
    }

    #[test]
    fn offset_alignment_and_blend_and_horizontal_wipe() {
        let mut a = Image::new(10, 10, 0x202020).unwrap();
        a.fill(Area::new(3, 3, 4, 4), 0xe0e0e0);
        let mut b = Image::new(10, 10, 0x202020).unwrap();
        b.fill(Area::new(2, 3, 4, 4), 0xe0e0e0);
        assert!(highlight(&a, &b, 0).unwrap().1.changed > 0);
        assert_eq!(highlight_offset(&a, &b, 0, (1, 0)).unwrap().1.changed, 0);

        let mid = blend(&a, &Image::new(10, 10, 0xffffff).unwrap(), 128, (0, 0)).unwrap();
        assert_ne!(mid.pixels[0], 0xff202020);
        assert_ne!(mid.pixels[0], 0xffffffff);

        // Offset onion-skin export must match live blend_into(a, shifted(b)) pixel-for-pixel.
        let off = (3, -2);
        let export = blend(&a, &b, 140, off).unwrap();
        let b_shifted = shifted(&b, off, 0x161a24).unwrap();
        let mut live = Image::new(10, 10, 0).unwrap();
        blend_into(&a, &b_shifted, 140, &mut live);
        assert_eq!(export.pixels, live.pixels);

        let hw =
            wipe_oriented(&a, &Image::new(10, 10, 0x112233).unwrap(), 5, true, (0, 0)).unwrap();
        assert_eq!(hw.pixels[0], 0xff202020);
        assert_eq!(hw.pixels[95], 0xff112233);
    }

    #[test]
    fn incompatible_sizes_are_never_counted() {
        let a = Image::new(2, 4, 0).unwrap();
        let b = Image::new(4, 2, 0).unwrap();
        assert!(highlight(&a, &b, 0).is_err());
        assert!(wipe(&a, &b, 1).is_err());
    }

    #[test]
    fn masking_precedes_measurement_and_export() {
        use crate::{
            edit::{Mark, Shot, Tool},
            image::Point,
        };
        let mut left = Shot::new(Image::new(5, 2, 0).unwrap());
        let mut right = Shot::new(Image::new(5, 2, 0xffffff).unwrap());
        for shot in [&mut left, &mut right] {
            shot.add(Mark::simple(Tool::Mask, Point::new(0, 0), Point::new(2, 2)));
        }
        let (a, b) = (left.visible(), right.visible());
        let (_, diff) = highlight(&a, &b, 0).unwrap();
        assert_eq!(diff.percent(), 60.);
        let out = wipe(&a, &b, 3).unwrap();
        assert_eq!(
            out.pixels[..5],
            [0xff151925, 0xff151925, 0xff000000, 0xffffffff, 0xffffffff]
        );
        assert_eq!(wipe(&a, &b, -1).unwrap().pixels, b.pixels);
        assert_eq!(wipe(&a, &b, 8).unwrap().pixels, a.pixels);
    }

    #[test]
    fn clusters_separate_diff_regions_in_reading_order() {
        let a = Image::new(120, 96, 0xf0f0f0).unwrap();
        let mut b = a.clone();
        b.fill(Area::new(80, 64, 16, 12), 0x112233);
        b.fill(Area::new(8, 8, 14, 10), 0x445566);
        let (_, diff) = highlight(&a, &b, 0).unwrap();
        assert_eq!(diff.regions.len(), 2);
        assert!(diff.regions[0].y < diff.regions[1].y);
        assert!(diff.regions[0].contains(crate::image::Point::new(12, 12)));
        assert!(diff.regions[1].contains(crate::image::Point::new(86, 68)));
    }
}
