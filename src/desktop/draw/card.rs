//! Exportable A/B handoff cards (adaptive horizontal/vertical layout) and callout stamps.
use super::{CENTER, INK, LEFT, PAPER, RIGHT, Surface};
use ici::image::{Area, Image};
use windows_sys::Win32::Graphics::Gdi::{DT_CALCRECT, DT_EDITCONTROL, DT_WORDBREAK};

pub fn recommend_vertical(a: &Image, b: &Image) -> bool {
    let ra = a.w as f64 / a.h.max(1) as f64;
    let rb = b.w as f64 / b.h.max(1) as f64;
    (ra >= 2.2 && rb >= 2.2) || (ra + rb) >= 4.8
}

/// The preview, clipboard and file all consume the same flattened image.
pub fn card(a: &Image, b: Option<&Image>, request: &str) -> Result<Image, String> {
    card_with_layout(a, b, request, false)
}

struct CardSlot<'a> {
    badge: Area,
    label_area: Area,
    frame: Area,
    tag: &'static str,
    title: &'static str,
    accent: u32,
    img: &'a Image,
}

struct CardMetrics {
    w: i32,
    text_top: i32,
    badge_radius: f32,
    frame_radius: f32,
    badge_font: i32,
    brand_font: i32,
    req_font: i32,
}

pub fn card_with_layout(
    a: &Image,
    b: Option<&Image>,
    request: &str,
    vertical: bool,
) -> Result<Image, String> {
    let max_scale = |img: &Image| if img.w.max(img.h) < 320 { 1.5 } else { 1.0 };
    let pad = 36;
    let err = "이미지 생성에 필요한 메모리가 부족합니다.";
    let style = DT_WORDBREAK | DT_EDITCONTROL;

    let (metrics, slots): (CardMetrics, Vec<CardSlot<'_>>) = if let Some(b_img) = b
        && vertical
    {
        let col = a.w.max(b_img.w).clamp(640, 1320);
        let fit_h = |i: &Image| {
            let s = (col as f64 / i.w.max(1) as f64).min(max_scale(i));
            ((i.h as f64 * s).round() as i32).clamp(110, 620)
        };
        let ha = fit_h(a);
        let hb = fit_h(b_img);
        let y_a = 88;
        let y_b_header = y_a + ha + 28;
        let y_b = y_b_header + 54;
        (
            CardMetrics {
                w: col + pad * 2,
                text_top: y_b + hb + 36,
                badge_radius: 10.0,
                frame_radius: 12.0,
                badge_font: 24,
                brand_font: 28,
                req_font: 30,
            },
            vec![
                CardSlot {
                    badge: Area::new(pad, 24, 40, 40),
                    label_area: Area::new(pad + 54, 24, col - 140, 40),
                    frame: Area::new(pad, y_a, col, ha),
                    tag: "A",
                    title: "대상 화면",
                    accent: 0x5943dd,
                    img: a,
                },
                CardSlot {
                    badge: Area::new(pad, y_b_header, 40, 40),
                    label_area: Area::new(pad + 54, y_b_header, col - 140, 40),
                    frame: Area::new(pad, y_b, col, hb),
                    tag: "B",
                    title: "참고 화면",
                    accent: 0x00775e,
                    img: b_img,
                },
            ],
        )
    } else {
        let pair = b.is_some();
        let col = match b {
            Some(b_img) => a.w.max(b_img.w).clamp(460, 740),
            None => a.w.clamp(640, 1440),
        };
        let gap = 36;
        let media_h = |i: &Image| {
            let s = (col as f64 / i.w.max(1) as f64).min(max_scale(i));
            (i.h as f64 * s).round() as i32
        };
        let h = media_h(a).max(b.map_or(0, media_h)).clamp(180, 1080);
        let slots = std::iter::once(a)
            .chain(b)
            .enumerate()
            .map(|(index, img)| {
                let x = pad + index as i32 * (col + gap);
                CardSlot {
                    badge: Area::new(x, 24, 42, 42),
                    label_area: Area::new(x + 56, 24, col - 140, 42),
                    frame: Area::new(x, 86, col, h),
                    tag: if index == 0 { "A" } else { "B" },
                    title: if index == 0 {
                        "대상 화면"
                    } else {
                        "참고 화면"
                    },
                    accent: if index == 0 { 0x5943dd } else { 0x00775e },
                    img,
                }
            })
            .collect();
        (
            CardMetrics {
                w: if pair {
                    col * 2 + pad * 2 + gap
                } else {
                    col + pad * 2
                },
                text_top: 88 + h + 36,
                badge_radius: 11.0,
                frame_radius: 13.0,
                badge_font: 25,
                brand_font: 29,
                req_font: 31,
            },
            slots,
        )
    };

    let w = metrics.w;
    let text_box = Area::new(pad, metrics.text_top, w - pad * 2, 5000);
    let text_h = if request.trim().is_empty() {
        0
    } else {
        Surface::new(1, 1).ok_or(err)?.text(
            text_box,
            request,
            metrics.req_font,
            true,
            INK,
            style | DT_CALCRECT,
        )
    };
    let total_h = if text_h > 0 {
        metrics.text_top + text_h + 34
    } else {
        metrics.text_top
    };
    let surface = Surface::new(w, total_h).ok_or(err)?;
    surface.rect(Area::new(0, 0, w, surface.h), PAPER, 0);
    surface.canvas(|c| {
        c.stroke_rounded_rect(Area::new(0, 0, w, surface.h), 0.0, 2.0, 0xd8ddd5, 255);
        for slot in &slots {
            c.fill_rounded_rect(slot.badge, metrics.badge_radius, slot.accent, 255);
            c.fill_rounded_rect(slot.frame, metrics.frame_radius, 0xffffff, 255);
            c.stroke_rounded_rect(slot.frame, metrics.frame_radius, 1.5, 0xd8ddd5, 255);
        }
        if text_h > 0 {
            c.fill_rect(
                Area::new(pad, metrics.text_top - 16, w - pad * 2, 1),
                0xd8ddd5,
                255,
            );
        }
    });
    for slot in &slots {
        surface.text(
            slot.badge,
            slot.tag,
            metrics.badge_font,
            true,
            0xffffff,
            CENTER,
        );
        surface.text(
            slot.label_area,
            slot.title,
            metrics.badge_font,
            true,
            INK,
            LEFT,
        );
        let inner = Area::new(
            slot.frame.x + 8,
            slot.frame.y + 8,
            slot.frame.w - 16,
            (slot.frame.h - 16).max(16),
        );
        surface.blit(
            slot.img,
            inner.fit(slot.img.w, slot.img.h, max_scale(slot.img)),
        );
    }
    surface.text(
        Area::new(w - pad - 76, 22, 76, 42),
        "ici.",
        metrics.brand_font,
        true,
        0x4b5c53,
        RIGHT,
    );
    if text_h > 0 {
        surface.text(text_box, request, metrics.req_font, true, INK, style);
    }
    surface.image()
}

/// Pre-render an anti-aliased high-contrast callout label stamp with ClearType Korean text.
pub fn render_callout_stamp(
    text: &str,
    ink: ici::marks::Ink,
    source_edge: i32,
) -> Option<ici::edit::Stamp> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let font_px = ((source_edge + 350) / 38).clamp(16, 42) + (ink.weight.clamp(1, 3) - 1) * 4;
    let max_w = (source_edge / 2).clamp(220, 560);
    let (tw, th) = Surface::new(1, 1)?.measure_text(trimmed, font_px, true, max_w);
    let pad_x = (font_px * 7 / 10).max(12);
    let pad_y = (font_px * 4 / 10).max(8);
    let pw = (tw + pad_x * 2 + 4).clamp(40, 1200);
    let ph = (th + pad_y * 2 + 4).clamp(28, 600);
    let surface = Surface::new(pw, ph)?;
    let pill = Area::new(1, 1, pw - 2, ph - 2);
    let radius = (ph as f32 * 0.32).clamp(8.0, 16.0);
    surface.rect(Area::new(0, 0, pw, ph), ink.color, 0);
    let text_color = if ink.color == ici::marks::PALETTE[4] {
        0x14171e
    } else {
        0xffffff
    };
    surface.text(
        Area::new(1 + pad_x, 1 + pad_y, tw + 4, th + 4),
        trimmed,
        font_px,
        true,
        text_color,
        DT_WORDBREAK | DT_EDITCONTROL,
    );
    surface.canvas(|c| {
        c.stroke_rounded_rect(pill, radius, 1.8, 0xffffff, 235);
    });
    let mut img = surface.image().ok()?;
    let cx = pill.x as f32 + pill.w as f32 * 0.5;
    let cy = pill.y as f32 + pill.h as f32 * 0.5;
    let hx = pill.w as f32 * 0.5;
    let hy = pill.h as f32 * 0.5;
    for y in 0..ph {
        let py = y as f32 + 0.5;
        for x in 0..pw {
            let px = x as f32 + 0.5;
            let qx = (px - cx).abs() - (hx - radius);
            let qy = (py - cy).abs() - (hy - radius);
            let mx = qx.max(0.0);
            let my = qy.max(0.0);
            let d = (mx * mx + my * my).sqrt() + qx.max(qy).min(0.0) - radius;
            let cov = ((0.5 - d).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            let p = &mut img.pixels[(y * pw + x) as usize];
            *p = (cov << 24) | (*p & 0xffffff);
        }
    }
    Some(ici::edit::Stamp {
        w: pw,
        h: ph,
        pixels: img.pixels,
    })
}
