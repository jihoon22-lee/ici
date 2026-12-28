//! OCR stays editable. A table is a layout suggestion, never a computed value.
use crate::image::{Area, Image};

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
        let rows = grid_rows(words.clone());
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
}

fn format_tsv(rows: &[Vec<String>]) -> String {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|cell| {
                    let clean = cell.replace(['\t', '\n', '\r'], " ");
                    let trimmed = clean.trim();
                    // Don't turn a screenshot into an executable spreadsheet formula.
                    if trimmed.starts_with(['=', '+', '-', '@']) {
                        format!("'{trimmed}")
                    } else {
                        trimmed.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\t")
        })
        .collect::<Vec<_>>()
        .join("\r\n")
}

fn format_markdown(rows: &[Vec<String>]) -> String {
    let Some((header, body)) = rows.split_first() else {
        return String::new();
    };
    let esc = |s: &str| {
        s.replace(['\t', '\n', '\r'], " ")
            .trim()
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

fn grid_rows(mut words: Vec<Word>) -> Option<Vec<Vec<String>>> {
    // Group by the vertical centre, not WinRT's line order. A column
    // is often returned as its own line even when the baselines match.
    words.retain(|w| w.bounds.w > 0 && w.bounds.h > 0 && !w.text.trim().is_empty());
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
        if let Some(last) = rows.last_mut()
            && (center(&word) - center(&last[0])).abs() <= em / 2
        {
            last.push(word)
        } else {
            rows.push(vec![word])
        }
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
    // Build column intervals via horizontal span merging across multi-cell rows.
    // This handles left-aligned text and right-aligned numbers accurately.
    let mut intervals: Vec<(i32, i32)> = Vec::new();
    for row in rows.iter().filter(|r| r.len() >= 2) {
        for cell in row {
            intervals.push((cell.bounds.x, cell.bounds.right()));
        }
    }
    if intervals.is_empty() {
        return None;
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
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        if row.len() > cols.len() {
            return None;
        }
        let mut cells = vec![String::new(); cols.len()];
        let mut next = 0;
        let count = row.len();
        for (i, word) in row.into_iter().enumerate() {
            let end = cols.len() - (count - i);
            let wl = word.bounds.x;
            let wr = word.bounds.right();
            let col = (next..=end).max_by_key(|&c| {
                let (cl, cr) = cols[c];
                let overlap = (wr.min(cr) - wl.max(cl)).max(0);
                let dist = ((wl + wr) / 2).abs_diff((cl + cr) / 2);
                (overlap, std::cmp::Reverse(dist))
            })?;
            cells[col] = word.text.trim().to_string();
            next = col + 1;
        }
        out.push(cells);
    }
    Some(out)
}

/// Add a quiet margin matching the image's outer border color so WinRT OCR does
/// not drop characters touching the crop edge.
pub fn pad_for_ocr(input: &Image, max_dim: i32) -> Result<(Image, i32), String> {
    let pad = 20
        .min((max_dim - input.w).max(0) / 2)
        .min((max_dim - input.h).max(0) / 2);
    if pad <= 0 {
        return Ok((input.clone(), 0));
    }
    let (mut sr, mut sg, mut sb, mut n) = (0u64, 0u64, 0u64, 0u64);
    let mut sample = |x: i32, y: i32| {
        if let Some(rgb) = input.pixel(crate::image::Point::new(x, y)) {
            sr += u64::from((rgb >> 16) & 0xff);
            sg += u64::from((rgb >> 8) & 0xff);
            sb += u64::from(rgb & 0xff);
            n += 1;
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
    let bg = sr.checked_div(n).map_or(0xffffff, |r| {
        ((r as u32) << 16) | (((sg / n) as u32) << 8) | ((sb / n) as u32)
    });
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

/// An optional second read for small or dark text. Upscale 2× from the *masked*
/// selection with band-adaptive theme inversion and mild stroke sharpening.
pub fn enhance(input: &Image) -> Result<Image, String> {
    if input.w > 2048 || input.h > 2048 {
        return Err(
            "작은 글자 확대는 2048 × 2048 이내에서 사용할 수 있습니다. X로 더 좁게 잘라 주세요."
                .into(),
        );
    }
    let w = input.w;
    let h = input.h;
    let luma: Vec<i32> = input
        .pixels
        .iter()
        .map(|&v| ((77 * ((v >> 16) & 255) + 150 * ((v >> 8) & 255) + 29 * (v & 255)) >> 8) as i32)
        .collect();

    // Detect dark bands independently (mixed dark toolbar + light body).
    let band_h = (h / 4).clamp(16, 128).min(h.max(1));
    let mut row_dark = vec![false; h as usize];
    for y0 in (0..h).step_by(band_h as usize) {
        let y1 = (y0 + band_h).min(h);
        let mut sum = 0i64;
        let mut count = 0i64;
        for y in y0..y1 {
            let start = (y * w) as usize;
            sum += luma[start..start + w as usize]
                .iter()
                .map(|&v| v as i64)
                .sum::<i64>();
            count += w as i64;
        }
        let dark = sum < count * 128;
        for flag in &mut row_dark[y0 as usize..y1 as usize] {
            *flag = dark;
        }
    }

    let get = |x: i32, y: i32| {
        let cx = x.clamp(0, w - 1);
        let cy = y.clamp(0, h - 1);
        let v = luma[(cy * w + cx) as usize];
        if row_dark[cy as usize] { 255 - v } else { v }
    };

    // 2× bilinear upscale into an intermediate luma plane.
    let ow = w * 2;
    let oh = h * 2;
    let mut up = vec![0i32; (ow * oh) as usize];
    for y in 0..h {
        for x in 0..w {
            let a = get(x, y);
            let b = get(x + 1, y);
            let c = get(x, y + 1);
            let d = get(x + 1, y + 1);
            let base = (2 * y * ow + 2 * x) as usize;
            up[base] = a;
            up[base + 1] = (a + b) / 2;
            up[base + ow as usize] = (a + c) / 2;
            up[base + ow as usize + 1] = (a + b + c + d) / 4;
        }
    }

    // Mild unsharp mask + contrast stretch to crisp up thin anti-aliased glyphs.
    let mut out = Image::new(ow, oh, 0xffffff)?;
    for y in 0..oh {
        let ym = (y - 1).max(0);
        let yp = (y + 1).min(oh - 1);
        for x in 0..ow {
            let xm = (x - 1).max(0);
            let xp = (x + 1).min(ow - 1);
            let c = up[(y * ow + x) as usize];
            let neighbors = up[(ym * ow + x) as usize]
                + up[(yp * ow + x) as usize]
                + up[(y * ow + xm) as usize]
                + up[(y * ow + xp) as usize];
            let sharp = c + ((c * 4 - neighbors) * 3) / 20;
            let v = ((sharp - 128) * 5 / 4 + 128).clamp(0, 255) as u32;
            out.pixels[(y * ow + x) as usize] = 0xff000000 | (v * 0x010101);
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
    fn avoid_fabricating_columns_in_prose() {
        assert!(grid_rows(vec![word("Hello", 0, 0), word("world", 20, 1)]).is_none());
        assert!(grid_rows(vec![]).is_none());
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
        let mut words = vec![Word {
            bounds: Area::new(25, 22, 10, 6),
            text: "ok".into(),
        }];
        unpad_words(&mut words, pad, src.bounds());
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
