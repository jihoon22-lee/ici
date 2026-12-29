//! Exportable A/B handoff cards (adaptive horizontal/vertical layout) and callout stamps.
use super::{
    ACCENT_A, ACCENT_B, CARD_BORDER, CARD_BRAND_FG, CARD_FRAME_BG, CARD_SUBTITLE_FG, CENTER, INK,
    LEFT, PAPER, RIGHT, Surface,
};
use ici::image::{Area, Image};
use windows_sys::Win32::Graphics::Gdi::{DT_CALCRECT, DT_EDITCONTROL, DT_WORDBREAK};

pub use ici::pin_math::recommend_vertical;

/// The preview, clipboard and file all consume the same flattened image.
pub fn card(a: &Image, b: Option<&Image>, request: &str) -> Result<Image, String> {
    card_with_layout(a, b, request, false)
}

struct CardSlot<'a> {
    badge: Option<Area>,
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
    req_font: i32,
    sub_font: i32,
    connector: Option<(i32, i32)>,
}

pub fn card_with_layout(
    a: &Image,
    b: Option<&Image>,
    request: &str,
    vertical: bool,
) -> Result<Image, String> {
    card_with_options(a, b, request, vertical, ("대상 화면", "참고 화면"))
}

pub fn card_with_options(
    a: &Image,
    b: Option<&Image>,
    request: &str,
    vertical: bool,
    titles: (&'static str, &'static str),
) -> Result<Image, String> {
    let max_scale = |img: &Image| if img.w.max(img.h) < 320 { 1.5 } else { 1.0 };
    let pad = 32;
    let header_h = 38;
    let header_to_frame = 16;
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
        let y_a_hdr = 24;
        let y_a = y_a_hdr + header_h + header_to_frame;
        let y_b_hdr = y_a + ha + 28;
        let y_b = y_b_hdr + header_h + header_to_frame;
        (
            CardMetrics {
                w: col + pad * 2,
                text_top: y_b + hb + 30,
                badge_radius: 10.0,
                frame_radius: 12.0,
                badge_font: 22,
                req_font: 28,
                sub_font: 23,
                connector: None,
            },
            vec![
                CardSlot {
                    badge: Some(Area::new(pad, y_a_hdr, header_h, header_h)),
                    label_area: Area::new(pad + header_h + 12, y_a_hdr, col - 140, header_h),
                    frame: Area::new(pad, y_a, col, ha),
                    tag: "A",
                    title: titles.0,
                    accent: ACCENT_A,
                    img: a,
                },
                CardSlot {
                    badge: Some(Area::new(pad, y_b_hdr, header_h, header_h)),
                    label_area: Area::new(pad + header_h + 12, y_b_hdr, col - 140, header_h),
                    frame: Area::new(pad, y_b, col, hb),
                    tag: "B",
                    title: titles.1,
                    accent: ACCENT_B,
                    img: b_img,
                },
            ],
        )
    } else if let Some(b_img) = b {
        let col = a.w.max(b_img.w).clamp(460, 740);
        let gap = 40;
        let media_h = |i: &Image| {
            let s = (col as f64 / i.w.max(1) as f64).min(max_scale(i));
            (i.h as f64 * s).round() as i32
        };
        let h = media_h(a).max(media_h(b_img)).clamp(180, 1080);
        let y_hdr = 24;
        let y_frame = y_hdr + header_h + header_to_frame;
        let slots = [a, b_img]
            .into_iter()
            .enumerate()
            .map(|(index, img)| {
                let x = pad + index as i32 * (col + gap);
                CardSlot {
                    badge: Some(Area::new(x, y_hdr, header_h, header_h)),
                    label_area: Area::new(x + header_h + 12, y_hdr, col - 140, header_h),
                    frame: Area::new(x, y_frame, col, h),
                    tag: if index == 0 { "A" } else { "B" },
                    title: if index == 0 { titles.0 } else { titles.1 },
                    accent: if index == 0 { ACCENT_A } else { ACCENT_B },
                    img,
                }
            })
            .collect();
        (
            CardMetrics {
                w: col * 2 + pad * 2 + gap,
                text_top: y_frame + h + 30,
                badge_radius: 10.0,
                frame_radius: 12.0,
                badge_font: 22,
                req_font: 29,
                sub_font: 24,
                connector: Some((pad + col + gap / 2, y_frame + h / 2)),
            },
            slots,
        )
    } else {
        // Single-shot memo card: omit [A] badge/header completely for a clean handoff card.
        let col = a.w.clamp(640, 1440);
        let s = (col as f64 / a.w.max(1) as f64).min(max_scale(a));
        let h = ((a.h as f64 * s).round() as i32).clamp(180, 1080);
        let y_frame = pad;
        (
            CardMetrics {
                w: col + pad * 2,
                text_top: y_frame + h + 28,
                badge_radius: 10.0,
                frame_radius: 12.0,
                badge_font: 22,
                req_font: 28,
                sub_font: 23,
                connector: None,
            },
            vec![CardSlot {
                badge: None,
                label_area: Area::default(),
                frame: Area::new(pad, y_frame, col, h),
                tag: "",
                title: "",
                accent: ACCENT_A,
                img: a,
            }],
        )
    };

    let w = metrics.w;
    let trimmed = request.trim();
    let (primary_line, secondary_lines) = if let Some((first, rest)) = trimmed.split_once('\n') {
        let rest = rest.trim();
        if rest.is_empty() {
            (first.trim(), "")
        } else {
            (first.trim(), rest)
        }
    } else {
        (trimmed, "")
    };

    let text_w = (w - pad * 2 - 64).max(160);
    let measure_surf = Surface::new(1, 1).ok_or(err)?;
    let primary_h = if primary_line.is_empty() {
        0
    } else {
        measure_surf.text(
            Area::new(pad, metrics.text_top, text_w, 4000),
            primary_line,
            metrics.req_font,
            true,
            INK,
            style | DT_CALCRECT,
        )
    };
    let secondary_h = if secondary_lines.is_empty() {
        0
    } else {
        measure_surf.text(
            Area::new(pad, metrics.text_top, text_w, 4000),
            secondary_lines,
            metrics.sub_font,
            false,
            CARD_SUBTITLE_FG,
            style | DT_CALCRECT,
        )
    };
    let text_gap = if primary_h > 0 && secondary_h > 0 {
        8
    } else {
        0
    };
    let text_h = primary_h + text_gap + secondary_h;
    let total_h = if text_h > 0 {
        metrics.text_top + text_h + 30
    } else {
        metrics.text_top + 16
    };
    let surface = Surface::new(w, total_h).ok_or(err)?;
    surface.rect(Area::new(0, 0, w, surface.h), PAPER, 0);
    surface.canvas(|c| {
        c.stroke_rounded_rect(Area::new(0, 0, w, surface.h), 0.0, 2.0, CARD_BORDER, 255);
        for slot in &slots {
            if let Some(badge) = slot.badge {
                c.fill_rounded_rect(badge, metrics.badge_radius, slot.accent, 255);
            }
            c.fill_rounded_rect(slot.frame, metrics.frame_radius, CARD_FRAME_BG, 255);
            c.stroke_rounded_rect(slot.frame, metrics.frame_radius, 1.5, CARD_BORDER, 255);
        }
        if let Some((cx, cy)) = metrics.connector {
            c.fill_circle(cx as f32, cy as f32, 16.0, PAPER, 255);
            c.stroke_rounded_rect(
                Area::new(cx - 16, cy - 16, 32, 32),
                16.0,
                1.5,
                CARD_BORDER,
                255,
            );
        }
        if text_h > 0 {
            c.fill_rect(
                Area::new(pad, metrics.text_top - 14, w - pad * 2, 1),
                CARD_BORDER,
                255,
            );
        }
    });
    for slot in &slots {
        if let Some(badge) = slot.badge {
            surface.text(badge, slot.tag, metrics.badge_font, true, 0xffffff, CENTER);
            surface.text(
                slot.label_area,
                slot.title,
                metrics.badge_font,
                true,
                INK,
                LEFT,
            );
        }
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
    if let Some((cx, cy)) = metrics.connector {
        surface.text(
            Area::new(cx - 16, cy - 16, 32, 32),
            "→",
            20,
            true,
            CARD_BRAND_FG,
            CENTER,
        );
    }
    if primary_h > 0 {
        surface.text(
            Area::new(pad, metrics.text_top, text_w, primary_h + 12),
            primary_line,
            metrics.req_font,
            true,
            INK,
            style,
        );
    }
    if secondary_h > 0 {
        surface.text(
            Area::new(
                pad,
                metrics.text_top + primary_h + text_gap,
                text_w,
                secondary_h + 12,
            ),
            secondary_lines,
            metrics.sub_font,
            false,
            CARD_SUBTITLE_FG,
            style,
        );
    }
    // Subtle brand mark at bottom-right so it never competes with A/B titles.
    surface.text(
        Area::new(w - pad - 56, total_h - 32, 56, 22),
        "ici.",
        17,
        true,
        CARD_BRAND_FG,
        RIGHT,
    );
    surface.image()
}

/// Pre-render an anti-aliased high-contrast callout label stamp (grayscale AA
/// avoids ClearType RGB subpixel fringing on transparent alpha boundaries).
pub fn render_callout_stamp(
    text: &str,
    ink: ici::marks::Ink,
    img_w: i32,
    img_h: i32,
) -> Option<ici::edit::Stamp> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let source_edge = img_w.max(img_h).max(64);
    let max_font_for_h = ((img_h - 14) / 2).clamp(13, 44);
    let font_px = (((source_edge + 350) / 38).clamp(15, 40) + (ink.weight.clamp(1, 3) - 1) * 4)
        .min(max_font_for_h);
    let max_w = (img_w - 24).clamp(120, (source_edge / 2).clamp(220, 560));
    let (tw, th) = Surface::new(1, 1)?.measure_text(trimmed, font_px, true, max_w);
    let pad_x = (font_px * 7 / 10).max(10);
    let pad_y = (font_px * 4 / 10).max(6);
    let pw = (tw + pad_x * 2 + 4).clamp(36, img_w.clamp(120, 1200));
    let ph = (th + pad_y * 2 + 4).clamp(24, img_h.clamp(48, 600));
    let surface = Surface::new(pw, ph)?;
    let pill = Area::new(1, 1, pw - 2, ph - 2);
    let radius = (ph as f32 * 0.32).clamp(7.0, 16.0);
    surface.rect(Area::new(0, 0, pw, ph), ink.color, 0);
    let text_color = ici::marks::text_on(ink.color);
    let border_color = ici::marks::outline_for(ink.color);
    surface.text_aa(
        Area::new(1 + pad_x, 1 + pad_y, tw + 4, th + 4),
        trimmed,
        font_px,
        text_color,
        DT_WORDBREAK | DT_EDITCONTROL,
    );
    surface.canvas(|c| {
        c.stroke_rounded_rect(pill, radius, 1.8, border_color, 235);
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
