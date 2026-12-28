//! No screen or clipboard access. Four warm-ups per operation, then CSV to stdout.
use super::{
    draw::Surface,
    session::{Page, Session},
};
use ici::{
    edit::{Intent, Mark, Tool},
    image::{Area, Image, Point},
};
use std::{hint::black_box, time::Instant};
use windows_sys::Win32::Graphics::Gdi::GdiFlush;

fn timed(name: &str, n: usize, mut f: impl FnMut(i32), csv: &mut String) {
    for i in -4..n as i32 {
        let t = Instant::now();
        f(i + 4);
        unsafe {
            GdiFlush();
        }
        if i >= 0 {
            csv.push_str(&format!("{name},{i},{}\n", t.elapsed().as_micros()))
        }
    }
}
#[test]
#[ignore = "manual Windows rendering benchmark with synthetic 4K pixels"]
fn render_timings() {
    let mut csv = "operation,iteration,us\n".to_string();
    let mut s = Session::default();
    let buf = Surface::new(1920, 1080).unwrap();
    let mut pic = Image::new(3840, 2160, 0xf0ecea).unwrap();
    for col in 0..32 {
        for row in 0..18 {
            pic.fill(
                Area::new(col * 120, row * 120, 84, 84),
                ((row + col * 2) * 45577) as u32,
            )
        }
    }
    let screen = Area::new(0, 0, 1920, 1080);
    s.begin(pic.clone(), screen, 96);
    s.lens = true;
    timed(
        "lens",
        40,
        |i| {
            s.cursor = Point::new(400 + i * 16, 300 + i * 8);
            s.paint(&buf)
        },
        &mut csv,
    );
    s.lens = false;
    s.down = Some(Point::new(0, 0));
    s.cursor = Point::new(1920, 1080);
    s.finish_drag().unwrap();
    for i in 0..12 {
        s.shots[0].add(Mark::simple(
            Tool::Arrow,
            Point::new(30, 100 * i),
            Point::new(2500, 600 + 100 * i),
        ));
    }
    s.show(Page::Edit).unwrap();
    s.down = Some(Point::new(450, 340));
    timed(
        "drag",
        40,
        |i| {
            s.cursor = Point::new(650 + i * 12, 500);
            s.paint(&buf)
        },
        &mut csv,
    );
    s.down = None;
    s.show(Page::Hidden).unwrap();
    s.begin(pic, screen, 96);
    s.down = Some(Point::new(0, 0));
    s.cursor = Point::new(1920, 1080);
    s.finish_drag().unwrap();
    timed(
        "pair",
        24,
        |i| {
            s.intent = Intent::ALL[i as usize % 4].0;
            s.show(Page::Pair).unwrap();
            black_box(s.preview.as_ref());
        },
        &mut csv,
    );
    let a = s.shots[0].visible();
    let b = s.shots[1].visible();
    timed(
        "diff",
        12,
        |_| {
            black_box(ici::compare::highlight(&a, &b, 8).unwrap());
        },
        &mut csv,
    );
    timed(
        "auto_align",
        12,
        |_| {
            black_box(ici::align::auto_align(&a, &b, 16));
        },
        &mut csv,
    );
    print!("{csv}");
}
