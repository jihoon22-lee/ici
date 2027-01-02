//! Pure cross-platform human-sovereign MCP (Model Context Protocol, 2025-11) core.
//! Zero external dependencies, zero `.unwrap()` in non-test code.
//!
//! Security model:
//! - NO silent screen capture or history reading tools exist.
//! - `ici.get_published_context` / `ici://published/latest` reads ONLY the explicit
//!   one-shot slot populated by the user via `Ctrl+Shift+A` preview confirmation
//!   (TTL 120s, immediately cleared after 1 consumption).
//! - `ici.request_point` ALWAYS requires an interactive visible `Page::Select` overlay.
//!   Esc or 60s timeout returns `{ "cancelled": true }` with 0 bytes of image/UIA/OCR metadata.

use crate::context::{JsonWriter, sha256_hex};
use std::{
    io::{Read, Write},
    time::{Duration, Instant},
};

pub const MCP_PROTOCOL_VERSION: &str = "2025-11-25";
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_JSON_DEPTH: u8 = 32;
pub const PUBLISHED_TTL: Duration = Duration::from_secs(120);
pub const REQUEST_POINT_TIMEOUT: Duration = Duration::from_secs(60);

pub const ERR_PARSE: i32 = -32700;
pub const ERR_INVALID_REQUEST: i32 = -32600;
pub const ERR_METHOD_NOT_FOUND: i32 = -32601;
pub const ERR_INVALID_PARAMS: i32 = -32602;
pub const ERR_BUSY: i32 = -32001;
pub const ERR_DISABLED: i32 = -32002;

/// Deterministic Named Pipe path scoped to current user SID hash and session ID.
pub fn pipe_name(user_sid: &str, session_id: u32) -> String {
    let hash = sha256_hex(user_sid.as_bytes());
    format!(r"\\.\pipe\ici-mcp-{}-{session_id}", &hash[..16])
}

/// Write a 4-byte little-endian length-prefixed frame (≤16 MiB).
pub fn write_frame(w: &mut impl Write, payload: &[u8]) -> Result<(), String> {
    if payload.is_empty() || payload.len() > MAX_FRAME_BYTES {
        return Err("MCP 프레임 크기가 허용 범위를 벗어났습니다.".into());
    }
    let len = (payload.len() as u32).to_le_bytes();
    w.write_all(&len).map_err(|e| e.to_string())?;
    w.write_all(payload).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())
}

/// Read a 4-byte little-endian length-prefixed frame (≤16 MiB).
pub fn read_frame(r: &mut impl Read) -> Result<Vec<u8>, String> {
    let mut hdr = [0u8; 4];
    r.read_exact(&mut hdr).map_err(|e| e.to_string())?;
    let len = u32::from_le_bytes(hdr) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err("잘못된 MCP 프레임 길이입니다.".into());
    }
    let mut buf = Vec::new();
    buf.try_reserve_exact(len)
        .map_err(|_| "MCP 프레임 메모리가 부족합니다.")?;
    buf.resize(len, 0);
    r.read_exact(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

/// Minimal strict JSON value AST (depth-capped, zero-dependency).
#[derive(Clone, Debug, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Int(i64),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    pub fn parse(src: &str) -> Result<Self, String> {
        if src.len() > MAX_FRAME_BYTES {
            return Err("JSON 페이로드가 16 MiB 한도를 초과했습니다.".into());
        }
        let mut p = Parser::new(src);
        let val = p.parse_value(0)?;
        p.skip_ws();
        if p.pos != p.bytes.len() {
            return Err("JSON 뒤에 예상치 못한 문자가 있습니다.".into());
        }
        Ok(val)
    }

    pub fn get(&self, key: &str) -> Option<&Self> {
        let Self::Object(entries) = self else {
            return None;
        };
        entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn write_to(&self, out: &mut JsonWriter) {
        match self {
            Self::Null => out.null(),
            Self::Bool(b) => out.bool(*b),
            Self::Int(n) => out.i64(*n),
            Self::Number(f) => out.f64(*f),
            Self::String(s) => out.str(s),
            Self::Array(items) => {
                out.raw("[");
                for (i, v) in items.iter().enumerate() {
                    if i > 0 {
                        out.raw(",");
                    }
                    v.write_to(out);
                }
                out.raw("]");
            }
            Self::Object(entries) => {
                out.raw("{");
                for (i, (k, v)) in entries.iter().enumerate() {
                    if i > 0 {
                        out.raw(",");
                    }
                    out.str(k);
                    out.raw(":");
                    v.write_to(out);
                }
                out.raw("}");
            }
        }
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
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

    fn expect(&mut self, ch: u8) -> Result<(), String> {
        if self.advance() == Some(ch) {
            Ok(())
        } else {
            Err("잘못된 JSON 구문입니다.".into())
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        if self.pos + 4 > self.bytes.len() {
            return Err("잘못된 유니코드 이스케이프입니다.".into());
        }
        let s =
            std::str::from_utf8(&self.bytes[self.pos..self.pos + 4]).map_err(|_| "잘못된 UTF-8")?;
        self.pos += 4;
        u16::from_str_radix(s, 16).map_err(|_| "잘못된 유니코드 이스케이프입니다.".into())
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = self.advance().ok_or("불완전한 이스케이프")?;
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
                            self.expect(b'\\')?;
                            self.expect(b'u')?;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("잘못된 서로게이트 쌍입니다.".into());
                            }
                            let combined = 0x1_0000
                                + (((u32::from(code - 0xD800)) << 10) | u32::from(low - 0xDC00));
                            out.push(char::from_u32(combined).ok_or("잘못된 유니코드")?);
                        } else {
                            out.push(char::from_u32(u32::from(code)).ok_or("잘못된 유니코드")?);
                        }
                    }
                    _ => return Err("지원하지 않는 이스케이프 문자입니다.".into()),
                }
            } else if b < 0x20 {
                return Err("JSON 문자열에 제어문자가 포함될 수 없습니다.".into());
            } else {
                let rest =
                    std::str::from_utf8(&self.bytes[self.pos..]).map_err(|_| "잘못된 UTF-8")?;
                let ch = rest.chars().next().ok_or("잘못된 UTF-8")?;
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        Err("닫히지 않은 JSON 문자열입니다.".into())
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let mut is_float = false;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let slice = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "잘못된 숫자 형식입니다.")?;
        if is_float {
            let v = slice
                .parse::<f64>()
                .map_err(|_| "잘못된 숫자 형식입니다.")?;
            Ok(JsonValue::Number(v))
        } else if let Ok(i) = slice.parse::<i64>() {
            Ok(JsonValue::Int(i))
        } else {
            let v = slice
                .parse::<f64>()
                .map_err(|_| "잘못된 숫자 형식입니다.")?;
            Ok(JsonValue::Number(v))
        }
    }

    fn parse_value(&mut self, depth: u8) -> Result<JsonValue, String> {
        if depth > MAX_JSON_DEPTH {
            return Err("JSON 중첩 깊이가 한도(32)를 초과했습니다.".into());
        }
        self.skip_ws();
        match self.peek().ok_or("빈 JSON 입력입니다.")? {
            b'"' => Ok(JsonValue::String(self.parse_string()?)),
            b'{' => {
                self.advance();
                let mut entries = Vec::new();
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.advance();
                    return Ok(JsonValue::Object(entries));
                }
                loop {
                    self.skip_ws();
                    let k = self.parse_string()?;
                    self.skip_ws();
                    self.expect(b':')?;
                    let v = self.parse_value(depth + 1)?;
                    entries.push((k, v));
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => {
                            self.advance();
                        }
                        Some(b'}') => {
                            self.advance();
                            return Ok(JsonValue::Object(entries));
                        }
                        _ => return Err("잘못된 JSON 객체 구문입니다.".into()),
                    }
                }
            }
            b'[' => {
                self.advance();
                let mut items = Vec::new();
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.advance();
                    return Ok(JsonValue::Array(items));
                }
                loop {
                    items.push(self.parse_value(depth + 1)?);
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => {
                            self.advance();
                        }
                        Some(b']') => {
                            self.advance();
                            return Ok(JsonValue::Array(items));
                        }
                        _ => return Err("잘못된 JSON 배열 구문입니다.".into()),
                    }
                }
            }
            b't' => {
                if self.bytes[self.pos..].starts_with(b"true") {
                    self.pos += 4;
                    Ok(JsonValue::Bool(true))
                } else {
                    Err("잘못된 JSON 리터럴입니다.".into())
                }
            }
            b'f' => {
                if self.bytes[self.pos..].starts_with(b"false") {
                    self.pos += 5;
                    Ok(JsonValue::Bool(false))
                } else {
                    Err("잘못된 JSON 리터럴입니다.".into())
                }
            }
            b'n' => {
                if self.bytes[self.pos..].starts_with(b"null") {
                    self.pos += 4;
                    Ok(JsonValue::Null)
                } else {
                    Err("잘못된 JSON 리터럴입니다.".into())
                }
            }
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err("알 수 없는 JSON 토큰입니다.".into()),
        }
    }
}

/// One-shot ephemeral slot for user-published `ici.context.v1` packets.
/// Consumed and immediately cleared after a single read or TTL expiration.
#[derive(Default)]
pub struct PublishedSlot {
    entry: Option<(String, Instant, Duration)>,
}

impl PublishedSlot {
    pub fn publish(&mut self, json: String, now: Instant) {
        self.entry = Some((json, now, PUBLISHED_TTL));
    }

    pub fn is_available(&mut self, now: Instant) -> bool {
        if let Some((_, at, ttl)) = &self.entry
            && now.duration_since(*at) >= *ttl
        {
            self.entry = None;
        }
        self.entry.is_some()
    }

    pub fn consume(&mut self, now: Instant) -> Option<String> {
        if !self.is_available(now) {
            return None;
        }
        self.entry.take().map(|(json, _, _)| json)
    }

    pub fn clear(&mut self) {
        self.entry = None;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointExpect {
    #[default]
    Region,
    Point,
    Pair,
    Ocr,
}

impl PointExpect {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "point" => Self::Point,
            "pair" => Self::Pair,
            "ocr" => Self::Ocr,
            _ => Self::Region,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PointRequest {
    pub id: JsonValue,
    pub reason: String,
    pub expect: PointExpect,
    pub client_name: String,
    pub client_pid: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RouteOutcome {
    /// Immediate JSON-RPC response string to send back.
    Response(String),
    /// Notification — send no response.
    NoResponse,
    /// Interactive pointing request requiring visible `Page::Select` overlay.
    RequestPoint(PointRequest),
}

pub fn jsonrpc_error(id: &JsonValue, code: i32, message: &str) -> String {
    let mut w = JsonWriter::with_capacity(128);
    w.raw("{\"jsonrpc\":\"2.0\",\"id\":");
    id.write_to(&mut w);
    w.raw(",\"error\":{\"code\":");
    w.i64(i64::from(code));
    w.raw(",\"message\":");
    w.str(message);
    w.raw("}}");
    w.finish()
}

pub fn jsonrpc_result_raw(id: &JsonValue, result_json: &str) -> String {
    let mut w = JsonWriter::with_capacity(result_json.len() + 48);
    w.raw("{\"jsonrpc\":\"2.0\",\"id\":");
    id.write_to(&mut w);
    w.raw(",\"result\":");
    w.raw(result_json);
    w.raw("}");
    w.finish()
}

pub fn cancelled_response(id: &JsonValue) -> String {
    let text = "{\"cancelled\":true}";
    let mut w = JsonWriter::with_capacity(128);
    w.raw("{\"content\":[{\"type\":\"text\",\"text\":");
    w.str(text);
    w.raw("}],\"isError\":false}");
    jsonrpc_result_raw(id, &w.finish())
}

pub fn context_tool_response(id: &JsonValue, context_json: &str) -> String {
    let mut w = JsonWriter::with_capacity(context_json.len() + 96);
    w.raw("{\"content\":[{\"type\":\"text\",\"text\":");
    w.str(context_json);
    w.raw("}],\"isError\":false}");
    jsonrpc_result_raw(id, &w.finish())
}

/// Route an incoming MCP JSON-RPC 2.0 message.
pub fn route_request(
    raw_json: &str,
    slot: &mut PublishedSlot,
    point_busy: bool,
    client_name: &str,
    client_pid: u32,
    now: Instant,
) -> RouteOutcome {
    let msg = match JsonValue::parse(raw_json) {
        Ok(v) => v,
        Err(e) => return RouteOutcome::Response(jsonrpc_error(&JsonValue::Null, ERR_PARSE, &e)),
    };
    let Some(method) = msg.get("method").and_then(JsonValue::as_str) else {
        let id = msg.get("id").cloned().unwrap_or(JsonValue::Null);
        return RouteOutcome::Response(jsonrpc_error(
            &id,
            ERR_INVALID_REQUEST,
            "method 필드가 없습니다.",
        ));
    };
    let Some(id) = msg.get("id").cloned() else {
        // Notification (no `id`): never reply.
        return RouteOutcome::NoResponse;
    };

    match method {
        "initialize" => {
            let mut w = JsonWriter::with_capacity(256);
            w.raw("{\"protocolVersion\":");
            w.str(MCP_PROTOCOL_VERSION);
            w.raw(",\"capabilities\":{\"tools\":{\"listChanged\":false},\"resources\":{\"listChanged\":false}},\"serverInfo\":{\"name\":\"ici-mcp\",\"version\":");
            w.str(env!("CARGO_PKG_VERSION"));
            w.raw("}}");
            RouteOutcome::Response(jsonrpc_result_raw(&id, &w.finish()))
        }
        "ping" => RouteOutcome::Response(jsonrpc_result_raw(&id, "{}")),
        "tools/list" => RouteOutcome::Response(jsonrpc_result_raw(&id, TOOLS_LIST_JSON)),
        "resources/list" => {
            let avail = slot.is_available(now);
            let body = if avail {
                "{\"resources\":[{\"uri\":\"ici://published/latest\",\"name\":\"Published ici context\",\"mimeType\":\"application/json\"}]}"
            } else {
                "{\"resources\":[]}"
            };
            RouteOutcome::Response(jsonrpc_result_raw(&id, body))
        }
        "resources/read" => {
            let uri = msg
                .get("params")
                .and_then(|p| p.get("uri"))
                .and_then(JsonValue::as_str)
                .unwrap_or("");
            if uri != "ici://published/latest" {
                return RouteOutcome::Response(jsonrpc_error(
                    &id,
                    ERR_INVALID_PARAMS,
                    "지원하지 않는 리소스 URI입니다.",
                ));
            }
            let text = slot
                .consume(now)
                .unwrap_or_else(|| "{\"available\":false}".to_string());
            let mut w = JsonWriter::with_capacity(text.len() + 128);
            w.raw("{\"contents\":[{\"uri\":\"ici://published/latest\",\"mimeType\":\"application/json\",\"text\":");
            w.str(&text);
            w.raw("}]}");
            RouteOutcome::Response(jsonrpc_result_raw(&id, &w.finish()))
        }
        "tools/call" => {
            let params = msg.get("params");
            let tool = params
                .and_then(|p| p.get("name"))
                .and_then(JsonValue::as_str)
                .unwrap_or("");
            match tool {
                "ici.get_published_context" => {
                    let payload = slot
                        .consume(now)
                        .unwrap_or_else(|| "{\"available\":false}".to_string());
                    RouteOutcome::Response(context_tool_response(&id, &payload))
                }
                "ici.request_point" => {
                    if point_busy {
                        return RouteOutcome::Response(jsonrpc_error(
                            &id,
                            ERR_BUSY,
                            "다른 화면 지정 요청을 처리 중입니다.",
                        ));
                    }
                    let args = params.and_then(|p| p.get("arguments"));
                    let reason: String = args
                        .and_then(|a| a.get("reason"))
                        .and_then(JsonValue::as_str)
                        .unwrap_or("화면 영역 지정 요청")
                        .trim()
                        .chars()
                        .take(120)
                        .collect();
                    let expect = args
                        .and_then(|a| a.get("expect"))
                        .and_then(JsonValue::as_str)
                        .map(PointExpect::parse)
                        .unwrap_or_default();
                    RouteOutcome::RequestPoint(PointRequest {
                        id,
                        reason,
                        expect,
                        client_name: client_name.chars().take(64).collect(),
                        client_pid,
                    })
                }
                _ => RouteOutcome::Response(jsonrpc_error(
                    &id,
                    ERR_METHOD_NOT_FOUND,
                    "알 수 없는 도구입니다.",
                )),
            }
        }
        _ => RouteOutcome::Response(jsonrpc_error(
            &id,
            ERR_METHOD_NOT_FOUND,
            "지원하지 않는 MCP 메서드입니다.",
        )),
    }
}

const TOOLS_LIST_JSON: &str = concat!(
    "{\"tools\":[",
    "{\"name\":\"ici.get_published_context\",",
    "\"description\":\"Read the one-shot ici.context.v1 packet explicitly published by the user (Ctrl+Shift+A). Never captures silently.\",",
    "\"inputSchema\":{\"type\":\"object\",\"properties\":{},\"additionalProperties\":false}},",
    "{\"name\":\"ici.request_point\",",
    "\"description\":\"Ask the user via a visible interactive overlay to point at a screen region. Esc cancels and returns zero screen data.\",",
    "\"inputSchema\":{\"type\":\"object\",\"properties\":{",
    "\"reason\":{\"type\":\"string\",\"maxLength\":120},",
    "\"expect\":{\"type\":\"string\",\"enum\":[\"point\",\"region\",\"pair\",\"ocr\"]}},",
    "\"required\":[\"reason\"],\"additionalProperties\":false}}",
    "]}"
);

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn json_parser_enforces_depth_and_handles_surrogates() {
        let parsed =
            JsonValue::parse(r#"{"msg":"한글 \uD83D\uDE00 \"ok\"","n":42,"b":true}"#).unwrap();
        assert_eq!(
            parsed.get("msg").and_then(JsonValue::as_str),
            Some("한글 😀 \"ok\"")
        );
        assert_eq!(parsed.get("n").and_then(JsonValue::as_i64), Some(42));

        let deep = "[".repeat(40) + &"]".repeat(40);
        assert!(JsonValue::parse(&deep).is_err());
        assert!(JsonValue::parse("{\"a\":1} extra").is_err());
    }

    #[test]
    fn frame_roundtrip_and_size_rejection() {
        let mut wire = Vec::new();
        write_frame(&mut wire, b"{\"ping\":1}").unwrap();
        let got = read_frame(&mut Cursor::new(&wire)).unwrap();
        assert_eq!(got, b"{\"ping\":1}");

        let zero = 0u32.to_le_bytes();
        assert!(read_frame(&mut Cursor::new(&zero)).is_err());
        let huge = ((MAX_FRAME_BYTES as u32) + 1).to_le_bytes();
        assert!(read_frame(&mut Cursor::new(&huge)).is_err());
    }

    #[test]
    fn one_shot_slot_consumes_once_and_expires() {
        let t0 = Instant::now();
        let mut slot = PublishedSlot::default();
        assert!(!slot.is_available(t0));
        slot.publish("{\"schema\":\"ici.context.v1\"}".into(), t0);
        assert!(slot.is_available(t0 + Duration::from_secs(10)));
        assert_eq!(
            slot.consume(t0 + Duration::from_secs(10)).as_deref(),
            Some("{\"schema\":\"ici.context.v1\"}")
        );
        // Consumed once -> must be empty immediately.
        assert_eq!(slot.consume(t0 + Duration::from_secs(11)), None);

        // Expired after 120s TTL.
        slot.publish("{\"expired\":true}".into(), t0);
        assert_eq!(slot.consume(t0 + Duration::from_secs(121)), None);
    }

    #[test]
    fn mcp_router_enforces_human_sovereign_surface_and_cancel_zero_bytes() {
        let now = Instant::now();
        let mut slot = PublishedSlot::default();

        // Notification produces no response.
        assert_eq!(
            route_request(
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                &mut slot,
                false,
                "test.exe",
                1234,
                now
            ),
            RouteOutcome::NoResponse
        );

        // Initialize + tools/list contain ONLY the 2 human-sovereign tools.
        let RouteOutcome::Response(init) = route_request(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
            &mut slot,
            false,
            "test.exe",
            1234,
            now,
        ) else {
            panic!("expected response");
        };
        assert!(init.contains(MCP_PROTOCOL_VERSION));

        let RouteOutcome::Response(tools) = route_request(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            &mut slot,
            false,
            "test.exe",
            1234,
            now,
        ) else {
            panic!("expected response");
        };
        assert!(tools.contains("ici.get_published_context"));
        assert!(tools.contains("ici.request_point"));
        assert!(!tools.contains("capture_screen"));

        // Empty slot returns available:false.
        let RouteOutcome::Response(empty) = route_request(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ici.get_published_context"}}"#,
            &mut slot,
            false,
            "test.exe",
            1234,
            now,
        ) else {
            panic!("expected response");
        };
        assert!(empty.contains("available"));
        assert!(empty.contains("false"));

        // Single-flight busy rejection on ici.request_point.
        let RouteOutcome::Response(busy) = route_request(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"ici.request_point","arguments":{"reason":"오류 문구"}}}"#,
            &mut slot,
            true,
            "claude.exe",
            999,
            now,
        ) else {
            panic!("expected busy");
        };
        assert!(busy.contains("-32001"));

        // When not busy, emits interactive RequestPoint.
        let RouteOutcome::RequestPoint(req) = route_request(
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"ici.request_point","arguments":{"reason":"버튼 확인","expect":"region"}}}"#,
            &mut slot,
            false,
            "claude.exe",
            999,
            now,
        ) else {
            panic!("expected RequestPoint");
        };
        assert_eq!(req.reason, "버튼 확인");
        assert_eq!(req.expect, PointExpect::Region);
        let cancel = cancelled_response(&req.id);
        assert!(cancel.contains("cancelled"));
        assert!(!cancel.contains("image"));
        assert!(!cancel.contains("uia"));
    }

    #[test]
    fn pipe_name_hashes_sid_and_scopes_session() {
        let p = pipe_name("S-1-5-21-123456-789", 1);
        assert!(p.starts_with(r"\\.\pipe\ici-mcp-"));
        assert!(p.ends_with("-1"));
        assert!(!p.contains("S-1-5-21"));
    }
}
