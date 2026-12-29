//! Synthetic input only. No monitor, user windows, hotkeys or clipboard involved.
use super::{draw::*, native, output};
use ici::{
    edit::{Intent, Mark, Shot, Tool},
    image::{Area, Image, Point},
};
use std::{fs, path::Path};

pub fn sample() -> Result<Image, String> {
    make_sample(false)
}
pub fn reference() -> Result<Image, String> {
    make_sample(true)
}
fn make_sample(reference: bool) -> Result<Image, String> {
    let s = Surface::new(840, 460).ok_or("GDI")?;
    s.rect(Area::new(0, 0, 840, 460), 0xe6e2f6, 0);
    s.rect(Area::new(60, 42, 720, 376), 0xffffff, 25);
    s.text(
        Area::new(98, 78, 630, 60),
        "여기만 선택 2026",
        38,
        true,
        INK,
        LEFT,
    );
    s.text(
        Area::new(98, 144, 630, 62),
        "Select this area 2026",
        32,
        false,
        INK,
        LEFT,
    );
    s.text(Area::new(98, 213, 630, 62), "12,500원", 29, true, INK, LEFT);
    let button = if reference {
        Area::new(508, 210, 225, 72)
    } else {
        Area::new(98, 300, 635, 72)
    };
    s.rect(button, if reference { 0x087956 } else { 0x5a46dc }, 12);
    s.text(button, "저장", 28, true, 0xffffff, CENTER);
    s.image()
}

pub fn check(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir(path)?;
    fs::write(path.join("version.txt"), env!("CARGO_PKG_VERSION"))?;
    fs::write(path.join("stage.txt"), "render")?;
    let src = sample()?;
    frames(path, &src)?;
    fs::write(path.join("stage.txt"), "repeat editing")?;
    repeat_edits(path)?;
    let mut shot = Shot::new(src.crop(Area::new(60, 42, 720, 376)).ok_or("crop")?);
    let a = shot.render(None);
    shot.add(Mark::simple(
        Tool::Arrow,
        Point::new(500, 282),
        Point::new(578, 181),
    ));
    let mut smart_mask = Mark::simple(Tool::Mask, Point::new(31, 169), Point::new(240, 229));
    smart_mask.match_bg = true;
    shot.add(smart_mask);
    let mut spotlight = Mark::simple(Tool::Highlight, Point::new(340, 150), Point::new(660, 340));
    spotlight.spotlight = true;
    shot.add(spotlight);
    if let Some(stamp) = render_callout_stamp("여기를 확인", ici::marks::Ink::default(), 720, 376)
    {
        shot.add(Mark::callout_with_tail(
            Point::new(380, 60),
            Some(Point::new(500, 282)),
            "여기를 확인",
            Some(std::sync::Arc::new(stamp)),
        ));
    }
    // Diagonal orthogonal L-ruler.
    shot.add(Mark::simple(
        Tool::Ruler,
        Point::new(60, 40),
        Point::new(160, 110),
    ));
    let b = shot.render(None);
    let pic = card_with_options(
        &a,
        Some(&b),
        Intent::Compare.text(),
        false,
        ("비교 대상", "비교 기준"),
    )?;
    let png = pic.png()?;
    if pic.pixels != Image::read_png(std::io::Cursor::new(&png))?.pixels {
        return Err("PNG".into());
    }
    fs::write(path.join("pair.png"), png)?;
    let vert = card_with_layout(&a, Some(&b), Intent::Layout.text(), true)?;
    let single = card(&a, None, "단독 메모 카드 확인")?;
    if vert.w <= 0 || single.w <= 0 {
        return Err("card".into());
    }
    fs::write(path.join("mark.png"), b.png()?)?;
    if output::dib(&a).len() != 40 + a.pixels.len() * 4 {
        return Err("DIB".into());
    }
    for tag in ["ko", "en-US"] {
        fs::write(path.join("stage.txt"), format!("ocr {tag}"))?;
        let result = native::recognize(&a, tag).unwrap_or_else(|s| format!("unavailable: {s}"));
        fs::write(path.join(format!("{tag}.txt")), result)?;
    }
    fs::write(path.join("stage.txt"), "ocr table")?;
    table_sample(path)?;
    fs::remove_file(path.join("stage.txt"))?;
    fs::write(path.join("complete.txt"), "OK")?;
    Ok(())
}

fn table_sample(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let table = Surface::new(780, 208).ok_or("GDI")?;
    table.rect(Area::new(0, 0, 780, 208), 0xffffff, 0);
    for (row, fields) in [
        ["Project", "Count", "Price"],
        ["Green", "270", "850"],
        ["Blue", "", "480"],
        ["Orange", "380", "720"],
    ]
    .iter()
    .enumerate()
    {
        for (col, text) in fields.iter().enumerate() {
            table.text(
                Area::new(36 + 260 * col as i32, 10 + 48 * row as i32, 205, 44),
                text,
                28,
                false,
                INK,
                LEFT,
            );
        }
    }
    let img = table.image()?;
    fs::write(path.join("table.png"), img.png()?)?;
    for (mode, input) in [
        ("table", img.clone()),
        ("table-2x", ici::ocr::enhance(&img)?),
    ] {
        let result = native::recognize_layout(&input, "en-US", &false.into())
            .map(|r| r.table.unwrap_or_else(|| format!("no table: {}", r.text)))
            .unwrap_or_else(|s| format!("unavailable: {s}"));
        fs::write(path.join(format!("{mode}.tsv")), result)?;
    }
    let small = Surface::new(380, 50).ok_or("GDI")?;
    small.rect(Area::new(0, 0, 380, 50), INK, 0);
    small.text(
        Area::new(10, 0, 360, 50),
        "Small screen text 2026",
        14,
        false,
        0xffffff,
        LEFT,
    );
    let enhanced = ici::ocr::enhance(&small.image()?)?;
    fs::write(path.join("enhanced.png"), enhanced.png()?)?;
    let result =
        native::recognize(&enhanced, "en-US").unwrap_or_else(|s| format!("unavailable: {s}"));
    fs::write(path.join("small.txt"), result)?;
    Ok(())
}

fn frames(path: &Path, src: &Image) -> Result<(), Box<dyn std::error::Error>> {
    use super::session::{Page, Session};
    let mut s = Session::default();
    for (i, (w, h, dpi)) in [(1280, 800, 120), (1280, 800, 144)].into_iter().enumerate() {
        let dest = Surface::new(w, h).ok_or("render")?;
        s.begin(
            if i == 0 {
                src.clone()
            } else {
                make_sample(true)?
            },
            Area::new(-w, 0, w, h),
            dpi,
        );
        let view = s.view;
        let pos =
            |x: i32, y: i32| Point::new(view.x + x * view.w / src.w, view.y + y * view.h / src.h);
        s.down = Some(pos(42, 32));
        s.cursor = pos(796, 429);
        if i == 0 {
            s.lens = true;
            s.paint(&dest);
            fs::write(path.join("select.png"), dest.image()?.png()?)?;
        }
        s.finish_drag()?;
        if s.input.is_some() {
            return Err("uncropped source".into());
        }
        if i == 0 {
            s.shots[0].add(Mark::simple(
                Tool::Arrow,
                Point::new(510, 300),
                Point::new(620, 196),
            ));
            s.show(Page::Edit)?;
            s.paint(&dest);
            fs::write(path.join("edit.png"), dest.image()?.png()?)?;
            s.show(Page::Hidden)?;
        } else {
            s.show(Page::Pair)?;
            s.paint(&dest);
            fs::write(path.join("preview.png"), dest.image()?.png()?)?;
            s.show(Page::Inspect)?;
            s.paint(&dest);
            fs::write(path.join("split.png"), dest.image()?.png()?)?;
            s.inspect_mode(true, false);
            if !s.inspect.as_ref().is_some_and(|v| v.is_diff()) {
                return Err("pixel comparison".into());
            }
            s.paint(&dest);
            fs::write(path.join("difference.png"), dest.image()?.png()?)?;
            fs::write(path.join("delta.png"), s.output()?.png()?)?;
            // Exercise v0.3.0 Inspect Onion/Flicker/AutoAlign/F1 help rendering.
            s.inspect_set_mode(ici::inspect::InspectMode::Onion, false);
            s.paint(&dest);
            s.inspect_set_mode(ici::inspect::InspectMode::Flicker, false);
            s.paint(&dest);
            if let Some(view) = &mut s.inspect {
                let _ = view.auto_align();
                if view.summary_text().is_empty() {
                    return Err("inspect summary".into());
                }
            }
            s.show_help = true;
            s.paint(&dest);
            s.show_help = false;
        }
    }
    Ok(())
}

/// Check resource lifetime in the single-threaded self-test, not in parallel
/// unit tests where a change in process-wide GDI usage would be ambiguous.
fn repeat_edits(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use super::session::{Page, Session};
    use windows_sys::Win32::{
        Graphics::Gdi::GdiFlush,
        System::Threading::{GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources},
    };
    let count = |kind| unsafe {
        GdiFlush();
        GetGuiResources(GetCurrentProcess(), kind)
    };
    let cycle = || -> Result<(), String> {
        let mut s = Session::default();
        let buf = Surface::new(800, 520).ok_or("GDI")?;
        s.begin(
            Image::new(480, 300, 0xffddcc)?,
            Area::new(0, 0, 800, 520),
            96,
        );
        s.down = Some(Point::new(160, 120));
        s.cursor = Point::new(640, 400);
        s.paint(&buf);
        s.finish_drag()?;
        if s.input.is_some() || s.shade.get().is_some() {
            return Err("frame retention".into());
        }
        s.tool = Tool::Mask;
        s.down = Some(Point::new(s.view.x, s.view.y));
        s.cursor = Point::new(s.view.right(), s.view.bottom());
        s.finish_drag()?;
        s.shots[0].undo();
        s.shots[0].redo();
        s.show(Page::Edit)?;
        if s.output()?.pixels.iter().any(|p| *p != 0xff151925) {
            return Err("mask history".into());
        }
        s.paint(&buf);
        s.show(Page::Hidden)?;
        Ok(())
    };
    cycle()?;
    let gdi_before = count(GR_GDIOBJECTS);
    let user_before = count(GR_USEROBJECTS);
    for _ in 0..100 {
        cycle()?;
    }
    let gdi_after = count(GR_GDIOBJECTS);
    let user_after = count(GR_USEROBJECTS);
    fs::write(
        path.join("resources.txt"),
        format!("cycles=100\ngdi={gdi_before}->{gdi_after}\nuser={user_before}->{user_after}\n"),
    )?;
    if gdi_after > gdi_before + 4 {
        return Err("GDI handles retained after 100 edit cycles".into());
    }
    if user_after > user_before + 4 {
        return Err("USER handles retained after 100 edit cycles".into());
    }
    Ok(())
}
