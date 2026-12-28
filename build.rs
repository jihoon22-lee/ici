//! Embed a versioned Windows icon without downloading a resource compiler.
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=packaging/ici.rc");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=ICI_RC");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // Cross-builds for local debugging can omit PE resources. Packaging
    // checks the final file version and runs on native Windows.
    if !cfg!(windows) && env::var_os("ICI_RC").is_none() {
        return;
    }
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let version = env!("CARGO_PKG_VERSION");
    let numeric = version.split('-').next().unwrap().replace('.', ",");
    let rc = include_str!("packaging/ici.rc")
        .replace("$VERSION", version)
        .replace("$NUMERIC", &numeric);
    fs::write(dir.join("ici.rc"), rc).unwrap();
    fs::write(dir.join("ici.ico"), icon()).unwrap();
    let compiler = env::var_os("ICI_RC")
        .map(PathBuf::from)
        .or_else(sdk)
        .unwrap_or_else(|| "rc.exe".into());
    let result = Command::new(compiler)
        .current_dir(&dir)
        .args(["/nologo", "/fo", "ici.res", "ici.rc"])
        .status()
        .expect("Install the Windows SDK or set ICI_RC to the resource compiler");
    assert!(result.success(), "failed to build Windows resources");
    println!(
        "cargo:rustc-link-arg-bin=ici={}",
        dir.join("ici.res").display()
    );
}

fn sdk() -> Option<PathBuf> {
    let root = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
    fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|d| d.path().join("x64/rc.exe"))
        .filter(|p| p.is_file())
        .max()
}

// ICO directory followed by bottom-up, 32-bit, uncompressed ARGB DIBs.
// Matches `ici::canvas::render_brand_icon` using smooth SDF squircle + crisp `ici` strokes.
fn icon() -> Vec<u8> {
    const SIZES: [u32; 6] = [16, 24, 32, 48, 64, 128];
    let mut out = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
    let mut images = vec![];
    for n in SIZES {
        let offset = 6 + 16 * SIZES.len() + images.len();
        let start = images.len();
        for value in [40, n, n * 2, 0x00200001, 0, n * n * 4, 0, 0, 0, 0] {
            images.extend(value.to_le_bytes());
        }
        let pixels = render_ico_pixels(n);
        let stride = n.div_ceil(32) * 4;
        let mut mask = vec![0u8; (stride * n) as usize];
        // ICO DIBs are bottom-up.
        for row in 0..n {
            let src_y = n - 1 - row;
            for col in 0..n {
                let p = pixels[(src_y * n + col) as usize];
                if (p >> 24) < 128 {
                    mask[(row * stride + col / 8) as usize] |= 0x80 >> (col % 8);
                }
                images.extend(p.to_le_bytes());
            }
        }
        images.extend(mask);
        out.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        out.extend(((images.len() - start) as u32).to_le_bytes());
        out.extend((offset as u32).to_le_bytes());
    }
    out.extend(images);
    out
}

fn render_ico_pixels(size: u32) -> Vec<u32> {
    let n = size as i32;
    let s = size as f32;
    let cx = s * 0.5;
    let cy = s * 0.5;
    let hx = s * 0.47;
    let hy = s * 0.47;
    let radius = s * 0.24;
    let rrect = |px: f32, py: f32| {
        let qx = (px - cx).abs() - (hx - radius);
        let qy = (py - cy).abs() - (hy - radius);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius
    };
    let cov = |d: f32| ((0.5 - d).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let blend = |dst: u32, src: u32, a: u8| {
        if a == 0 {
            return dst;
        }
        if a == 255 {
            return 0xff000000 | (src & 0xffffff);
        }
        let aa = u32::from(a);
        let inv = 255 - aa;
        let ch = |sh: u32| (((src >> sh) & 0xff) * aa + ((dst >> sh) & 0xff) * inv + 127) / 255;
        0xff000000 | (ch(16) << 16) | (ch(8) << 8) | ch(0)
    };
    let mut pixels = vec![0u32; (n * n) as usize];
    for y in 0..n {
        let py = y as f32 + 0.5;
        let t = (py / s).clamp(0.0, 1.0);
        let r = (158.0 - 20.0 * t) as u32;
        let g = (245.0 - 12.0 * t) as u32;
        let b = (198.0 - 14.0 * t) as u32;
        for x in 0..n {
            let a = cov(rrect(x as f32 + 0.5, py));
            if a != 0 {
                pixels[(y * n + x) as usize] = (u32::from(a) << 24) | (r << 16) | (g << 8) | b;
            }
        }
    }
    let ink = 0x15241c;
    let stroke = (s * 0.068).max(1.0);
    let dot_r = (s * 0.072).max(1.1);
    let lx = s * 0.22;
    let rx = s * 0.78;
    let dot_y = s * 0.27;
    let top_y = s * 0.44;
    let bot_y = s * 0.74;
    let circle = |pixels: &mut [u32], ux: f32, uy: f32, rad: f32| {
        for y in 0..n {
            let dy = y as f32 + 0.5 - uy;
            for x in 0..n {
                let dx = x as f32 + 0.5 - ux;
                let a = cov(dx.hypot(dy) - rad);
                if a != 0 {
                    let p = &mut pixels[(y * n + x) as usize];
                    *p = blend(*p, ink, a);
                }
            }
        }
    };
    let capsule = |pixels: &mut [u32], ax: f32, ay: f32, bx: f32, by: f32, rad: f32| {
        let abx = bx - ax;
        let aby = by - ay;
        let len2 = abx * abx + aby * aby;
        for y in 0..n {
            let py = y as f32 + 0.5;
            for x in 0..n {
                let px = x as f32 + 0.5;
                let apx = px - ax;
                let apy = py - ay;
                let t = if len2 > 1e-6 {
                    ((apx * abx + apy * aby) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let d = (apx - abx * t).hypot(apy - aby * t) - rad;
                let a = cov(d);
                if a != 0 {
                    let p = &mut pixels[(y * n + x) as usize];
                    *p = blend(*p, ink, a);
                }
            }
        }
    };
    circle(&mut pixels, lx, dot_y, dot_r);
    capsule(&mut pixels, lx, top_y, lx, bot_y, stroke);
    circle(&mut pixels, rx, dot_y, dot_r);
    capsule(&mut pixels, rx, top_y, rx, bot_y, stroke);
    let (c_cx, c_cy, c_rad) = (s * 0.52, s * 0.59, s * 0.145);
    let (start_ang, end_ang) = (0.58f32, std::f32::consts::TAU - 0.58f32);
    let mut prev = (
        c_cx + c_rad * start_ang.cos(),
        c_cy + c_rad * start_ang.sin(),
    );
    for i in 1..=16 {
        let ang = start_ang + (end_ang - start_ang) * (i as f32 / 16.0);
        let next = (c_cx + c_rad * ang.cos(), c_cy + c_rad * ang.sin());
        capsule(&mut pixels, prev.0, prev.1, next.0, next.1, stroke);
        prev = next;
    }
    for y in 0..n {
        let py = y as f32 + 0.5;
        for x in 0..n {
            let a = cov(rrect(x as f32 + 0.5, py));
            let p = &mut pixels[(y * n + x) as usize];
            *p = (u32::from(a) << 24) | (*p & 0xffffff);
        }
    }
    pixels
}
