//! Wipe comparison keeps both display-sized bitmaps while dragging.
//! Original dimensions are required for any quantitative measurement.
use super::draw::{BG, Surface};
use ici::{
    compare::{self, Difference},
    image::{Area, Image},
};
use std::{cell::OnceCell, rc::Rc};

pub struct Inspect {
    left: Rc<Image>,
    pub right: Rc<Image>,
    pub right_preview: OnceCell<Image>,
    pub exact: bool,
    pub split: i32,
    pub tolerance: u8,
    diff: Option<(Rc<Image>, Difference)>,
    pub highlights: bool,
}

impl Inspect {
    pub fn new(mut left: Rc<Image>, mut right: Rc<Image>) -> Result<Self, String> {
        let exact = left.bounds() == right.bounds();
        if !exact {
            let rect =
                Area::new(0, 0, 1680, 1080).fit(left.w.max(right.w), left.h.max(right.h), 1.);
            let canvas = |src: &Image| -> Result<Rc<Image>, String> {
                let buffer = Surface::new(rect.w, rect.h).ok_or("비교 이미지 메모리 부족")?;
                let area = Area::new(0, 0, rect.w, rect.h);
                buffer.rect(area, BG, 0);
                buffer.blit(src, area.fit(src.w, src.h, 1.));
                Ok(Rc::new(buffer.image()?))
            };
            left = canvas(&left)?;
            right = canvas(&right)?;
        }
        Ok(Self {
            split: left.w / 2,
            left,
            right,
            exact,
            highlights: false,
            diff: None,
            tolerance: 0,
            right_preview: OnceCell::new(),
        })
    }
    pub fn view(&self) -> Rc<Image> {
        if self.highlights
            && let Some((img, _)) = &self.diff
        {
            return img.clone();
        }
        self.left.clone()
    }
    pub fn update(&mut self, highlights: bool, step: bool) -> Result<(), String> {
        if highlights && !self.exact {
            return Err("크기가 다릅니다. B를 선택할 때 Q로 A의 크기에 맞춰 보세요.".into());
        }
        if highlights && (step || self.diff.is_none()) {
            let tolerance = if step {
                match self.tolerance {
                    0 => 8,
                    8 => 24,
                    _ => 0,
                }
            } else {
                self.tolerance
            };
            let (img, delta) = compare::highlight(&self.left, &self.right, tolerance)?;
            self.diff = Some((Rc::new(img), delta));
            self.tolerance = tolerance;
        }
        self.highlights = highlights;
        Ok(())
    }
    pub fn output(&self) -> Result<Image, String> {
        compare::wipe(&self.left, &self.right, self.split)
    }
    pub fn caption(&self) -> String {
        if self.highlights
            && let Some((_, delta)) = self.diff
        {
            let region = delta.bounds.map_or_else(
                || "같음".to_string(),
                |r| format!("범위 {} × {} px", r.w, r.h),
            );
            let percent = if delta.changed != 0 && delta.percent() < 0.01 {
                "<0.01%".to_string()
            } else {
                format!("{:.2}%", delta.percent())
            };
            return format!(
                "RGB 허용차 {}    ·    달라진 곳 {} px  ({percent})    ·    {region}",
                self.tolerance, delta.changed
            );
        }
        let mode = if self.exact {
            "Space 차이 강조"
        } else {
            "크기가 달라 가운데 정렬한 미리보기입니다"
        };
        format!("왼쪽 A   /   오른쪽 B    ·    드래그 또는 ← →    ·    {mode}")
    }
    pub fn position(&mut self, x: i32) {
        self.split = x.clamp(0, self.left.w);
    }
    pub fn boundary(&self, view: Area) -> i32 {
        view.x
            + ((self.split as i64 * view.w as i64 + self.left.w as i64 / 2) / self.left.w as i64)
                as i32
    }
}
