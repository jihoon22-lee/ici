//! Numbered badges are rasterised directly so clipboard, PNG, and preview agree.
use crate::image::{Area, Image, Point};

pub const PALETTE: [u32; 5] = [0xff4d20, 0x7c49ff, 0x008758, 0x006cca, 0xfcbe20];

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

const DIGITS: [[u8; 7]; 10] = [
    [14, 17, 19, 21, 25, 17, 14],
    [4, 12, 4, 4, 4, 4, 14],
    [14, 17, 1, 2, 4, 8, 31],
    [30, 1, 1, 14, 1, 1, 30],
    [2, 6, 10, 18, 31, 2, 2],
    [31, 16, 16, 30, 1, 1, 30],
    [6, 8, 16, 30, 17, 17, 14],
    [31, 1, 2, 4, 8, 8, 8],
    [14, 17, 17, 14, 17, 17, 14],
    [14, 17, 17, 15, 1, 2, 12],
];

pub fn badge(img: &mut Image, at: Point, number: usize, color: u32) {
    let unit = ((img.w.max(img.h) + 500) / 550).clamp(2, 8);
    let radius = unit * 8;
    let (cx, cy) = (at.x, at.y);
    for y in -radius..=radius {
        let w = (((radius * radius - y * y) as f64).sqrt().round()) as i32;
        img.fill(Area::new(cx - w, cy + y, 2 * w + 1, 1), 0xffffff);
        if y.abs() <= radius - 2 {
            let w = ((((radius - 2).pow(2) - y * y) as f64).sqrt().round()) as i32;
            img.fill(Area::new(cx - w, cy + y, 2 * w + 1, 1), color)
        }
    }
    let digits = number.to_string();
    let ink = if color == PALETTE[4] {
        0x191c23
    } else {
        0xffffff
    };
    for (i, c) in digits.bytes().enumerate() {
        let left = cx - (digits.len() as i32 * 6 - 1) * unit / 2 + i as i32 * 6 * unit;
        for (y, bits) in DIGITS[(c - b'0') as usize].iter().enumerate() {
            for x in 0..5 {
                if bits & (16 >> x) != 0 {
                    img.fill(
                        Area::new(
                            left + x * unit,
                            cy - 7 * unit / 2 + y as i32 * unit,
                            unit,
                            unit,
                        ),
                        ink,
                    )
                }
            }
        }
    }
}
