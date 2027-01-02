//! Cross-platform semantic UI element model, 2-stage snap logic, Zero-OCR
//! text/table extraction (reusing `ocr::format_tsv` / `ocr::format_markdown`),
//! and non-destructive privacy redaction suggestions.
//!
//! Privacy invariants:
//! - `IsPassword == true` elements NEVER retain `name` or `value`.
//! - `RedactSuggestion` NEVER retains raw secret strings (only bounds, reason, label, confidence).

use crate::{
    context::{UiaElementExport, UiaExport},
    image::{Area, Point},
    ocr::{Reading, Word, format_markdown, format_tsv},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SnapMode {
    Off,
    Window,
    #[default]
    Element,
}

impl SnapMode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Window,
            Self::Window => Self::Element,
            Self::Element => Self::Off,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "false" | "0" => Some(Self::Off),
            "window" | "true" | "1" => Some(Self::Window),
            "element" | "uia" | "auto" => Some(Self::Element),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Window => "window",
            Self::Element => "element",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Off => "W 스냅 끔",
            Self::Window => "W 창 스냅",
            Self::Element => "W 요소 스냅",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlKind {
    Window,
    Pane,
    Group,
    Button,
    Edit,
    Document,
    Text,
    Link,
    Image,
    CheckBox,
    RadioButton,
    ComboBox,
    List,
    ListItem,
    Table,
    DataGrid,
    Header,
    HeaderItem,
    DataItem,
    Tab,
    TabItem,
    ToolBar,
    Menu,
    MenuItem,
    Other(u32),
}

impl ControlKind {
    pub fn from_uia_id(id: u32) -> Self {
        match id {
            50000 => Self::Button,
            50002 => Self::CheckBox,
            50003 => Self::ComboBox,
            50004 => Self::Edit,
            50005 => Self::Link,
            50006 => Self::Image,
            50007 => Self::ListItem,
            50008 => Self::List,
            50009 => Self::Menu,
            50011 => Self::MenuItem,
            50013 => Self::RadioButton,
            50018 => Self::Tab,
            50019 => Self::TabItem,
            50020 => Self::Text,
            50021 => Self::ToolBar,
            50026 => Self::Group,
            50028 => Self::DataGrid,
            50029 => Self::DataItem,
            50030 => Self::Document,
            50032 => Self::Window,
            50033 => Self::Pane,
            50034 => Self::Header,
            50035 => Self::HeaderItem,
            50036 => Self::Table,
            other => Self::Other(other),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Window => "Window",
            Self::Pane => "Pane",
            Self::Group => "Group",
            Self::Button => "Button",
            Self::Edit => "Edit",
            Self::Document => "Document",
            Self::Text => "Text",
            Self::Link => "Link",
            Self::Image => "Image",
            Self::CheckBox => "CheckBox",
            Self::RadioButton => "RadioButton",
            Self::ComboBox => "ComboBox",
            Self::List => "List",
            Self::ListItem => "ListItem",
            Self::Table => "Table",
            Self::DataGrid => "DataGrid",
            Self::Header => "Header",
            Self::HeaderItem => "HeaderItem",
            Self::DataItem => "DataItem",
            Self::Tab => "Tab",
            Self::TabItem => "TabItem",
            Self::ToolBar => "ToolBar",
            Self::Menu => "Menu",
            Self::MenuItem => "MenuItem",
            Self::Other(_) => "Control",
        }
    }

    /// Compact label shown on hover badge (never exposes element text on hover).
    pub fn pill_label(self) -> &'static str {
        match self {
            Self::Window => "창",
            Self::Pane => "패널",
            Self::Group => "그룹",
            Self::Button => "버튼",
            Self::Edit => "입력",
            Self::Document => "문서",
            Self::Text => "텍스트",
            Self::Link => "링크",
            Self::Image => "이미지",
            Self::CheckBox => "체크",
            Self::RadioButton => "라디오",
            Self::ComboBox => "선택",
            Self::List => "목록",
            Self::ListItem => "항목",
            Self::Table => "표",
            Self::DataGrid => "그리드",
            Self::Header => "머리글",
            Self::HeaderItem => "열 제목",
            Self::DataItem => "셀",
            Self::Tab => "탭",
            Self::TabItem => "탭 항목",
            Self::ToolBar => "도구 모음",
            Self::Menu => "메뉴",
            Self::MenuItem => "메뉴 항목",
            Self::Other(_) => "요소",
        }
    }

    pub fn is_table_container(self) -> bool {
        matches!(self, Self::Table | Self::DataGrid)
    }

    pub fn is_container(self) -> bool {
        matches!(
            self,
            Self::Window | Self::Pane | Self::Group | Self::Document | Self::Table | Self::DataGrid
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiaElement {
    pub id: u32,
    pub parent: Option<u32>,
    pub depth: u8,
    pub kind: ControlKind,
    /// Monitor-local coordinates during Select, or crop-local coordinates after `crop()`.
    pub bounds: Area,
    /// Strictly `None` when `is_password == true`.
    pub name: Option<String>,
    /// Strictly `None` when `is_password == true`.
    pub value: Option<String>,
    pub is_password: bool,
    pub is_offscreen: bool,
    pub is_enabled: bool,
    /// `(row, col, row_span, col_span)` from `GridItemPattern`.
    pub grid_pos: Option<(u32, u32, u32, u32)>,
    pub z_order: u32,
}

impl UiaElement {
    /// Enforce password hygiene so a password field can never hold `name` or `value`.
    pub fn sanitize_password(&mut self) {
        if self.is_password {
            self.name = None;
            self.value = None;
        }
    }

    fn text_payload(&self) -> Option<&str> {
        if self.is_password {
            return None;
        }
        let v = self
            .value
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let n = self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        v.or(n)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiaSnapshot {
    pub monitor_bounds: Area,
    pub elements: Vec<UiaElement>,
    pub truncated: bool,
    pub elapsed_ms: u32,
    pub source_hwnd: isize,
    pub password_fields_excluded: usize,
}

impl UiaSnapshot {
    /// Pick the most specific visible element containing `(x, y)`.
    /// Prefers higher z-order windows (smaller `z_order`), then smaller area, then deeper node.
    pub fn hit_test(&self, x: i32, y: i32) -> Option<&UiaElement> {
        let pt = Point::new(x, y);
        self.elements
            .iter()
            .filter(|e| {
                !e.is_offscreen && e.bounds.w >= 4 && e.bounds.h >= 4 && e.bounds.contains(pt)
            })
            .min_by_key(|e| {
                (
                    e.z_order,
                    i64::from(e.bounds.w) * i64::from(e.bounds.h),
                    std::cmp::Reverse(e.depth),
                )
            })
    }

    /// Clip snapshot strictly to `rect`, shifting coordinates to crop-local origin.
    pub fn crop(&self, rect: Area) -> Self {
        let mut elements = Vec::new();
        let mut excluded = 0usize;
        for e in &self.elements {
            if let Some(clipped) = e.bounds.clip(rect) {
                let mut c = e.clone();
                c.bounds = Area::new(clipped.x - rect.x, clipped.y - rect.y, clipped.w, clipped.h);
                c.sanitize_password();
                if c.is_password {
                    excluded += 1;
                }
                elements.push(c);
            }
        }
        Self {
            monitor_bounds: Area::new(0, 0, rect.w.max(0), rect.h.max(0)),
            elements,
            truncated: self.truncated,
            elapsed_ms: self.elapsed_ms,
            source_hwnd: self.source_hwnd,
            password_fields_excluded: self.password_fields_excluded.max(excluded),
        }
    }

    /// Extract lossless text/table into `ocr::Reading`.
    /// Reuses `ocr::format_tsv` and `ocr::format_markdown` for formula neutralization.
    /// Returns `None` when UIA has no meaningful text (triggering WinRT OCR fallback).
    pub fn extract_reading(&self) -> Option<Reading> {
        let visible: Vec<&UiaElement> = self
            .elements
            .iter()
            .filter(|e| !e.is_offscreen && !e.is_password && e.bounds.w > 0 && e.bounds.h > 0)
            .collect();

        // 1. Prefer structured GridItemPattern table if ≥2 rows and ≥2 columns exist.
        if let Some(rows) = extract_grid_rows(&visible) {
            let tsv = format_tsv(&rows);
            let md = format_markdown(&rows);
            let lines: Vec<String> = rows
                .iter()
                .map(|r| {
                    r.iter()
                        .map(|c| c.trim())
                        .filter(|c| !c.is_empty())
                        .collect::<Vec<_>>()
                        .join("\t")
                })
                .filter(|l| !l.is_empty())
                .collect();
            let words: Vec<Word> = visible
                .iter()
                .filter(|e| e.grid_pos.is_some())
                .filter_map(|e| {
                    let txt = e.text_payload()?;
                    Some(Word {
                        bounds: e.bounds,
                        text: txt.to_string(),
                    })
                })
                .collect();
            if !lines.is_empty() {
                return Some(Reading {
                    text: lines.join("\r\n"),
                    table: Some(tsv),
                    markdown_table: Some(md),
                    words,
                });
            }
        }

        // 2. General reading-order extraction from leaf / non-container elements.
        let mut items: Vec<(&UiaElement, &str)> = visible
            .into_iter()
            .filter(|e| {
                !matches!(
                    e.kind,
                    ControlKind::Window | ControlKind::Pane | ControlKind::Group
                )
            })
            .filter_map(|e| Some((e, e.text_payload()?)))
            .collect();
        if items.is_empty() {
            return None;
        }
        let mut heights: Vec<i32> = items.iter().map(|(e, _)| e.bounds.h).collect();
        heights.sort_unstable();
        let line_h = heights[heights.len() / 2].max(12);
        items.sort_by_key(|(e, _)| ((e.bounds.y + e.bounds.h / 2) / line_h, e.bounds.x));

        let mut lines = Vec::new();
        let mut words = Vec::new();
        let mut last_row: Option<i32> = None;
        let mut current = String::new();
        for (el, txt) in items {
            let row = (el.bounds.y + el.bounds.h / 2) / line_h;
            if let Some(prev) = last_row
                && prev != row
                && !current.is_empty()
            {
                lines.push(std::mem::take(&mut current));
            }
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(txt);
            last_row = Some(row);
            words.push(Word {
                bounds: el.bounds,
                text: txt.to_string(),
            });
        }
        if !current.is_empty() {
            lines.push(current);
        }
        let text_chars: usize = lines
            .iter()
            .map(|l| l.chars().filter(|c| !c.is_whitespace()).count())
            .sum();
        if text_chars == 0 {
            return None;
        }
        Some(Reading::from_lines(lines, words))
    }

    /// Convert to `context::UiaExport` DTO, excluding all password elements.
    pub fn to_context_export(&self) -> UiaExport {
        let elements = self
            .elements
            .iter()
            .filter(|e| !e.is_offscreen && !e.is_password)
            .enumerate()
            .map(|(i, e)| UiaElementExport {
                som_id: format!("U{}", i + 1),
                control_type: e.kind.as_str().to_string(),
                name: e.name.clone(),
                is_table: e.kind.is_table_container(),
                grid_pos: e.grid_pos.map(|(r, c, rs, cs)| [r, c, rs, cs]),
                bounds: e.bounds,
            })
            .collect();
        UiaExport {
            truncated: self.truncated,
            elements,
        }
    }
}

fn extract_grid_rows(elements: &[&UiaElement]) -> Option<Vec<Vec<String>>> {
    let mut max_row = 0usize;
    let mut max_col = 0usize;
    let mut count = 0usize;
    for el in elements {
        if let Some((r, c, _, _)) = el.grid_pos {
            max_row = max_row.max(r as usize + 1);
            max_col = max_col.max(c as usize + 1);
            count += 1;
        }
    }
    if count < 4 || max_row < 2 || max_col < 2 || max_row > 512 || max_col > 64 {
        return None;
    }
    let mut rows = vec![vec![String::new(); max_col]; max_row];
    for el in elements {
        if let Some((r, c, _, _)) = el.grid_pos
            && let Some(txt) = el.text_payload()
            && let Some(cell) = rows
                .get_mut(r as usize)
                .and_then(|row| row.get_mut(c as usize))
        {
            if cell.is_empty() {
                *cell = txt.to_string();
            } else {
                cell.push(' ');
                cell.push_str(txt);
            }
        }
    }
    Some(rows)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RedactReason {
    PasswordField,
    UrlQueryOrToken,
    ApiKeyOrBearer,
    Email,
    PhoneOrRrn,
    CardNumber,
}

/// Non-destructive privacy redaction suggestion.
/// Strictly NEVER stores raw secret text — only bounds, reason, label, and confidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RedactSuggestion {
    pub bounds: Area,
    pub reason: RedactReason,
    pub label: &'static str,
    pub confidence_pct: u8,
}

/// Detect privacy-sensitive regions strictly within already-cropped UIA/OCR data.
pub fn detect_privacy_hints(
    uia: Option<&UiaSnapshot>,
    ocr: Option<&Reading>,
) -> Vec<RedactSuggestion> {
    let mut out = Vec::new();
    let mut push = |bounds: Area, reason: RedactReason, label: &'static str, confidence_pct: u8| {
        if bounds.w <= 0 || bounds.h <= 0 {
            return;
        }
        if let Some(existing) = out
            .iter_mut()
            .find(|s: &&mut RedactSuggestion| s.reason == reason && s.bounds.clip(bounds).is_some())
        {
            if confidence_pct > existing.confidence_pct {
                existing.confidence_pct = confidence_pct;
            }
            let x0 = existing.bounds.x.min(bounds.x);
            let y0 = existing.bounds.y.min(bounds.y);
            let x1 = existing.bounds.right().max(bounds.right());
            let y1 = existing.bounds.bottom().max(bounds.bottom());
            existing.bounds = Area::new(x0, y0, (x1 - x0).max(1), (y1 - y0).max(1));
            return;
        }
        out.push(RedactSuggestion {
            bounds,
            reason,
            label,
            confidence_pct,
        });
    };

    if let Some(snap) = uia {
        for el in &snap.elements {
            if el.is_offscreen {
                continue;
            }
            if el.is_password {
                push(
                    el.bounds,
                    RedactReason::PasswordField,
                    "비밀번호 입력칸",
                    99,
                );
                continue;
            }
            if let Some(txt) = el.text_payload() {
                scan_text_for_hints(txt, el.bounds, &mut push);
            }
        }
    }

    if let Some(reading) = ocr {
        for wd in &reading.words {
            scan_text_for_hints(&wd.text, wd.bounds, &mut push);
        }
    }

    out.sort_by_key(|s| (std::cmp::Reverse(s.confidence_pct), s.bounds.y, s.bounds.x));
    out.truncate(64);
    out
}

fn scan_text_for_hints(
    text: &str,
    bounds: Area,
    push: &mut impl FnMut(Area, RedactReason, &'static str, u8),
) {
    if contains_url_secret_query(text) {
        push(bounds, RedactReason::UrlQueryOrToken, "URL 토큰 의심", 90);
    }
    if contains_api_key_or_bearer(text) {
        push(bounds, RedactReason::ApiKeyOrBearer, "API 키·토큰 의심", 94);
    }
    if contains_email(text) {
        push(bounds, RedactReason::Email, "이메일 주소", 75);
    }
    if contains_kr_rrn(text) {
        push(bounds, RedactReason::PhoneOrRrn, "주민등록번호 의심", 92);
    } else if contains_kr_phone(text) {
        push(bounds, RedactReason::PhoneOrRrn, "전화번호", 80);
    }
    if contains_luhn_card(text) {
        push(bounds, RedactReason::CardNumber, "카드 번호 의심", 88);
    }
}

fn contains_url_secret_query(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    if !(lower.contains("http://") || lower.contains("https://")) {
        return false;
    }
    let Some((_, query)) = lower.split_once('?') else {
        return false;
    };
    [
        "token=",
        "access_token=",
        "api_key=",
        "apikey=",
        "key=",
        "code=",
        "session=",
        "sig=",
    ]
    .iter()
    .any(|needle| query.contains(needle))
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

fn contains_api_key_or_bearer(s: &str) -> bool {
    let bytes = s.as_bytes();
    // Bearer <token>
    let lower = s.to_ascii_lowercase();
    if let Some(idx) = lower.find("bearer ") {
        let rest = &lower.as_bytes()[idx + 7..];
        let run = rest.iter().take_while(|&&b| is_token_char(b)).count();
        if run >= 16 {
            return true;
        }
    }
    // Prefixed API keys: sk-, ghp_/gho_/ghu_/ghs_/ghr_, AKIA, AIza
    for i in 0..bytes.len() {
        let tail = &bytes[i..];
        let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if !prev_ok {
            continue;
        }
        if tail.starts_with(b"sk-")
            && tail[3..].iter().take_while(|&&b| is_token_char(b)).count() >= 20
        {
            return true;
        }
        if tail.len() >= 24
            && (tail.starts_with(b"ghp_")
                || tail.starts_with(b"gho_")
                || tail.starts_with(b"ghu_")
                || tail.starts_with(b"ghs_")
                || tail.starts_with(b"ghr_"))
            && tail[4..]
                .iter()
                .take_while(|&&b| b.is_ascii_alphanumeric())
                .count()
                >= 20
        {
            return true;
        }
        if tail.starts_with(b"AKIA")
            && tail[4..].len() >= 16
            && tail[4..20]
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return true;
        }
        if tail.starts_with(b"AIza")
            && tail[4..].iter().take_while(|&&b| is_token_char(b)).count() >= 30
        {
            return true;
        }
    }
    false
}

fn contains_email(s: &str) -> bool {
    for tok in
        s.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | ',' | ';'))
    {
        let Some((local, domain)) = tok.split_once('@') else {
            continue;
        };
        if local.is_empty() || domain.contains('@') || !domain.contains('.') {
            continue;
        }
        let Some((_, tld)) = domain.rsplit_once('.') else {
            continue;
        };
        let local_ok = local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'));
        let dom_ok = domain
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
        let tld_ok = tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic());
        if local_ok && dom_ok && tld_ok {
            return true;
        }
    }
    false
}

fn contains_kr_phone(s: &str) -> bool {
    let bytes = s.as_bytes();
    for i in 0..bytes.len() {
        if i > 0 && bytes[i - 1].is_ascii_digit() {
            continue;
        }
        let tail = &bytes[i..];
        if tail.starts_with(b"010-") && tail.len() >= 13 {
            let mid_ok = tail[4..8].iter().all(u8::is_ascii_digit);
            let sep = tail[8] == b'-';
            let end_ok = tail[9..13].iter().all(u8::is_ascii_digit);
            let next_ok = tail.get(13).is_none_or(|b| !b.is_ascii_digit());
            if mid_ok && sep && end_ok && next_ok {
                return true;
            }
        }
        if tail.starts_with(b"010")
            && tail.len() >= 11
            && tail[..11].iter().all(u8::is_ascii_digit)
            && tail.get(11).is_none_or(|b| !b.is_ascii_digit())
        {
            return true;
        }
    }
    false
}

fn contains_kr_rrn(s: &str) -> bool {
    let bytes = s.as_bytes();
    for i in 0..bytes.len() {
        if i > 0 && bytes[i - 1].is_ascii_digit() {
            continue;
        }
        let tail = &bytes[i..];
        if tail.len() < 14 || tail[6] != b'-' {
            continue;
        }
        if tail.get(14).is_some_and(u8::is_ascii_digit) {
            continue;
        }
        let mut digits = [0u8; 13];
        let mut ok = true;
        for (k, &b) in tail[..6].iter().chain(&tail[7..14]).enumerate() {
            if !b.is_ascii_digit() {
                ok = false;
                break;
            }
            digits[k] = b - b'0';
        }
        if !ok || !(1..=8).contains(&digits[6]) {
            continue;
        }
        let mm = digits[2] * 10 + digits[3];
        let dd = digits[4] * 10 + digits[5];
        if !(1..=12).contains(&mm) || !(1..=31).contains(&dd) {
            continue;
        }
        const WEIGHTS: [u32; 12] = [2, 3, 4, 5, 6, 7, 8, 9, 2, 3, 4, 5];
        let sum: u32 = digits[..12]
            .iter()
            .zip(WEIGHTS)
            .map(|(&d, w)| u32::from(d) * w)
            .sum();
        let check = (11 - (sum % 11)) % 10;
        if check == u32::from(digits[12]) {
            return true;
        }
    }
    false
}

fn contains_luhn_card(s: &str) -> bool {
    let mut digits = Vec::new();
    let flush = |ds: &mut Vec<u8>| -> bool {
        let valid = (13..=19).contains(&ds.len()) && luhn_ok(ds);
        ds.clear();
        valid
    };
    for b in s.bytes() {
        if b.is_ascii_digit() {
            digits.push(b - b'0');
        } else if matches!(b, b'-' | b' ') && !digits.is_empty() {
            continue;
        } else if flush(&mut digits) {
            return true;
        }
    }
    flush(&mut digits)
}

fn luhn_ok(digits: &[u8]) -> bool {
    let mut sum = 0u32;
    for (i, &d) in digits.iter().rev().enumerate() {
        let mut v = u32::from(d);
        if i % 2 == 1 {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
    }
    sum > 0 && sum.is_multiple_of(10)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn elem(id: u32, kind: ControlKind, bounds: Area, z: u32, depth: u8) -> UiaElement {
        UiaElement {
            id,
            parent: None,
            depth,
            kind,
            bounds,
            name: None,
            value: None,
            is_password: false,
            is_offscreen: false,
            is_enabled: true,
            grid_pos: None,
            z_order: z,
        }
    }

    #[test]
    fn snap_mode_cycles_and_parses() {
        assert_eq!(SnapMode::Off.next(), SnapMode::Window);
        assert_eq!(SnapMode::Window.next(), SnapMode::Element);
        assert_eq!(SnapMode::Element.next(), SnapMode::Off);
        assert_eq!(SnapMode::parse("uia"), Some(SnapMode::Element));
        assert_eq!(SnapMode::parse("window"), Some(SnapMode::Window));
        assert_eq!(SnapMode::parse("false"), Some(SnapMode::Off));
        assert_eq!(SnapMode::parse("nope"), None);
    }

    #[test]
    fn hit_test_prefers_z_order_then_smallest_area_and_ignores_offscreen() {
        let mut hidden = elem(9, ControlKind::Button, Area::new(10, 10, 20, 20), 0, 5);
        hidden.is_offscreen = true;
        let snap = UiaSnapshot {
            monitor_bounds: Area::new(0, 0, 1920, 1080),
            elements: vec![
                hidden,
                elem(1, ControlKind::Pane, Area::new(0, 0, 400, 300), 0, 1),
                elem(2, ControlKind::Button, Area::new(50, 50, 80, 30), 0, 3),
                elem(3, ControlKind::Button, Area::new(40, 40, 120, 60), 1, 4),
            ],
            ..Default::default()
        };
        assert_eq!(snap.hit_test(60, 60).map(|e| e.id), Some(2));
        assert_eq!(snap.hit_test(10, 10).map(|e| e.id), Some(1));
        assert_eq!(snap.hit_test(900, 900), None);
    }

    #[test]
    fn crop_translates_coordinates_and_sanitizes_password_fields() {
        let mut pw = elem(1, ControlKind::Edit, Area::new(120, 140, 200, 30), 0, 2);
        pw.is_password = true;
        pw.name = Some("LEAK_NAME".into());
        pw.value = Some("LEAK_PASS".into());
        let snap = UiaSnapshot {
            monitor_bounds: Area::new(0, 0, 1920, 1080),
            elements: vec![pw],
            ..Default::default()
        };
        let cropped = snap.crop(Area::new(100, 100, 300, 200));
        assert_eq!(cropped.elements.len(), 1);
        assert_eq!(cropped.elements[0].bounds, Area::new(20, 40, 200, 30));
        assert_eq!(cropped.elements[0].name, None);
        assert_eq!(cropped.elements[0].value, None);
        assert_eq!(cropped.password_fields_excluded, 1);
        assert!(cropped.extract_reading().is_none());
        assert!(cropped.to_context_export().elements.is_empty());
    }

    #[test]
    fn extract_reading_reconstructs_grid_and_neutralizes_formulas() {
        let cell = |id: u32, r: u32, c: u32, txt: &str| {
            let mut e = elem(
                id,
                ControlKind::DataItem,
                Area::new((c * 80) as i32, (r * 24) as i32, 75, 22),
                0,
                3,
            );
            e.value = Some(txt.into());
            e.grid_pos = Some((r, c, 1, 1));
            e
        };
        let snap = UiaSnapshot {
            monitor_bounds: Area::new(0, 0, 400, 200),
            elements: vec![
                cell(1, 0, 0, "이름"),
                cell(2, 0, 1, "수식"),
                cell(3, 1, 0, "a|b"),
                cell(4, 1, 1, "=HYPERLINK(\"x\")"),
            ],
            ..Default::default()
        };
        let reading = snap.extract_reading().unwrap();
        assert_eq!(
            reading.table.as_deref(),
            Some("이름\t수식\r\na|b\t'=HYPERLINK(\"x\")")
        );
        assert!(reading.markdown_table.as_deref().unwrap().contains("a\\|b"));
    }

    #[test]
    fn detect_privacy_hints_covers_all_reasons_and_verifies_luhn() {
        let mut pw = elem(1, ControlKind::Edit, Area::new(0, 0, 100, 24), 0, 2);
        pw.is_password = true;
        let mut url = elem(2, ControlKind::Edit, Area::new(0, 30, 300, 24), 0, 2);
        url.value = Some("https://example.com/cb?access_token=abc123def456".into());
        let mut key = elem(3, ControlKind::Text, Area::new(0, 60, 280, 20), 0, 2);
        key.name = Some("sk-1234567890abcdefghij1234".into());
        let mut mail = elem(4, ControlKind::Text, Area::new(0, 90, 200, 20), 0, 2);
        mail.name = Some("alice@example.com".into());
        let mut phone = elem(5, ControlKind::Text, Area::new(0, 120, 160, 20), 0, 2);
        phone.name = Some("010-1234-5678".into());
        let mut card = elem(6, ControlKind::Text, Area::new(0, 150, 180, 20), 0, 2);
        card.name = Some("4532-0151-1283-0366".into()); // valid Luhn
        let mut bad_card = elem(7, ControlKind::Text, Area::new(0, 180, 180, 20), 0, 2);
        bad_card.name = Some("4532-0151-1283-0367".into()); // invalid Luhn

        let snap = UiaSnapshot {
            elements: vec![pw, url, key, mail, phone, card, bad_card],
            ..Default::default()
        };
        let hints = detect_privacy_hints(Some(&snap), None);
        let reasons: Vec<RedactReason> = hints.iter().map(|h| h.reason).collect();
        assert!(reasons.contains(&RedactReason::PasswordField));
        assert!(reasons.contains(&RedactReason::UrlQueryOrToken));
        assert!(reasons.contains(&RedactReason::ApiKeyOrBearer));
        assert!(reasons.contains(&RedactReason::Email));
        assert!(reasons.contains(&RedactReason::PhoneOrRrn));
        assert!(reasons.contains(&RedactReason::CardNumber));
        // Invalid Luhn must NOT trigger a CardNumber hint.
        assert!(
            !hints
                .iter()
                .any(|h| h.bounds.y == 180 && h.reason == RedactReason::CardNumber)
        );
        // Debug representation must never leak raw secret values.
        let dbg = format!("{hints:?}");
        assert!(!dbg.contains("sk-1234567890"));
        assert!(!dbg.contains("alice@example.com"));
        assert!(!dbg.contains("4532-0151"));
    }

    #[test]
    fn context_export_filters_masked_uia_elements() {
        let mut e1 = elem(1, ControlKind::Edit, Area::new(10, 10, 60, 20), 0, 2);
        e1.name = Some("secret".into());
        let mut e2 = elem(2, ControlKind::Button, Area::new(100, 10, 60, 20), 0, 2);
        e2.name = Some("저장".into());
        let snap = UiaSnapshot {
            elements: vec![e1, e2],
            ..Default::default()
        };
        let export = snap.to_context_export();
        let kept =
            crate::context::redact_uia_inside_masks(&export.elements, &[Area::new(0, 0, 80, 40)]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].name.as_deref(), Some("저장"));
    }
}
