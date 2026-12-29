//! Session-level zoom adapter delegating pure viewport math to `ici::zoom::Zoom`.
use super::session::{Page, Session};
use ici::image::Point;
pub use ici::zoom::Zoom;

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
        if !self.zoom.magnify(self.view, pic.bounds(), delta, at) {
            return;
        }
        self.invalidate_scaled();
        if let Some(view) = &mut self.inspect {
            view.invalidate_previews();
        }
        self.hint.clear();
    }
    pub fn begin_pan(&mut self, at: Point) -> bool {
        if self.down.is_some() {
            return false;
        }
        self.zoom.begin_pan(self.view, at)
    }
    pub fn pan_to(&mut self, p: Point) {
        if self.zoom.pan_to(self.view, p) {
            self.invalidate_scaled();
            if let Some(view) = &mut self.inspect {
                view.invalidate_previews();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ici::{
        edit::{Shot, Tool},
        image::{Area, Image},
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
