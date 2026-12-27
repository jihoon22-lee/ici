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
        let (x, y) = (self.x.max(b.x), self.y.max(b.y));
        let (w, h) = (
            self.right().min(b.right()) - x,
            self.bottom().min(b.bottom()) - y,
        );
        (w > 0 && h > 0).then(|| Self::new(x, y, w, h))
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
            ((n.clamp(0, span) as i64 * size as i64) / span.max(1) as i64) as i32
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
    pub fn read_png(source: impl BufRead + Seek) -> Result<Self, String> {
        let mut decoder = png::Decoder::new(source);
        decoder.set_ignore_text_chunk(true);
        decoder.set_ignore_iccp_chunk(true);
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut decoder = decoder.read_info().map_err(|e| e.to_string())?;
        let info = decoder.info();
        if info.animation_control.is_some() {
            return Err("애니메이션이 없는 PNG를 선택하세요.".into());
        }
        let mut out = Self::new(info.width as i32, info.height as i32, 0)?;
        let size = decoder
            .output_buffer_size()
            .ok_or("메모리 한도를 넘었습니다.")?;
        let mut buf = Vec::new();
        buf.try_reserve_exact(size).map_err(|_| "PNG 메모리 부족")?;
        buf.resize(size, 0);
        let frame = decoder.next_frame(&mut buf).map_err(|e| e.to_string())?;
        decoder.finish().map_err(|e| e.to_string())?;
        if frame.width != out.w as u32 || frame.height != out.h as u32 {
            return Err("정지 PNG를 선택하세요.".into());
        }
        for (dest, p) in out
            .pixels
            .iter_mut()
            .zip(buf.chunks_exact(frame.color_type.samples()))
        {
            let (r, g, b, a) = match *p {
                [v] => (v, v, v, 255),
                [v, a] => (v, v, v, a),
                [r, g, b] => (r, g, b, 255),
                [r, g, b, a] => (r, g, b, a),
                _ => return Err("지원하지 않는 픽셀 형식입니다.".into()),
            };
            // Composite against white. Invisible RGB must never resurface on export.
            let mix = |v: u8| 255 - (255 - u32::from(v)) * u32::from(a) / 255;
            *dest = 0xff000000 | mix(r) << 16 | mix(g) << 8 | mix(b)
        }
        Ok(out)
    }
    pub fn png(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        self.write_png(&mut out)?;
        Ok(out)
    }

    /// Stream RGB rows instead of holding another three bytes per source pixel.
    pub fn write_png(&self, out: impl Write) -> Result<(), String> {
        let mut enc = png::Encoder::new(out, self.w as u32, self.h as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_compression(png::Compression::Fast);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        let mut stream = writer
            .stream_writer_with_size(65536)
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
}
