//! Optional lightweight user preferences (portable-first, LocalAppData fallback).
//! Never stores captured images, OCR text, notes, or recent file paths.
use crate::{marks::PALETTE, save};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub const FILE_NAME: &str = "ici.ini";
const MAX_CONFIG_BYTES: u64 = 64 * 1024;
pub const PRESET_SHORTCUT_COUNT: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorFormat {
    #[default]
    HexUpper,
    HexLower,
    Rgb,
}

impl ColorFormat {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "hex_upper" | "hex" => Some(Self::HexUpper),
            "hex_lower" => Some(Self::HexLower),
            "rgb" => Some(Self::Rgb),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::HexUpper => "hex_upper",
            Self::HexLower => "hex_lower",
            Self::Rgb => "rgb",
        }
    }

    pub fn format(self, rgb: u32) -> String {
        let r = (rgb >> 16) & 0xff;
        let g = (rgb >> 8) & 0xff;
        let b = rgb & 0xff;
        match self {
            Self::HexUpper => format!("#{rgb:06X}"),
            Self::HexLower => format!("#{rgb:06x}"),
            Self::Rgb => format!("rgb({r}, {g}, {b})"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DefaultQuick {
    #[default]
    Edit,
    Copy,
    Text,
    Pin,
}

impl DefaultQuick {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "edit" => Some(Self::Edit),
            "copy" => Some(Self::Copy),
            "text" | "ocr" => Some(Self::Text),
            "pin" => Some(Self::Pin),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Edit => "edit",
            Self::Copy => "copy",
            Self::Text => "text",
            Self::Pin => "pin",
        }
    }
}

/// Parsed Win32 RegisterHotKey specification (cross-platform pure parser).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeySpec {
    pub mods: u32,
    pub vk: u32,
    pub label: String,
}

/// Parse user-defined hotkey strings like `"Ctrl+Shift+A"`, `"Alt+A"`, `"PrintScreen"`,
/// `"Ctrl+Alt+F9"`. Rejects bare printable keys without a modifier so normal typing is never stolen.
pub fn parse_hotkey(raw: &str) -> Option<HotkeySpec> {
    const MOD_ALT: u32 = 0x0001;
    const MOD_CONTROL: u32 = 0x0002;
    const MOD_SHIFT: u32 = 0x0004;
    const MOD_WIN: u32 = 0x0008;

    let mut mods = 0u32;
    let mut key: Option<(u32, String, bool)> = None;
    for part in raw.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "super" => mods |= MOD_WIN,
            _ => {
                if key.is_some() {
                    return None;
                }
                let parsed = match lower.as_str() {
                    "printscreen" | "prtsc" | "snapshot" => (0x2Cu32, "PrintScreen".into(), true),
                    "insert" | "ins" => (0x2D, "Insert".into(), true),
                    "pause" => (0x13, "Pause".into(), true),
                    s if s.len() == 1 => {
                        let b = s.as_bytes()[0].to_ascii_uppercase();
                        if b.is_ascii_uppercase() || b.is_ascii_digit() {
                            (u32::from(b), (b as char).to_string(), false)
                        } else {
                            return None;
                        }
                    }
                    s if s.starts_with('f') => {
                        let n: u32 = s[1..].parse().ok()?;
                        if (1..=12).contains(&n) {
                            (0x6F + n, format!("F{n}"), true)
                        } else {
                            return None;
                        }
                    }
                    _ => return None,
                };
                key = Some(parsed);
            }
        }
    }
    let (vk, key_label, allowed_without_mod) = key?;
    if mods == 0 && !allowed_without_mod {
        return None;
    }
    let mut parts = Vec::new();
    if mods & MOD_CONTROL != 0 {
        parts.push("Ctrl".to_string());
    }
    if mods & MOD_ALT != 0 {
        parts.push("Alt".to_string());
    }
    if mods & MOD_SHIFT != 0 {
        parts.push("Shift".to_string());
    }
    if mods & MOD_WIN != 0 {
        parts.push("Win".to_string());
    }
    parts.push(key_label);
    Some(HotkeySpec {
        mods,
        vk,
        label: parts.join(" + "),
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub shortcut: Option<usize>,
    pub hotkey: Option<String>,
    pub hotkey_repeat: Option<String>,
    pub hotkey_ocr: Option<String>,
    pub ink_color: Option<u32>,
    pub ink_weight: Option<i32>,
    pub ocr_lang: Option<String>,
    pub pair_vertical: Option<bool>,
    pub window_snap: Option<bool>,
    pub snap_mode: Option<crate::uia::SnapMode>,
    pub default_quick: Option<DefaultQuick>,
    pub delay_sec: Option<u32>,
    pub color_format: Option<ColorFormat>,
    pub mcp_enabled: Option<bool>,
    pub ai_endpoint: Option<String>,
    pub ai_model: Option<String>,
}

impl Config {
    pub fn parse(src: &str) -> Self {
        let mut cfg = Self::default();
        let clean = src.strip_prefix('\u{FEFF}').unwrap_or(src);
        for raw in clean.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim();
            match key {
                "shortcut" => {
                    if let Ok(idx) = val.parse::<usize>()
                        && idx < PRESET_SHORTCUT_COUNT
                    {
                        cfg.shortcut = Some(idx);
                    }
                }
                "hotkey" => {
                    if let Some(spec) = parse_hotkey(val) {
                        cfg.hotkey = Some(spec.label);
                    }
                }
                "hotkey_repeat" => {
                    if let Some(spec) = parse_hotkey(val) {
                        cfg.hotkey_repeat = Some(spec.label);
                    }
                }
                "hotkey_ocr" => {
                    if let Some(spec) = parse_hotkey(val) {
                        cfg.hotkey_ocr = Some(spec.label);
                    }
                }
                "ink_color" => {
                    let hex = val.strip_prefix('#').unwrap_or(val);
                    if hex.len() == 6
                        && let Ok(rgb) = u32::from_str_radix(hex, 16)
                        && let Some(norm) = crate::marks::normalize_palette_color(rgb)
                    {
                        cfg.ink_color = Some(norm);
                    }
                }
                "ink_weight" => {
                    if let Ok(w) = val.parse::<i32>()
                        && (1..=3).contains(&w)
                    {
                        cfg.ink_weight = Some(w);
                    }
                }
                "ocr_lang" => {
                    if is_valid_lang_tag(val) {
                        cfg.ocr_lang = Some(val.to_string());
                    }
                }
                "pair_vertical" => match val {
                    "true" | "1" | "vertical" => cfg.pair_vertical = Some(true),
                    "false" | "0" | "horizontal" => cfg.pair_vertical = Some(false),
                    "auto" => cfg.pair_vertical = None,
                    _ => {}
                },
                "pair_layout" => match val {
                    "vertical" | "true" | "1" => cfg.pair_vertical = Some(true),
                    "horizontal" | "false" | "0" => cfg.pair_vertical = Some(false),
                    "auto" => cfg.pair_vertical = None,
                    _ => {}
                },
                "window_snap" => match val.to_ascii_lowercase().as_str() {
                    "true" | "1" | "on" => cfg.window_snap = Some(true),
                    "false" | "0" | "off" => cfg.window_snap = Some(false),
                    _ => {}
                },
                "snap_mode" => {
                    if let Some(m) = crate::uia::SnapMode::parse(val) {
                        cfg.snap_mode = Some(m);
                    }
                }
                "default_quick" => {
                    if let Some(q) = DefaultQuick::parse(val) {
                        cfg.default_quick = Some(q);
                    }
                }
                "delay_sec" => {
                    if let Ok(s) = val.parse::<u32>()
                        && (1..=10).contains(&s)
                    {
                        cfg.delay_sec = Some(s);
                    }
                }
                "color_format" => {
                    if let Some(f) = ColorFormat::parse(val) {
                        cfg.color_format = Some(f);
                    }
                }
                "mcp_enabled" => match val.to_ascii_lowercase().as_str() {
                    "true" | "1" | "on" => cfg.mcp_enabled = Some(true),
                    "false" | "0" | "off" => cfg.mcp_enabled = Some(false),
                    _ => {}
                },
                "ai_endpoint" => {
                    if val.is_empty() {
                        cfg.ai_endpoint = None;
                    } else if crate::ai::validate_ai_endpoint(val, false).is_ok() {
                        cfg.ai_endpoint = Some(val.to_string());
                    }
                }
                "ai_model"
                    if !val.is_empty()
                        && val.len() <= 128
                        && val.bytes().all(|b| {
                            b.is_ascii_alphanumeric()
                                || matches!(b, b'-' | b'_' | b'.' | b':' | b'/')
                        }) =>
                {
                    cfg.ai_model = Some(val.to_string());
                }
                _ => {}
            }
        }
        cfg
    }

    pub fn serialize(&self) -> String {
        let mut out = String::from(
            "# ici 설정 파일 (화면 이미지, 글자, 메모, 최근 경로는 저장하지 않습니다)\n",
        );
        if let Some(idx) = self.shortcut.filter(|&i| i < PRESET_SHORTCUT_COUNT) {
            out.push_str(&format!("shortcut = {idx}\n"));
        }
        if let Some(hk) = self.hotkey.as_deref().and_then(parse_hotkey) {
            out.push_str(&format!("hotkey = {}\n", hk.label));
        }
        if let Some(hk) = self.hotkey_repeat.as_deref().and_then(parse_hotkey) {
            out.push_str(&format!("hotkey_repeat = {}\n", hk.label));
        }
        if let Some(hk) = self.hotkey_ocr.as_deref().and_then(parse_hotkey) {
            out.push_str(&format!("hotkey_ocr = {}\n", hk.label));
        }
        if let Some(rgb) = self.ink_color.filter(|c| PALETTE.contains(c)) {
            out.push_str(&format!("ink_color = #{rgb:06X}\n"));
        }
        if let Some(w) = self.ink_weight.filter(|w| (1..=3).contains(w)) {
            out.push_str(&format!("ink_weight = {w}\n"));
        }
        if let Some(lang) = self.ocr_lang.as_deref().filter(|t| is_valid_lang_tag(t)) {
            out.push_str(&format!("ocr_lang = {lang}\n"));
        }
        if let Some(vertical) = self.pair_vertical {
            out.push_str(&format!(
                "pair_layout = {}\n",
                if vertical { "vertical" } else { "horizontal" }
            ));
        }
        if let Some(snap) = self.window_snap {
            out.push_str(&format!("window_snap = {snap}\n"));
        }
        if let Some(mode) = self.snap_mode {
            out.push_str(&format!("snap_mode = {}\n", mode.as_str()));
        }
        if let Some(q) = self.default_quick {
            out.push_str(&format!("default_quick = {}\n", q.as_str()));
        }
        if let Some(sec) = self.delay_sec.filter(|s| (1..=10).contains(s)) {
            out.push_str(&format!("delay_sec = {sec}\n"));
        }
        if let Some(fmt) = self.color_format {
            out.push_str(&format!("color_format = {}\n", fmt.as_str()));
        }
        if let Some(enabled) = self.mcp_enabled {
            out.push_str(&format!("mcp_enabled = {enabled}\n"));
        }
        if let Some(ep) = self
            .ai_endpoint
            .as_deref()
            .filter(|u| crate::ai::validate_ai_endpoint(u, false).is_ok())
        {
            out.push_str(&format!("ai_endpoint = {ep}\n"));
        }
        if let Some(model) = self
            .ai_model
            .as_deref()
            .filter(|m| !m.is_empty() && m.len() <= 128)
        {
            out.push_str(&format!("ai_model = {model}\n"));
        }
        out
    }

    /// Read portable `ici.ini` next to the executable first, then fallback to
    /// `%LOCALAPPDATA%\ici\ici.ini`. Never writes to disk while loading.
    pub fn load_from(exe_dir: Option<&Path>, local_app_data: Option<&Path>) -> Self {
        let paths = candidates(exe_dir, local_app_data);
        if paths.len() == 2
            && paths[0].exists()
            && paths[1].exists()
            && is_path_read_only(&paths[0])
            && let Some(text) = read_bounded(&paths[1])
        {
            return Self::parse(&text);
        }
        for candidate in paths {
            if let Some(text) = read_bounded(&candidate) {
                return Self::parse(&text);
            }
        }
        Self::default()
    }

    /// Save atomically to portable `exe_dir/ici.ini` first; if that directory is
    /// not writable (e.g. Program Files or MSIX package), fall back to
    /// `%LOCALAPPDATA%\ici\ici.ini`.
    pub fn save_to(
        &self,
        exe_dir: Option<&Path>,
        local_app_data: Option<&Path>,
    ) -> Result<PathBuf, String> {
        let data = self.serialize();
        let mut last_err = String::from("설정 저장 경로를 찾을 수 없습니다.");
        for path in candidates(exe_dir, local_app_data) {
            if let Some(parent) = path.parent()
                && !parent.exists()
                && let Err(e) = fs::create_dir_all(parent)
            {
                last_err = e.to_string();
                continue;
            }
            match save::write_atomic(&path, |f| {
                f.write_all(data.as_bytes()).map_err(|e| e.to_string())
            }) {
                Ok(()) => return Ok(path),
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    pub fn resolved_snap_mode(&self) -> crate::uia::SnapMode {
        if let Some(mode) = self.snap_mode {
            return mode;
        }
        match self.window_snap {
            Some(false) => crate::uia::SnapMode::Off,
            Some(true) | None => crate::uia::SnapMode::Element,
        }
    }

    pub fn is_mcp_enabled(&self) -> bool {
        self.mcp_enabled.unwrap_or(false)
    }

    pub fn load_default() -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        Self::load_from(exe_dir.as_deref(), local.as_deref())
    }

    pub fn save_default(&self) -> Result<PathBuf, String> {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        self.save_to(exe_dir.as_deref(), local.as_deref())
    }
}

fn candidates(exe_dir: Option<&Path>, local_app_data: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::with_capacity(2);
    if let Some(dir) = exe_dir {
        out.push(dir.join(FILE_NAME));
    }
    if let Some(local) = local_app_data {
        let fallback = local.join("ici").join(FILE_NAME);
        if !out.contains(&fallback) {
            out.push(fallback);
        }
    }
    out
}

fn read_bounded(path: &Path) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut buf = Vec::new();
    file.take(MAX_CONFIG_BYTES).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn is_path_read_only(path: &Path) -> bool {
    let file_ro = fs::metadata(path)
        .map(|m| m.permissions().readonly())
        .unwrap_or(false);
    let dir_ro = path
        .parent()
        .and_then(|p| fs::metadata(p).ok())
        .map(|m| m.permissions().readonly())
        .unwrap_or(false);
    file_ro || dir_ro
}

fn is_valid_lang_tag(s: &str) -> bool {
    s.is_empty() || (s.len() <= 24 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ici-cfg-{tag}-{}-{ts}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn roundtrip_and_invalid_values_are_ignored() {
        let cfg = Config {
            shortcut: Some(4),
            hotkey: Some("Ctrl + Shift + A".into()),
            hotkey_repeat: Some("Ctrl + Alt + R".into()),
            hotkey_ocr: Some("PrintScreen".into()),
            ink_color: Some(PALETTE[3]),
            ink_weight: Some(2),
            ocr_lang: Some("en-US".into()),
            pair_vertical: Some(true),
            window_snap: Some(false),
            snap_mode: Some(crate::uia::SnapMode::Element),
            default_quick: Some(DefaultQuick::Copy),
            delay_sec: Some(5),
            color_format: Some(ColorFormat::Rgb),
            mcp_enabled: Some(true),
            ai_endpoint: Some("http://127.0.0.1:5272/v1/chat/completions".into()),
            ai_model: Some("phi-4-mini".into()),
        };
        let text = cfg.serialize();
        assert_eq!(Config::parse(&text), cfg);

        let broken = "\
# comment
shortcut = 99
hotkey = A
hotkey_repeat = Ctrl+NotAKey
ink_color = #123456
ink_weight = 0
ocr_lang = ../../evil
pair_vertical = maybe
delay_sec = 0
color_format = hsl
unknown_key = hello
";
        assert_eq!(Config::parse(broken), Config::default());

        assert_eq!(ColorFormat::HexUpper.format(0x0a1b2c), "#0A1B2C");
        assert_eq!(ColorFormat::HexLower.format(0x0a1b2c), "#0a1b2c");
        assert_eq!(ColorFormat::Rgb.format(0x0a1b2c), "rgb(10, 27, 44)");

        // UTF-8 BOM on the first line and explicit pair_layout = auto/horizontal/vertical.
        let with_bom = "\u{FEFF}shortcut = 1\npair_layout = horizontal\n";
        let parsed = Config::parse(with_bom);
        assert_eq!(parsed.shortcut, Some(1));
        assert_eq!(parsed.pair_vertical, Some(false));
        assert_eq!(Config::parse("pair_layout = auto\n").pair_vertical, None);
        assert_eq!(
            Config::parse("window_snap = false\n").resolved_snap_mode(),
            crate::uia::SnapMode::Off
        );
        assert_eq!(
            Config::parse("window_snap = true\n").resolved_snap_mode(),
            crate::uia::SnapMode::Element
        );
        assert_eq!(
            Config::parse("snap_mode = window\nwindow_snap = false\n").resolved_snap_mode(),
            crate::uia::SnapMode::Window
        );
        assert_eq!(Config::parse("snap_mode = invalid\n").snap_mode, None);
        assert!(!Config::default().is_mcp_enabled());
        assert_eq!(
            Config::parse("ai_endpoint = https://evil.example.com/v1\n").ai_endpoint,
            None
        );
    }

    #[test]
    fn portable_first_and_fallback_when_exe_dir_missing() {
        let root = temp_dir("paths");
        let exe_dir = root.join("portable");
        let local_dir = root.join("local");
        fs::create_dir_all(&exe_dir).unwrap();

        let cfg = Config {
            shortcut: Some(1),
            ink_color: Some(PALETTE[1]),
            ink_weight: Some(3),
            ocr_lang: Some("ko".into()),
            pair_vertical: Some(false),
            ..Default::default()
        };

        // Load does not create any file.
        assert_eq!(
            Config::load_from(Some(&exe_dir), Some(&local_dir)),
            Config::default()
        );
        assert!(!exe_dir.join(FILE_NAME).exists());
        assert!(!local_dir.exists());

        // Portable save writes next to exe.
        let saved = cfg.save_to(Some(&exe_dir), Some(&local_dir)).unwrap();
        assert_eq!(saved, exe_dir.join(FILE_NAME));
        assert_eq!(Config::load_from(Some(&exe_dir), Some(&local_dir)), cfg);

        // When exe_dir is unusable (a file instead of directory), falls back to LocalAppData.
        let blocked = root.join("not-a-dir");
        fs::write(&blocked, b"x").unwrap();
        let fallback = cfg.save_to(Some(&blocked), Some(&local_dir)).unwrap();
        assert_eq!(fallback, local_dir.join("ici").join(FILE_NAME));
        assert_eq!(Config::load_from(Some(&blocked), Some(&local_dir)), cfg);

        fs::remove_dir_all(root).unwrap();
    }
}
