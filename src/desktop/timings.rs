//! No screen or clipboard access. Four warm-ups per operation, then p50/p95/p99/max CSV + handle counts.
use super::{
    draw::Surface,
    session::{Page, Session},
};
use ici::{
    edit::{Intent, Mark, Tool},
    image::{Area, Image, Point},
    inspect::InspectMode,
};
use std::{hint::black_box, time::Instant};
use windows_sys::Win32::{
    Graphics::Gdi::GdiFlush,
    System::Threading::{GetCurrentProcess, GetGuiResources},
};

fn gui_counts() -> (u32, u32) {
    unsafe {
        let p = GetCurrentProcess();
        (GetGuiResources(p, 0), GetGuiResources(p, 1))
    }
}

fn timed(name: &str, n: usize, mut f: impl FnMut(i32), csv: &mut String, summary: &mut String) {
    let mut samples = Vec::with_capacity(n);
    for i in -4..n as i32 {
        let t = Instant::now();
        f(i + 4);
        unsafe {
            GdiFlush();
        }
        if i >= 0 {
            let us = t.elapsed().as_micros();
            samples.push(us);
            csv.push_str(&format!("{name},{i},{us}\n"));
        }
    }
    samples.sort_unstable();
    let pick = |pct: usize| samples[(samples.len() * pct / 100).min(samples.len() - 1)];
    summary.push_str(&format!(
        "{name:24} p50={:6}us  p95={:6}us  p99={:6}us  max={:6}us\n",
        pick(50),
        pick(95),
        pick(99),
        samples[samples.len() - 1]
    ));
}

#[test]
#[ignore = "manual Windows rendering benchmark with synthetic 4K pixels"]
fn render_timings() {
    let (gdi0, user0) = gui_counts();
    let mut csv = "operation,iteration,us\n".to_string();
    let mut summary = String::new();
    let mut s = Session::default();
    let buf = Surface::new(3840, 2160).unwrap();
    let mut pic = Image::new(3840, 2160, 0xf0ecea).unwrap();
    for col in 0..32 {
        for row in 0..18 {
            pic.fill(
                Area::new(col * 120, row * 120, 84, 84),
                ((row + col * 2) * 45577) as u32,
            )
        }
    }
    let screen = Area::new(0, 0, 3840, 2160);
    timed(
        "select_cold_first_frame",
        6,
        |_| {
            s.begin(pic.clone(), screen, 192);
            s.paint(&buf);
        },
        &mut csv,
        &mut summary,
    );
    s.begin(pic.clone(), screen, 192);
    s.lens = true;
    timed(
        "select_lens_4k",
        40,
        |i| {
            s.cursor = Point::new(800 + i * 24, 600 + i * 12);
            s.paint(&buf)
        },
        &mut csv,
        &mut summary,
    );
    s.lens = false;
    s.down = Some(Point::new(200, 200));
    timed(
        "select_drag_box_4k",
        40,
        |i| {
            s.cursor = Point::new(1000 + i * 28, 700 + i * 16);
            s.paint(&buf)
        },
        &mut csv,
        &mut summary,
    );
    s.down = Some(Point::new(0, 0));
    s.cursor = Point::new(3840, 2160);
    s.finish_drag().unwrap();
    for i in 0..12 {
        s.shots[0].add(Mark::simple(
            Tool::Arrow,
            Point::new(30, 140 * i),
            Point::new(2800, 600 + 140 * i),
        ));
    }
    s.show(Page::Edit).unwrap();
    s.down = Some(Point::new(900, 680));
    timed(
        "edit_drag_arrow_4k",
        40,
        |i| {
            s.cursor = Point::new(1300 + i * 24, 1000);
            s.paint(&buf)
        },
        &mut csv,
        &mut summary,
    );
    s.tool = Tool::Marker;
    timed(
        "edit_drag_marker_4k",
        24,
        |i| {
            s.cursor = Point::new(1300 + i * 24, 1000);
            s.paint(&buf)
        },
        &mut csv,
        &mut summary,
    );
    s.down = None;
    let center = Point::new(s.view.x + s.view.w / 2, s.view.y + s.view.h / 2);
    s.magnify(1, center);
    s.magnify(1, center);
    assert!(s.begin_pan(center));
    timed(
        "edit_pan_4x_4k",
        30,
        |i| {
            s.pan_to(Point::new(center.x - i * 12, center.y - i * 6));
            s.paint(&buf);
        },
        &mut csv,
        &mut summary,
    );
    s.zoom.pan = None;
    s.magnify(0, center);
    s.show(Page::Hidden).unwrap();
    s.begin(pic.clone(), screen, 192);
    s.down = Some(Point::new(0, 0));
    s.cursor = Point::new(3840, 2160);
    s.finish_drag().unwrap();
    timed(
        "pair_card",
        16,
        |i| {
            s.intent = Intent::ALL[i as usize % 4].0;
            s.show(Page::Pair).unwrap();
            black_box(s.preview.as_ref());
        },
        &mut csv,
        &mut summary,
    );
    s.show(Page::Inspect).unwrap();
    timed(
        "inspect_split_drag_4k",
        30,
        |i| {
            if let Some(v) = s.inspect.as_mut() {
                v.position(600 + i * 40);
            }
            s.paint(&buf);
        },
        &mut csv,
        &mut summary,
    );
    s.inspect_set_mode(InspectMode::Onion, false);
    timed(
        "inspect_onion_drag_4k",
        30,
        |i| {
            if let Some(v) = s.inspect.as_mut() {
                v.set_onion_alpha(((i * 8) & 0xff) as u8);
            }
            s.paint(&buf);
        },
        &mut csv,
        &mut summary,
    );
    s.inspect_set_mode(InspectMode::Flicker, false);
    timed(
        "inspect_flicker_4k",
        30,
        |_| {
            s.inspect_set_mode(InspectMode::Flicker, false);
            s.paint(&buf);
        },
        &mut csv,
        &mut summary,
    );
    let a = s.shots[0].visible();
    let b = s.shots[1].visible();
    let mut b_shifted = Image::new(3840, 2160, 0xf0ecea).unwrap();
    for col in 0..32 {
        for row in 0..18 {
            b_shifted.fill(
                Area::new(col * 120 - 11, row * 120 + 7, 84, 84),
                ((row + col * 2) * 45577) as u32,
            )
        }
    }
    timed(
        "diff_4k",
        12,
        |_| {
            black_box(ici::compare::highlight(&a, &b, 8).unwrap());
        },
        &mut csv,
        &mut summary,
    );
    timed(
        "auto_align_identical_4k",
        12,
        |_| {
            black_box(ici::align::auto_align(&a, &b, 16));
        },
        &mut csv,
        &mut summary,
    );
    timed(
        "auto_align_shifted_4k",
        8,
        |_| {
            black_box(ici::align::auto_align(&pic, &b_shifted, 16));
        },
        &mut csv,
        &mut summary,
    );
    let mut encoded = Vec::new();
    timed(
        "png_encode_4k",
        6,
        |_| {
            encoded = black_box(pic.png().unwrap());
        },
        &mut csv,
        &mut summary,
    );
    timed(
        "png_decode_4k",
        6,
        |_| {
            black_box(Image::read_png(std::io::Cursor::new(&encoded)).unwrap());
        },
        &mut csv,
        &mut summary,
    );
    let crop2k = pic.crop(Area::new(0, 0, 2048, 2048)).unwrap();
    timed(
        "ocr_enhance_2048",
        6,
        |_| {
            black_box(ici::ocr::enhance(&crop2k).unwrap());
        },
        &mut csv,
        &mut summary,
    );
    let (gdi1, user1) = gui_counts();
    print!(
        "{csv}\n--- SUMMARY (4K 3840x2160) ---\n{summary}handles: gdi={gdi0}->{gdi1} user={user0}->{user1}\n"
    );
}
