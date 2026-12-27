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
    fs::write(path.join("stage.txt"), "render")?;
    let src = sample()?;
    frames(path, &src)?;
    let mut shot = Shot::new(src.crop(Area::new(60, 42, 720, 376)).ok_or("crop")?);
    let a = shot.render(None);
    shot.add(Mark {
        tool: Tool::Arrow,
        a: Point::new(500, 282),
        b: Point::new(578, 181),
    });
    shot.add(Mark {
        tool: Tool::Mask,
        a: Point::new(31, 169),
        b: Point::new(240, 229),
    });
    let b = shot.render(None);
    let pic = card(&a, Some(&b), Intent::Layout.text())?;
    let png = pic.png()?;
    if pic.pixels != Image::read_png(std::io::Cursor::new(&png))?.pixels {
        return Err("PNG".into());
    }
    fs::write(path.join("pair.png"), png)?;
    fs::write(path.join("mark.png"), b.png()?)?;
    if output::dib(&a).len() != 40 + a.pixels.len() * 4 {
        return Err("DIB".into());
    }
    for tag in ["ko", "en-US"] {
        fs::write(path.join("stage.txt"), format!("ocr {tag}"))?;
        let result = native::recognize(&a, tag).unwrap_or_else(|s| format!("unavailable: {s}"));
        fs::write(path.join(format!("{tag}.txt")), result)?;
    }
    fs::remove_file(path.join("stage.txt"))?;
    fs::write(path.join("complete.txt"), "OK")?;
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
            s.paint(&dest);
            fs::write(path.join("select.png"), dest.image()?.png()?)?;
        }
        s.finish_drag()?;
        if s.input.is_some() {
            return Err("uncropped source".into());
        }
        if i == 0 {
            s.shots[0].add(Mark {
                tool: Tool::Arrow,
                a: Point::new(510, 300),
                b: Point::new(620, 196),
            });
            s.show(Page::Edit)?;
            s.paint(&dest);
            fs::write(path.join("edit.png"), dest.image()?.png()?)?;
            s.show(Page::Hidden)?;
        } else {
            s.show(Page::Pair)?;
            s.paint(&dest);
            fs::write(path.join("preview.png"), dest.image()?.png()?)?;
        }
    }
    Ok(())
}
