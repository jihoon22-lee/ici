//! Cross-platform CLI argument parser and `ICI1` / `ICI2` `WM_COPYDATA` codec.
//! Supports `lens` -> `ici` handoff:
//! `ici.exe <prev.png> <curr.png> --inspect --intent=compare --diff --auto-align --tol=8`

use crate::{
    context::{JsonWriter, intent_key, parse_intent_key},
    edit::Intent,
};
use std::{ffi::OsString, path::PathBuf};

/// Legacy single-instance `WM_COPYDATA` magic (`"ICI1"`, NUL-separated paths, ≤8 KiB).
pub const COPYDATA_MAGIC_V1: usize = 0x4943_4931;
/// Extended single-instance `WM_COPYDATA` magic (`"ICI2"`, UTF-8 JSON envelope, ≤16 KiB).
pub const COPYDATA_MAGIC_V2: usize = 0x4943_4932;
pub const MAX_COPYDATA_V1_BYTES: usize = 8192;
pub const MAX_COPYDATA_V2_BYTES: usize = 16384;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LaunchPage {
    #[default]
    Auto,
    Pair,
    Inspect,
}

impl LaunchPage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Pair => "pair",
            Self::Inspect => "inspect",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "pair" => Some(Self::Pair),
            "inspect" => Some(Self::Inspect),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    pub page: LaunchPage,
    pub intent: Option<Intent>,
    pub diff: bool,
    pub auto_align: bool,
    pub tolerance: Option<u8>,
    pub common_crop: bool,
}

impl LaunchOptions {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn wants_inspect(&self) -> bool {
        self.page == LaunchPage::Inspect || self.diff || self.auto_align || self.common_crop
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchRequest {
    pub demo: bool,
    pub files: Vec<PathBuf>,
    pub options: LaunchOptions,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchMode {
    Normal(LaunchRequest),
    SelfTest(Option<PathBuf>),
    ExportIcons(Option<PathBuf>),
}

pub fn is_valid_tolerance(tol: u8) -> bool {
    matches!(tol, 0 | 8 | 24)
}

/// Parse CLI arguments (excluding argv[0]). Keeps `--self-test` and `--export-icons` exact.
pub fn parse_args<I: IntoIterator<Item = OsString>>(args: I) -> LaunchMode {
    let items: Vec<OsString> = args.into_iter().collect();
    if let Some(first) = items.first().and_then(|s| s.to_str()) {
        if first == "--self-test" {
            return LaunchMode::SelfTest(items.get(1).map(PathBuf::from));
        }
        if first == "--export-icons" {
            return LaunchMode::ExportIcons(items.get(1).map(PathBuf::from));
        }
    }

    let mut req = LaunchRequest::default();
    let mut after_double_dash = false;
    for arg in items {
        if !after_double_dash && let Some(s) = arg.to_str() {
            if s == "--" {
                after_double_dash = true;
                continue;
            }
            if s == "--demo" {
                req.demo = true;
                continue;
            }
            if s == "--inspect" {
                req.options.page = LaunchPage::Inspect;
                continue;
            }
            if s == "--pair" {
                req.options.page = LaunchPage::Pair;
                continue;
            }
            if s == "--diff" {
                req.options.diff = true;
                req.options.page = LaunchPage::Inspect;
                continue;
            }
            if s == "--auto-align" {
                req.options.auto_align = true;
                req.options.page = LaunchPage::Inspect;
                continue;
            }
            if s == "--common-crop" {
                req.options.common_crop = true;
                req.options.page = LaunchPage::Inspect;
                continue;
            }
            if let Some(val) = s.strip_prefix("--intent=") {
                if let Some(intent) = parse_intent_key(val) {
                    req.options.intent = Some(intent);
                }
                continue;
            }
            if let Some(val) = s.strip_prefix("--tol=") {
                if let Ok(tol) = val.parse::<u8>()
                    && is_valid_tolerance(tol)
                {
                    req.options.tolerance = Some(tol);
                }
                continue;
            }
            if s.starts_with('-') {
                // Unknown flag: ignore gracefully so future options remain backward-compatible.
                continue;
            }
        }
        if req.files.len() < 2 {
            req.files.push(PathBuf::from(arg));
        }
    }
    LaunchMode::Normal(req)
}

/// Encode legacy `ICI1` payload (NUL-separated UTF-8 paths, ≤8 KiB).
pub fn encode_copydata_v1(files: &[PathBuf]) -> Option<Vec<u8>> {
    if files.is_empty() {
        return None;
    }
    let payload = files
        .iter()
        .take(2)
        .filter_map(|p| p.to_str())
        .collect::<Vec<_>>()
        .join("\0");
    if payload.is_empty() || payload.len() > MAX_COPYDATA_V1_BYTES {
        return None;
    }
    Some(payload.into_bytes())
}

/// Decode legacy `ICI1` payload (NUL-separated UTF-8 paths, ≤8 KiB).
pub fn decode_copydata_v1(bytes: &[u8]) -> Option<Vec<PathBuf>> {
    if bytes.is_empty() || bytes.len() > MAX_COPYDATA_V1_BYTES {
        return None;
    }
    let s = std::str::from_utf8(bytes).ok()?;
    let paths: Vec<PathBuf> = s
        .split('\0')
        .filter(|p| !p.is_empty())
        .take(2)
        .map(PathBuf::from)
        .collect();
    (!paths.is_empty()).then_some(paths)
}

/// Encode extended `ICI2` UTF-8 JSON envelope (≤16 KiB).
pub fn encode_copydata_v2(files: &[PathBuf], options: &LaunchOptions) -> Option<Vec<u8>> {
    if files.is_empty() {
        return None;
    }
    let mut w = JsonWriter::with_capacity(256);
    w.raw("{");
    let mut need = false;
    w.key("files", &mut need);
    w.raw("[");
    let mut count = 0usize;
    for p in files.iter().take(2) {
        let s = p.to_str()?;
        if s.is_empty() {
            continue;
        }
        if count > 0 {
            w.raw(",");
        }
        w.str(s);
        count += 1;
    }
    if count == 0 {
        return None;
    }
    w.raw("]");
    w.key("page", &mut need);
    w.str(options.page.as_str());
    if let Some(intent) = options.intent {
        w.key("intent", &mut need);
        w.str(intent_key(intent));
    }
    if options.diff {
        w.key("diff", &mut need);
        w.bool(true);
    }
    if options.auto_align {
        w.key("auto_align", &mut need);
        w.bool(true);
    }
    if let Some(tol) = options.tolerance.filter(|&t| is_valid_tolerance(t)) {
        w.key("tol", &mut need);
        w.u64(u64::from(tol));
    }
    if options.common_crop {
        w.key("common_crop", &mut need);
        w.bool(true);
    }
    w.raw("}");
    let bytes = w.finish().into_bytes();
    (bytes.len() <= MAX_COPYDATA_V2_BYTES).then_some(bytes)
}

/// Decode extended `ICI2` UTF-8 JSON envelope strictly (≤16 KiB, max 2 files).
pub fn decode_copydata_v2(bytes: &[u8]) -> Option<(Vec<PathBuf>, LaunchOptions)> {
    if bytes.is_empty() || bytes.len() > MAX_COPYDATA_V2_BYTES {
        return None;
    }
    let s = std::str::from_utf8(bytes).ok()?;
    let mut p = JsonParser::new(s);
    p.skip_ws();
    p.expect_byte(b'{')?;
    let mut files = Vec::new();
    let mut opts = LaunchOptions::default();
    p.skip_ws();
    if p.peek() == Some(b'}') {
        return None;
    }
    loop {
        p.skip_ws();
        let key = p.parse_string()?;
        p.skip_ws();
        p.expect_byte(b':')?;
        p.skip_ws();
        match key.as_str() {
            "files" => {
                p.expect_byte(b'[')?;
                p.skip_ws();
                if p.peek() != Some(b']') {
                    loop {
                        p.skip_ws();
                        let path_s = p.parse_string()?;
                        if !path_s.is_empty() && files.len() < 2 {
                            files.push(PathBuf::from(path_s));
                        } else if files.len() >= 2 {
                            return None;
                        }
                        p.skip_ws();
                        match p.peek()? {
                            b',' => {
                                p.advance();
                            }
                            b']' => break,
                            _ => return None,
                        }
                    }
                }
                p.expect_byte(b']')?;
            }
            "page" => {
                let raw = p.parse_string()?;
                opts.page = LaunchPage::parse(&raw)?;
            }
            "intent" => {
                if p.eat_null() {
                    opts.intent = None;
                } else {
                    let raw = p.parse_string()?;
                    opts.intent = Some(parse_intent_key(&raw)?);
                }
            }
            "diff" => opts.diff = p.parse_bool()?,
            "auto_align" => opts.auto_align = p.parse_bool()?,
            "common_crop" => opts.common_crop = p.parse_bool()?,
            "tol" => {
                if p.eat_null() {
                    opts.tolerance = None;
                } else {
                    let v = p.parse_u8()?;
                    if !is_valid_tolerance(v) {
                        return None;
                    }
                    opts.tolerance = Some(v);
                }
            }
            _ => {
                p.skip_value()?;
            }
        }
        p.skip_ws();
        match p.peek()? {
            b',' => {
                p.advance();
            }
            b'}' => {
                p.advance();
                break;
            }
            _ => return None,
        }
    }
    p.skip_ws();
    if p.pos != p.bytes.len() || files.is_empty() {
        return None;
    }
    Some((files, opts))
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn advance(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.pos += 1;
        }
    }

    fn expect_byte(&mut self, expected: u8) -> Option<()> {
        (self.advance()? == expected).then_some(())
    }

    fn eat_null(&mut self) -> bool {
        if self.bytes[self.pos..].starts_with(b"null") {
            self.pos += 4;
            true
        } else {
            false
        }
    }

    fn parse_bool(&mut self) -> Option<bool> {
        if self.bytes[self.pos..].starts_with(b"true") {
            self.pos += 4;
            Some(true)
        } else if self.bytes[self.pos..].starts_with(b"false") {
            self.pos += 5;
            Some(false)
        } else {
            None
        }
    }

    fn parse_u8(&mut self) -> Option<u8> {
        let start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if self.pos == start {
            return None;
        }
        let slice = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
        slice.parse::<u8>().ok()
    }

    fn parse_hex4(&mut self) -> Option<u16> {
        if self.pos + 4 > self.bytes.len() {
            return None;
        }
        let s = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4]).ok()?;
        self.pos += 4;
        u16::from_str_radix(s, 16).ok()
    }

    fn parse_string(&mut self) -> Option<String> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Some(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = self.advance()?;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{08}'),
                    b'f' => out.push('\u{0c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            self.expect_byte(b'\\')?;
                            self.expect_byte(b'u')?;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return None;
                            }
                            let combined = 0x1_0000
                                + (((u32::from(code - 0xD800)) << 10) | u32::from(low - 0xDC00));
                            out.push(char::from_u32(combined)?);
                        } else {
                            out.push(char::from_u32(u32::from(code))?);
                        }
                    }
                    _ => return None,
                }
            } else if b < 0x20 {
                return None;
            } else {
                let rest = std::str::from_utf8(&self.bytes[self.pos..]).ok()?;
                let ch = rest.chars().next()?;
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        None
    }

    fn skip_value(&mut self) -> Option<()> {
        self.skip_value_depth(0)
    }

    fn skip_value_depth(&mut self, depth: u8) -> Option<()> {
        if depth > 8 {
            return None;
        }
        self.skip_ws();
        match self.peek()? {
            b'"' => {
                let _ = self.parse_string()?;
                Some(())
            }
            b'{' => {
                self.advance();
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.advance();
                    return Some(());
                }
                loop {
                    self.skip_ws();
                    let _ = self.parse_string()?;
                    self.skip_ws();
                    self.expect_byte(b':')?;
                    self.skip_value_depth(depth + 1)?;
                    self.skip_ws();
                    match self.peek()? {
                        b',' => {
                            self.advance();
                        }
                        b'}' => {
                            self.advance();
                            return Some(());
                        }
                        _ => return None,
                    }
                }
            }
            b'[' => {
                self.advance();
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.advance();
                    return Some(());
                }
                loop {
                    self.skip_value_depth(depth + 1)?;
                    self.skip_ws();
                    match self.peek()? {
                        b',' => {
                            self.advance();
                        }
                        b']' => {
                            self.advance();
                            return Some(());
                        }
                        _ => return None,
                    }
                }
            }
            b't' => self.parse_bool().map(|_| ()),
            b'f' => self.parse_bool().map(|_| ()),
            b'n' => self.eat_null().then_some(()),
            b'-' | b'0'..=b'9' => {
                if self.peek() == Some(b'-') {
                    self.advance();
                }
                let start = self.pos;
                while matches!(
                    self.peek(),
                    Some(b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
                ) {
                    self.pos += 1;
                }
                (self.pos > start).then_some(())
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_lens_compare_cli_and_preserves_legacy_modes() {
        assert_eq!(
            parse_args(args(&["--self-test", "out"])),
            LaunchMode::SelfTest(Some(PathBuf::from("out")))
        );
        assert_eq!(
            parse_args(args(&["--export-icons", "icons"])),
            LaunchMode::ExportIcons(Some(PathBuf::from("icons")))
        );
        let mode = parse_args(args(&[
            "C:\\snap\\prev.png",
            "C:\\snap\\curr.png",
            "--inspect",
            "--intent=compare",
            "--diff",
            "--auto-align",
            "--tol=8",
            "--common-crop",
            "--unknown-future-flag",
        ]));
        assert_eq!(
            mode,
            LaunchMode::Normal(LaunchRequest {
                demo: false,
                files: vec![
                    PathBuf::from("C:\\snap\\prev.png"),
                    PathBuf::from("C:\\snap\\curr.png"),
                ],
                options: LaunchOptions {
                    page: LaunchPage::Inspect,
                    intent: Some(Intent::Compare),
                    diff: true,
                    auto_align: true,
                    tolerance: Some(8),
                    common_crop: true,
                },
            })
        );

        // Invalid tolerance is ignored safely; `--` allows dash-prefixed filenames.
        let edge = parse_args(args(&[
            "--tol=99",
            "--intent=bogus",
            "--",
            "-a.png",
            "b.png",
        ]));
        assert_eq!(
            edge,
            LaunchMode::Normal(LaunchRequest {
                demo: false,
                files: vec![PathBuf::from("-a.png"), PathBuf::from("b.png")],
                options: LaunchOptions::default(),
            })
        );
    }

    #[test]
    fn copydata_v1_and_v2_roundtrip_and_reject_bad_payloads() {
        let files = vec![
            PathBuf::from("C:\\Users\\jihoon\\스냅 \"A\".png"),
            PathBuf::from("C:\\Users\\jihoon\\스냅 B.png"),
        ];
        let v1 = encode_copydata_v1(&files).unwrap();
        assert_eq!(decode_copydata_v1(&v1).unwrap(), files);
        assert!(decode_copydata_v1(&vec![b'a'; MAX_COPYDATA_V1_BYTES + 1]).is_none());

        let opts = LaunchOptions {
            page: LaunchPage::Inspect,
            intent: Some(Intent::Compare),
            diff: true,
            auto_align: true,
            tolerance: Some(24),
            common_crop: false,
        };
        let v2 = encode_copydata_v2(&files, &opts).unwrap();
        let (dec_files, dec_opts) = decode_copydata_v2(&v2).unwrap();
        assert_eq!(dec_files, files);
        assert_eq!(dec_opts, opts);

        // Unknown forward-compatible key is skipped cleanly.
        let with_extra =
            br#"{"files":["a.png","b.png"],"page":"inspect","extra":{"nested":[1,true,null]}}"#;
        let (ef, eo) = decode_copydata_v2(with_extra).unwrap();
        assert_eq!(ef.len(), 2);
        assert_eq!(eo.page, LaunchPage::Inspect);

        // Reject oversized, invalid tolerance, 3 files, and trailing garbage.
        assert!(decode_copydata_v2(&vec![b' '; MAX_COPYDATA_V2_BYTES + 1]).is_none());
        assert!(decode_copydata_v2(br#"{"files":["a.png"],"tol":12}"#).is_none());
        assert!(decode_copydata_v2(br#"{"files":["a.png","b.png","c.png"]}"#).is_none());
        assert!(decode_copydata_v2(br#"{"files":["a.png"]} garbage"#).is_none());
        assert!(decode_copydata_v2(b"{}").is_none());
    }
}
