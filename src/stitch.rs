//! Deterministic manual-scroll stitching built on `align.rs` luminance helpers.
//!
//! Strictly passive: `ici` NEVER injects synthetic scroll events (`SendInput` / `WM_MOUSEWHEEL`).
//! The user scrolls manually while frames are fed into `ScrollStitcher::push_frame`.

use crate::{
    align::{downsample_2x, luma_full},
    image::{Area, Image},
};

pub const MAX_STITCH_HEIGHT: i32 = 24_000;
pub const MAX_STITCH_PIXELS: usize = 40_000_000;
const STICKY_ROW_SAD_LIMIT: u32 = 2;
const MATCH_MAX_AVG_SAD: u32 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StitchStep {
    Added {
        total_height: i32,
        frames: usize,
        dy: i32,
    },
    Duplicate,
    Reversed,
    LowConfidence,
    LimitReached,
}

/// Detect unchanged sticky header and footer band heights between two equal-sized luma frames.
pub fn detect_sticky_bands(prev: &[u8], next: &[u8], w: i32, h: i32) -> (i32, i32) {
    if w <= 0 || h <= 0 {
        return (0, 0);
    }
    let wu = w as usize;
    let hu = h as usize;
    let cap = hu / 3;
    let row_sad = |y: usize| -> u32 {
        let start = y * wu;
        let a = &prev[start..start + wu];
        let b = &next[start..start + wu];
        let sum: u64 = a
            .iter()
            .zip(b)
            .map(|(&va, &vb)| u64::from(va.abs_diff(vb)))
            .sum();
        (sum / wu.max(1) as u64) as u32
    };

    let mut top = 0usize;
    while top < cap && row_sad(top) <= STICKY_ROW_SAD_LIMIT {
        top += 1;
    }
    let mut bot = 0usize;
    while bot < cap && (top + bot + 32) < hu && row_sad(hu - 1 - bot) <= STICKY_ROW_SAD_LIMIT {
        bot += 1;
    }
    (top as i32, bot as i32)
}

#[allow(clippy::too_many_arguments)]
fn strip_avg_sad(
    prev: &[u8],
    next: &[u8],
    w: i32,
    prev_y0: i32,
    next_y0: i32,
    strip_h: i32,
    dx: i32,
    row_step: i32,
    best: u32,
) -> Option<u32> {
    let x0 = dx.max(0);
    let x1 = (w + dx).min(w);
    if x1 <= x0 || strip_h <= 0 {
        return None;
    }
    let span = (x1 - x0) as usize;
    let step = row_step.max(1) as usize;
    let rows = ((strip_h - 1) as usize) / step + 1;
    let total = (span as u64) * (rows as u64);
    let max_sum = (u64::from(best) + 1).saturating_mul(total);
    let wu = w as usize;
    let mut sum = 0u64;
    for dy_r in (0..strip_h).step_by(step) {
        let pa = (prev_y0 + dy_r) as usize * wu + x0 as usize;
        let nb = (next_y0 + dy_r) as usize * wu + (x0 - dx) as usize;
        let sa = &prev[pa..pa + span];
        let sb = &next[nb..nb + span];
        let mut rsum = 0u32;
        for (&va, &vb) in sa.iter().zip(sb) {
            rsum += u32::from(va.abs_diff(vb));
        }
        sum += u64::from(rsum);
        if sum > max_sum {
            return None;
        }
    }
    Some((sum / total.max(1)) as u32)
}

/// Find scroll displacement `dy` (pixels scrolled DOWN; `> 0` means content moved UP in `next`),
/// fine horizontal drift `dx` (`±4px`), and match average SAD.
/// Evaluates the exact overlapping scrollable band so both tiny (1px) and large (~80%)
/// manual scrolls match reliably.
pub fn find_vertical_shift(
    prev: &[u8],
    next: &[u8],
    w: i32,
    h: i32,
    top_sticky: i32,
    bot_sticky: i32,
) -> Option<(i32, i32, u32)> {
    let content_top = top_sticky.clamp(0, h);
    let content_bot = (h - bot_sticky).clamp(content_top, h);
    let content_h = content_bot - content_top;
    if content_h < 24 {
        return Some((0, 0, 0));
    }

    // Check identical scrollable content immediately (duplicate frame).
    if let Some(0) = strip_avg_sad(
        prev,
        next,
        w,
        content_top,
        content_top,
        content_h,
        0,
        (content_h / 120).max(1),
        0,
    ) {
        return Some((0, 0, 0));
    }

    let min_overlap = (content_h / 6).clamp(24, 96).min(content_h);
    let max_shift = content_h - min_overlap;
    let full_step = (content_h / 96).max(1);

    let mut best_dy = 0i32;
    let mut best_dx = 0i32;
    let mut best_sad = u32::MAX;

    // Coarse-to-fine search for downward scroll (dy > 0: prev[top+dy..bot] == next[top..bot-dy]).
    let (search_lo, search_hi) = if content_h >= 96 && max_shift >= 16 {
        if let (Some((w2, h2, p2)), Some((_, _, n2))) =
            (downsample_2x(prev, w, h), downsample_2x(next, w, h))
        {
            let ct2 = (content_top / 2).clamp(0, h2);
            let cb2 = (content_bot / 2).clamp(ct2, h2);
            let ch2 = cb2 - ct2;
            let min_ov2 = (min_overlap / 2).max(12).min(ch2);
            let max_s2 = ch2 - min_ov2;
            let mut coarse_dy = 0i32;
            let mut coarse_sad = u32::MAX;
            for dy2 in 0..=max_s2 {
                let ov2 = ch2 - dy2;
                if let Some(sad) =
                    strip_avg_sad(&p2, &n2, w2, ct2 + dy2, ct2, ov2, 0, 2, coarse_sad)
                    && (sad < coarse_sad || (sad == coarse_sad && dy2 < coarse_dy))
                {
                    coarse_sad = sad;
                    coarse_dy = dy2;
                }
            }
            let est = coarse_dy * 2;
            ((est - 6).max(0), (est + 6).min(max_shift))
        } else {
            (0, max_shift)
        }
    } else {
        (0, max_shift)
    };

    for dy in search_lo..=search_hi {
        let ov = content_h - dy;
        if let Some(sad) = strip_avg_sad(
            prev,
            next,
            w,
            content_top + dy,
            content_top,
            ov,
            0,
            full_step,
            best_sad,
        ) && (sad < best_sad || (sad == best_sad && dy < best_dy))
        {
            best_sad = sad;
            best_dy = dy;
            best_dx = 0;
        }
    }

    // Fine horizontal refinement (±4px) around best_dy.
    if best_sad > 0 {
        let ov = content_h - best_dy;
        for dx in -4..=4 {
            if dx == 0 {
                continue;
            }
            if let Some(sad) = strip_avg_sad(
                prev,
                next,
                w,
                content_top + best_dy,
                content_top,
                ov,
                dx,
                full_step,
                best_sad,
            ) && sad < best_sad
            {
                best_sad = sad;
                best_dx = dx;
            }
        }
    }

    if best_sad <= MATCH_MAX_AVG_SAD {
        return Some((best_dy, best_dx, best_sad));
    }

    // Detect reverse scroll (rev > 0: prev[top..bot-rev] == next[top+rev..bot]).
    for rev in 1..=max_shift {
        let ov = content_h - rev;
        if let Some(sad) = strip_avg_sad(
            prev,
            next,
            w,
            content_top,
            content_top + rev,
            ov,
            0,
            full_step,
            MATCH_MAX_AVG_SAD,
        ) && sad <= MATCH_MAX_AVG_SAD
        {
            return Some((-rev, 0, sad));
        }
    }

    None
}

/// Choose the horizontal scanline within the overlap minimizing row SAD
/// so text glyphs are never half-blended.
fn find_lowest_sad_seam(
    prev: &[u8],
    next: &[u8],
    w: i32,
    dy: i32,
    dx: i32,
    content_top: i32,
    content_bot: i32,
) -> i32 {
    let overlap_start = content_top + dy;
    let overlap_end = content_bot;
    if overlap_end <= overlap_start {
        return content_bot;
    }
    let wu = w as usize;
    let x0 = dx.max(0) as usize;
    let x1 = (w + dx).min(w) as usize;
    let span = x1.saturating_sub(x0);
    if span == 0 {
        return (overlap_start + overlap_end) / 2;
    }
    let mut best_y = overlap_end - 1;
    let mut best_sad = u64::MAX;
    for prev_y in overlap_start..overlap_end {
        let next_y = prev_y - dy;
        let pa = prev_y as usize * wu + x0;
        let nb = next_y as usize * wu + (x0 as i32 - dx) as usize;
        let sa = &prev[pa..pa + span];
        let sb = &next[nb..nb + span];
        let sad: u64 = sa
            .iter()
            .zip(sb)
            .map(|(&va, &vb)| u64::from(va.abs_diff(vb)))
            .sum();
        if sad < best_sad {
            best_sad = sad;
            best_y = prev_y;
        }
    }
    best_y
}

/// Incremental manual-scroll stitcher that retains only the stitched body pixels
/// plus the latest frame (never buffers all raw frames in RAM).
pub struct ScrollStitcher {
    width: i32,
    frame_h: i32,
    top_sticky: i32,
    bot_sticky: i32,
    frames: usize,
    last_luma: Vec<u8>,
    /// Accumulated stitched rows from the top of frame 0 down to the last seam cut.
    body_pixels: Vec<u32>,
    body_h: i32,
    footer_pixels: Vec<u32>,
}

impl Default for ScrollStitcher {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollStitcher {
    pub fn new() -> Self {
        Self {
            width: 0,
            frame_h: 0,
            top_sticky: 0,
            bot_sticky: 0,
            frames: 0,
            last_luma: Vec::new(),
            body_pixels: Vec::new(),
            body_h: 0,
            footer_pixels: Vec::new(),
        }
    }

    pub fn frame_count(&self) -> usize {
        self.frames
    }

    pub fn current_height(&self) -> i32 {
        self.body_h + self.bot_sticky
    }

    pub fn push_frame(&mut self, frame: Image) -> Result<StitchStep, String> {
        let luma = luma_full(&frame).ok_or("스티칭 루마 버퍼 메모리가 부족합니다.")?;
        if self.frames == 0 {
            self.width = frame.w;
            self.frame_h = frame.h;
            self.body_h = frame.h;
            self.body_pixels = frame.pixels.clone();
            self.last_luma = luma;
            self.frames = 1;
            return Ok(StitchStep::Added {
                total_height: self.body_h,
                frames: 1,
                dy: 0,
            });
        }
        if frame.w != self.width || frame.h != self.frame_h {
            return Err("모든 스티칭 프레임의 가로·세로 크기가 같아야 합니다.".into());
        }
        let w = self.width;
        let h = self.frame_h;
        let (detected_top, detected_bot) = detect_sticky_bands(&self.last_luma, &luma, w, h);
        // Lock sticky band sizes on the first moving transition.
        if self.frames == 1 && (detected_top > 0 || detected_bot > 0) {
            self.top_sticky = detected_top;
            self.bot_sticky = detected_bot;
        }
        let top = self.top_sticky.max(detected_top).min(h / 3);
        let bot = self.bot_sticky.max(detected_bot).min(h / 3);
        let Some((dy, dx, _sad)) = find_vertical_shift(&self.last_luma, &luma, w, h, top, bot)
        else {
            return Ok(StitchStep::LowConfidence);
        };
        if dy == 0 {
            return Ok(StitchStep::Duplicate);
        }
        if dy < 0 {
            return Ok(StitchStep::Reversed);
        }

        // Enforce 24,000px height and 40M pixel hard caps before growing buffer.
        let new_total_h = self.body_h.saturating_add(dy);
        let new_total_px = (new_total_h as usize).saturating_mul(w as usize);
        if new_total_h > MAX_STITCH_HEIGHT || new_total_px > MAX_STITCH_PIXELS {
            return Ok(StitchStep::LimitReached);
        }

        let content_top = top;
        let content_bot = h - bot;
        let seam_prev_y =
            find_lowest_sad_seam(&self.last_luma, &luma, w, dy, dx, content_top, content_bot);
        // Keep previously stitched rows up to `seam_prev_y`.
        // Frame 0's `body_pixels` still includes the bottom sticky footer; from frame 2 onward,
        // `body_pixels` ends strictly at `content_bot` (footer lives in `footer_pixels`).
        let prev_body_bot = if self.frames == 1 { h } else { content_bot };
        let trim_tail = (prev_body_bot - seam_prev_y).max(0);
        let keep_rows = (self.body_h - trim_tail).max(0) as usize;
        let wu = w as usize;
        self.body_pixels.truncate(keep_rows * wu);

        let next_start_y = (seam_prev_y - dy).clamp(content_top, content_bot) as usize;
        let next_end_y = content_bot as usize;
        let append_rows = next_end_y.saturating_sub(next_start_y);
        self.body_pixels
            .try_reserve_exact(append_rows * wu)
            .map_err(|_| "스티칭 이미지 메모리가 부족합니다.")?;
        self.body_pixels
            .extend_from_slice(&frame.pixels[next_start_y * wu..next_end_y * wu]);
        self.body_h = (keep_rows + append_rows) as i32;

        // Preserve sticky footer from the latest frame.
        if bot > 0 {
            self.bot_sticky = bot;
            let fstart = (h - bot) as usize * wu;
            self.footer_pixels.clear();
            self.footer_pixels
                .extend_from_slice(&frame.pixels[fstart..]);
        }

        self.last_luma = luma;
        self.frames += 1;
        Ok(StitchStep::Added {
            total_height: self.current_height(),
            frames: self.frames,
            dy,
        })
    }

    /// Assemble the final flattened stitched image (header + scrollable body + footer).
    pub fn finish(self) -> Option<Image> {
        if self.frames == 0 || self.width <= 0 {
            return None;
        }
        let wu = self.width as usize;
        let total_h = self.body_h + if self.frames > 1 { self.bot_sticky } else { 0 };
        let mut img = Image::new(self.width, total_h.min(MAX_STITCH_HEIGHT), 0xffffff).ok()?;
        let body_copy = self.body_pixels.len().min(img.pixels.len());
        img.pixels[..body_copy].copy_from_slice(&self.body_pixels[..body_copy]);
        if self.frames > 1 && self.bot_sticky > 0 && !self.footer_pixels.is_empty() {
            let dst_start = (self.body_h as usize) * wu;
            let copy_len = self
                .footer_pixels
                .len()
                .min(img.pixels.len().saturating_sub(dst_start));
            if copy_len > 0 {
                img.pixels[dst_start..dst_start + copy_len]
                    .copy_from_slice(&self.footer_pixels[..copy_len]);
            }
        }
        let _ = Area::new(0, 0, img.w, img.h);
        Some(img)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_page(w: i32, total_h: i32) -> Image {
        let mut page = Image::new(w, total_h, 0xf7f8fa).unwrap();
        // Distinct non-repeating color bars and blocks at varied y positions.
        for i in 0..(total_h / 40) {
            let y = i * 40 + 4;
            let color = (((i * 73 + 21) % 200) as u32) << 16
                | (((i * 131 + 40) % 200) as u32) << 8
                | (((i * 53 + 90) % 200) as u32);
            let bar_w = 120 + ((i * 67) % (w - 200).max(80));
            page.fill(
                Area::new(24 + (i % 5) * 18, y, bar_w.min(w - 40), 22),
                color,
            );
        }
        page
    }

    fn viewport_slice(
        page: &Image,
        scroll_y: i32,
        vh: i32,
        top_sticky: i32,
        bot_sticky: i32,
    ) -> Image {
        let mut frame = Image::new(page.w, vh, 0xffffff).unwrap();
        let w = page.w as usize;
        for y in 0..vh {
            if y < top_sticky {
                frame.pixels[y as usize * w..(y + 1) as usize * w].fill(0xff14171e);
            } else if y >= vh - bot_sticky {
                frame.pixels[y as usize * w..(y + 1) as usize * w].fill(0xff1c202a);
            } else {
                let sy = (scroll_y + y) as usize;
                frame.pixels[y as usize * w..(y + 1) as usize * w]
                    .copy_from_slice(&page.pixels[sy * w..(sy + 1) * w]);
            }
        }
        frame
    }

    #[test]
    fn stitches_sticky_header_and_footer_frames_deterministically() {
        let page = synthetic_page(400, 1400);
        let (vh, top_s, bot_s) = (400, 48, 36);
        let f0 = viewport_slice(&page, 0, vh, top_s, bot_s);
        let f1 = viewport_slice(&page, 180, vh, top_s, bot_s);
        let f2 = viewport_slice(&page, 360, vh, top_s, bot_s);

        let mut stitcher = ScrollStitcher::new();
        assert_eq!(
            stitcher.push_frame(f0.clone()).unwrap(),
            StitchStep::Added {
                total_height: vh,
                frames: 1,
                dy: 0,
            }
        );
        // Duplicate frame must be skipped.
        assert_eq!(
            stitcher.push_frame(f0.clone()).unwrap(),
            StitchStep::Duplicate
        );

        // Scroll down by 180px.
        let step1 = stitcher.push_frame(f1).unwrap();
        assert_eq!(
            step1,
            StitchStep::Added {
                total_height: 580,
                frames: 2,
                dy: 180,
            }
        );

        // Reverse scroll back to 0 must be rejected.
        assert_eq!(stitcher.push_frame(f0).unwrap(), StitchStep::Reversed);

        // Scroll down another 180px.
        let step2 = stitcher.push_frame(f2).unwrap();
        assert_eq!(
            step2,
            StitchStep::Added {
                total_height: 760,
                frames: 3,
                dy: 180,
            }
        );

        let out = stitcher.finish().unwrap();
        assert_eq!(out.w, 400);
        assert_eq!(out.h, 760);
        // Header preserved at top, footer preserved at bottom.
        assert_eq!(out.pixels[0], 0xff14171e);
        assert_eq!(
            out.pixels[(out.h - 1) as usize * out.w as usize],
            0xff1c202a
        );
    }

    #[test]
    fn enforces_24000px_height_hard_cap() {
        let mut s = ScrollStitcher::new();
        let f0 = Image::new(200, 100, 0x112233).unwrap();
        s.push_frame(f0).unwrap();
        s.body_h = MAX_STITCH_HEIGHT;
        let mut page = synthetic_page(200, 200);
        page.fill(Area::new(0, 0, 200, 10), 0xaa0000);
        s.last_luma = luma_full(&viewport_slice(&page, 0, 100, 0, 0)).unwrap();
        let f1 = viewport_slice(&page, 40, 100, 0, 0);
        assert_eq!(s.push_frame(f1).unwrap(), StitchStep::LimitReached);
    }
}
