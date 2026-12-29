//! Viewport magnification state for Edit, Inspect, and OCR.
//! Stores source-space bounds so magnification never alters exported coordinates.
use crate::image::{Area, Point};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Zoom {
    pub level: u32,
    pub pan: Option<(Point, Area)>,
    source: Area,
    bounds: Area,
}

impl Zoom {
    pub fn reset_if_changed(&mut self, bounds: Area) {
        if self.bounds != bounds {
            *self = Self::default();
        }
    }

    pub fn source(&self, full: Area) -> Area {
        if self.level == 0 { full } else { self.source }
    }

    pub fn map(&self, view: Area, full: Area, p: Point) -> Point {
        let r = self.source(full);
        let q = view.map(p, r.w, r.h);
        Point::new(q.x + r.x, q.y + r.y)
    }

    pub fn place(&mut self, x: i32, y: i32) {
        let max_x = (self.bounds.w - self.source.w).max(0);
        let max_y = (self.bounds.h - self.source.h).max(0);
        self.source.x = x.clamp(0, max_x);
        self.source.y = y.clamp(0, max_y);
    }

    /// Adjust zoom level (`delta == 0` resets to 1x) anchored at viewport point `at`.
    /// Returns `true` if the visible source region changed.
    pub fn magnify(&mut self, view: Area, full: Area, delta: i32, at: Point) -> bool {
        let level = if delta == 0 {
            0
        } else {
            (self.level as i32 + delta.signum()).clamp(0, 3) as u32
        };
        if level == self.level {
            return false;
        }
        let at = if view.contains(at) {
            at
        } else {
            Point::new(view.x + view.w / 2, view.y + view.h / 2)
        };
        let anchor = self.map(view, full, at);
        self.level = level;
        self.bounds = full;
        let w = (full.w >> level).max(1);
        let h = (full.h >> level).max(1);
        let origin = view.map(at, w, h);
        self.source = Area::new(0, 0, w, h);
        self.place(anchor.x - origin.x, anchor.y - origin.y);
        true
    }

    /// Focus and zoom directly onto a source-space region (e.g. a diff cluster).
    pub fn focus_region(&mut self, full: Area, region: Area) -> bool {
        if full.w <= 0 || full.h <= 0 || region.w <= 0 || region.h <= 0 {
            return false;
        }
        let mut level = 0u32;
        for cand in [3u32, 2, 1] {
            let vw = (full.w >> cand).max(1);
            let vh = (full.h >> cand).max(1);
            if region.w + 48 <= vw && region.h + 48 <= vh {
                level = cand;
                break;
            }
        }
        self.pan = None;
        self.level = level;
        self.bounds = full;
        if level == 0 {
            self.source = full;
            return true;
        }
        let w = (full.w >> level).max(1);
        let h = (full.h >> level).max(1);
        self.source = Area::new(0, 0, w, h);
        let cx = region.x + region.w / 2;
        let cy = region.y + region.h / 2;
        self.place(cx - w / 2, cy - h / 2);
        true
    }

    pub fn begin_pan(&mut self, view: Area, at: Point) -> bool {
        if self.level == 0 || !view.contains(at) {
            return false;
        }
        self.pan = Some((at, self.source));
        true
    }

    pub fn pan_to(&mut self, view: Area, p: Point) -> bool {
        let Some((start, r)) = self.pan else {
            return false;
        };
        let dx = ((start.x - p.x) as i64 * r.w as i64 / view.w.max(1) as i64) as i32;
        let dy = ((start.y - p.y) as i64 * r.h as i64 / view.h.max(1) as i64) as i32;
        let old = self.source;
        self.place(r.x + dx, r.y + dy);
        old != self.source
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_anchors_pointer_pans_safely_and_focuses_regions() {
        let full = Area::new(0, 0, 1600, 800);
        let view = Area::new(100, 80, 800, 400);
        let center = Point::new(500, 280);
        let mut z = Zoom::default();
        assert_eq!(z.map(view, full, center), Point::new(800, 400));
        assert!(z.magnify(view, full, 1, center));
        assert!(z.magnify(view, full, 1, center));
        assert_eq!(z.source(full), Area::new(600, 300, 400, 200));
        assert_eq!(z.map(view, full, center), Point::new(800, 400));
        assert!(z.begin_pan(view, center));
        assert!(z.pan_to(view, Point::new(center.x - 1600, center.y - 800)));
        assert_eq!(z.source(full), Area::new(1200, 600, 400, 200));
        // Zero-sized view must not divide by zero.
        let _ = z.pan_to(Area::new(0, 0, 0, 0), Point::new(10, 10));
        assert!(z.focus_region(full, Area::new(1400, 700, 40, 30)));
        assert_eq!(z.level, 3);
        let r = z.source(full);
        assert!(r.contains(Point::new(1420, 715)));
    }
}
