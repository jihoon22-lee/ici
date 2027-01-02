//! Pure cross-platform opt-in on-device AI provider abstraction and security validators.
//!
//! Guarantees:
//! - Zero model weights and zero implicit downloads in `ici.exe`.
//! - Loopback-only (`127.0.0.1` / `[::1]` / `localhost`) endpoints enforced by default.
//! - Every `AiResult` is strictly marked `estimated: true`.
//! - AI-generated table text is re-sanitized through `ocr::sanitize_cell_chars` + formula neutralization.

use crate::{context::sha256_hex, image::Image, ocr::sanitize_cell_chars, uia::UiaElement};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiTask {
    MathToLatex,
    CodeBlock,
    ComplexTableMarkdown,
    VisualElements,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiCapabilities {
    pub provider_id: &'static str,
    pub tasks: Vec<AiTask>,
    pub local_only: bool,
}

#[derive(Clone, Debug)]
pub struct AiResult {
    pub text: Option<String>,
    pub boxes: Vec<UiaElement>,
    pub provider_id: String,
    pub model_name: String,
    /// Always `true`: UI must label AI output as estimated and editable beside the original.
    pub estimated: bool,
}

impl AiResult {
    pub fn text(
        provider_id: impl Into<String>,
        model_name: impl Into<String>,
        text: String,
    ) -> Self {
        Self {
            text: Some(text),
            boxes: Vec::new(),
            provider_id: provider_id.into(),
            model_name: model_name.into(),
            estimated: true,
        }
    }
}

pub trait LocalAiProvider: Send + Sync {
    fn probe(&self) -> Option<AiCapabilities>;
    fn run(&self, task: AiTask, crop: &Image, cancel: &AtomicBool) -> Result<AiResult, String>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedEndpoint {
    pub https: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

/// Strictly validate an opt-in AI HTTP(S) endpoint.
/// Rejects credentials, control characters, non-HTTP(S) schemes, and non-loopback hosts
/// unless `allow_remote` is explicitly enabled.
pub fn validate_ai_endpoint(raw: &str, allow_remote: bool) -> Result<ParsedEndpoint, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return Err("AI 엔드포인트 주소가 비어 있거나 너무 깁니다.".into());
    }
    if trimmed.bytes().any(|b| b < 0x21 || b == 0x7f) {
        return Err("AI 엔드포인트 주소에 허용되지 않는 문자가 있습니다.".into());
    }
    let (https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("AI 엔드포인트는 http:// 또는 https://로 시작해야 합니다.".into());
    };
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/v1/chat/completions"),
    };
    if authority.contains('@') {
        return Err("AI 엔드포인트 URL에 인증 정보를 포함할 수 없습니다.".into());
    }
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let (ipv6, tail) = after_open
            .split_once(']')
            .ok_or("잘못된 IPv6 호스트 형식입니다.")?;
        let port = if let Some(p) = tail.strip_prefix(':') {
            p.parse::<u16>().map_err(|_| "잘못된 포트 번호입니다.")?
        } else if tail.is_empty() {
            if https { 443 } else { 80 }
        } else {
            return Err("잘못된 IPv6 포트 구문입니다.".into());
        };
        (ipv6.to_ascii_lowercase(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        let port = p.parse::<u16>().map_err(|_| "잘못된 포트 번호입니다.")?;
        (h.to_ascii_lowercase(), port)
    } else {
        (authority.to_ascii_lowercase(), if https { 443 } else { 80 })
    };
    if host.is_empty() || port == 0 {
        return Err("AI 엔드포인트 호스트 또는 포트가 비어 있습니다.".into());
    }
    let is_loopback = matches!(host.as_str(), "127.0.0.1" | "::1" | "localhost");
    if !allow_remote && !is_loopback {
        return Err(
            "보안상 기본 설정에서는 로컬 루프백(127.0.0.1 / [::1] / localhost)만 허용됩니다."
                .into(),
        );
    }
    Ok(ParsedEndpoint {
        https,
        host,
        port,
        path: path.to_string(),
    })
}

/// Verify SHA-256 hex digest of an optional local sidecar binary or model manifest.
pub fn verify_manifest_sha256(bytes: &[u8], expected_hex: &str) -> Result<(), String> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("잘못된 SHA-256 매니페스트 형식입니다.".into());
    }
    let actual = sha256_hex(bytes);
    if actual != expected {
        return Err("로컬 AI 모듈의 SHA-256 검증에 실패했습니다.".into());
    }
    Ok(())
}

/// Re-sanitize AI-generated Markdown table cells so untrusted model output cannot
/// smuggle spreadsheet formulas, control characters, or unescaped pipes.
pub fn sanitize_ai_table_output(raw: &str) -> String {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() >= 2 {
            let inner = &trimmed[1..trimmed.len() - 1];
            let cells: Vec<String> = inner
                .split('|')
                .map(|cell| {
                    let clean = sanitize_cell_chars(cell);
                    if clean.chars().all(|c| c == '-' || c == ':' || c == ' ') && !clean.is_empty()
                    {
                        return clean;
                    }
                    let dangerous = clean.starts_with(['=', '+', '-', '@'])
                        || clean.strip_prefix('"').is_some_and(|rest| {
                            rest.trim_start().starts_with(['=', '+', '-', '@'])
                        });
                    let safe = if dangerous {
                        format!("'{clean}")
                    } else {
                        clean
                    };
                    safe.replace('\\', "\\\\")
                })
                .collect();
            out.push(format!("| {} |", cells.join(" | ")));
        } else {
            out.push(sanitize_cell_chars(trimmed));
        }
    }
    out.join("\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        image::Area,
        ocr::{Reading, Word},
    };

    struct MockProvider {
        fail: bool,
    }
    impl LocalAiProvider for MockProvider {
        fn probe(&self) -> Option<AiCapabilities> {
            Some(AiCapabilities {
                provider_id: "mock",
                tasks: vec![AiTask::MathToLatex],
                local_only: true,
            })
        }
        fn run(
            &self,
            _task: AiTask,
            _crop: &Image,
            cancel: &AtomicBool,
        ) -> Result<AiResult, String> {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err("cancelled".into());
            }
            if self.fail {
                return Err("provider error".into());
            }
            Ok(AiResult::text("mock", "tiny", "\\frac{a}{b}".into()))
        }
    }

    #[test]
    fn validates_loopback_endpoints_and_rejects_remote_or_userinfo() {
        let ep = validate_ai_endpoint("http://127.0.0.1:5272/v1/chat/completions", false).unwrap();
        assert_eq!(
            (ep.host.as_str(), ep.port, ep.https),
            ("127.0.0.1", 5272, false)
        );
        assert!(validate_ai_endpoint("http://[::1]:8080/v1/chat/completions", false).is_ok());
        assert!(validate_ai_endpoint("http://localhost:11434", false).is_ok());
        assert!(
            validate_ai_endpoint("https://api.example.com/v1/chat/completions", false).is_err()
        );
        assert!(validate_ai_endpoint("https://api.example.com/v1/chat/completions", true).is_ok());
        assert!(validate_ai_endpoint("http://user:pw@127.0.0.1:8080", false).is_err());
        assert!(validate_ai_endpoint("file:///etc/passwd", false).is_err());
    }

    #[test]
    fn ai_result_always_estimated_and_mock_respects_cancel() {
        let p = MockProvider { fail: false };
        let img = Image::new(8, 8, 0).unwrap();
        let res = p
            .run(AiTask::MathToLatex, &img, &AtomicBool::new(false))
            .unwrap();
        assert!(res.estimated);
        assert!(
            p.run(AiTask::MathToLatex, &img, &AtomicBool::new(true))
                .is_err()
        );
        assert!(
            MockProvider { fail: true }
                .run(AiTask::MathToLatex, &img, &AtomicBool::new(false))
                .is_err()
        );
    }

    #[test]
    fn deterministic_code_block_reconstructs_indentation() {
        let reading = Reading {
            text: "fn main() {\nlet x = 1;\n}".into(),
            table: None,
            markdown_table: None,
            words: vec![
                Word {
                    bounds: Area::new(10, 0, 20, 12),
                    text: "fn".into(),
                },
                Word {
                    bounds: Area::new(34, 0, 42, 12),
                    text: "main()".into(),
                },
                Word {
                    bounds: Area::new(80, 0, 8, 12),
                    text: "{".into(),
                },
                Word {
                    bounds: Area::new(34, 18, 22, 12),
                    text: "let".into(),
                },
                Word {
                    bounds: Area::new(60, 18, 10, 12),
                    text: "x".into(),
                },
                Word {
                    bounds: Area::new(74, 18, 8, 12),
                    text: "=".into(),
                },
                Word {
                    bounds: Area::new(86, 18, 12, 12),
                    text: "1;".into(),
                },
                Word {
                    bounds: Area::new(10, 36, 8, 12),
                    text: "}".into(),
                },
            ],
        };
        let code = reading.format_code_block();
        assert!(code.starts_with("```\r\n"));
        assert!(code.contains("fn main() {\r\n  let x = 1;\r\n}"));
        assert!(code.ends_with("\r\n```"));
    }

    #[test]
    fn sanitize_ai_table_output_neutralizes_formulas_and_invisibles() {
        let raw = "| 이름 | 값 |\n| --- | --- |\n| test | \u{200b}=HYPERLINK(\"x\") |\n";
        let clean = sanitize_ai_table_output(raw);
        assert!(clean.contains("'=HYPERLINK(\"x\")"));
        assert!(!clean.contains('\u{200b}'));
    }

    #[test]
    fn verify_manifest_sha256_accepts_match_and_rejects_mismatch() {
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(verify_manifest_sha256(b"abc", expected).is_ok());
        assert!(verify_manifest_sha256(b"abd", expected).is_err());
        assert!(verify_manifest_sha256(b"abc", "not-a-hash").is_err());
    }
}
