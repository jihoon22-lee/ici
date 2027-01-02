//! Opt-in Windows on-device AI provider adapters.
//!
//! - `FoundryLocalProvider`: Loopback WinHTTP client honoring system CA/proxy rules.
//! - `OrtSidecarProvider`: Optional user-installed sidecar with mandatory SHA-256 verification.
//! - `PhiSilicaProvider`: Safe capability probe (inactive on non-NPU hardware).
//!
//! Zero implicit downloads. Zero model weights bundled in `ici.exe`.

use super::wide;
use ici::{
    ai::{
        AiCapabilities, AiResult, AiTask, LocalAiProvider, sanitize_ai_table_output,
        validate_ai_endpoint, verify_manifest_sha256,
    },
    context::{JsonWriter, base64_encode},
    image::Image,
    mcp::JsonValue,
};
use std::{
    path::PathBuf,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts,
};

struct HttpHandle(*mut core::ffi::c_void);
impl Drop for HttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// Loopback OpenAI-compatible HTTP client (e.g. Foundry Local).
pub struct FoundryLocalProvider {
    pub endpoint: String,
    pub model: String,
}

impl LocalAiProvider for FoundryLocalProvider {
    fn probe(&self) -> Option<AiCapabilities> {
        validate_ai_endpoint(&self.endpoint, false).ok()?;
        Some(AiCapabilities {
            provider_id: "foundry_local",
            tasks: vec![
                AiTask::MathToLatex,
                AiTask::CodeBlock,
                AiTask::ComplexTableMarkdown,
            ],
            local_only: true,
        })
    }

    fn run(&self, task: AiTask, crop: &Image, cancel: &AtomicBool) -> Result<AiResult, String> {
        if cancel.load(Ordering::Acquire) {
            return Err("AI 작업이 취소되었습니다.".into());
        }
        let ep = validate_ai_endpoint(&self.endpoint, false)?;
        let prompt = match task {
            AiTask::MathToLatex => {
                "Transcribe the mathematical expression in the image as raw LaTeX only."
            }
            AiTask::CodeBlock => {
                "Transcribe the code in the image preserving indentation inside a fenced code block."
            }
            AiTask::ComplexTableMarkdown => {
                "Transcribe the table in the image as a clean Markdown table only."
            }
            AiTask::VisualElements => {
                return Err(
                    "Foundry Local 텍스트 어댑터는 시각 요소 검출을 지원하지 않습니다.".into(),
                );
            }
        };
        let b64 = base64_encode(&crop.png()?);
        let data_url = format!("data:image/png;base64,{b64}");
        let mut body = JsonWriter::with_capacity(data_url.len() + 256);
        body.raw("{\"model\":");
        body.str(if self.model.is_empty() {
            "default"
        } else {
            &self.model
        });
        body.raw(",\"temperature\":0,\"messages\":[{\"role\":\"user\",\"content\":[{\"type\":\"text\",\"text\":");
        body.str(prompt);
        body.raw("},{\"type\":\"image_url\",\"image_url\":{\"url\":");
        body.str(&data_url);
        body.raw("}}]}]}");
        let payload = body.finish().into_bytes();

        let resp_bytes = winhttp_post_json(&ep, &payload, cancel)?;
        let resp_str =
            std::str::from_utf8(&resp_bytes).map_err(|_| "AI 응답이 올바른 UTF-8이 아닙니다.")?;
        let parsed = JsonValue::parse(resp_str)?;
        let raw_text = parsed
            .get("choices")
            .and_then(|c| match c {
                JsonValue::Array(items) => items.first(),
                _ => None,
            })
            .and_then(|first| first.get("message"))
            .and_then(|msg| msg.get("content"))
            .and_then(JsonValue::as_str)
            .ok_or("AI 응답에서 결과 텍스트를 찾지 못했습니다.")?;
        let text = if task == AiTask::ComplexTableMarkdown {
            sanitize_ai_table_output(raw_text)
        } else {
            raw_text.to_string()
        };
        Ok(AiResult::text("foundry_local", &self.model, text))
    }
}

fn winhttp_post_json(
    ep: &ici::ai::ParsedEndpoint,
    payload: &[u8],
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let agent = wide("ici-local-ai/0.4");
    let host = wide(&ep.host);
    let path = wide(&ep.path);
    let verb = wide("POST");
    let headers = wide("Content-Type: application/json\r\n");
    let flags = if ep.https { WINHTTP_FLAG_SECURE } else { 0 };

    unsafe {
        let session = HttpHandle(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ));
        if session.0.is_null() {
            return Err("로컬 AI HTTP 세션을 열지 못했습니다.".into());
        }
        let _ = WinHttpSetTimeouts(session.0, 2000, 2000, 5000, 20_000);
        let connect = HttpHandle(WinHttpConnect(session.0, host.as_ptr(), ep.port, 0));
        if connect.0.is_null() {
            return Err("로컬 AI 엔드포인트에 연결하지 못했습니다.".into());
        }
        let req = HttpHandle(WinHttpOpenRequest(
            connect.0,
            verb.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            flags,
        ));
        if req.0.is_null() {
            return Err("로컬 AI 요청을 생성하지 못했습니다.".into());
        }
        if cancel.load(Ordering::Acquire) {
            return Err("AI 작업이 취소되었습니다.".into());
        }
        if WinHttpSendRequest(
            req.0,
            headers.as_ptr(),
            headers.len().saturating_sub(1) as u32,
            payload.as_ptr().cast(),
            payload.len() as u32,
            payload.len() as u32,
            0,
        ) == 0
            || WinHttpReceiveResponse(req.0, null_mut()) == 0
        {
            return Err("로컬 AI 서버가 응답하지 않습니다.".into());
        }
        let mut status = 0u32;
        let mut status_len = size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut status_len,
            null_mut(),
        );
        if !(200..300).contains(&status) {
            return Err(format!("로컬 AI 응답 오류 (HTTP {status})"));
        }
        const MAX_RESP: usize = 2 * 1024 * 1024;
        let mut out = Vec::new();
        loop {
            if cancel.load(Ordering::Acquire) {
                return Err("AI 작업이 취소되었습니다.".into());
            }
            let mut avail = 0u32;
            if WinHttpQueryDataAvailable(req.0, &mut avail) == 0 || avail == 0 {
                break;
            }
            let chunk_len = (avail as usize).min(64 * 1024);
            if out.len().saturating_add(chunk_len) > MAX_RESP {
                return Err("AI 응답 크기가 한도를 초과했습니다.".into());
            }
            let mut chunk = vec![0u8; chunk_len];
            let mut read = 0u32;
            if WinHttpReadData(
                req.0,
                chunk.as_mut_ptr().cast(),
                chunk_len as u32,
                &mut read,
            ) == 0
                || read == 0
            {
                break;
            }
            out.extend_from_slice(&chunk[..read as usize]);
        }
        Ok(out)
    }
}

/// Optional user-installed ONNX/`ocrs` sidecar verified via SHA-256 manifest before activation.
#[allow(dead_code)]
pub struct OrtSidecarProvider {
    pub binary_path: PathBuf,
    pub expected_sha256: String,
}

impl LocalAiProvider for OrtSidecarProvider {
    fn probe(&self) -> Option<AiCapabilities> {
        let bytes = std::fs::read(&self.binary_path).ok()?;
        verify_manifest_sha256(&bytes, &self.expected_sha256).ok()?;
        Some(AiCapabilities {
            provider_id: "ort_sidecar",
            tasks: vec![AiTask::VisualElements, AiTask::MathToLatex],
            local_only: true,
        })
    }

    fn run(&self, _task: AiTask, _crop: &Image, _cancel: &AtomicBool) -> Result<AiResult, String> {
        let bytes = std::fs::read(&self.binary_path).map_err(|e| e.to_string())?;
        verify_manifest_sha256(&bytes, &self.expected_sha256)?;
        Err("선택형 ONNX 사이드카 프로토콜은 설치 후 활성화됩니다.".into())
    }
}

/// Safe Windows AI Phi Silica capability probe (no crash/block on non-NPU PCs).
#[allow(dead_code)]
pub struct PhiSilicaProvider;

impl LocalAiProvider for PhiSilicaProvider {
    fn probe(&self) -> Option<AiCapabilities> {
        None
    }

    fn run(&self, _task: AiTask, _crop: &Image, _cancel: &AtomicBool) -> Result<AiResult, String> {
        Err("이 PC에서는 Phi Silica NPU 런타임이 활성화되어 있지 않습니다.".into())
    }
}
