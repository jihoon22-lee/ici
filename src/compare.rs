//! Pixel comparison uses only the *visible* flattened selections.
//! Layout and display scaling are deliberately outside these calculations.
use crate::image::{Area, Image};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Difference {
    pub changed: usize,
    pub total: usize,
    pub bounds: Option<Area>,
}

impl Difference {
    pub fn percent(self) -> f64 {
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
    let (mut left, mut right, mut top, mut bottom) = (a.w, 0, a.h, 0);
    let mut changed = 0usize;
    let mut total = 0usize;
    for y in 0..a.h {
        let by = y - dy;
        if !(0..b.h).contains(&by) {
            continue;
        }
        let row_a = &a.pixels[(y * a.w) as usize..((y + 1) * a.w) as usize];
        let row_b = &b.pixels[(by * b.w) as usize..((by + 1) * b.w) as usize];
        let dest = &mut img.pixels[(y * a.w) as usize..((y + 1) * a.w) as usize];
        for x in 0..a.w {
            let bx = x - dx;
            if !(0..b.w).contains(&bx) {
                continue;
            }
            total += 1;
            let av = row_a[x as usize];
            let bv = row_b[bx as usize];
            let [_, ar, ag, ab] = av.to_be_bytes();
            let [_, br, bg, bb] = bv.to_be_bytes();
            let delta = ar.abs_diff(br).max(ag.abs_diff(bg)).max(ab.abs_diff(bb));
            if delta > tolerance {
                changed += 1;
                left = left.min(x);
                right = right.max(x + 1);
                top = top.min(y);
                bottom = bottom.max(y + 1);
                // Blend vivid coral/amber with local luminance so text inside diffs remains legible.
                let luma_a = (u32::from(ar) + u32::from(ag) * 2 + u32::from(ab)) >> 2;
                let luma_b = (u32::from(br) + u32::from(bg) * 2 + u32::from(bb)) >> 2;
                let lum = (luma_a + luma_b) >> 1;
                let (hr, hg, hb): (u32, u32, u32) = if delta > 48 {
                    (255, 74, 64)
                } else {
                    (255, 138, 56)
                };
                let r = (hr * 72 + lum * 28) / 100;
                let g = (hg * 72 + lum * 28) / 100;
                let bl = (hb * 72 + lum * 28) / 100;
                dest[x as usize] = 0xff000000 | (r << 16) | (g << 8) | bl;
            } else {
                let v = 24 + ((u32::from(ar) + u32::from(ag) * 2 + u32::from(ab)) >> 3);
                dest[x as usize] = 0xff000000 | (v * 0x010101);
            }
        }
    }
    let bounds = (changed != 0).then(|| Area::new(left, top, right - left, bottom - top));
    Ok((
        img,
        Difference {
            changed,
            total,
            bounds,
        },
    ))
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

/// Onion-skin blend between A (`alpha_b == 0`) and offset-aligned B (`alpha_b == 255`).
pub fn blend(a: &Image, b: &Image, alpha_b: u8, offset: (i32, i32)) -> Result<Image, String> {
    same_size(a, b)?;
    let (dx, dy) = offset;
    let mut out = Image::new(a.w, a.h, 0x161a24)?;
    let ab = u32::from(alpha_b);
    let aa = 255 - ab;
    for y in 0..a.h {
        let by = y - dy;
        let row_a = &a.pixels[(y * a.w) as usize..((y + 1) * a.w) as usize];
        let dest = &mut out.pixels[(y * a.w) as usize..((y + 1) * a.w) as usize];
        if !(0..b.h).contains(&by) {
            dest.copy_from_slice(row_a);
            continue;
        }
        let row_b = &b.pixels[(by * b.w) as usize..((by + 1) * b.w) as usize];
        for x in 0..a.w {
            let bx = x - dx;
            let pa = row_a[x as usize];
            if !(0..b.w).contains(&bx) {
                dest[x as usize] = pa;
                continue;
            }
            let pb = row_b[bx as usize];
            let r = (((pa >> 16) & 0xff) * aa + ((pb >> 16) & 0xff) * ab + 127) / 255;
            let g = (((pa >> 8) & 0xff) * aa + ((pb >> 8) & 0xff) * ab + 127) / 255;
            let bl = ((pa & 0xff) * aa + (pb & 0xff) * ab + 127) / 255;
            dest[x as usize] = 0xff000000 | (r << 16) | (g << 8) | bl;
        }
    }
    Ok(out)
}

/// Export the current vertical wipe without the editor's handle or chrome.
pub fn wipe(a: &Image, b: &Image, split: i32) -> Result<Image, String> {
    wipe_oriented(a, b, split, false, (0, 0))
}

/// Export a vertical (`horizontal == false`) or horizontal (`horizontal == true`) split wipe.
pub fn wipe_oriented(
    a: &Image,
    b: &Image,
    split: i32,
    horizontal: bool,
    offset: (i32, i32),
) -> Result<Image, String> {
    same_size(a, b)?;
    let b_aligned = if offset == (0, 0) {
        None
    } else {
        Some(shifted(b, offset, 0x161a24)?)
    };
    let rhs_img = b_aligned.as_ref().unwrap_or(b);
    let w = a.w as usize;
    let mut out = Image::new(a.w, a.h, 0)?;
    if horizontal {
        let split_y = split.clamp(0, a.h) as usize;
        let top_px = split_y * w;
        out.pixels[..top_px].copy_from_slice(&a.pixels[..top_px]);
        out.pixels[top_px..].copy_from_slice(&rhs_img.pixels[top_px..]);
    } else {
        let split_x = split.clamp(0, a.w) as usize;
        for ((row, lhs), rhs) in out
            .pixels
            .chunks_exact_mut(w)
            .zip(a.pixels.chunks_exact(w))
            .zip(rhs_img.pixels.chunks_exact(w))
        {
            row[..split_x].copy_from_slice(&lhs[..split_x]);
            row[split_x..].copy_from_slice(&rhs[split_x..]);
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
        assert!(r > 190 && r > g + 50 && r > bl + 80);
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
}
