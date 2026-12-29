//! Unified semantic design tokens for live overlay chrome, export cards, and pins.

pub const BG: u32 = 0x14171e;
pub const DOCK: u32 = 0x1c202a;
pub const DOCK_BORDER: u32 = 0x3a4356;
pub const BORDER_STRONG: u32 = 0x4f5a72;
pub const BTN: u32 = 0x252b38;
pub const BTN_HOVER: u32 = 0x343c4e;
pub const BTN_ACTIVE: u32 = 0x5d4ce4;
pub const BTN_ACTIVE_BORDER: u32 = 0x8072f0;
pub const BTN_DISABLED: u32 = 0x191d26;
pub const KEYCAP_BG: u32 = 0x151821;
pub const KEYCAP_PRIMARY_BG: u32 = 0x76d6a4;
pub const KEYCAP_ACTIVE_BG: u32 = 0x4939c7;
pub const KEYCAP_ACTIVE_FG: u32 = 0xe7e4ff;
pub const KEYCAP_FG: u32 = 0x9aa4b8;
pub const ENTRY_BG: u32 = 0x1b202b;
pub const PAPER: u32 = 0xf4f5f1;
pub const MUTED: u32 = 0x9aa4b8;
pub const DISABLED_FG: u32 = 0x6b758a;
pub const MINT: u32 = 0x92f1bf;
pub const MINT_HOVER: u32 = 0xa9f6ce;
pub const MINT_DARK: u32 = 0x008758;
pub const INK: u32 = 0x13221b;
pub const DANGER: u32 = 0xff5d52;
pub const DANGER_TEXT: u32 = 0xffd7d4;
pub const MASK_DARK: u32 = 0x151925;
pub const CLICK_THROUGH_ACCENT: u32 = 0xfcbe20;

// Export handoff card tokens.
pub const CARD_BORDER: u32 = 0xd2d7cf;
pub const CARD_FRAME_BG: u32 = 0xebeee9;
pub const CARD_BRAND_FG: u32 = 0x6a7870;
pub const CARD_SUBTITLE_FG: u32 = 0x3a4640;
pub const ACCENT_A: u32 = 0x5943dd;
pub const ACCENT_B: u32 = 0x00775e;

// Four-tier corner radii (logical dp).
pub const RADIUS_SM: i32 = 6;
pub const RADIUS_MD: i32 = 10;
pub const RADIUS_LG: i32 = 14;
