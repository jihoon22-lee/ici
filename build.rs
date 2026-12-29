//! Embed a versioned Windows icon without downloading a resource compiler.
#[path = "src/brand_icon.rs"]
mod brand_icon;

use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=packaging/ici.rc");
    println!("cargo:rerun-if-changed=packaging/ici.manifest");
    println!("cargo:rerun-if-changed=src/brand_icon.rs");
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
    let dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    let version = env!("CARGO_PKG_VERSION");
    let numeric = version
        .split('-')
        .next()
        .expect("CARGO_PKG_VERSION is non-empty")
        .replace('.', ",");
    let rc = include_str!("packaging/ici.rc")
        .replace("$VERSION", version)
        .replace("$NUMERIC", &numeric);
    fs::write(dir.join("ici.rc"), rc).expect("write generated ici.rc");
    fs::write(
        dir.join("ici.manifest"),
        include_str!("packaging/ici.manifest"),
    )
    .expect("write ici.manifest");
    fs::write(dir.join("ici.ico"), icon()).expect("write generated ici.ico");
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
// Uses the shared `src/brand_icon.rs` SDF renderer so PE and tray icons stay identical.
fn icon() -> Vec<u8> {
    const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
    let mut out = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
    let mut images = vec![];
    for n in SIZES {
        let offset = 6 + 16 * SIZES.len() + images.len();
        let start = images.len();
        for value in [40, n, n * 2, 0x00200001, 0, n * n * 4, 0, 0, 0, 0] {
            images.extend(value.to_le_bytes());
        }
        let pixels = brand_icon::render_brand_icon(n);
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
        let dir_dim = if n >= 256 { 0u8 } else { n as u8 };
        out.extend([dir_dim, dir_dim, 0, 0, 1, 0, 32, 0]);
        out.extend(((images.len() - start) as u32).to_le_bytes());
        out.extend((offset as u32).to_le_bytes());
    }
    out.extend(images);
    out
}
