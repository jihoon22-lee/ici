//! OCR stays editable. A table is a layout suggestion, never a computed value.
use crate::image::{Area, Image, luma as pixel_luma};
use std::borrow::Cow;

#[derive(Debug, Clone)]
pub struct Word {
    pub bounds: Area,
    pub text: String,
}

#[derive(Debug, Default, Clone)]
pub struct Reading {
    pub text: String,
    pub table: Option<String>,
    pub markdown_table: Option<String>,
    pub words: Vec<Word>,
}
impl Reading {
    pub fn from_lines(lines: Vec<String>, words: Vec<Word>) -> Self {
        let rows = grid_rows(&words);
        let table = rows.as_deref().map(format_tsv);
        let markdown_table = rows.as_deref().map(format_markdown);
        Self {
            text: lines.join("\r\n"),
            table,
            markdown_table,
            words,
        }
    }
    pub fn one_line(&self) -> String {
        self.text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Deterministic zero-AI fenced code block preserving indentation using
    /// word left-margin (`bounds.x`) histogram. Falls back to raw text when words are empty.
    pub fn format_code_block(&self) -> String {
        if self.words.is_empty() {
            return format!("```\r\n{}\r\n```", self.text);
        }
        let mut words: Vec<&Word> = self
            .words
            .iter()
            .filter(|w| w.bounds.w > 0 && w.bounds.h > 0 && !w.text.trim().is_empty())
            .collect();
        if words.is_empty() {
            return format!("```\r\n{}\r\n```", self.text);
        }
        let mut heights: Vec<i32> = words.iter().map(|w| w.bounds.h).collect();
        heights.sort_unstable();
        let em = heights[heights.len() / 2].max(6);
        let center_y = |w: &Word| w.bounds.y + w.bounds.h / 2;
        words.sort_by_key(|w| center_y(w));

        let mut lines: Vec<Vec<&Word>> = Vec::new();
        for w in words {
            let same = lines.last().is_some_and(|row| {
                let r0 = row[0];
                let overlap = (w.bounds.bottom().min(r0.bounds.bottom())
                    - w.bounds.y.max(r0.bounds.y))
                .max(0);
                let min_h = w.bounds.h.min(r0.bounds.h).max(1);
                overlap * 100 >= min_h * 45 || (center_y(w) - center_y(r0)).abs() <= em / 2
            });
            if same && let Some(last) = lines.last_mut() {
                last.push(w);
            } else {
                lines.push(vec![w]);
            }
        }
        for line in &mut lines {
            line.sort_by_key(|w| w.bounds.x);
        }
        let min_x = lines
            .iter()
            .filter_map(|l| l.first().map(|w| w.bounds.x))
            .min()
            .unwrap_or(0);
        let mut pos_deltas: Vec<i32> = lines
            .iter()
            .filter_map(|l| l.first().map(|w| w.bounds.x - min_x))
            .filter(|&d| d >= em / 2)
            .collect();
        pos_deltas.sort_unstable();
        let indent_step = pos_deltas.first().copied().unwrap_or(em * 2).max(em.max(6));
        let mut body = Vec::with_capacity(lines.len());
        for line in lines {
            let lead = line.first().map_or(0, |w| (w.bounds.x - min_x).max(0));
            let levels = ((lead + indent_step / 2) / indent_step).clamp(0, 12) as usize;
            let text = line
                .into_iter()
                .map(|w| w.text.trim())
                .collect::<Vec<_>>()
                .join(" ");
            body.push(format!("{}{}", "  ".repeat(levels), text));
        }
        format!("```\r\n{}\r\n```", body.join("\r\n"))
    }
}

pub(crate) fn sanitize_cell_chars(cell: &str) -> String {
    let mut clean = String::with_capacity(cell.len());
    for ch in cell.chars() {
        match ch {
            '\t' | '\n' | '\r' => clean.push(' '),
            // Strip ASCII control characters, BOM, and zero-width invisibles so
            // hidden prefixes cannot smuggle spreadsheet formulas.
            '\u{0000}'..='\u{001f}'
            | '\u{007f}'
            | '\u{feff}'
            | '\u{200b}'..='\u{200d}'
            | '\u{2060}' => {}
            _ => clean.push(ch),
        }
    }
    clean.trim().to_string()
}

pub(crate) fn format_tsv(rows: &[Vec<String>]) -> String {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|cell| {
                    let trimmed = sanitize_cell_chars(cell);
                    // Don't turn a screenshot into an executable spreadsheet formula
                    // (including double-quoted formula smuggling like `"=HYPERLINK(...)`).
                    let dangerous = trimmed.starts_with(['=', '+', '-', '@'])
                        || trimmed.strip_prefix('"').is_some_and(|rest| {
                            rest.trim_start().starts_with(['=', '+', '-', '@'])
                        });
                    if dangerous {
                        format!("'{trimmed}")
                    } else {
                        trimmed
                    }
                })
                .collect::<Vec<_>>()
                .join("\t")
        })
        .collect::<Vec<_>>()
        .join("\r\n")
}

pub(crate) fn format_markdown(rows: &[Vec<String>]) -> String {
    let Some((header, body)) = rows.split_first() else {
        return String::new();
    };
    // Escape backslashes BEFORE pipes so `foo\|bar` cannot break Markdown table columns.
    let esc = |s: &str| {
        sanitize_cell_chars(s)
            .replace('\\', "\\\\")
            .replace('|', "\\|")
    };
    let line = |cells: &[String]| {
        format!(
            "| {} |",
            cells.iter().map(|c| esc(c)).collect::<Vec<_>>().join(" | ")
        )
    };
    let sep = format!("| {} |", vec!["---"; header.len()].join(" | "));
    let mut out = Vec::with_capacity(rows.len() + 1);
    out.push(line(header));
    out.push(sep);
    for row in body {
        out.push(line(row));
    }
    out.join("\r\n")
}

fn grid_rows(input_words: &[Word]) -> Option<Vec<Vec<String>>> {
    // Group by vertical overlap / baseline proximity, not WinRT's line order.
    let mut words: Vec<Word> = input_words
        .iter()
        .filter(|w| w.bounds.w > 0 && w.bounds.h > 0 && !w.text.trim().is_empty())
        .cloned()
        .collect();
    if words.len() < 2 || words.len() > 10_000 {
        return None;
    }
    let mut heights = words.iter().map(|w| w.bounds.h).collect::<Vec<_>>();
    heights.sort_unstable();
    let em = heights[heights.len() / 2].max(3);
    let center = |w: &Word| w.bounds.y + w.bounds.h / 2;
    words.sort_by_key(center);
    let mut rows: Vec<Vec<Word>> = Vec::new();
    for word in words {
        let same_row = rows.last().is_some_and(|last| {
            let ref_w = &last[0];
            let overlap = (word.bounds.bottom().min(ref_w.bounds.bottom())
                - word.bounds.y.max(ref_w.bounds.y))
            .max(0);
            let min_h = word.bounds.h.min(ref_w.bounds.h).max(1);
            overlap * 100 >= min_h * 45 || (center(&word) - center(ref_w)).abs() <= em / 2
        });
        if same_row {
            if let Some(last) = rows.last_mut() {
                last.push(word);
            }
        } else {
            rows.push(vec![word]);
        }
    }
    // Single-row navbars or toolbars are never tables.
    if rows.len() < 2 {
        return None;
    }
    for row in &mut rows {
        row.sort_by_key(|w| w.bounds.x);
        let mut cells: Vec<Word> = vec![];
        for word in row.drain(..) {
            if let Some(prev) = cells.last_mut()
                && word.bounds.x - prev.bounds.right() <= em
            {
                prev.text.push(' ');
                prev.text.push_str(&word.text);
                prev.bounds.w = prev.bounds.w.max(word.bounds.right() - prev.bounds.x);
            } else {
                cells.push(word);
            }
        }
        *row = cells;
    }
    // Require at least 2 multi-cell rows (or 1 multi-cell header + aligned rows) so prose
    // or a single header line with a wide paragraph isn't misclassified.
    let multi_rows: Vec<&Vec<Word>> = rows.iter().filter(|r| r.len() >= 2).collect();
    if multi_rows.is_empty() {
        return None;
    }
    let mut intervals: Vec<(i32, i32)> = Vec::new();
    for row in &multi_rows {
        for cell in *row {
            intervals.push((cell.bounds.x, cell.bounds.right()));
        }
    }
    intervals.sort_by_key(|&(l, _)| l);
    let mut cols: Vec<(i32, i32)> = Vec::new();
    for (l, r) in intervals {
        if let Some(last) = cols.last_mut()
            && l <= last.1 + (em / 3)
        {
            last.1 = last.1.max(r);
        } else {
            cols.push((l, r));
        }
    }
    if !(2..=32).contains(&cols.len()) {
        return None;
    }
    // 1D DP monotonic assignment minimizes total center distance while rewarding overlap.
    let num_cols = cols.len();
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        if row.len() > num_cols {
            return None;
        }
        let m = row.len();
        let cost = |i: usize, c: usize| -> i64 {
            let wl = row[i].bounds.x;
            let wr = row[i].bounds.right();
            let (cl, cr) = cols[c];
            let overlap = (wr.min(cr) - wl.max(cl)).max(0);
            let dist = i64::from(((wl + wr) / 2 - (cl + cr) / 2).abs());
            if overlap > 0 {
                dist - i64::from(overlap) * 16
            } else {
                dist + 10_000
            }
        };
        const INF: i64 = i64::MAX / 4;
        let mut dp = vec![vec![INF; num_cols]; m];
        let mut parent = vec![vec![0usize; num_cols]; m];
        for (c, slot) in dp[0].iter_mut().enumerate().take(num_cols - m + 1) {
            *slot = cost(0, c);
        }
        for i in 1..m {
            let max_c = num_cols - (m - i);
            for c in i..=max_c {
                let cell_cost = cost(i, c);
                let mut best_prev = INF;
                let mut best_p = i - 1;
                for (p, &val) in dp[i - 1].iter().enumerate().take(c).skip(i - 1) {
                    if val < best_prev {
                        best_prev = val;
                        best_p = p;
                    }
                }
                dp[i][c] = best_prev + cell_cost;
                parent[i][c] = best_p;
            }
        }
        let mut last_c = m - 1;
        let mut best_total = INF;
        for (c, &val) in dp[m - 1].iter().enumerate().skip(m - 1) {
            if val < best_total {
                best_total = val;
                last_c = c;
            }
        }
        let mut chosen = vec![0usize; m];
        let mut cur_c = last_c;
        for i in (0..m).rev() {
            chosen[i] = cur_c;
            cur_c = parent[i][cur_c];
        }
        let mut cells = vec![String::new(); num_cols];
        for (word, col) in row.into_iter().zip(chosen) {
            cells[col] = word.text.trim().to_string();
        }
        out.push(cells);
    }
    Some(out)
}

/// Add a quiet margin matching the image's outer border median color so WinRT OCR does
/// not drop characters touching the crop edge. Returns `Cow::Borrowed` when `pad == 0`.
pub fn pad_for_ocr_cow<'a>(
    input: &'a Image,
    max_dim: i32,
) -> Result<(Cow<'a, Image>, i32), String> {
    let pad = 20
        .min((max_dim - input.w).max(0) / 2)
        .min((max_dim - input.h).max(0) / 2);
    if pad <= 0 {
        return Ok((Cow::Borrowed(input), 0));
    }
    let (padded, pad) = pad_for_ocr(input, max_dim)?;
    Ok((Cow::Owned(padded), pad))
}

/// Add a quiet margin matching the image's outer border median color so WinRT OCR does
/// not drop characters touching the crop edge.
pub fn pad_for_ocr(input: &Image, max_dim: i32) -> Result<(Image, i32), String> {
    let pad = 20
        .min((max_dim - input.w).max(0) / 2)
        .min((max_dim - input.h).max(0) / 2);
    if pad <= 0 {
        return Ok((input.clone(), 0));
    }
    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    let mut sample = |x: i32, y: i32| {
        if let Some(rgb) = input.pixel(crate::image::Point::new(x, y)) {
            rs.push(((rgb >> 16) & 0xff) as u8);
            gs.push(((rgb >> 8) & 0xff) as u8);
            bs.push((rgb & 0xff) as u8);
        }
    };
    let step_x = (input.w / 64).max(1);
    let step_y = (input.h / 64).max(1);
    for x in (0..input.w).step_by(step_x as usize) {
        sample(x, 0);
        sample(x, input.h - 1);
    }
    for y in (0..input.h).step_by(step_y as usize) {
        sample(0, y);
        sample(input.w - 1, y);
    }
    let bg = if rs.is_empty() {
        0xffffff
    } else {
        rs.sort_unstable();
        gs.sort_unstable();
        bs.sort_unstable();
        let mid = rs.len() / 2;
        (u32::from(rs[mid]) << 16) | (u32::from(gs[mid]) << 8) | u32::from(bs[mid])
    };
    let mut out = Image::new(input.w + pad * 2, input.h + pad * 2, bg)?;
    for y in 0..input.h {
        let src_start = (y * input.w) as usize;
        let dst_start = ((y + pad) * out.w + pad) as usize;
        out.pixels[dst_start..dst_start + input.w as usize]
            .copy_from_slice(&input.pixels[src_start..src_start + input.w as usize]);
    }
    Ok((out, pad))
}

/// Shift OCR word bounds back into original image coordinates after `pad_for_ocr`.
pub fn unpad_words(words: &mut [Word], pad: i32, bounds: Area) {
    if pad <= 0 {
        return;
    }
    for w in words {
        let shifted = Area::new(w.bounds.x - pad, w.bounds.y - pad, w.bounds.w, w.bounds.h);
        w.bounds = bounds.clip(shifted).unwrap_or_default();
    }
}

/// Shift OCR word bounds back into original coordinates and drop out-of-bounds/empty artifacts.
pub fn unpad_and_filter_words(words: &mut Vec<Word>, pad: i32, bounds: Area) {
    unpad_words(words, pad, bounds);
    words.retain(|w| w.bounds.w > 0 && w.bounds.h > 0 && !w.text.trim().is_empty());
}

/// An optional second read for small or dark text. Upscale 2× from the *masked*
/// selection with row-hysteresis theme inversion and mild stroke sharpening.
pub fn enhance(input: &Image) -> Result<Image, String> {
    if input.w > 2048 || input.h > 2048 {
        return Err(
            "작은 글자 확대는 2048 × 2048 이내에서 사용할 수 있습니다. X로 더 좁게 잘라 주세요."
                .into(),
        );
    }
    let w = input.w as usize;
    let h = input.h as usize;
    let mut luma = Vec::new();
    luma.try_reserve_exact(input.pixels.len())
        .map_err(|_| "OCR 확대 메모리가 부족합니다.")?;
    luma.extend(input.pixels.iter().map(|&v| pixel_luma(v)));

    // Compute per-row mean luma and apply smoothed hysteresis so dark toolbars + light bodies
    // invert cleanly without slicing text glyphs across a fixed band boundary.
    let row_means: Vec<u16> = (0..h)
        .map(|y| {
            let row = &luma[y * w..(y + 1) * w];
            let sum: u64 = row.iter().map(|&v| u64::from(v)).sum();
            (sum / w.max(1) as u64) as u16
        })
        .collect();
    let mut invert_row = vec![false; h];
    let mut dark_state = row_means.first().is_some_and(|&m| m < 128);
    let win = (h / 16).clamp(1, 12);
    for (y, inv_slot) in invert_row.iter_mut().enumerate().take(h) {
        let lo = y.saturating_sub(win);
        let hi = (y + win + 1).min(h);
        let local_avg: u32 =
            row_means[lo..hi].iter().map(|&m| u32::from(m)).sum::<u32>() / (hi - lo).max(1) as u32;
        if dark_state {
            if local_avg > 142 {
                dark_state = false;
            }
        } else if local_avg < 114 {
            dark_state = true;
        }
        *inv_slot = dark_state;
    }
    for (y, &inv) in invert_row.iter().enumerate() {
        if inv {
            for p in &mut luma[y * w..(y + 1) * w] {
                *p = 255 - *p;
            }
        }
    }

    // 2× bilinear upscale into a compact u8 luma plane (4× less RAM than i32).
    let ow = w * 2;
    let oh = h * 2;
    let mut up = Vec::new();
    up.try_reserve_exact(ow * oh)
        .map_err(|_| "OCR 확대 메모리가 부족합니다.")?;
    up.resize(ow * oh, 0);
    for y in 0..h {
        let r0 = &luma[y * w..(y + 1) * w];
        let y1 = (y + 1).min(h - 1);
        let r1 = &luma[y1 * w..(y1 + 1) * w];
        let (dst0, dst1) = up[2 * y * ow..(2 * y + 2) * ow].split_at_mut(ow);
        for (((pair0, pair1), p0), p1) in dst0
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(dst1.as_chunks_mut::<2>().0.iter_mut())
            .zip(r0.windows(2))
            .zip(r1.windows(2))
        {
            let a = u16::from(p0[0]);
            let b = u16::from(p0[1]);
            let c = u16::from(p1[0]);
            let d = u16::from(p1[1]);
            pair0[0] = a as u8;
            pair0[1] = ((a + b + 1) >> 1) as u8;
            pair1[0] = ((a + c + 1) >> 1) as u8;
            pair1[1] = ((a + b + c + d + 2) >> 2) as u8;
        }
        let a = u16::from(r0[w - 1]);
        let c = u16::from(r1[w - 1]);
        let ac = ((a + c + 1) >> 1) as u8;
        dst0[ow - 2] = a as u8;
        dst0[ow - 1] = a as u8;
        dst1[ow - 2] = ac;
        dst1[ow - 1] = ac;
    }
    // Release source luma plane before allocating the 2x BGRA output image.
    drop(luma);

    // Mild unsharp mask + contrast stretch to crisp up thin anti-aliased glyphs.
    let mut out = Image::new(ow as i32, oh as i32, 0xffffff)?;
    #[inline(always)]
    fn sharpen(c: i32, neighbors: i32) -> u32 {
        let sharp = c + (((c * 4 - neighbors) * 3) / 20);
        let v = (((sharp - 128) * 5) / 4 + 128).clamp(0, 255) as u32;
        0xff000000 | (v * 0x010101)
    }
    for y in 0..oh {
        let r_prev = &up[y.saturating_sub(1) * ow..(y.saturating_sub(1) + 1) * ow];
        let r_cur = &up[y * ow..(y + 1) * ow];
        let r_next = &up[(y + 1).min(oh - 1) * ow..((y + 1).min(oh - 1) + 1) * ow];
        let dest = &mut out.pixels[y * ow..(y + 1) * ow];

        // Left edge pixel (x = 0).
        let c0 = i32::from(r_cur[0]);
        let n0 = i32::from(r_prev[0]) + i32::from(r_next[0]) + c0 + i32::from(r_cur[1.min(ow - 1)]);
        dest[0] = sharpen(c0, n0);

        // Interior pixels (1..ow-1) using zipped slices to eliminate bounds checks.
        if ow > 2 {
            for (((dst, &up_p), &dn_p), win) in dest[1..ow - 1]
                .iter_mut()
                .zip(&r_prev[1..ow - 1])
                .zip(&r_next[1..ow - 1])
                .zip(r_cur.windows(3))
            {
                let c = i32::from(win[1]);
                let neighbors =
                    i32::from(up_p) + i32::from(dn_p) + i32::from(win[0]) + i32::from(win[2]);
                *dst = sharpen(c, neighbors);
            }
        }

        // Right edge pixel (x = ow - 1).
        if ow > 1 {
            let rx = ow - 1;
            let cr = i32::from(r_cur[rx]);
            let nr = i32::from(r_prev[rx]) + i32::from(r_next[rx]) + i32::from(r_cur[rx - 1]) + cr;
            dest[rx] = sharpen(cr, nr);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn word(text: &str, x: i32, y: i32) -> Word {
        Word {
            bounds: Area::new(x, y, 14, 12),
            text: text.into(),
        }
    }

    #[test]
    fn reconstructs_columns_right_aligned_numbers_and_markdown() {
        let input = vec![
            word("이름", 10, 1),
            word("세트", 80, 2),
            Word {
                bounds: Area::new(160, 1, 32, 12),
                text: "수량".into(),
            },
            Word {
                bounds: Area::new(184, 26, 8, 12),
                text: "5".into(),
            },
            word("Tool", 10, 24),
            word("A", 28, 24),
            word("=1+2", 80, 48),
            Word {
                bounds: Area::new(156, 48, 36, 12),
                text: "12,500".into(),
            },
        ];
        let reading = Reading::from_lines(vec!["raw".into()], input);
        assert_eq!(
            reading.table.as_deref(),
            Some("이름\t세트\t수량\r\nTool A\t\t5\r\n\t'=1+2\t12,500")
        );
        assert_eq!(
            reading.markdown_table.as_deref(),
            Some(
                "| 이름 | 세트 | 수량 |\r\n| --- | --- | --- |\r\n| Tool A |  | 5 |\r\n|  | =1+2 | 12,500 |"
            )
        );
    }

    #[test]
    fn avoid_fabricating_columns_in_prose_and_single_row_navbar() {
        assert!(grid_rows(&[word("Hello", 0, 0), word("world", 20, 1)]).is_none());
        // Single-row navbar with wide gaps must not become a 1-row table.
        assert!(
            grid_rows(&[
                word("홈", 10, 10),
                word("문서", 120, 10),
                word("설정", 240, 10),
            ])
            .is_none()
        );
        assert!(grid_rows(&[]).is_none());
    }

    #[test]
    fn tsv_and_markdown_neutralize_quoted_formulas_invisibles_and_escaped_pipes() {
        let rows = vec![
            vec!["항목".into(), "값".into()],
            vec!["\u{200b}=SUM(A1)".into(), "\"=HYPERLINK(\"x\")\"".into()],
            vec!["a\\|b".into(), "c|d".into()],
        ];
        let tsv = format_tsv(&rows);
        assert!(tsv.contains("'=SUM(A1)"));
        assert!(tsv.contains("'\"=HYPERLINK(\"x\")\""));
        let md = format_markdown(&rows);
        assert!(md.contains("a\\\\\\|b"));
        assert!(md.contains("c\\|d"));
    }

    #[test]
    fn retains_original_for_review() {
        let reading = Reading::from_lines(vec!["one two".into(), "three".into()], vec![]);
        assert_eq!(reading.one_line(), "one two three");
        assert_eq!(reading.text, "one two\r\nthree");
    }

    #[test]
    fn pad_and_unpad_preserve_border_color_and_word_coords() {
        let src = Image::new(20, 10, 0x18202c).unwrap();
        let (padded, pad) = pad_for_ocr(&src, 4096).unwrap();
        assert_eq!(pad, 20);
        assert_eq!((padded.w, padded.h), (60, 50));
        assert_eq!(padded.pixel(crate::image::Point::new(0, 0)), Some(0x18202c));
        let mut words = vec![
            Word {
                bounds: Area::new(25, 22, 10, 6),
                text: "ok".into(),
            },
            Word {
                bounds: Area::new(0, 0, 5, 5),
                text: "ghost".into(),
            },
        ];
        unpad_and_filter_words(&mut words, pad, src.bounds());
        assert_eq!(words.len(), 1);
        assert_eq!(words[0].bounds, Area::new(5, 2, 10, 6));
    }

    #[test]
    fn light_and_dark_text_and_size_cap() {
        let mut src = Image::new(3, 2, 0).unwrap();
        src.fill(Area::new(1, 0, 1, 1), 0xffffff);
        let boosted = enhance(&src).unwrap();
        assert_eq!((boosted.w, boosted.h), (6, 4));
        assert_eq!(boosted.pixels[0], 0xffffffff);
        assert_eq!(boosted.pixels[2], 0xff000000);
        assert!(enhance(&Image::new(2049, 1, 0).unwrap()).is_err());
    }
}
