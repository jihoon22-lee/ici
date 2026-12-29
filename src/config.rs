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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub shortcut: Option<usize>,
    pub ink_color: Option<u32>,
    pub ink_weight: Option<i32>,
    pub ocr_lang: Option<String>,
    pub pair_vertical: Option<bool>,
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
                        && idx < 3
                    {
                        cfg.shortcut = Some(idx);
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
                _ => {}
            }
        }
        cfg
    }

    pub fn serialize(&self) -> String {
        let mut out = String::from(
            "# ici 설정 파일 (화면 이미지, 글자, 메모, 최근 경로는 저장하지 않습니다)\n",
        );
        if let Some(idx) = self.shortcut.filter(|&i| i < 3) {
            out.push_str(&format!("shortcut = {idx}\n"));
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
        out
    }

    /// Read portable `ici.ini` next to the executable first, then fallback to
    /// `%LOCALAPPDATA%\ici\ici.ini`. Never writes to disk while loading.
    pub fn load_from(exe_dir: Option<&Path>, local_app_data: Option<&Path>) -> Self {
        let paths = candidates(exe_dir, local_app_data);
        // If a portable config exists but its file or parent directory is read-only
        // while a LocalAppData config also exists, prefer LocalAppData so saved
        // changes are not shadowed on restart.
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
            shortcut: Some(2),
            ink_color: Some(PALETTE[3]),
            ink_weight: Some(2),
            ocr_lang: Some("en-US".into()),
            pair_vertical: Some(true),
        };
        let text = cfg.serialize();
        assert_eq!(Config::parse(&text), cfg);

        let broken = "\
# comment
shortcut = 99
ink_color = #123456
ink_weight = 0
ocr_lang = ../../evil
pair_vertical = maybe
unknown_key = hello
";
        assert_eq!(Config::parse(broken), Config::default());

        // UTF-8 BOM on the first line and explicit pair_layout = auto/horizontal/vertical.
        let with_bom = "\u{FEFF}shortcut = 1\npair_layout = horizontal\n";
        let parsed = Config::parse(with_bom);
        assert_eq!(parsed.shortcut, Some(1));
        assert_eq!(parsed.pair_vertical, Some(false));
        assert_eq!(Config::parse("pair_layout = auto\n").pair_vertical, None);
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
