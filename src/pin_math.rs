//! Cross-platform geometry and budget policies for floating Pin windows
//! and adaptive A/B Pair card orientation.
use crate::image::{Area, Image, Point};

pub const PIN_LIMIT: usize = 6;
pub const PIN_TOTAL_PIXELS: usize = 40_000_000;

pub fn pin_fits_budget(count: usize, current_pixels: usize, new_pixels: usize) -> bool {
    count < PIN_LIMIT
        && current_pixels
            .checked_add(new_pixels)
            .is_some_and(|total| total <= PIN_TOTAL_PIXELS)
}

pub fn pin_size(img: &Image, screen: Area, zoom: f64) -> Area {
    let fit = Area::new(0, 0, screen.w, screen.h).fit(img.w, img.h, zoom);
    Area::new(0, 0, fit.w.max(42), fit.h.max(30))
}

pub fn pin_anchor(old: Area, mouse: Point, new: Area, screen: Area) -> Area {
    let adjust = |origin: i32, source: i32, dest: i32, at: i32, start: i32, length: i32| {
        let edge = at
            - ((at - origin).clamp(0, source) as i64 * dest as i64 / source.max(1) as i64) as i32;
        edge.clamp(start, start + (length - dest).max(0))
    };
    Area::new(
        adjust(old.x, old.w, new.w, mouse.x, screen.x, screen.w),
        adjust(old.y, old.h, new.h, mouse.y, screen.y, screen.h),
        new.w,
        new.h,
    )
}

pub fn pin_clamp_to_area(rect: Area, screen: Area) -> Area {
    let w = rect.w.min(screen.w).max(1);
    let h = rect.h.min(screen.h).max(1);
    let x = rect.x.clamp(screen.x, screen.x + (screen.w - w).max(0));
    let y = rect.y.clamp(screen.y, screen.y + (screen.h - h).max(0));
    Area::new(x, y, w, h)
}

/// Recommend stacking A above B when both captures are wide banners.
pub fn recommend_vertical(a: &Image, b: &Image) -> bool {
    let ra = a.w as f64 / a.h.max(1) as f64;
    let rb = b.w as f64 / b.h.max(1) as f64;
    (ra >= 2.2 && rb >= 2.2) || (ra + rb) >= 4.8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_geometry_and_budget_enforced() {
        let display = Area::new(-1920, -80, 1920, 1080);
        let old = Area::new(-1024, 300, 400, 200);
        let large = Area::new(0, 0, 800, 400);
        assert_eq!(
            pin_anchor(old, Point::new(-824, 400), large, display),
            Area::new(-1224, 200, 800, 400)
        );
        assert_eq!(
            pin_size(
                &Image::new(1, 1, 0).unwrap(),
                Area::new(0, 0, 1280, 720),
                1.
            ),
            Area::new(0, 0, 42, 30)
        );
        assert_eq!(
            pin_clamp_to_area(Area::new(2500, 1400, 300, 200), Area::new(0, 0, 1920, 1080)),
            Area::new(1620, 880, 300, 200)
        );
        assert!(pin_fits_budget(5, 39_000_000, 1_000_000));
        assert!(!pin_fits_budget(6, 0, 100));
        assert!(!pin_fits_budget(1, 39_000_000, 1_000_001));
        assert!(recommend_vertical(
            &Image::new(900, 200, 0).unwrap(),
            &Image::new(800, 250, 0).unwrap()
        ));
        assert!(!recommend_vertical(
            &Image::new(400, 300, 0).unwrap(),
            &Image::new(500, 300, 0).unwrap()
        ));
    }
}
