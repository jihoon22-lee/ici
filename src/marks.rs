//! WCAG-checked ink color palette, contrast-adaptive outlines, and stroke weight for marks.
pub const PALETTE: [u32; 5] = [0xe03b12, 0x7c49ff, 0x008758, 0x006cca, 0xfcbe20];
pub const PALETTE_NAMES: [&str; 5] = ["주황", "보라", "초록", "파랑", "노랑"];
const LEGACY_ORANGE: u32 = 0xff4d20;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Ink {
    pub color: u32,
    pub weight: i32,
}

impl Default for Ink {
    fn default() -> Self {
        Self {
            color: PALETTE[0],
            weight: 1,
        }
    }
}

/// Normalize legacy saved colors (e.g. v0.2 `#FF4D20` -> WCAG AA `#E03B12`).
pub fn normalize_palette_color(rgb: u32) -> Option<u32> {
    if PALETTE.contains(&rgb) {
        Some(rgb)
    } else if rgb == LEGACY_ORANGE {
        Some(PALETTE[0])
    } else {
        None
    }
}

pub fn ink_name(rgb: u32) -> &'static str {
    PALETTE
        .iter()
        .position(|&c| c == rgb)
        .map_or("사용자 색", |idx| PALETTE_NAMES[idx])
}

/// High-contrast outline halo color so yellow marks stay legible on white UIs
/// and darker marks stay legible on dark themes.
pub fn outline_for(rgb: u32) -> u32 {
    if rgb == PALETTE[4] {
        0x14171e
    } else {
        0xffffff
    }
}

/// High-contrast foreground text color for filled badges and callouts.
pub fn text_on(rgb: u32) -> u32 {
    if rgb == PALETTE[4] {
        0x14171e
    } else {
        0xffffff
    }
}
