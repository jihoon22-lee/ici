//! Editing magnifies a viewport within the selection. Store every annotation
//! in source coordinates so a change of zoom never changes the exported area.
use super::session::{Page, Session};
use ici::image::{Area, Point};

#[derive(Default)]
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
    fn place(&mut self, x: i32, y: i32) {
        self.source.x = x.clamp(0, self.bounds.w - self.source.w);
        self.source.y = y.clamp(0, self.bounds.h - self.source.h);
    }
}
impl Session {
    pub fn magnify(&mut self, delta: i32, at: Point) {
        if !matches!(self.page, Page::Edit | Page::Inspect)
            || self.down.is_some()
            || self.zoom.pan.is_some()
        {
            return;
        }
        let Some(pic) = self.preview.as_ref() else {
            return;
        };
        let level = if delta == 0 {
            0
        } else {
            (self.zoom.level as i32 + delta.signum()).clamp(0, 3) as u32
        };
        if level == self.zoom.level {
            return;
        }
        let at = if self.view.contains(at) {
            at
        } else {
            Point::new(self.view.x + self.view.w / 2, self.view.y + self.view.h / 2)
        };
        let anchor = self.zoom.map(self.view, pic.bounds(), at);
        self.zoom.level = level;
        self.zoom.bounds = pic.bounds();
        let w = (pic.w >> level).max(1);
        let h = (pic.h >> level).max(1);
        let origin = self.view.map(at, w, h);
        self.zoom.source = Area::new(0, 0, w, h);
        self.zoom.place(anchor.x - origin.x, anchor.y - origin.y);
        self.scaled.take();
        if let Some(view) = &mut self.inspect {
            view.right_preview.take();
        }
        self.hint.clear();
    }
    pub fn begin_pan(&mut self, at: Point) -> bool {
        if self.zoom.level == 0 || self.down.is_some() || !self.view.contains(at) {
            return false;
        }
        self.zoom.pan = Some((at, self.zoom.source));
        true
    }
    pub fn pan_to(&mut self, p: Point) {
        if let Some((start, r)) = self.zoom.pan {
            let dx = ((start.x - p.x) as i64 * r.w as i64 / self.view.w.max(1) as i64) as i32;
            let dy = ((start.y - p.y) as i64 * r.h as i64 / self.view.h.max(1) as i64) as i32;
            let old = self.zoom.source;
            self.zoom.place(r.x + dx, r.y + dy);
            if old != self.zoom.source {
                self.scaled.take();
                if let Some(view) = &mut self.inspect {
                    view.right_preview.take();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ici::{
        edit::{Shot, Tool},
        image::Image,
    };
    #[test]
    fn zoom_keeps_pixel_under_pointer_and_export_stays_full_resolution() {
        let mut s = Session {
            screen: Area::new(0, 0, 1280, 720),
            ..Default::default()
        };
        let source = Image::new(1600, 800, 0x118833).unwrap();
        let full = source.bounds();
        s.shots.push(Shot::new(source));
        s.show(Page::Edit).unwrap();
        let v = s.view;
        let centre = Point::new(v.x + v.w / 2, v.y + v.h / 2);
        let anchor = s.zoom.map(v, full, centre);
        s.magnify(1, centre);
        s.magnify(1, centre);
        assert_eq!(s.zoom.map(v, full, centre), anchor);
        assert_eq!(s.zoom.source(full), Area::new(600, 300, 400, 200));
        assert!(s.begin_pan(centre));
        s.pan_to(Point::new(centre.x - v.w * 2, centre.y - v.h * 2));
        s.zoom.pan = None;
        assert_eq!(s.zoom.source(full), Area::new(1200, 600, 400, 200));
        s.tool = Tool::Mask;
        s.down = Some(Point::new(v.x, v.y));
        s.cursor = Point::new(v.right(), v.bottom());
        s.finish_drag().unwrap();
        let pic = s.output().unwrap();
        assert_eq!(pic.bounds(), full);
        assert_eq!(pic.pixel(Point::new(1199, 600)), Some(0x118833));
        assert_eq!(pic.pixel(Point::new(1200, 600)), Some(0x151925));
        assert_eq!(pic.pixel(Point::new(1599, 799)), Some(0x151925));
        s.magnify(0, centre);
        assert_eq!(s.zoom.source(full), full);
    }
}
