//! Ink color palette and stroke weight for marks.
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
