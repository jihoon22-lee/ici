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
        self.changed as f64 * 100.0 / self.total as f64
    }
}

fn same_size(a: &Image, b: &Image) -> Result<(), String> {
    if a.w != b.w || a.h != b.h {
        return Err("픽셀을 대조하려면 A와 B의 크기를 맞춰 주세요.".into());
    }
    Ok(())
}

/// A change exceeds the tolerance in at least one RGB channel. Unchanged
/// pixels become a dim monochrome reference. Ignore the GDI alpha byte.
pub fn highlight(a: &Image, b: &Image, tolerance: u8) -> Result<(Image, Difference), String> {
    same_size(a, b)?;
    let mut img = Image::new(a.w, a.h, 0)?;
    let (mut left, mut right, mut top, mut bottom) = (a.w, 0, a.h, 0);
    let mut changed = 0;
    for (y, ((dest, row_a), row_b)) in img
        .pixels
        .chunks_exact_mut(a.w as usize)
        .zip(a.pixels.chunks_exact(a.w as usize))
        .zip(b.pixels.chunks_exact(a.w as usize))
        .enumerate()
    {
        for (x, ((p, &av), &bv)) in dest.iter_mut().zip(row_a).zip(row_b).enumerate() {
            let [_, ar, ag, ab] = av.to_be_bytes();
            let [_, br, bg, bb] = bv.to_be_bytes();
            let delta = ar.abs_diff(br).max(ag.abs_diff(bg)).max(ab.abs_diff(bb));
            if delta > tolerance {
                changed += 1;
                left = left.min(x as i32);
                right = right.max(x as i32 + 1);
                top = top.min(y as i32);
                bottom = y as i32 + 1;
                *p = 0xffff5946;
            } else {
                let v = 25 + ((ar as u32 + ag as u32 * 2 + ab as u32) >> 3);
                *p = 0xff000000 | (v * 0x010101);
            }
        }
    }
    let bounds = (changed != 0).then(|| Area::new(left, top, right - left, bottom - top));
    Ok((
        img,
        Difference {
            changed,
            total: a.pixels.len(),
            bounds,
        },
    ))
}

/// Export the current wipe without the editor's handle or chrome.
pub fn wipe(a: &Image, b: &Image, split: i32) -> Result<Image, String> {
    same_size(a, b)?;
    let split = split.clamp(0, a.w) as usize;
    let w = a.w as usize;
    let mut out = Image::new(a.w, a.h, 0)?;
    for ((row, lhs), rhs) in out
        .pixels
        .chunks_exact_mut(w)
        .zip(a.pixels.chunks_exact(w))
        .zip(b.pixels.chunks_exact(w))
    {
        row[..split].copy_from_slice(&lhs[..split]);
        row[split..].copy_from_slice(&rhs[split..]);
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
        assert_eq!(view.pixels[23], 0xffff5946);
        assert_eq!(diff.bounds, Some(Area::new(5, 3, 1, 1)));
        assert_eq!(highlight(&a, &b, 9).unwrap().1.bounds, None);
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
            shot.add(Mark {
                tool: Tool::Mask,
                a: Point::new(0, 0),
                b: Point::new(2, 2),
            });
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
