//! RAM-only 3–10s micro-loop capture ring buffer and pure-Rust APNG encoder.
//!
//! Privacy invariants:
//! - Hard RAM cap of 96 MiB (`MAX_LOOP_BYTES`).
//! - Zero temporary files on disk.
//! - `clear()` zeroes and drops every buffered frame immediately.

use crate::{image::Image, save};
use std::{collections::VecDeque, io::Write, path::Path};

pub const MAX_LOOP_BYTES: usize = 96 * 1024 * 1024;
pub const MAX_LOOP_DURATION_MS: u64 = 10_000;

#[derive(Clone)]
pub struct LoopFrame {
    pub image: Image,
    pub timestamp_ms: u64,
    pub delay_ms: u16,
}

impl LoopFrame {
    pub fn byte_len(&self) -> usize {
        self.image.pixels.len().saturating_mul(4)
    }
}

pub struct LoopBuffer {
    frames: VecDeque<LoopFrame>,
    used_bytes: usize,
    max_bytes: usize,
    max_duration_ms: u64,
}

impl Default for LoopBuffer {
    fn default() -> Self {
        Self::new(MAX_LOOP_BYTES, MAX_LOOP_DURATION_MS)
    }
}

impl LoopBuffer {
    pub fn new(max_bytes: usize, max_duration_ms: u64) -> Self {
        Self {
            frames: VecDeque::new(),
            used_bytes: 0,
            max_bytes: max_bytes.max(1),
            max_duration_ms: max_duration_ms.max(100),
        }
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes
    }

    pub fn frames(&self) -> &VecDeque<LoopFrame> {
        &self.frames
    }

    /// Push a frame strictly in RAM, evicting oldest frames to respect byte & duration caps.
    pub fn push(&mut self, image: Image, timestamp_ms: u64) -> bool {
        let cost = image.pixels.len().saturating_mul(4);
        if cost == 0 || cost > self.max_bytes {
            return false;
        }
        // Drop frames exceeding max duration window.
        while let Some(front) = self.frames.front() {
            if timestamp_ms.saturating_sub(front.timestamp_ms) > self.max_duration_ms {
                if let Some(old) = self.frames.pop_front() {
                    self.used_bytes = self.used_bytes.saturating_sub(old.byte_len());
                }
            } else {
                break;
            }
        }
        // Drop oldest frames to stay within byte cap.
        while self.used_bytes.saturating_add(cost) > self.max_bytes {
            let Some(old) = self.frames.pop_front() else {
                return false;
            };
            self.used_bytes = self.used_bytes.saturating_sub(old.byte_len());
        }
        if let Some(prev) = self.frames.back_mut() {
            let delta = timestamp_ms.saturating_sub(prev.timestamp_ms);
            prev.delay_ms = delta.clamp(16, 2000) as u16;
        }
        self.frames.push_back(LoopFrame {
            image,
            timestamp_ms,
            delay_ms: 100,
        });
        self.used_bytes = self.used_bytes.saturating_add(cost);
        true
    }

    /// Extract two frames `(A, B)` to feed directly into `Inspect`.
    pub fn extract_pair(&self, idx_a: usize, idx_b: usize) -> Option<(Image, Image)> {
        let a = self.frames.get(idx_a)?.image.clone();
        let b = self.frames.get(idx_b)?.image.clone();
        Some((a, b))
    }

    /// Immediately zero pixel memory and release all buffered frames.
    pub fn clear(&mut self) {
        for mut f in self.frames.drain(..) {
            f.image.pixels.fill(0);
        }
        self.used_bytes = 0;
    }
}

impl Drop for LoopBuffer {
    fn drop(&mut self) {
        self.clear();
    }
}

fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for part in parts {
        for &b in *part {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
    }
    !crc
}

fn write_chunk(out: &mut impl Write, kind: &[u8; 4], data: &[u8]) -> Result<(), String> {
    let len = (data.len() as u32).to_be_bytes();
    let crc = crc32(&[kind, data]).to_be_bytes();
    out.write_all(&len).map_err(|e| e.to_string())?;
    out.write_all(kind).map_err(|e| e.to_string())?;
    out.write_all(data).map_err(|e| e.to_string())?;
    out.write_all(&crc).map_err(|e| e.to_string())
}

/// Extract `(IHDR_data, concatenated_IDAT_data)` from a standard PNG byte stream.
fn split_png_chunks(png_bytes: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    const SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if png_bytes.len() < 8 || &png_bytes[..8] != SIG {
        return Err("올바른 PNG 프레임 데이터가 아닙니다.".into());
    }
    let mut pos = 8usize;
    let mut ihdr = Vec::new();
    let mut idat = Vec::new();
    while pos + 8 <= png_bytes.len() {
        let len = u32::from_be_bytes([
            png_bytes[pos],
            png_bytes[pos + 1],
            png_bytes[pos + 2],
            png_bytes[pos + 3],
        ]) as usize;
        let kind = &png_bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start
            .checked_add(len)
            .ok_or("PNG 청크 길이가 범위를 벗어났습니다.")?;
        if data_end + 4 > png_bytes.len() {
            return Err("잘린 PNG 프레임입니다.".into());
        }
        let data = &png_bytes[data_start..data_end];
        if kind == b"IHDR" {
            ihdr = data.to_vec();
        } else if kind == b"IDAT" {
            idat.extend_from_slice(data);
        } else if kind == b"IEND" {
            break;
        }
        pos = data_end + 4;
    }
    if ihdr.is_empty() || idat.is_empty() {
        return Err("PNG 프레임에 IHDR 또는 IDAT 청크가 없습니다.".into());
    }
    Ok((ihdr, idat))
}

fn write_fctl(out: &mut impl Write, seq: u32, w: u32, h: u32, delay_ms: u16) -> Result<(), String> {
    let mut data = [0u8; 26];
    data[0..4].copy_from_slice(&seq.to_be_bytes());
    data[4..8].copy_from_slice(&w.to_be_bytes());
    data[8..12].copy_from_slice(&h.to_be_bytes());
    // x_offset = 0, y_offset = 0
    data[20..22].copy_from_slice(&delay_ms.max(16).to_be_bytes());
    data[22..24].copy_from_slice(&1000u16.to_be_bytes());
    // dispose_op = APNG_DISPOSE_OP_NONE (0), blend_op = APNG_BLEND_OP_SOURCE (0)
    write_chunk(out, b"fcTL", &data)
}

/// Encode equal-sized frames into a valid APNG byte stream (`acTL`/`fcTL`/`fdAT`)
/// using zero extra crates beyond the existing `png` encoder.
pub fn encode_apng(frames: &[&LoopFrame], out: &mut impl Write) -> Result<(), String> {
    let first = frames.first().ok_or("저장할 루프 프레임이 없습니다.")?;
    let (w, h) = (first.image.w, first.image.h);
    if w <= 0 || h <= 0 {
        return Err("잘못된 루프 프레임 크기입니다.".into());
    }
    let (ihdr, first_idat) = split_png_chunks(&first.image.png()?)?;
    out.write_all(b"\x89PNG\r\n\x1a\n")
        .map_err(|e| e.to_string())?;
    write_chunk(out, b"IHDR", &ihdr)?;

    let mut actl = [0u8; 8];
    actl[0..4].copy_from_slice(&(frames.len() as u32).to_be_bytes());
    // num_plays = 0 -> infinite loop
    write_chunk(out, b"acTL", &actl)?;

    let mut seq = 0u32;
    write_fctl(out, seq, w as u32, h as u32, first.delay_ms)?;
    seq += 1;
    write_chunk(out, b"IDAT", &first_idat)?;

    for frame in &frames[1..] {
        if frame.image.w != w || frame.image.h != h {
            return Err("모든 APNG 프레임의 크기가 같아야 합니다.".into());
        }
        let (_, idat) = split_png_chunks(&frame.image.png()?)?;
        write_fctl(out, seq, w as u32, h as u32, frame.delay_ms)?;
        seq += 1;
        let mut fdat = Vec::with_capacity(4 + idat.len());
        fdat.extend_from_slice(&seq.to_be_bytes());
        fdat.extend_from_slice(&idat);
        seq += 1;
        write_chunk(out, b"fdAT", &fdat)?;
    }

    write_chunk(out, b"IEND", &[])
}

/// Atomically save a RAM-only `LoopBuffer` as an animated PNG (`.png` / `.apng`).
pub fn save_apng(path: &Path, buf: &LoopBuffer) -> Result<(), String> {
    let valid_ext = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("png") || e.eq_ignore_ascii_case("apng"));
    if !valid_ext {
        return Err("이름이 .png 또는 .apng로 끝나는 파일을 선택하세요.".into());
    }
    let refs: Vec<&LoopFrame> = buf.frames().iter().collect();
    save::write_atomic(path, |out| encode_apng(&refs, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_buffer_enforces_byte_and_duration_caps_and_clears() {
        let mut buf = LoopBuffer::new(10 * 10 * 4 * 2, 500);
        assert!(buf.push(Image::new(10, 10, 0x110000).unwrap(), 0));
        assert!(buf.push(Image::new(10, 10, 0x002200).unwrap(), 100));
        assert_eq!(buf.len(), 2);
        assert_eq!(buf.used_bytes(), 800);
        assert_eq!(buf.frames()[0].delay_ms, 100);

        // Byte cap evicts oldest frame.
        assert!(buf.push(Image::new(10, 10, 0x000033).unwrap(), 200));
        assert_eq!(buf.len(), 2);
        assert_eq!(buf.frames()[0].timestamp_ms, 100);

        // Duration cap evicts expired frames.
        assert!(buf.push(Image::new(10, 10, 0xffffff).unwrap(), 900));
        assert_eq!(buf.len(), 1);

        // Frame exceeding max_bytes is rejected.
        assert!(!buf.push(Image::new(20, 20, 0).unwrap(), 950));

        // Pair extraction + clear.
        assert!(buf.push(Image::new(10, 10, 0x123456).unwrap(), 950));
        let (a, b) = buf.extract_pair(0, 1).unwrap();
        assert_ne!(a.pixels, b.pixels);
        buf.clear();
        assert!(buf.is_empty());
        assert_eq!(buf.used_bytes(), 0);
    }

    #[test]
    fn encode_apng_writes_valid_actl_fctl_fdat_chunks_and_crcs() {
        let f1 = LoopFrame {
            image: Image::new(8, 6, 0xff0000).unwrap(),
            timestamp_ms: 0,
            delay_ms: 120,
        };
        let f2 = LoopFrame {
            image: Image::new(8, 6, 0x0000ff).unwrap(),
            timestamp_ms: 120,
            delay_ms: 180,
        };
        let mut bytes = Vec::new();
        encode_apng(&[&f1, &f2], &mut bytes).unwrap();
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

        // Walk every chunk and verify IEEE CRC32 + presence of acTL/fcTL/IDAT/fdAT/IEND.
        let mut pos = 8usize;
        let mut kinds = Vec::new();
        while pos + 8 <= bytes.len() {
            let len =
                u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
                    as usize;
            let kind = &bytes[pos + 4..pos + 8];
            let data = &bytes[pos + 8..pos + 8 + len];
            let stored_crc = u32::from_be_bytes([
                bytes[pos + 8 + len],
                bytes[pos + 9 + len],
                bytes[pos + 10 + len],
                bytes[pos + 11 + len],
            ]);
            assert_eq!(stored_crc, crc32(&[kind, data]));
            kinds.push(String::from_utf8_lossy(kind).into_owned());
            pos += 12 + len;
        }
        assert_eq!(
            kinds,
            vec!["IHDR", "acTL", "fcTL", "IDAT", "fcTL", "fdAT", "IEND"]
        );
    }
}
