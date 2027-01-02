//! Pure cross-platform serialization contracts for `ici.context.v1`,
//! `ici.diff_spec.v1`, and canonical `idk.clip` v1 (`.idk.clip.json`).
//! Zero external dependencies (no `serde`), zero `.unwrap()` in non-test code.

use crate::{
    compare::Difference,
    edit::{Intent, Mark, Shot, Tool},
    image::{Area, Image, Point},
    inspect::Inspect,
    ocr::{Reading, Word},
    save,
};
use std::{io::Write, path::Path};

pub const CONTEXT_SCHEMA: &str = "ici.context.v1";
pub const DIFF_SPEC_SCHEMA: &str = "ici.diff_spec.v1";
pub const IDK_CLIP_KIND: &str = "idk.clip";
pub const IDK_CLIP_VERSION: u32 = 1;
pub const MAX_EXPORT_MARKS: usize = 300;
pub const MAX_DIFF_CLUSTERS: usize = 32;

/// Canonical lowercase intent identifier shared across `ici`, `lens`, and `idk`.
pub fn intent_key(intent: Intent) -> &'static str {
    match intent {
        Intent::Layout => "layout",
        Intent::Color => "color",
        Intent::Spacing => "spacing",
        Intent::Compare => "compare",
        Intent::Custom => "custom",
    }
}

/// Parse canonical intent string (case-insensitive).
pub fn parse_intent_key(raw: &str) -> Option<Intent> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "layout" => Some(Intent::Layout),
        "color" => Some(Intent::Color),
        "spacing" => Some(Intent::Spacing),
        "compare" => Some(Intent::Compare),
        "custom" => Some(Intent::Custom),
        _ => None,
    }
}

/// Format UTC timestamp in RFC 3339 format (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn format_utc_rfc3339(
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
) -> String {
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Format timestamped default filename for `.idk.clip.json` export.
pub fn format_clip_filename(
    prefix: &str,
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
) -> String {
    let clean: String = prefix
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(24)
        .collect();
    let stem = if clean.is_empty() { "ici" } else { &clean };
    format!("{stem}-{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}.idk.clip.json")
}

/// Save a serialized `.idk.clip.json` payload atomically.
pub fn save_idk_clip(path: &Path, json: &str) -> Result<(), String> {
    let is_json = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
    if !is_json {
        return Err("이름이 .idk.clip.json 또는 .json으로 끝나는 파일을 선택하세요.".into());
    }
    save::write_atomic(path, |out| {
        out.write_all(json.as_bytes()).map_err(|e| e.to_string())
    })
}

/// Minimal strict JSON writer for zero-dependency serialization.
#[derive(Default)]
pub struct JsonWriter {
    buf: String,
}

impl JsonWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(cap: usize) -> Self {
        Self {
            buf: String::with_capacity(cap),
        }
    }

    pub fn finish(self) -> String {
        self.buf
    }

    pub fn raw(&mut self, s: &str) {
        self.buf.push_str(s);
    }

    pub fn comma(&mut self, need: &mut bool) {
        if *need {
            self.buf.push(',');
        } else {
            *need = true;
        }
    }

    pub fn key(&mut self, k: &str, need: &mut bool) {
        self.comma(need);
        self.str(k);
        self.buf.push(':');
    }

    pub fn str(&mut self, s: &str) {
        self.buf.push('"');
        for ch in s.chars() {
            match ch {
                '"' => self.buf.push_str("\\\""),
                '\\' => self.buf.push_str("\\\\"),
                '\u{08}' => self.buf.push_str("\\b"),
                '\u{0c}' => self.buf.push_str("\\f"),
                '\n' => self.buf.push_str("\\n"),
                '\r' => self.buf.push_str("\\r"),
                '\t' => self.buf.push_str("\\t"),
                c if (c as u32) < 0x20 => {
                    self.buf.push_str(&format!("\\u{:04x}", c as u32));
                }
                c => self.buf.push(c),
            }
        }
        self.buf.push('"');
    }

    pub fn opt_str(&mut self, s: Option<&str>) {
        match s {
            Some(v) => self.str(v),
            None => self.buf.push_str("null"),
        }
    }

    pub fn bool(&mut self, v: bool) {
        self.buf.push_str(if v { "true" } else { "false" });
    }

    pub fn i64(&mut self, v: i64) {
        self.buf.push_str(&v.to_string());
    }

    pub fn u64(&mut self, v: u64) {
        self.buf.push_str(&v.to_string());
    }

    pub fn opt_u64(&mut self, v: Option<u64>) {
        match v {
            Some(n) => self.u64(n),
            None => self.buf.push_str("null"),
        }
    }

    pub fn f64(&mut self, v: f64) {
        let clean = if v.is_finite() { v } else { 0.0 };
        let formatted = format!("{clean:.6}");
        let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
        if trimmed.is_empty() || trimmed == "-0" {
            self.buf.push('0');
        } else {
            self.buf.push_str(trimmed);
        }
    }

    pub fn opt_f64(&mut self, v: Option<f64>) {
        match v {
            Some(n) => self.f64(n),
            None => self.buf.push_str("null"),
        }
    }

    pub fn null(&mut self) {
        self.buf.push_str("null");
    }

    pub fn box_px(&mut self, area: Area) {
        self.raw("{\"x\":");
        self.i64(i64::from(area.x));
        self.raw(",\"y\":");
        self.i64(i64::from(area.y));
        self.raw(",\"w\":");
        self.i64(i64::from(area.w.max(1)));
        self.raw(",\"h\":");
        self.i64(i64::from(area.h.max(1)));
        self.raw("}");
    }

    pub fn box_norm(&mut self, area: Area, img_w: i32, img_h: i32) {
        let iw = f64::from(img_w.max(1));
        let ih = f64::from(img_h.max(1));
        let nx = (f64::from(area.x) / iw).clamp(0.0, 1.0);
        let ny = (f64::from(area.y) / ih).clamp(0.0, 1.0);
        let nw = (f64::from(area.w.max(1)) / iw).clamp(0.0, (1.0 - nx).max(0.0));
        let nh = (f64::from(area.h.max(1)) / ih).clamp(0.0, (1.0 - ny).max(0.0));
        self.raw("{\"x\":");
        self.f64(nx);
        self.raw(",\"y\":");
        self.f64(ny);
        self.raw(",\"w\":");
        self.f64(nw);
        self.raw(",\"h\":");
        self.f64(nh);
        self.raw("}");
    }

    pub fn point_pair(&mut self, p: Point, img_w: i32, img_h: i32) {
        let iw = f64::from(img_w.max(1));
        let ih = f64::from(img_h.max(1));
        let nx = (f64::from(p.x) / iw).clamp(0.0, 1.0);
        let ny = (f64::from(p.y) / ih).clamp(0.0, 1.0);
        self.raw("{\"px\":{\"x\":");
        self.i64(i64::from(p.x));
        self.raw(",\"y\":");
        self.i64(i64::from(p.y));
        self.raw("},\"norm\":{\"x\":");
        self.f64(nx);
        self.raw(",\"y\":");
        self.f64(ny);
        self.raw("}}");
    }
}

/// Remove any OCR word whose bounding box overlaps any opaque `Tool::Mask` area.
pub fn redact_inside_masks(words: &[Word], masks: &[Area]) -> Vec<Word> {
    if masks.is_empty() {
        return words.to_vec();
    }
    words
        .iter()
        .filter(|w| masks.iter().all(|m| m.clip(w.bounds).is_none()))
        .cloned()
        .collect()
}

/// UIA element export DTO (hook prepared for Wave 2 `src/uia.rs` integration).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiaElementExport {
    pub som_id: String,
    pub control_type: String,
    pub name: Option<String>,
    pub is_table: bool,
    pub grid_pos: Option<[u32; 4]>,
    pub bounds: Area,
}

/// Remove any UIA element whose bounding box overlaps any opaque `Tool::Mask` area.
pub fn redact_uia_inside_masks(
    elements: &[UiaElementExport],
    masks: &[Area],
) -> Vec<UiaElementExport> {
    if masks.is_empty() {
        return elements.to_vec();
    }
    elements
        .iter()
        .filter(|e| masks.iter().all(|m| m.clip(e.bounds).is_none()))
        .cloned()
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiaExport {
    pub truncated: bool,
    pub elements: Vec<UiaElementExport>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OcrSource {
    Uia,
    WinrtOcr,
    LocalAi,
}

impl OcrSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Uia => "uia",
            Self::WinrtOcr => "winrt_ocr",
            Self::LocalAi => "local_ai",
        }
    }

    pub fn is_ai_estimated(self) -> bool {
        matches!(self, Self::LocalAi)
    }
}

#[derive(Clone, Debug)]
pub struct OcrExport<'a> {
    pub source: OcrSource,
    pub language: &'a str,
    pub reading: &'a Reading,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageDelivery<'a> {
    InlineBase64(&'a str),
    ResourceRef(&'a str),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrivacyHintsSummary {
    pub unapplied_redact_hints: usize,
    pub password_fields_excluded: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffScope {
    Exact,
    CommonCrop,
    PreviewOnly,
}

impl DiffScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::CommonCrop => "common_crop",
            Self::PreviewOnly => "preview_only",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiffSpec {
    pub intent: Intent,
    pub intent_prompt: String,
    pub scope: DiffScope,
    pub a_size: (i32, i32),
    pub b_size: (i32, i32),
    pub common_area: Option<Area>,
    pub offset: (i32, i32),
    pub tolerance_rgb: u8,
    /// Strictly `None` when `scope == DiffScope::PreviewOnly`.
    pub changed_px: Option<u64>,
    /// Strictly `None` when `scope == DiffScope::PreviewOnly`.
    pub total_px: Option<u64>,
    /// Strictly `None` when `scope == DiffScope::PreviewOnly`.
    pub percent: Option<f64>,
    pub clusters: Vec<Area>,
}

impl DiffSpec {
    /// Build a truthful `ici.diff_spec.v1` from an `Inspect` session.
    /// Enforces `changed_px = total_px = percent = None` when `!inspect.can_measure()`.
    pub fn from_inspect(inspect: &Inspect, intent: Intent, intent_prompt: &str) -> Self {
        let (a_size, b_size) = inspect.orig_sizes();
        let scope = if inspect.exact {
            DiffScope::Exact
        } else if inspect.common_crop {
            DiffScope::CommonCrop
        } else {
            DiffScope::PreviewOnly
        };
        let common_area = (scope == DiffScope::CommonCrop).then(|| {
            let (cw, ch) = inspect.common_dims();
            Area::new(0, 0, cw.max(1), ch.max(1))
        });
        let delta: Option<Difference> = if scope == DiffScope::PreviewOnly {
            None
        } else {
            inspect.compute_diff_snapshot()
        };
        let (changed_px, total_px, percent, mut clusters) = match delta {
            Some(d) if scope != DiffScope::PreviewOnly => (
                Some(d.changed as u64),
                Some(d.total as u64),
                Some(d.percent()),
                d.regions,
            ),
            _ => (None, None, None, Vec::new()),
        };
        clusters.truncate(MAX_DIFF_CLUSTERS);
        Self {
            intent,
            intent_prompt: intent_prompt.trim().to_string(),
            scope,
            a_size,
            b_size,
            common_area,
            offset: (
                inspect.offset.0.clamp(-64, 64),
                inspect.offset.1.clamp(-64, 64),
            ),
            tolerance_rgb: inspect.tolerance,
            changed_px,
            total_px,
            percent,
            clusters,
        }
    }

    pub fn write_json(&self, out: &mut JsonWriter) {
        let ref_w = self.common_area.map_or(self.a_size.0, |c| c.w).max(1);
        let ref_h = self.common_area.map_or(self.a_size.1, |c| c.h).max(1);
        let (changed_px, total_px, percent) = if self.scope == DiffScope::PreviewOnly {
            (None, None, None)
        } else {
            (self.changed_px, self.total_px, self.percent)
        };
        out.raw("{");
        let mut need = false;
        out.key("schema", &mut need);
        out.str(DIFF_SPEC_SCHEMA);
        out.key("intent", &mut need);
        out.str(intent_key(self.intent));
        if !self.intent_prompt.is_empty() {
            out.key("intent_prompt", &mut need);
            out.str(&self.intent_prompt);
        }
        out.key("scope", &mut need);
        out.str(self.scope.as_str());
        out.key("a_size", &mut need);
        out.raw("{\"w\":");
        out.i64(i64::from(self.a_size.0.max(1)));
        out.raw(",\"h\":");
        out.i64(i64::from(self.a_size.1.max(1)));
        out.raw("}");
        out.key("b_size", &mut need);
        out.raw("{\"w\":");
        out.i64(i64::from(self.b_size.0.max(1)));
        out.raw(",\"h\":");
        out.i64(i64::from(self.b_size.1.max(1)));
        out.raw("}");
        out.key("common_area_px", &mut need);
        match self.common_area {
            Some(c) => out.box_px(c),
            None => out.null(),
        }
        out.key("offset_px", &mut need);
        out.raw("{\"dx\":");
        out.i64(i64::from(self.offset.0.clamp(-64, 64)));
        out.raw(",\"dy\":");
        out.i64(i64::from(self.offset.1.clamp(-64, 64)));
        out.raw("}");
        out.key("tolerance_rgb", &mut need);
        out.u64(u64::from(self.tolerance_rgb));
        out.key("changed_px", &mut need);
        out.opt_u64(changed_px);
        out.key("total_px", &mut need);
        out.opt_u64(total_px);
        out.key("percent", &mut need);
        out.opt_f64(percent);
        out.key("clusters", &mut need);
        out.raw("[");
        if self.scope != DiffScope::PreviewOnly {
            for (i, area) in self.clusters.iter().take(MAX_DIFF_CLUSTERS).enumerate() {
                if i > 0 {
                    out.raw(",");
                }
                out.raw("{\"id\":");
                out.str(&format!("D{}", i + 1));
                out.raw(",\"px\":");
                out.box_px(*area);
                out.raw(",\"norm\":");
                out.box_norm(*area, ref_w, ref_h);
                out.raw("}");
            }
        }
        out.raw("]}");
    }

    pub fn to_json(&self) -> String {
        let mut w = JsonWriter::with_capacity(512);
        self.write_json(&mut w);
        w.finish()
    }
}

pub struct ContextPacketOptions<'a> {
    pub packet_id: Option<&'a str>,
    pub created_at_utc: &'a str,
    pub intent: Option<Intent>,
    pub note: &'a str,
    pub image_w: i32,
    pub image_h: i32,
    pub image_sha256: &'a str,
    pub delivery: ImageDelivery<'a>,
    pub privacy_hints: PrivacyHintsSummary,
    pub uia: Option<&'a UiaExport>,
    pub ocr: Option<OcrExport<'a>>,
    pub diff: Option<&'a DiffSpec>,
}

/// Write an `ici.context.v1` JSON object directly into `out`.
///
/// Privacy invariants enforced structurally:
/// - Only marks after the last `Tool::Trim` (`shot.editable_marks()`) are exported.
/// - `Tool::Mask` marks are exported strictly as opaque bounding boxes (`opaque_redaction: true`).
/// - Any OCR word or UIA element overlapping any `Tool::Mask` rect is stripped before serialization.
pub fn write_context_packet_json(
    out: &mut JsonWriter,
    shot: &Shot,
    opts: &ContextPacketOptions<'_>,
) {
    let img_w = opts.image_w.max(1);
    let img_h = opts.image_h.max(1);
    let source_edge = img_w.max(img_h);

    // Collect mask rectangles strictly from editable (post-Trim) marks.
    let masks: Vec<Area> = shot
        .editable_marks()
        .filter(|(m, _)| m.tool == Tool::Mask)
        .map(|(m, _)| Area::span(m.a, m.b))
        .filter(|r| r.w > 0 && r.h > 0)
        .collect();

    let fallback_id = if opts.image_sha256.len() >= 24 {
        format!("ici-{}", &opts.image_sha256[..24])
    } else {
        format!("ici-ctx-{}x{}", img_w, img_h)
    };
    let packet_id = opts.packet_id.unwrap_or(&fallback_id);

    out.raw("{");
    let mut need = false;
    out.key("schema", &mut need);
    out.str(CONTEXT_SCHEMA);
    out.key("packet_id", &mut need);
    out.str(packet_id);
    out.key("created_at_utc", &mut need);
    out.str(opts.created_at_utc);

    out.key("privacy", &mut need);
    out.raw("{\"redaction_flattened\":true,\"masked_count\":");
    out.u64(masks.len() as u64);
    out.raw(",\"pre_trim_excluded\":true,\"unapplied_redact_hints\":");
    out.u64(opts.privacy_hints.unapplied_redact_hints as u64);
    out.raw(",\"password_fields_excluded\":");
    out.u64(opts.privacy_hints.password_fields_excluded as u64);
    out.raw("}");

    out.key("intent", &mut need);
    match opts.intent {
        Some(i) => out.str(intent_key(i)),
        None => out.null(),
    }

    let trimmed_note: String = opts.note.trim().chars().take(500).collect();
    if !trimmed_note.is_empty() {
        out.key("note", &mut need);
        out.str(&trimmed_note);
    }

    out.key("image", &mut need);
    out.raw("{\"width\":");
    out.i64(i64::from(img_w));
    out.raw(",\"height\":");
    out.i64(i64::from(img_h));
    out.raw(",\"media_type\":\"image/png\",\"sha256\":");
    out.str(opts.image_sha256);
    out.raw(",\"delivery\":");
    match opts.delivery {
        ImageDelivery::InlineBase64(b64) => {
            out.raw("{\"mode\":\"inline_base64\",\"base64\":");
            out.str(b64);
            out.raw("}");
        }
        ImageDelivery::ResourceRef(uri) => {
            out.raw("{\"mode\":\"resource_ref\",\"mcp_resource_uri\":");
            out.str(uri);
            out.raw("}");
        }
    }
    out.raw("}");

    out.key("marks", &mut need);
    out.raw("[");
    let (mut n_seq, mut a_seq, mut k_seq, mut g_seq, mut h_seq, mut m_seq, mut r_seq) =
        (0u32, 0u32, 0u32, 0u32, 0u32, 0u32, 0u32);
    let mut emitted = 0usize;
    for (mark, ink) in shot.editable_marks() {
        if emitted >= MAX_EXPORT_MARKS {
            break;
        }
        if matches!(mark.tool, Tool::Move | Tool::Trim) {
            continue;
        }
        if emitted > 0 {
            out.raw(",");
        }
        emitted += 1;
        write_mark_json(
            out,
            mark,
            ink.color,
            source_edge,
            img_w,
            img_h,
            &mut n_seq,
            &mut a_seq,
            &mut k_seq,
            &mut g_seq,
            &mut h_seq,
            &mut m_seq,
            &mut r_seq,
        );
    }
    out.raw("]");

    if let Some(uia) = opts.uia {
        let filtered = redact_uia_inside_masks(&uia.elements, &masks);
        out.key("uia", &mut need);
        out.raw("{\"truncated\":");
        out.bool(uia.truncated);
        out.raw(",\"elements\":[");
        for (i, el) in filtered.iter().enumerate() {
            if i > 0 {
                out.raw(",");
            }
            out.raw("{\"som_id\":");
            out.str(&el.som_id);
            out.raw(",\"control_type\":");
            out.str(&el.control_type);
            out.raw(",\"name\":");
            out.opt_str(el.name.as_deref());
            out.raw(",\"is_table\":");
            out.bool(el.is_table);
            if let Some(gp) = el.grid_pos {
                out.raw(",\"grid_pos\":[");
                out.u64(u64::from(gp[0]));
                out.raw(",");
                out.u64(u64::from(gp[1]));
                out.raw(",");
                out.u64(u64::from(gp[2]));
                out.raw(",");
                out.u64(u64::from(gp[3]));
                out.raw("]");
            }
            out.raw(",\"px\":");
            out.box_px(el.bounds);
            out.raw(",\"norm\":");
            out.box_norm(el.bounds, img_w, img_h);
            out.raw("}");
        }
        out.raw("]}");
    }

    if let Some(ocr) = &opts.ocr {
        let safe_words = redact_inside_masks(&ocr.reading.words, &masks);
        let safe_text = if masks.is_empty() {
            ocr.reading.text.clone()
        } else {
            // Recompute text strictly from surviving non-masked words so masked secrets
            // can never leak via raw `reading.text`, `table`, or `markdown_table`.
            let surviving: Vec<&str> = safe_words.iter().map(|w| w.text.as_str()).collect();
            surviving.join(" ")
        };
        let safe_one_line = safe_text.split_whitespace().collect::<Vec<_>>().join(" ");
        out.key("ocr", &mut need);
        out.raw("{\"source\":");
        out.str(ocr.source.as_str());
        out.raw(",\"ai_estimated\":");
        out.bool(ocr.source.is_ai_estimated());
        if !ocr.language.is_empty() {
            out.raw(",\"language\":");
            out.str(ocr.language);
        }
        out.raw(",\"text\":");
        out.str(&safe_text);
        out.raw(",\"one_line\":");
        out.str(&safe_one_line);
        out.raw(",\"table_tsv\":");
        out.opt_str(if masks.is_empty() {
            ocr.reading.table.as_deref()
        } else {
            None
        });
        out.raw(",\"table_markdown\":");
        out.opt_str(if masks.is_empty() {
            ocr.reading.markdown_table.as_deref()
        } else {
            None
        });
        out.raw(",\"words\":[");
        for (i, wd) in safe_words.iter().enumerate() {
            if i > 0 {
                out.raw(",");
            }
            out.raw("{\"text\":");
            out.str(&wd.text);
            out.raw(",\"px\":");
            out.box_px(wd.bounds);
            out.raw(",\"norm\":");
            out.box_norm(wd.bounds, img_w, img_h);
            out.raw("}");
        }
        out.raw("]}");
    }

    if let Some(diff) = opts.diff {
        out.key("diff", &mut need);
        diff.write_json(out);
    }

    out.raw("}");
}

#[allow(clippy::too_many_arguments)]
fn write_mark_json(
    out: &mut JsonWriter,
    mark: &Mark,
    color_rgb: u32,
    source_edge: i32,
    img_w: i32,
    img_h: i32,
    n_seq: &mut u32,
    a_seq: &mut u32,
    k_seq: &mut u32,
    g_seq: &mut u32,
    h_seq: &mut u32,
    m_seq: &mut u32,
    r_seq: &mut u32,
) {
    let (id, kind) = match mark.tool {
        Tool::Number => {
            *n_seq += 1;
            (format!("N{n_seq}"), "number")
        }
        Tool::Arrow => {
            *a_seq += 1;
            (format!("A{a_seq}"), "arrow")
        }
        Tool::Callout => {
            *k_seq += 1;
            (format!("K{k_seq}"), "callout")
        }
        Tool::Ruler => {
            *g_seq += 1;
            (format!("G{g_seq}"), "ruler")
        }
        Tool::Highlight => {
            *h_seq += 1;
            (format!("H{h_seq}"), "highlight")
        }
        Tool::Marker => {
            *m_seq += 1;
            (format!("M{m_seq}"), "marker")
        }
        Tool::Mask => {
            *r_seq += 1;
            (format!("R{r_seq}"), "mask")
        }
        Tool::Move | Tool::Trim => return,
    };
    let bounds = if mark.tool == Tool::Mask {
        Area::span(mark.a, mark.b)
    } else {
        mark.bounds(source_edge)
    };
    let color_hex = format!("#{:06X}", color_rgb & 0x00ff_ffff);

    out.raw("{");
    let mut need = false;
    out.key("id", &mut need);
    out.str(&id);
    out.key("kind", &mut need);
    out.str(kind);
    if mark.tool == Tool::Number {
        out.key("seq", &mut need);
        out.u64(u64::from((*n_seq).clamp(1, 99)));
    }
    out.key("color", &mut need);
    out.str(&color_hex);
    out.key("px", &mut need);
    out.box_px(bounds);
    out.key("norm", &mut need);
    out.box_norm(bounds, img_w, img_h);

    match mark.tool {
        Tool::Mask => {
            // Zero interior content or label ever serialized for opaque redactions.
            out.key("opaque_redaction", &mut need);
            out.bool(true);
        }
        Tool::Arrow | Tool::Marker => {
            out.key("from", &mut need);
            out.point_pair(mark.a, img_w, img_h);
            out.key("to", &mut need);
            out.point_pair(mark.b, img_w, img_h);
        }
        Tool::Ruler => {
            let dx = (mark.b.x - mark.a.x).abs();
            let dy = (mark.b.y - mark.a.y).abs();
            let dist = f64::from(dx).hypot(f64::from(dy));
            out.key("from", &mut need);
            out.point_pair(mark.a, img_w, img_h);
            out.key("to", &mut need);
            out.point_pair(mark.b, img_w, img_h);
            out.key("measure", &mut need);
            out.raw("{\"dx\":");
            out.i64(i64::from(dx));
            out.raw(",\"dy\":");
            out.i64(i64::from(dy));
            out.raw(",\"dist_px\":");
            out.f64(dist);
            out.raw("}");
        }
        Tool::Callout => {
            if let Some(tail) = mark.tail {
                out.key("tail", &mut need);
                out.point_pair(tail, img_w, img_h);
            }
            if let Some(lbl) = mark.label.as_deref() {
                let clean: String = lbl.trim().chars().take(96).collect();
                out.key("label", &mut need);
                out.str(&clean);
            }
        }
        Tool::Highlight => {
            if mark.spotlight {
                out.key("spotlight", &mut need);
                out.bool(true);
            }
        }
        Tool::Number | Tool::Move | Tool::Trim => {}
    }
    out.raw("}");
}

pub fn build_context_packet_json(shot: &Shot, opts: &ContextPacketOptions<'_>) -> String {
    let mut w = JsonWriter::with_capacity(1024);
    write_context_packet_json(&mut w, shot, opts);
    w.finish()
}

pub struct IdkClipItemInput<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub shot: &'a Shot,
    pub image: &'a Image,
    pub include_context_packet: bool,
    pub ocr: Option<OcrExport<'a>>,
    pub uia: Option<&'a UiaExport>,
    pub privacy_hints: PrivacyHintsSummary,
}

pub struct IdkClipOptions<'a> {
    pub source_version: &'a str,
    pub created_at: &'a str,
    pub title: &'a str,
    pub goal: &'a str,
    pub intent: Intent,
    pub diff_spec: Option<&'a DiffSpec>,
}

/// Serialize canonical cross-audited `.idk.clip.json` (`kind: "idk.clip"`, `version: 1`).
pub fn build_idk_clip_json(
    items: &[IdkClipItemInput<'_>],
    opts: &IdkClipOptions<'_>,
) -> Result<String, String> {
    if items.is_empty() {
        return Err("내보낼 이미지가 없습니다.".into());
    }
    let target_mode = if items.len() >= 2 {
        "direct_compare"
    } else {
        "annotate"
    };
    let mut out = JsonWriter::with_capacity(4096);
    out.raw("{");
    let mut need = false;
    out.key("kind", &mut need);
    out.str(IDK_CLIP_KIND);
    out.key("version", &mut need);
    out.u64(u64::from(IDK_CLIP_VERSION));
    out.key("sourceApp", &mut need);
    out.str("ici");
    out.key("sourceVersion", &mut need);
    out.str(opts.source_version);
    out.key("createdAt", &mut need);
    out.str(opts.created_at);
    out.key("title", &mut need);
    out.str(opts.title);
    out.key("goal", &mut need);
    out.str(opts.goal);
    out.key("intent", &mut need);
    out.str(intent_key(opts.intent));
    out.key("targetMode", &mut need);
    out.str(target_mode);
    out.key("items", &mut need);
    out.raw("[");
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            out.raw(",");
        }
        let png_bytes = item.image.png()?;
        let sha = sha256_hex(&png_bytes);
        let b64 = base64_encode(&png_bytes);
        out.raw("{");
        let mut ineed = false;
        out.key("id", &mut ineed);
        out.str(item.id);
        out.key("label", &mut ineed);
        out.str(item.label);
        out.key("mimeType", &mut ineed);
        out.str("image/png");
        out.key("width", &mut ineed);
        out.i64(i64::from(item.image.w.max(1)));
        out.key("height", &mut ineed);
        out.i64(i64::from(item.image.h.max(1)));
        out.key("sha256", &mut ineed);
        out.str(&sha);
        out.key("dataBase64", &mut ineed);
        out.str(&b64);
        if item.include_context_packet {
            let ctx_opts = ContextPacketOptions {
                packet_id: None,
                created_at_utc: opts.created_at,
                intent: Some(opts.intent),
                note: &item.shot.note,
                image_w: item.image.w,
                image_h: item.image.h,
                image_sha256: &sha,
                delivery: ImageDelivery::ResourceRef(&format!("idk-clip://item/{}", item.id)),
                privacy_hints: item.privacy_hints,
                uia: item.uia,
                ocr: item.ocr.clone(),
                diff: None,
            };
            out.key("contextPacket", &mut ineed);
            write_context_packet_json(&mut out, item.shot, &ctx_opts);
        }
        out.raw("}");
    }
    out.raw("]");
    if let Some(diff) = opts.diff_spec {
        out.key("diffSpec", &mut need);
        diff.write_json(&mut out);
    }
    out.raw("}");
    Ok(out.finish())
}

/// Pure Rust RFC 4648 standard Base64 encoder (zero dependencies).
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, rem) = input.as_chunks::<3>();
    for c in chunks {
        let n = (u32::from(c[0]) << 16) | (u32::from(c[1]) << 8) | u32::from(c[2]);
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(TABLE[(n & 0x3f) as usize] as char);
    }
    match rem {
        [a] => {
            let n = u32::from(*a) << 16;
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = (u32::from(*a) << 16) | (u32::from(*b) << 8);
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

/// Pure Rust FIPS 180-4 SHA-256 digest returning 64 lowercase hex characters.
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = sha256(data);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9).next_multiple_of(64));
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for block in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marks::Ink;
    use std::sync::Arc;

    #[test]
    fn sha256_and_base64_match_standard_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn json_writer_escapes_control_chars_quotes_and_backslashes() {
        let mut w = JsonWriter::new();
        w.str("a\"b\\c\nd\te\u{0001}\r\u{0008}\u{000c}");
        assert_eq!(w.finish(), "\"a\\\"b\\\\c\\nd\\te\\u0001\\r\\b\\f\"");
    }

    #[test]
    fn context_packet_excludes_pre_trim_marks_and_redacts_masked_words_and_uia() {
        let img = Image::new(200, 100, 0xffffff).unwrap();
        let mut shot = Shot::new(img);
        // Pre-trim secret mark must NOT appear in ici.context.v1.
        shot.commit(
            Mark::callout(Point::new(10, 10), "PRE_TRIM_SECRET", None),
            Ink::default(),
        );
        shot.commit(
            Mark::simple(Tool::Trim, Point::new(20, 10), Point::new(180, 90)),
            Ink::default(),
        );
        // Post-trim marks (160x80 coordinate space).
        shot.commit(
            Mark::simple(Tool::Mask, Point::new(10, 10), Point::new(60, 40)),
            Ink::default(),
        );
        shot.commit(
            Mark::simple(Tool::Number, Point::new(100, 30), Point::new(100, 30)),
            Ink::default(),
        );
        shot.commit(
            Mark::simple(Tool::Arrow, Point::new(80, 20), Point::new(120, 60)),
            Ink::default(),
        );
        shot.commit(
            Mark::callout_with_tail(
                Point::new(70, 50),
                Some(Point::new(120, 60)),
                "버튼 위치",
                None,
            ),
            Ink::default(),
        );
        shot.commit(
            Mark::simple(Tool::Ruler, Point::new(20, 50), Point::new(50, 50)),
            Ink::default(),
        );

        let reading = Reading::from_lines(
            vec!["SECRET_PASS public_label".into()],
            vec![
                Word {
                    bounds: Area::new(20, 15, 25, 10), // overlaps Mask(10..60, 10..40)
                    text: "SECRET_PASS".into(),
                },
                Word {
                    bounds: Area::new(90, 20, 40, 12), // outside Mask
                    text: "public_label".into(),
                },
            ],
        );
        let uia = UiaExport {
            truncated: false,
            elements: vec![
                UiaElementExport {
                    som_id: "U1".into(),
                    control_type: "Edit".into(),
                    name: Some("SECRET_UIA".into()),
                    is_table: false,
                    grid_pos: None,
                    bounds: Area::new(15, 15, 30, 12), // overlaps Mask
                },
                UiaElementExport {
                    som_id: "U2".into(),
                    control_type: "Button".into(),
                    name: Some("저장".into()),
                    is_table: false,
                    grid_pos: None,
                    bounds: Area::new(90, 20, 40, 20),
                },
            ],
        };
        let vis = shot.visible();
        let sha = sha256_hex(&vis.png().unwrap());
        let json = build_context_packet_json(
            &shot,
            &ContextPacketOptions {
                packet_id: None,
                created_at_utc: "2027-01-02T03:00:00Z",
                intent: Some(Intent::Layout),
                note: "배치만 확인",
                image_w: vis.w,
                image_h: vis.h,
                image_sha256: &sha,
                delivery: ImageDelivery::ResourceRef("ici://published/latest"),
                privacy_hints: PrivacyHintsSummary {
                    unapplied_redact_hints: 1,
                    password_fields_excluded: 2,
                },
                uia: Some(&uia),
                ocr: Some(OcrExport {
                    source: OcrSource::WinrtOcr,
                    language: "ko",
                    reading: &reading,
                }),
                diff: None,
            },
        );
        assert!(json.contains("\"schema\":\"ici.context.v1\""));
        assert!(json.contains("\"redaction_flattened\":true"));
        assert!(json.contains("\"masked_count\":1"));
        assert!(json.contains("\"pre_trim_excluded\":true"));
        assert!(json.contains("\"unapplied_redact_hints\":1"));
        assert!(json.contains("\"password_fields_excluded\":2"));
        assert!(json.contains("\"id\":\"R1\",\"kind\":\"mask\""));
        assert!(json.contains("\"opaque_redaction\":true"));
        assert!(json.contains("\"id\":\"N1\",\"kind\":\"number\",\"seq\":1"));
        assert!(json.contains("\"id\":\"A1\",\"kind\":\"arrow\""));
        assert!(json.contains("\"id\":\"K1\",\"kind\":\"callout\""));
        assert!(json.contains("\"id\":\"G1\",\"kind\":\"ruler\""));
        assert!(json.contains("public_label"));
        assert!(json.contains("\"som_id\":\"U2\""));
        assert!(!json.contains("PRE_TRIM_SECRET"));
        assert!(!json.contains("SECRET_PASS"));
        assert!(!json.contains("SECRET_UIA"));
        assert!(!json.contains("\"kind\":\"trim\""));
    }

    #[test]
    fn diff_spec_enforces_nulls_on_preview_only_and_serializes_clusters() {
        let small = Arc::new(Image::new(40, 20, 0x112233).unwrap());
        let big = Arc::new(Image::new(80, 40, 0x445566).unwrap());
        let mut insp = Inspect::new(small, big).unwrap();
        let preview = DiffSpec::from_inspect(&insp, Intent::Compare, "비교해 주세요");
        assert_eq!(preview.scope, DiffScope::PreviewOnly);
        let pj = preview.to_json();
        assert!(pj.contains("\"schema\":\"ici.diff_spec.v1\""));
        assert!(pj.contains("\"scope\":\"preview_only\""));
        assert!(pj.contains("\"changed_px\":null"));
        assert!(pj.contains("\"total_px\":null"));
        assert!(pj.contains("\"percent\":null"));
        assert!(pj.contains("\"clusters\":[]"));

        insp.toggle_common_crop().unwrap();
        let common = DiffSpec::from_inspect(&insp, Intent::Compare, "공통 영역");
        assert_eq!(common.scope, DiffScope::CommonCrop);
        let cj = common.to_json();
        assert!(cj.contains("\"scope\":\"common_crop\""));
        assert!(cj.contains("\"changed_px\":800"));
        assert!(cj.contains("\"id\":\"D1\""));
    }

    #[test]
    fn idk_clip_v1_golden_envelope_and_filename_format() {
        let a = Image::new(20, 10, 0x112233).unwrap();
        let b = Image::new(20, 10, 0x112288).unwrap();
        let shot_a = Shot::new(a.clone());
        let shot_b = Shot::new(b.clone());
        let insp = Inspect::new(Arc::new(a.clone()), Arc::new(b.clone())).unwrap();
        let diff = DiffSpec::from_inspect(&insp, Intent::Layout, "배치만");
        let json = build_idk_clip_json(
            &[
                IdkClipItemInput {
                    id: "A",
                    label: "대상 화면",
                    shot: &shot_a,
                    image: &a,
                    include_context_packet: true,
                    ocr: None,
                    uia: None,
                    privacy_hints: PrivacyHintsSummary::default(),
                },
                IdkClipItemInput {
                    id: "B",
                    label: "참고 화면",
                    shot: &shot_b,
                    image: &b,
                    include_context_packet: false,
                    ocr: None,
                    uia: None,
                    privacy_hints: PrivacyHintsSummary::default(),
                },
            ],
            &IdkClipOptions {
                source_version: "0.3.0",
                created_at: "2027-01-02T03:00:00Z",
                title: "ici A/B 비교 클립",
                goal: "배치만 B처럼 변경.",
                intent: Intent::Layout,
                diff_spec: Some(&diff),
            },
        )
        .unwrap();
        assert!(json.contains("\"kind\":\"idk.clip\""));
        assert!(json.contains("\"version\":1"));
        assert!(json.contains("\"sourceApp\":\"ici\""));
        assert!(json.contains("\"targetMode\":\"direct_compare\""));
        assert!(json.contains("\"items\":["));
        assert!(json.contains("\"mimeType\":\"image/png\""));
        assert!(json.contains("\"dataBase64\":\""));
        assert!(json.contains("\"contextPacket\":{\"schema\":\"ici.context.v1\""));
        assert!(json.contains("\"diffSpec\":{\"schema\":\"ici.diff_spec.v1\""));

        assert_eq!(
            format_clip_filename("ici-pair", 2027, 1, 2, 3, 4, 5),
            "ici-pair-20270102-030405.idk.clip.json"
        );
    }

    #[test]
    fn redact_inside_masks_strips_only_overlapping_words() {
        let masks = vec![Area::new(10, 10, 50, 20)];
        let words = vec![
            Word {
                bounds: Area::new(55, 15, 20, 10), // overlaps right edge
                text: "leak".into(),
            },
            Word {
                bounds: Area::new(60, 15, 20, 10), // strictly outside (exclusive right edge)
                text: "safe".into(),
            },
        ];
        let kept = redact_inside_masks(&words, &masks);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].text, "safe");
    }
}
