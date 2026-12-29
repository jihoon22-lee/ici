//! Standalone zero-dependency SDF brand icon renderer for `ici`.
//! Shared directly between `build.rs` (Windows PE `.ico`) and `ici::canvas` (tray icon)
//! so the executable and tray icon stay pixel-identical without code duplication.

#[inline(always)]
fn len2d(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

#[inline]
fn cov(d: f32) -> u8 {
    ((0.5 - d).clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

#[inline]
fn blend(dst: u32, src: u32, a: u8) -> u32 {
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
}

/// Render the unified anti-aliased `ici` brand icon as ARGB (`0xAARRGGBB`) pixels.
pub fn render_brand_icon(size: u32) -> Vec<u32> {
    let n = size.clamp(16, 256) as i32;
    let s = n as f32;
    let cx = s * 0.5;
    let cy = s * 0.5;
    let hx = s * 0.47;
    let hy = s * 0.47;
    let radius = s * 0.24;
    let rrect = |px: f32, py: f32| {
        let qx = (px - cx).abs() - (hx - radius);
        let qy = (py - cy).abs() - (hy - radius);
        len2d(qx.max(0.0), qy.max(0.0)) + qx.max(qy).min(0.0) - radius
    };

    // 1. Mint rounded squircle with subtle top-to-bottom depth gradient.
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

    // 2. Crisp `ici` mark blended onto the opaque mint interior with optical
    // small-size spacing so `i-c-i` stays cleanly separated even at 16px tray DPI.
    let ink = 0x15241c;
    let stroke = (s * 0.055).clamp(0.85, 14.0);
    let dot_r = (s * 0.062).clamp(0.95, 15.0);
    let lx = s * 0.20;
    let rx = s * 0.80;
    let dot_y = s * 0.25;
    let top_y = s * 0.44;
    let bot_y = s * 0.75;

    let circle = |pixels: &mut [u32], ux: f32, uy: f32, rad: f32| {
        let pad = rad + 1.5;
        let x0 = ((ux - pad).floor() as i32).max(0);
        let y0 = ((uy - pad).floor() as i32).max(0);
        let x1 = ((ux + pad).ceil() as i32).min(n);
        let y1 = ((uy + pad).ceil() as i32).min(n);
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - uy;
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - ux;
                let a = cov(len2d(dx, dy) - rad);
                if a != 0 {
                    let p = &mut pixels[(y * n + x) as usize];
                    *p = blend(*p, ink, a);
                }
            }
        }
    };
    let capsule = |pixels: &mut [u32], ax: f32, ay: f32, bx: f32, by: f32, rad: f32| {
        let pad = rad + 1.5;
        let x0 = ((ax.min(bx) - pad).floor() as i32).max(0);
        let y0 = ((ay.min(by) - pad).floor() as i32).max(0);
        let x1 = ((ax.max(bx) + pad).ceil() as i32).min(n);
        let y1 = ((ay.max(by) + pad).ceil() as i32).min(n);
        let abx = bx - ax;
        let aby = by - ay;
        let len2 = abx * abx + aby * aby;
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let apx = x as f32 + 0.5 - ax;
                let apy = py - ay;
                let t = if len2 > 1e-6 {
                    ((apx * abx + apy * aby) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let d = len2d(apx - abx * t, apy - aby * t) - rad;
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

    // Center 'c' arc (horizontally symmetric at 0.50 with clean separation from both `i`s).
    let (c_cx, c_cy, c_rad) = (s * 0.50, s * 0.595, s * 0.125);
    let (start_ang, end_ang) = (0.62f32, std::f32::consts::TAU - 0.62f32);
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

    // 3. Restore exact squircle corner alpha mask.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brand_icon_renders_squircle_mask_and_ink_at_all_ico_sizes() {
        for size in [16, 24, 32, 48, 64, 128, 256] {
            let icon = render_brand_icon(size);
            assert_eq!(icon.len(), (size * size) as usize);
            assert_eq!(icon[0] >> 24, 0, "top-left corner must be transparent");
            assert_eq!(
                icon[(size * size / 2 + size / 2) as usize] >> 24,
                255,
                "center must be opaque"
            );
            assert!(
                icon.iter()
                    .any(|&p| (p >> 24) == 255 && (p & 0xffffff) == 0x15241c),
                "expected crisp dark ink pixels at size {size}"
            );
        }
    }
}
