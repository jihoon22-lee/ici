//! OCR stays editable. A table is a layout suggestion, never a computed value.
use crate::image::{Area, Image};

#[derive(Debug, Clone)]
pub struct Word {
    pub bounds: Area,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Reading {
    pub text: String,
    pub table: Option<String>,
}
impl Reading {
    pub fn from_lines(lines: Vec<String>, words: Vec<Word>) -> Self {
        Self {
            text: lines.join("\r\n"),
            table: grid(words),
        }
    }
    pub fn one_line(&self) -> String {
        self.text.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

fn grid(mut words: Vec<Word>) -> Option<String> {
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
    let guide = rows.iter().max_by_key(|r| r.len())?;
    if !(2..=32).contains(&guide.len()) {
        return None;
    }
    let starts: Vec<_> = guide.iter().map(|c| c.bounds.x).collect();
    let mut lines = Vec::new();
    for row in rows {
        let mut cells = vec![String::new(); starts.len()];
        let mut next = 0;
        let count = row.len();
        for (i, word) in row.into_iter().enumerate() {
            // Preserve empty columns and monotone order. Keep enough columns
            // available even when right-aligned numbers have different widths.
            let end = starts.len() - (count - i);
            let col = (next..=end).min_by_key(|&c| starts[c].abs_diff(word.bounds.x))?;
            let value = word.text.replace(['\t', '\n', '\r'], " ");
            // Don't turn a screenshot into an executable spreadsheet formula.
            if value.trim_start().starts_with(['=', '+', '-', '@']) {
                cells[col].push('\'')
            }
            cells[col].push_str(value.trim());
            next = col + 1;
        }
        lines.push(cells.join("\t"));
    }
    Some(lines.join("\r\n"))
}

/// An optional second read for small or dark text. Upscale from the *masked*
/// selection only, preferring black text on white for both themes.
pub fn enhance(input: &Image) -> Result<Image, String> {
    if input.w > 2048 || input.h > 2048 {
        return Err(
            "작은 글자 확대는 2048 × 2048 이내에서 사용할 수 있습니다. X로 더 좁게 잘라 주세요."
                .into(),
        );
    }
    let mut out = Image::new(input.w * 2, input.h * 2, 0xffffff)?;
    let luma: Vec<i32> = input
        .pixels
        .iter()
        .map(|&v| ((77 * ((v >> 16) & 255) + 150 * ((v >> 8) & 255) + 29 * (v & 255)) >> 8) as i32)
        .collect();
    let dark = luma.iter().map(|&v| v as i64).sum::<i64>() < luma.len() as i64 * 128;
    let get = |x: i32, y: i32| luma[(y.min(input.h - 1) * input.w + x.min(input.w - 1)) as usize];
    for y in 0..input.h {
        for x in 0..input.w {
            let a = get(x, y);
            let b = get(x + 1, y);
            let c = get(x, y + 1);
            let d = get(x + 1, y + 1);
            for (k, value) in [a, (a + b) / 2, (a + c) / 2, (a + b + c + d) / 4]
                .into_iter()
                .enumerate()
            {
                let v = if dark { 255 - value } else { value };
                let v = ((v - 128) * 5 / 4 + 128).clamp(0, 255) as u32;
                out.pixels[(2 * y * out.w + 2 * x) as usize + (k / 2) * out.w as usize + k % 2] =
                    0xff000000 | (v * 0x010101);
            }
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
    fn reconstructs_columns_and_empty_cells() {
        let input = vec![
            word("이름", 10, 1),
            word("세트", 80, 2),
            word("수량", 160, 1),
            word("5", 161, 26),
            word("Tool", 10, 24),
            word("A", 28, 24),
            word("=1+2", 80, 48),
        ];
        assert_eq!(
            grid(input).unwrap(),
            "이름\t세트\t수량\r\nTool A\t\t5\r\n\t'=1+2\t"
        )
    }
    #[test]
    fn avoid_fabricating_columns_in_prose() {
        assert!(grid(vec![word("Hello", 0, 0), word("world", 20, 1)]).is_none());
        assert!(grid(vec![]).is_none());
    }
    #[test]
    fn retains_original_for_review() {
        let reading = Reading::from_lines(vec!["one two".into(), "three".into()], vec![]);
        assert_eq!(reading.one_line(), "one two three");
        assert_eq!(reading.text, "one two\r\nthree");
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
