//! Top-down pixels. Coordinates are local physical pixels, with exclusive right/bottom.
use std::io::{BufRead, Seek, Write};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}
impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Area {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(self) -> i32 {
        self.y + self.h
    }
    pub fn contains(self, p: Point) -> bool {
        (self.x..self.right()).contains(&p.x) && (self.y..self.bottom()).contains(&p.y)
    }
    pub fn span(a: Point, b: Point) -> Self {
        Self::new(
            a.x.min(b.x),
            a.y.min(b.y),
            (a.x - b.x).abs(),
            (a.y - b.y).abs(),
        )
    }
    pub fn clip(self, b: Area) -> Option<Self> {
        let ax0 = i64::from(self.x);
        let ay0 = i64::from(self.y);
        let ax1 = ax0 + i64::from(self.w);
        let ay1 = ay0 + i64::from(self.h);
        let bx0 = i64::from(b.x);
        let by0 = i64::from(b.y);
        let bx1 = bx0 + i64::from(b.w);
        let by1 = by0 + i64::from(b.h);
        let x = ax0.max(bx0);
        let y = ay0.max(by0);
        let w = ax1.min(bx1) - x;
        let h = ay1.min(by1) - y;
        if w <= 0 || h <= 0 {
            return None;
        }
        Some(Self::new(
            i32::try_from(x).ok()?,
            i32::try_from(y).ok()?,
            i32::try_from(w).ok()?,
            i32::try_from(h).ok()?,
        ))
    }
    pub fn fit(self, w: i32, h: i32, max_scale: f64) -> Self {
        let scale = (self.w as f64 / w as f64)
            .min(self.h as f64 / h as f64)
            .min(max_scale);
        let (w, h) = (
            ((w as f64 * scale).round() as i32).max(1),
            ((h as f64 * scale).round() as i32).max(1),
        );
        Self::new(self.x + (self.w - w) / 2, self.y + (self.h - h) / 2, w, h)
    }
    pub fn map(self, p: Point, w: i32, h: i32) -> Point {
        let convert = |n: i32, span: i32, size: i32| {
            let max_span = span.max(0);
            ((n.clamp(0, max_span) as i64 * size as i64) / span.max(1) as i64) as i32
        };
        Point::new(
            convert(p.x - self.x, self.w, w),
            convert(p.y - self.y, self.h, h),
        )
    }
}

#[derive(Clone)]
pub struct Image {
    pub w: i32,
    pub h: i32,
    // Numeric 0xffRRGGBB, little-endian memory layout is BGRA.
    pub pixels: Vec<u32>,
}

impl Image {
    pub fn new(w: i32, h: i32, color: u32) -> Result<Self, String> {
        if w <= 0 || h <= 0 || w > 32768 || h > 32768 || w as i64 * h as i64 > 36_000_000 {
            return Err("지원 범위를 벗어난 이미지입니다. 3,600만 픽셀 이하를 선택하세요.".into());
        }
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact((w * h) as usize)
            .map_err(|_| "이미지 메모리가 부족합니다.")?;
        pixels.resize((w * h) as usize, color | 0xff000000);
        Ok(Self { w, h, pixels })
    }
    pub fn bounds(&self) -> Area {
        Area::new(0, 0, self.w, self.h)
    }
    /// Read a rectangular portion without zeroing a second frame first.
    pub fn crop(&self, r: Area) -> Option<Self> {
        let r = self.bounds().clip(r)?;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact((r.w * r.h) as usize).ok()?;
        for y in r.y..r.bottom() {
            let start = (y * self.w + r.x) as usize;
            pixels.extend_from_slice(&self.pixels[start..start + r.w as usize]);
        }
        Some(Self {
            w: r.w,
            h: r.h,
            pixels,
        })
    }
    pub fn pixel(&self, p: Point) -> Option<u32> {
        self.bounds()
            .contains(p)
            .then(|| self.pixels[(p.y * self.w + p.x) as usize] & 0xffffff)
    }
    pub fn fill(&mut self, r: Area, c: u32) {
        if let Some(r) = self.bounds().clip(r) {
            for y in r.y..r.bottom() {
                let at = (y * self.w + r.x) as usize;
                self.pixels[at..at + r.w as usize].fill(c | 0xff000000)
            }
        }
    }

    /// Resample `src_rect` from `self` into `dst` (same pixel count as `dst.w * dst.h`).
    /// Uses fast separable box/area averaging when downscaling and bilinear filtering when
    /// upscaling, with zero intermediate full-image allocations.
    pub fn resample_into(&self, src_rect: Area, dst: &mut Image) {
        let Some(sr) = self.bounds().clip(src_rect) else {
            return;
        };
        if dst.w <= 0 || dst.h <= 0 {
            return;
        }
        if sr.w == dst.w && sr.h == dst.h {
            let len = dst.w as usize;
            for y in 0..dst.h as usize {
                let s_at = (sr.y as usize + y) * self.w as usize + sr.x as usize;
                let d_at = y * len;
                dst.pixels[d_at..d_at + len].copy_from_slice(&self.pixels[s_at..s_at + len]);
            }
            return;
        }
        let sw = self.w as usize;
        let dw = dst.w as usize;
        let dh = dst.h as usize;
        if sr.w >= dst.w && sr.h >= dst.h {
            // Area/box average for crisp downscaling without aliasing shimmer.
            let srw = sr.w as u64;
            let srh = sr.h as u64;
            let dw64 = dst.w as u64;
            let dh64 = dst.h as u64;
            for dy in 0..dh {
                let sy0 = sr.y as usize + ((dy as u64 * srh) / dh64) as usize;
                let sy1 = (sr.y as usize + (((dy as u64 + 1) * srh).div_ceil(dh64)) as usize)
                    .min(sr.bottom() as usize)
                    .max(sy0 + 1);
                let out_row = &mut dst.pixels[dy * dw..(dy + 1) * dw];
                for (dx, out_px) in out_row.iter_mut().enumerate() {
                    let sx0 = sr.x as usize + ((dx as u64 * srw) / dw64) as usize;
                    let sx1 = (sr.x as usize + (((dx as u64 + 1) * srw).div_ceil(dw64)) as usize)
                        .min(sr.right() as usize)
                        .max(sx0 + 1);
                    let mut r_sum = 0u32;
                    let mut g_sum = 0u32;
                    let mut b_sum = 0u32;
                    let count = ((sy1 - sy0) * (sx1 - sx0)) as u32;
                    for sy in sy0..sy1 {
                        let row = &self.pixels[sy * sw + sx0..sy * sw + sx1];
                        for &px in row {
                            r_sum += (px >> 16) & 0xff;
                            g_sum += (px >> 8) & 0xff;
                            b_sum += px & 0xff;
                        }
                    }
                    let half = count / 2;
                    let r = (r_sum + half) / count;
                    let g = (g_sum + half) / count;
                    let b = (b_sum + half) / count;
                    *out_px = 0xff000000 | (r << 16) | (g << 8) | b;
                }
            }
        } else {
            // Fixed-point 8-bit bilinear interpolation for smooth magnification/mixed scaling.
            let x_scale = ((sr.w as i64) << 16) / dst.w as i64;
            let y_scale = ((sr.h as i64) << 16) / dst.h as i64;
            let max_sx = (sr.right() - 1) as usize;
            let max_sy = (sr.bottom() - 1) as usize;
            let min_sx = sr.x as usize;
            let min_sy = sr.y as usize;
            for dy in 0..dh {
                let fy = ((dy as i64 * y_scale) + (y_scale >> 1) - 32768).max(0);
                let sy0 = (min_sy + (fy >> 16) as usize).min(max_sy);
                let sy1 = (sy0 + 1).min(max_sy);
                let wy = ((fy >> 8) & 0xff) as u32;
                let iwy = 256 - wy;
                let row0 = &self.pixels[sy0 * sw..(sy0 + 1) * sw];
                let row1 = &self.pixels[sy1 * sw..(sy1 + 1) * sw];
                let out_row = &mut dst.pixels[dy * dw..(dy + 1) * dw];
                for (dx, out_px) in out_row.iter_mut().enumerate() {
                    let fx = ((dx as i64 * x_scale) + (x_scale >> 1) - 32768).max(0);
                    let sx0 = (min_sx + (fx >> 16) as usize).min(max_sx);
                    let sx1 = (sx0 + 1).min(max_sx);
                    let wx = ((fx >> 8) & 0xff) as u32;
                    let iwx = 256 - wx;
                    let p00 = row0[sx0];
                    let p10 = row0[sx1];
                    let p01 = row1[sx0];
                    let p11 = row1[sx1];
                    let w00 = iwx * iwy;
                    let w10 = wx * iwy;
                    let w01 = iwx * wy;
                    let w11 = wx * wy;
                    let r = (((p00 >> 16) & 0xff) * w00
                        + ((p10 >> 16) & 0xff) * w10
                        + ((p01 >> 16) & 0xff) * w01
                        + ((p11 >> 16) & 0xff) * w11
                        + 32768)
                        >> 16;
                    let g = (((p00 >> 8) & 0xff) * w00
                        + ((p10 >> 8) & 0xff) * w10
                        + ((p01 >> 8) & 0xff) * w01
                        + ((p11 >> 8) & 0xff) * w11
                        + 32768)
                        >> 16;
                    let b = ((p00 & 0xff) * w00
                        + (p10 & 0xff) * w10
                        + (p01 & 0xff) * w01
                        + (p11 & 0xff) * w11
                        + 32768)
                        >> 16;
                    *out_px = 0xff000000 | (r << 16) | (g << 8) | b;
                }
            }
        }
    }

    /// Place `self` aspect-fitted and centered onto a `w x h` opaque background.
    pub fn fit_on_bg(&self, w: i32, h: i32, bg: u32) -> Result<Self, String> {
        let mut out = Self::new(w, h, bg)?;
        let fit = Area::new(0, 0, w, h).fit(self.w, self.h, 1.0);
        let mut scaled = Self::new(fit.w, fit.h, bg)?;
        self.resample_into(self.bounds(), &mut scaled);
        let dst_w = w as usize;
        let fw = fit.w as usize;
        for y in 0..fit.h as usize {
            let s_at = y * fw;
            let d_at = (fit.y as usize + y) * dst_w + fit.x as usize;
            out.pixels[d_at..d_at + fw].copy_from_slice(&scaled.pixels[s_at..s_at + fw]);
        }
        Ok(out)
    }
    pub fn read_png(source: impl BufRead + Seek) -> Result<Self, String> {
        // Match ici's 36M pixel cap (up to 36M * 4B = 144 MiB RGBA plus decoder overhead).
        let limits = png::Limits {
            bytes: 160 * 1024 * 1024,
        };
        let mut decoder = png::Decoder::new_with_limits(source, limits);
        decoder.set_ignore_text_chunk(true);
        decoder.set_ignore_iccp_chunk(true);
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut decoder = decoder.read_info().map_err(|e| e.to_string())?;
        let info = decoder.info();
        if info.animation_control.is_some() {
            return Err("애니메이션이 없는 PNG를 선택하세요.".into());
        }
        let w = i32::try_from(info.width)
            .map_err(|_| "지원 범위를 벗어난 이미지입니다. 3,600만 픽셀 이하를 선택하세요.")?;
        let h = i32::try_from(info.height)
            .map_err(|_| "지원 범위를 벗어난 이미지입니다. 3,600만 픽셀 이하를 선택하세요.")?;
        let mut out = Self::new(w, h, 0)?;
        let samples = decoder.info().color_type.samples();
        let row_bytes = (w as usize)
            .checked_mul(samples)
            .ok_or("메모리 한도를 넘었습니다.")?;
        let color_type = decoder.info().color_type;
        for y in 0..h as usize {
            let row = decoder
                .next_row()
                .map_err(|e| e.to_string())?
                .ok_or("잘린 PNG입니다.")?;
            let data = row.data();
            if data.len() < row_bytes {
                return Err("정지 PNG를 선택하세요.".into());
            }
            let dest_row = &mut out.pixels[y * w as usize..(y + 1) * w as usize];
            // Composite against white outside the per-pixel match so invisible RGB never resurfaces.
            match color_type {
                png::ColorType::Grayscale => {
                    for (dest, &v) in dest_row.iter_mut().zip(&data[..w as usize]) {
                        let g = u32::from(v);
                        *dest = 0xff000000 | (g << 16) | (g << 8) | g;
                    }
                }
                png::ColorType::GrayscaleAlpha => {
                    for (dest, &[v, a]) in dest_row
                        .iter_mut()
                        .zip(data[..row_bytes].as_chunks::<2>().0)
                    {
                        *dest = flatten_white(v, v, v, a);
                    }
                }
                png::ColorType::Rgb => {
                    for (dest, &[r, g, b]) in dest_row
                        .iter_mut()
                        .zip(data[..row_bytes].as_chunks::<3>().0)
                    {
                        *dest =
                            0xff000000 | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
                    }
                }
                png::ColorType::Rgba => {
                    for (dest, &[r, g, b, a]) in dest_row
                        .iter_mut()
                        .zip(data[..row_bytes].as_chunks::<4>().0)
                    {
                        *dest = flatten_white(r, g, b, a);
                    }
                }
                _ => return Err("지원하지 않는 픽셀 형식입니다.".into()),
            }
        }
        decoder.finish().map_err(|e| e.to_string())?;
        Ok(out)
    }

    /// Parse an uncompressed 24-bit or 32-bit Windows CF_DIB / CF_DIBV5 payload
    /// (`BI_RGB`, `BI_BITFIELDS`, `BI_ALPHABITFIELDS`) into an opaque white-flattened Image.
    pub fn read_dib(bytes: &[u8]) -> Result<Self, String> {
        let header_err = || "클립보드 비트맵 형식이 올바르지 않습니다.".to_string();
        if bytes.len() < 40 {
            return Err(header_err());
        }
        let header_size = read_u32_le(bytes, 0).ok_or_else(header_err)? as usize;
        if header_size < 40 || header_size > bytes.len() {
            return Err("지원하지 않는 비트맵 헤더입니다.".into());
        }
        let w = read_i32_le(bytes, 4).ok_or_else(header_err)?;
        let raw_h = read_i32_le(bytes, 8).ok_or_else(header_err)?;
        let top_down = raw_h < 0;
        let h = raw_h.checked_abs().ok_or("비트맵 크기 오류")?;
        if w <= 0 || h <= 0 || w > 32768 || h > 32768 || w as i64 * h as i64 > 36_000_000 {
            return Err("지원 범위를 벗어난 이미지입니다. 3,600만 픽셀 이하를 선택하세요.".into());
        }
        let planes = read_u16_le(bytes, 12).ok_or_else(header_err)?;
        if planes != 1 {
            return Err("지원하지 않는 클립보드 비트맵 형식입니다.".into());
        }
        let bpp = read_u16_le(bytes, 14).ok_or_else(header_err)?;
        let compression = read_u32_le(bytes, 16).ok_or_else(header_err)?;
        let clr_used = read_u32_le(bytes, 32).ok_or_else(header_err)? as usize;
        if clr_used > 65_536 {
            return Err("지원하지 않는 클립보드 비트맵 형식입니다.".into());
        }
        let (masks, mask_extra) = match (bpp, compression) {
            (24, 0) => (None, 0usize),
            (32, 0) => {
                let a_mask = if header_size >= 56 {
                    read_u32_le(bytes, 52).ok_or_else(header_err)?
                } else {
                    0
                };
                (Some((0x00ff_0000, 0x0000_ff00, 0x0000_00ff, a_mask)), 0)
            }
            (32, 3) => {
                let (off, extra, has_alpha) = if header_size == 40 {
                    (40, 12, false)
                } else if header_size >= 56 {
                    (40, 0, true)
                } else if header_size >= 52 {
                    (40, 0, false)
                } else {
                    return Err("지원하지 않는 비트맵 헤더입니다.".into());
                };
                let r = read_u32_le(bytes, off).ok_or("잘린 클립보드 비트맵입니다.")?;
                let g = read_u32_le(bytes, off + 4).ok_or("잘린 클립보드 비트맵입니다.")?;
                let b = read_u32_le(bytes, off + 8).ok_or("잘린 클립보드 비트맵입니다.")?;
                let a = if has_alpha {
                    read_u32_le(bytes, off + 12).ok_or("잘린 클립보드 비트맵입니다.")?
                } else {
                    0
                };
                (Some((r, g, b, a)), extra)
            }
            (32, 6) => {
                let extra = if header_size == 40 {
                    16
                } else if header_size >= 56 {
                    0
                } else {
                    return Err("지원하지 않는 비트맵 헤더입니다.".into());
                };
                let r = read_u32_le(bytes, 40).ok_or("잘린 클립보드 비트맵입니다.")?;
                let g = read_u32_le(bytes, 44).ok_or("잘린 클립보드 비트맵입니다.")?;
                let b = read_u32_le(bytes, 48).ok_or("잘린 클립보드 비트맵입니다.")?;
                let a = read_u32_le(bytes, 52).ok_or("잘린 클립보드 비트맵입니다.")?;
                (Some((r, g, b, a)), extra)
            }
            _ => return Err("지원하지 않는 클립보드 비트맵 형식입니다.".into()),
        };

        let channels = if let Some((r_mask, g_mask, b_mask, a_mask)) = masks {
            if ((r_mask & g_mask) | (r_mask & b_mask) | (g_mask & b_mask)) != 0 {
                return Err("지원하지 않는 클립보드 비트맵 마스크입니다.".into());
            }
            let rm =
                ChannelMask::new(r_mask).ok_or("지원하지 않는 클립보드 비트맵 마스크입니다.")?;
            let gm =
                ChannelMask::new(g_mask).ok_or("지원하지 않는 클립보드 비트맵 마스크입니다.")?;
            let bm =
                ChannelMask::new(b_mask).ok_or("지원하지 않는 클립보드 비트맵 마스크입니다.")?;
            let am = if a_mask != 0 && (a_mask & (r_mask | g_mask | b_mask)) == 0 {
                ChannelMask::new(a_mask)
            } else {
                None
            };
            Some((rm, gm, bm, am))
        } else {
            None
        };

        let data_offset = header_size
            .checked_add(mask_extra)
            .and_then(|n| n.checked_add(clr_used * 4))
            .ok_or("비트맵 크기 한도 초과")?;
        let stride = ((w as u64 * u64::from(bpp)).div_ceil(32) * 4) as usize;
        let needed = stride
            .checked_mul(h as usize)
            .and_then(|n| n.checked_add(data_offset))
            .ok_or("비트맵 크기 한도 초과")?;
        if bytes.len() < needed {
            return Err("잘린 클립보드 비트맵입니다.".into());
        }

        let mut out = Self::new(w, h, 0xffffff)?;
        let pixel_bytes = &bytes[data_offset..needed];

        if let Some((rm, gm, bm, am)) = channels {
            // Only flatten alpha when the DIB actually carries non-zero alpha values;
            // GDI BitBlt often leaves the alpha byte zeroed in 32-bit V4/V5 headers.
            let active_alpha = am.filter(|alpha_m| {
                let wu = w as usize;
                (0..h as usize).any(|row_idx| {
                    let row = &pixel_bytes[row_idx * stride..row_idx * stride + wu * 4];
                    row.as_chunks::<4>()
                        .0
                        .iter()
                        .any(|&raw| (u32::from_le_bytes(raw) & alpha_m.mask) != 0)
                })
            });
            let std_bgra =
                rm.mask == 0x00ff_0000 && gm.mask == 0x0000_ff00 && bm.mask == 0x0000_00ff;
            for y in 0..h {
                let src_y = if top_down { y } else { h - 1 - y } as usize;
                let row = &pixel_bytes[src_y * stride..src_y * stride + w as usize * 4];
                let dest_row = &mut out.pixels[(y * w) as usize..((y + 1) * w) as usize];
                if let Some(alpha_m) = active_alpha {
                    if std_bgra && alpha_m.mask == 0xff00_0000 {
                        for (dst, &[b, g, r, a]) in dest_row.iter_mut().zip(row.as_chunks::<4>().0)
                        {
                            *dst = flatten_white(r, g, b, a);
                        }
                    } else {
                        for (dst, &raw) in dest_row.iter_mut().zip(row.as_chunks::<4>().0) {
                            let px = u32::from_le_bytes(raw);
                            *dst = flatten_white(
                                rm.extract(px),
                                gm.extract(px),
                                bm.extract(px),
                                alpha_m.extract(px),
                            );
                        }
                    }
                } else if std_bgra {
                    for (dst, &raw) in dest_row.iter_mut().zip(row.as_chunks::<4>().0) {
                        *dst = u32::from_le_bytes(raw) | 0xff000000;
                    }
                } else {
                    for (dst, &raw) in dest_row.iter_mut().zip(row.as_chunks::<4>().0) {
                        let px = u32::from_le_bytes(raw);
                        *dst = 0xff000000
                            | (u32::from(rm.extract(px)) << 16)
                            | (u32::from(gm.extract(px)) << 8)
                            | u32::from(bm.extract(px));
                    }
                }
            }
        } else {
            for y in 0..h {
                let src_y = if top_down { y } else { h - 1 - y } as usize;
                let row = &pixel_bytes[src_y * stride..src_y * stride + w as usize * 3];
                let dest_row = &mut out.pixels[(y * w) as usize..((y + 1) * w) as usize];
                for (dst, &[b, g, r]) in dest_row.iter_mut().zip(row.as_chunks::<3>().0) {
                    *dst = 0xff000000 | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
                }
            }
        }
        Ok(out)
    }
    pub fn png(&self) -> Result<Vec<u8>, String> {
        let cap = ((self.w as usize * self.h as usize) / 4).clamp(65_536, 8 * 1024 * 1024);
        let mut out = Vec::new();
        let _ = out.try_reserve(cap);
        self.write_png(&mut out)?;
        Ok(out)
    }

    /// Stream RGB rows with single-pass `Filter::Up` (`Compression::Fastest`) for 3-5x faster
    /// 4K desktop UI encoding instead of 5-pass adaptive filtering.
    pub fn write_png(&self, out: impl Write) -> Result<(), String> {
        let mut enc = png::Encoder::new(out, self.w as u32, self.h as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_compression(png::Compression::Fastest);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        let mut stream = writer
            .stream_writer_with_size(256 * 1024)
            .map_err(|e| e.to_string())?;
        let mut rgb = vec![0; self.w as usize * 3];
        for row in self.pixels.chunks_exact(self.w as usize) {
            for (dest, p) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(row) {
                dest.copy_from_slice(&p.to_be_bytes()[1..]);
            }
            stream.write_all(&rgb).map_err(|e| e.to_string())?;
        }
        stream.finish().map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())
    }
}

#[inline(always)]
pub fn flatten_white(r: u8, g: u8, b: u8, a: u8) -> u32 {
    if a == 255 {
        return 0xff000000 | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
    }
    let mix = |v: u8| 255 - (255 - u32::from(v)) * u32::from(a) / 255;
    0xff000000 | (mix(r) << 16) | (mix(g) << 8) | mix(b)
}

#[inline(always)]
pub fn luma(rgb: u32) -> u8 {
    let r = (rgb >> 16) & 0xff;
    let g = (rgb >> 8) & 0xff;
    let b = rgb & 0xff;
    ((77 * r + 150 * g + 29 * b) >> 8) as u8
}

#[derive(Clone, Copy)]
struct ChannelMask {
    mask: u32,
    shift: u32,
    max: u32,
}

impl ChannelMask {
    fn new(mask: u32) -> Option<Self> {
        if mask == 0 {
            return None;
        }
        let shift = mask.trailing_zeros();
        let shifted = mask >> shift;
        if !shifted.checked_add(1).is_some_and(|n| (shifted & n) == 0) {
            return None;
        }
        Some(Self {
            mask,
            shift,
            max: shifted,
        })
    }

    #[inline(always)]
    fn extract(self, px: u32) -> u8 {
        let v = (px & self.mask) >> self.shift;
        if self.max == 255 {
            v as u8
        } else {
            ((u64::from(v) * 255 + u64::from(self.max) / 2) / u64::from(self.max)) as u8
        }
    }
}

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(off..off + 2)?.try_into().ok()?,
    ))
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(off..off + 4)?.try_into().ok()?,
    ))
}

fn read_i32_le(bytes: &[u8], off: usize) -> Option<i32> {
    Some(i32::from_le_bytes(
        bytes.get(off..off + 4)?.try_into().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reverse_drag_excludes_other_pixels() {
        let mut img = Image::new(6, 5, 0xff00ff).unwrap();
        img.fill(Area::new(1, 1, 4, 3), 0x123456);
        let rect = Area::span(Point::new(5, 4), Point::new(1, 1));
        let crop = img.crop(rect).unwrap();
        assert_eq!(crop.pixels, vec![0xff123456; 12]);
        assert_eq!(crop.pixel(Point::new(4, 2)), None);
        assert!(img.crop(Area::new(1, 2, 0, 12)).is_none());
    }
    #[test]
    fn scaled_edges() {
        let view = Area::new(-100, 40, 100, 60).fit(200, 80, 1.);
        assert_eq!(view, Area::new(-100, 50, 100, 40));
        assert_eq!(view.map(Point::new(5, 100), 200, 80), Point::new(200, 80));
        assert_eq!(view.map(Point::new(-90, 60), 200, 80), Point::new(20, 20));
        assert_eq!(view.map(Point::new(-200, -44), 200, 80), Point::default());
    }
    #[test]
    fn png_round_trip() {
        let mut pic = Image::new(7, 4, 0x990001).unwrap();
        pic.fill(Area::new(-1, 0, 4, 7), 0xffffff);
        let png = pic.png().unwrap();
        let read = Image::read_png(std::io::Cursor::new(png)).unwrap();
        assert_eq!(pic.pixels, read.pixels);
        assert_eq!(pic.pixel(Point::new(2, 1)), Some(0xffffff));
        assert_eq!(pic.pixel(Point::new(3, 1)), Some(0x990001));
        assert!(Image::new(32000, 31000, 0).is_err());
    }
    #[test]
    fn rejects_truncation_at_header_pixels_and_end_marker() {
        let png = Image::new(42, 38, 0x4488ff).unwrap().png().unwrap();
        for n in [0, 8, 24, png.len() / 2, png.len() - 8] {
            assert!(
                Image::read_png(std::io::Cursor::new(&png[..n])).is_err(),
                "length {n}"
            );
        }
    }
    #[test]
    fn alpha_is_flattened_and_invisible_colors_cannot_return() {
        let mut png = vec![];
        let mut encoder = png::Encoder::new(&mut png, 3, 1);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[1, 2, 3, 0, 0, 0, 0, 128, 20, 50, 70, 255])
            .unwrap();
        writer.finish().unwrap();
        let img = Image::read_png(std::io::Cursor::new(&png)).unwrap();
        assert_eq!(img.pixels, [0xffffffff, 0xff7f7f7f, 0xff143246]);
        let flattened = img.png().unwrap();
        assert_eq!(
            Image::read_png(std::io::Cursor::new(&flattened))
                .unwrap()
                .pixels,
            img.pixels
        );
    }

    fn dib_header(header_size: u32, w: i32, h: i32, bpp: u16, compression: u32) -> Vec<u8> {
        let mut buf = vec![0u8; header_size as usize];
        buf[0..4].copy_from_slice(&header_size.to_le_bytes());
        buf[4..8].copy_from_slice(&w.to_le_bytes());
        buf[8..12].copy_from_slice(&h.to_le_bytes());
        buf[12..14].copy_from_slice(&1u16.to_le_bytes());
        buf[14..16].copy_from_slice(&bpp.to_le_bytes());
        buf[16..20].copy_from_slice(&compression.to_le_bytes());
        buf
    }

    #[test]
    fn read_dib_handles_bitfields_rgba_and_10bit_masks() {
        // 40-byte BITMAPINFOHEADER + BI_BITFIELDS (RGBA byte order)
        let mut rgba = dib_header(40, 2, -1, 32, 3);
        rgba.extend(0x0000_00ffu32.to_le_bytes()); // R
        rgba.extend(0x0000_ff00u32.to_le_bytes()); // G
        rgba.extend(0x00ff_0000u32.to_le_bytes()); // B
        rgba.extend([0x12, 0x34, 0x56, 0x00]); // R=12, G=34, B=56
        rgba.extend([0xaa, 0xbb, 0xcc, 0xff]);
        let img = Image::read_dib(&rgba).unwrap();
        assert_eq!(img.pixels, [0xff123456, 0xffaabbcc]);

        // 10-bit RGB packed via BI_BITFIELDS (R: 30..20, G: 20..10, B: 10..0)
        let mut hdr = dib_header(40, 1, -1, 32, 3);
        hdr.extend(0x3ff0_0000u32.to_le_bytes());
        hdr.extend(0x000f_fc00u32.to_le_bytes());
        hdr.extend(0x0000_03ffu32.to_le_bytes());
        let px = (1023u32 << 20) | (512u32 << 10) | 256u32;
        hdr.extend(px.to_le_bytes());
        let img10 = Image::read_dib(&hdr).unwrap();
        assert_eq!(img10.pixels, [0xffff8040]);

        // BI_ALPHABITFIELDS (compression = 6, 40-byte header + 16-byte RGBA masks) + 1 palette entry
        let mut alpha_bf = dib_header(40, 2, -1, 32, 6);
        alpha_bf[32..36].copy_from_slice(&1u32.to_le_bytes()); // biClrUsed = 1 (4-byte palette)
        alpha_bf.extend(0x0000_00ffu32.to_le_bytes()); // R
        alpha_bf.extend(0x0000_ff00u32.to_le_bytes()); // G
        alpha_bf.extend(0x00ff_0000u32.to_le_bytes()); // B
        alpha_bf.extend(0xff00_0000u32.to_le_bytes()); // A
        alpha_bf.extend([0xde, 0xad, 0xbe, 0xef]); // ignored color table entry
        alpha_bf.extend([10, 20, 30, 0, 10, 20, 30, 255]);
        let img_abf = Image::read_dib(&alpha_bf).unwrap();
        assert_eq!(img_abf.pixels, [0xffffffff, 0xff0a141e]);
    }

    #[test]
    fn read_dib_flattens_v5_alpha_and_preserves_zero_alpha_gdi_bitmaps() {
        // BITMAPV5HEADER (124 bytes) with populated alpha channel -> flatten onto white.
        let mut v5 = dib_header(124, 3, -1, 32, 3);
        v5[40..44].copy_from_slice(&0x00ff_0000u32.to_le_bytes()); // R
        v5[44..48].copy_from_slice(&0x0000_ff00u32.to_le_bytes()); // G
        v5[48..52].copy_from_slice(&0x0000_00ffu32.to_le_bytes()); // B
        v5[52..56].copy_from_slice(&0xff00_0000u32.to_le_bytes()); // A
        // BGRA pixels: transparent hidden RGB, 50% black, opaque color
        v5.extend([3, 2, 1, 0, 0, 0, 0, 128, 70, 50, 20, 255]);
        let img = Image::read_dib(&v5).unwrap();
        assert_eq!(img.pixels, [0xffffffff, 0xff7f7f7f, 0xff143246]);

        // BITMAPV5HEADER where GDI left every alpha byte 0 -> keep opaque pixels.
        let mut gdi_v5 = dib_header(124, 2, -1, 32, 0);
        gdi_v5[52..56].copy_from_slice(&0xff00_0000u32.to_le_bytes());
        gdi_v5.extend([0x33, 0x22, 0x11, 0x00, 0x66, 0x55, 0x44, 0x00]);
        let img_opaque = Image::read_dib(&gdi_v5).unwrap();
        assert_eq!(img_opaque.pixels, [0xff112233, 0xff445566]);
    }

    #[test]
    fn read_dib_handles_24bit_padding_and_rejects_malformed_inputs() {
        // 3x2 bottom-up 24-bit DIB: row bytes = 9 -> padded stride = 12.
        let mut dib24 = dib_header(40, 3, 2, 24, 0);
        // Bottom row (y=1): blue, green, red + 3 pad bytes
        dib24.extend([0xff, 0, 0, 0, 0xff, 0, 0, 0, 0xff, 0, 0, 0]);
        // Top row (y=0): white, black, gray + 3 pad bytes
        dib24.extend([0xff, 0xff, 0xff, 0, 0, 0, 0x80, 0x80, 0x80, 0, 0, 0]);
        let img = Image::read_dib(&dib24).unwrap();
        assert_eq!(
            img.pixels,
            [
                0xffffffff, 0xff000000, 0xff808080, 0xff0000ff, 0xff00ff00, 0xffff0000
            ]
        );

        // Overlapping masks and non-contiguous masks must be rejected cleanly.
        let mut bad_mask = dib_header(40, 1, -1, 32, 3);
        bad_mask.extend(0x00ff_0000u32.to_le_bytes());
        bad_mask.extend(0x00ff_0000u32.to_le_bytes());
        bad_mask.extend(0x0000_00ffu32.to_le_bytes());
        bad_mask.extend([0, 0, 0, 0]);
        assert!(Image::read_dib(&bad_mask).is_err());

        let mut non_contig = dib_header(40, 1, -1, 32, 3);
        non_contig.extend(0x00f0_0f00u32.to_le_bytes());
        non_contig.extend(0x000f_0000u32.to_le_bytes());
        non_contig.extend(0x0000_00ffu32.to_le_bytes());
        non_contig.extend([0, 0, 0, 0]);
        assert!(Image::read_dib(&non_contig).is_err());

        assert!(Image::read_dib(&dib_header(40, 1, i32::MIN, 32, 0)).is_err());
        assert!(Image::read_dib(&dib24[..dib24.len() - 1]).is_err());

        // Regression: r_mask = 0xffff_ffff with g_mask = b_mask = 0 must not overflow shifted + 1.
        let mut full_mask = dib_header(40, 1, -1, 32, 3);
        full_mask.extend(0xffff_ffffu32.to_le_bytes());
        full_mask.extend(0u32.to_le_bytes());
        full_mask.extend(0u32.to_le_bytes());
        full_mask.extend([0, 0, 0, 0]);
        assert!(Image::read_dib(&full_mask).is_err());

        // biPlanes != 1 must be rejected.
        let mut bad_planes = dib24.clone();
        bad_planes[12..14].copy_from_slice(&2u16.to_le_bytes());
        assert!(Image::read_dib(&bad_planes).is_err());
    }

    #[test]
    fn area_clip_and_map_handle_extreme_and_negative_spans() {
        let extreme = Area::new(-2_000_000_000, -10, 2_000_000_500, 50);
        let mon = Area::new(0, 0, 1920, 1080);
        assert_eq!(extreme.clip(mon), Some(Area::new(0, 0, 500, 40)));
        assert_eq!(
            Area::new(10, 10, -5, -3).map(Point::new(0, 0), 100, 100),
            Point::new(0, 0)
        );
    }

    #[test]
    fn read_png_supports_large_images_above_64mib_within_36mp_cap() {
        // 6000x4000 RGB = 72,000,000 bytes (> png crate default 64 MiB limit, <= 36M px cap).
        let img = Image::new(6000, 4000, 0x224466).unwrap();
        let bytes = img.png().unwrap();
        let decoded = Image::read_png(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!((decoded.w, decoded.h), (6000, 4000));
        assert_eq!(decoded.pixels[0], 0xff224466);
        assert_eq!(*decoded.pixels.last().unwrap(), 0xff224466);
    }

    #[test]
    fn fuzz_style_read_dib_never_panics_on_hostile_bytes() {
        let mut seed = 0x517cc1b727220a95u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        // 2,000 deterministic pseudo-random + crafted boundary DIB payloads.
        for i in 0..2000 {
            let len = (next() % 220) as usize;
            let mut buf = vec![0u8; len];
            for b in &mut buf {
                *b = (next() & 0xff) as u8;
            }
            if i % 4 == 0 && len >= 40 {
                let hdr_size = [0u32, 39, 40, 52, 56, 108, 124, u32::MAX][(i / 4) % 8];
                let w = [i32::MIN, -1, 0, 1, 16, 32768, 32769][(i / 4) % 7];
                let h = [i32::MIN, -1, 0, 1, -16, 32768, 32769][(i / 4) % 7];
                let bpp = [0u16, 1, 8, 16, 24, 32, 64][(i / 4) % 7];
                let comp = [0u32, 1, 3, 6, 99][(i / 4) % 5];
                let clr = [0u32, 1, 65536, 65537, u32::MAX][(i / 4) % 5];
                buf[0..4].copy_from_slice(&hdr_size.to_le_bytes());
                buf[4..8].copy_from_slice(&w.to_le_bytes());
                buf[8..12].copy_from_slice(&h.to_le_bytes());
                buf[12..14].copy_from_slice(&1u16.to_le_bytes());
                buf[14..16].copy_from_slice(&bpp.to_le_bytes());
                buf[16..20].copy_from_slice(&comp.to_le_bytes());
                buf[32..36].copy_from_slice(&clr.to_le_bytes());
            }
            let _ = Image::read_dib(&buf);
        }
    }

    #[test]
    fn resample_and_fit_on_bg_preserve_solid_colors_and_letterbox() {
        let src = Image::new(20, 10, 0x336699).unwrap();
        let fitted = src.fit_on_bg(10, 10, 0x14171e).unwrap();
        assert_eq!(fitted.pixel(Point::new(0, 0)), Some(0x14171e));
        assert_eq!(fitted.pixel(Point::new(5, 5)), Some(0x336699));
        let mut up = Image::new(40, 20, 0).unwrap();
        src.resample_into(src.bounds(), &mut up);
        assert!(up.pixels.iter().all(|&p| p == 0xff336699));
    }
}
