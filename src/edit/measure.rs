use super::mark::Tool;
use crate::image::{Image, Point};

/// Apply Shift constraint to drag endpoint `b` relative to `a`.
pub fn constrain_drag(tool: Tool, a: Point, b: Point) -> Point {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    match tool {
        Tool::Arrow => {
            let angle = (dy as f64).atan2(dx as f64);
            let snapped =
                (angle / std::f64::consts::FRAC_PI_4).round() * std::f64::consts::FRAC_PI_4;
            let len = (dx as f64).hypot(dy as f64);
            Point::new(
                a.x + (len * snapped.cos()).round() as i32,
                a.y + (len * snapped.sin()).round() as i32,
            )
        }
        Tool::Marker | Tool::Ruler => {
            if dx.abs() >= dy.abs() {
                Point::new(b.x, a.y)
            } else {
                Point::new(a.x, b.y)
            }
        }
        Tool::Highlight | Tool::Mask | Tool::Trim => {
            let side = dx.abs().max(dy.abs());
            Point::new(
                a.x + if dx >= 0 { side } else { -side },
                a.y + if dy >= 0 { side } else { -side },
            )
        }
        _ => b,
    }
}

pub fn ruler_label(a: Point, b: Point) -> String {
    let dx = (b.x - a.x).abs();
    let dy = (b.y - a.y).abs();
    if dx == 0 {
        format!("{dy}px")
    } else if dy == 0 {
        format!("{dx}px")
    } else {
        format!("{dx}×{dy}px")
    }
}

pub fn ruler_summary(a: Point, b: Point) -> String {
    let dx = (b.x - a.x).abs();
    let dy = (b.y - a.y).abs();
    let dist = (dx as f64).hypot(dy as f64);
    if dx == 0 || dy == 0 {
        format!("측정 {} px", dx.max(dy))
    } else {
        format!("측정 {dx} × {dy} px (직선 {dist:.1} px)")
    }
}

/// Scan horizontally and vertically from `at` until a color edge (>24 RGB delta
/// from seed or >16 local gradient) is hit, returning the tighter snapped ruler
/// segment `(a, b)` for UI spacing checks.
pub fn smart_measure_span(img: &Image, at: Point) -> Option<(Point, Point)> {
    smart_measure_span_axis(img, at, None)
}

/// Like `smart_measure_span`, with optional explicit axis preference (`Some(true)` =
/// vertical, `Some(false)` = horizontal, `None` = auto).
pub fn smart_measure_span_axis(
    img: &Image,
    at: Point,
    force_vertical: Option<bool>,
) -> Option<(Point, Point)> {
    let seed = img.pixel(at)?;
    let rgb_delta = |a: u32, b: u32| {
        let [_, ar, ag, ab] = a.to_be_bytes();
        let [_, br, bg, bb] = b.to_be_bytes();
        ar.abs_diff(br).max(ag.abs_diff(bg)).max(ab.abs_diff(bb))
    };
    let scan = |dx: i32, dy: i32| -> (i32, bool) {
        let mut step = 1;
        let mut prev = seed;
        while step < 2000 {
            let p = Point::new(at.x + dx * step, at.y + dy * step);
            let Some(rgb) = img.pixel(p) else {
                return (step - 1, false);
            };
            if rgb_delta(seed, rgb) > 24 || rgb_delta(prev, rgb) > 16 {
                return (step - 1, true);
            }
            prev = rgb;
            step += 1;
        }
        (step - 1, false)
    };
    let (left, hit_l) = scan(-1, 0);
    let (right, hit_r) = scan(1, 0);
    let (up, hit_u) = scan(0, -1);
    let (down, hit_d) = scan(0, 1);
    let h_span = left + right + 1;
    let v_span = up + down + 1;
    if h_span < 3 && v_span < 3 {
        return None;
    }
    let h_edges = u8::from(hit_l) + u8::from(hit_r);
    let v_edges = u8::from(hit_u) + u8::from(hit_d);
    let auto_v =
        v_span >= 3 && (h_span < 3 || v_edges > h_edges || (v_edges == h_edges && v_span < h_span));
    let choose_v = match force_vertical {
        Some(true) if v_span >= 3 => true,
        Some(false) if h_span >= 3 => false,
        _ => auto_v,
    };
    if choose_v {
        Some((
            Point::new(at.x, at.y - up),
            Point::new(at.x, at.y + down + 1),
        ))
    } else {
        Some((
            Point::new(at.x - left, at.y),
            Point::new(at.x + right + 1, at.y),
        ))
    }
}
