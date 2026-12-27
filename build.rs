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

// ICO directory followed by bottom-up, 32-bit, uncompressed DIBs.
// Letter shapes are kept on a 32-unit grid to stay legible at 16 px.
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
        let stride = n.div_ceil(32) * 4;
        let mut mask = vec![0; (stride * n) as usize];
        for row in 0..n {
            for col in 0..n {
                let x = ((2 * col + 1) * 16 / n) as i32;
                let y = 31 - ((2 * row + 1) * 16 / n) as i32;
                let d = (7 - x.min(31 - x)).max(0);
                let e = (7 - y.min(31 - y)).max(0);
                let stem = ((4..8).contains(&x) || (24..28).contains(&x))
                    && ((7..11).contains(&y) || (13..25).contains(&y));
                let c = (10..22).contains(&x)
                    && (13..25).contains(&y)
                    && (x < 14 || !(16..22).contains(&y));
                let pixel: u32 = if d * d + e * e > 49 {
                    mask[(row * stride + col / 8) as usize] |= 0x80 >> (col % 8);
                    0
                } else if stem || c {
                    0xff18261e
                } else {
                    0xff92f1bf
                };
                images.extend(pixel.to_le_bytes());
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
