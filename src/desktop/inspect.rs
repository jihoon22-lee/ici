//! Multi-mode A/B inspection (split wipe, diff heatmap, onion-skin, flicker)
//! with ±16px auto-alignment and zoom-aware preview caching.
use super::draw::{BG, Surface};
use ici::{
    align,
    compare::{self, Difference},
    image::{Area, Image},
};
use std::{cell::OnceCell, rc::Rc};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InspectMode {
    Split,
    Diff,
    Onion,
    Flicker,
}

pub struct Inspect {
    left: Rc<Image>,
    pub right: Rc<Image>,
    pub right_aligned: Rc<Image>,
    pub right_preview: OnceCell<Image>,
    pub exact: bool,
    pub mode: InspectMode,
    pub horizontal: bool,
    pub split: i32,
    pub onion_alpha: u8,
    pub flicker_b: bool,
    pub offset: (i32, i32),
    pub tolerance: u8,
    diff: Option<(Rc<Image>, Difference)>,
    onion_cache: Option<Rc<Image>>,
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
            right_aligned: right.clone(),
            left,
            right,
            exact,
            mode: InspectMode::Split,
            horizontal: false,
            onion_alpha: 128,
            flicker_b: false,
            offset: (0, 0),
            diff: None,
            onion_cache: None,
            tolerance: 0,
            right_preview: OnceCell::new(),
        })
    }

    pub fn is_diff(&self) -> bool {
        self.mode == InspectMode::Diff
    }

    pub fn is_split(&self) -> bool {
        self.mode == InspectMode::Split
    }

    pub fn diff_bounds(&self) -> Option<Area> {
        self.diff.as_ref().and_then(|(_, d)| d.bounds)
    }

    pub fn axis_len(&self) -> i32 {
        if self.horizontal {
            self.left.h
        } else {
            self.left.w
        }
    }

    pub fn view(&self) -> Rc<Image> {
        match self.mode {
            InspectMode::Diff => self
                .diff
                .as_ref()
                .map_or_else(|| self.left.clone(), |(img, _)| img.clone()),
            InspectMode::Onion => self
                .onion_cache
                .as_ref()
                .cloned()
                .unwrap_or_else(|| self.left.clone()),
            InspectMode::Flicker => {
                if self.flicker_b {
                    self.right_aligned.clone()
                } else {
                    self.left.clone()
                }
            }
            InspectMode::Split => self.left.clone(),
        }
    }

    pub fn set_mode(&mut self, mode: InspectMode, step_tol: bool) -> Result<(), String> {
        if mode == InspectMode::Diff && !self.exact {
            return Err("크기가 다릅니다. B를 선택할 때 Q로 A의 크기에 맞춰 보세요.".into());
        }
        match mode {
            InspectMode::Diff => {
                if step_tol || self.diff.is_none() {
                    let tolerance = if step_tol {
                        match self.tolerance {
                            0 => 8,
                            8 => 24,
                            _ => 0,
                        }
                    } else {
                        self.tolerance
                    };
                    let (img, delta) =
                        compare::highlight_offset(&self.left, &self.right, tolerance, self.offset)?;
                    self.diff = Some((Rc::new(img), delta));
                    self.tolerance = tolerance;
                }
            }
            InspectMode::Onion => {
                if self.onion_cache.is_none() {
                    let img =
                        compare::blend(&self.left, &self.right, self.onion_alpha, self.offset)?;
                    self.onion_cache = Some(Rc::new(img));
                }
            }
            InspectMode::Flicker => {
                if self.mode == InspectMode::Flicker {
                    self.flicker_b = !self.flicker_b;
                } else {
                    self.flicker_b = true;
                }
            }
            InspectMode::Split => {}
        }
        self.mode = mode;
        Ok(())
    }

    pub fn toggle_axis(&mut self) {
        self.horizontal = !self.horizontal;
        self.split = self.axis_len() / 2;
        self.mode = InspectMode::Split;
    }

    pub fn set_onion_alpha(&mut self, alpha: u8) -> Result<(), String> {
        self.onion_alpha = alpha;
        let img = compare::blend(&self.left, &self.right, self.onion_alpha, self.offset)?;
        self.onion_cache = Some(Rc::new(img));
        self.mode = InspectMode::Onion;
        Ok(())
    }

    pub fn set_offset(&mut self, offset: (i32, i32)) -> Result<(), String> {
        if !self.exact {
            return Err("크기가 같은 두 화면에서만 픽셀 정렬을 사용할 수 있습니다.".into());
        }
        let clamped = (offset.0.clamp(-64, 64), offset.1.clamp(-64, 64));
        if clamped == self.offset {
            return Ok(());
        }
        self.offset = clamped;
        self.right_aligned = Rc::new(compare::shifted(&self.right, clamped, BG)?);
        self.right_preview.take();
        self.diff = None;
        self.onion_cache = None;
        let current = self.mode;
        if matches!(current, InspectMode::Diff | InspectMode::Onion) {
            self.set_mode(current, false)?;
        }
        Ok(())
    }

    pub fn nudge_offset(&mut self, dx: i32, dy: i32) -> Result<(), String> {
        self.set_offset((self.offset.0 + dx, self.offset.1 + dy))
    }

    pub fn auto_align(&mut self) -> Result<(i32, i32), String> {
        if !self.exact {
            return Err("크기가 같은 두 화면에서만 자동 맞춤을 사용할 수 있습니다.".into());
        }
        let off = align::auto_align(&self.left, &self.right, 16);
        self.set_offset(off)?;
        Ok(off)
    }

    pub fn output(&self) -> Result<Image, String> {
        if self.mode == InspectMode::Split {
            compare::wipe_oriented(
                &self.left,
                &self.right,
                self.split,
                self.horizontal,
                self.offset,
            )
        } else {
            Ok((*self.view()).clone())
        }
    }

    pub fn caption(&self) -> String {
        let offset_note = if self.offset != (0, 0) {
            format!(
                "    ·    정렬 ({:+}, {:+}) px",
                self.offset.0, self.offset.1
            )
        } else {
            String::new()
        };
        match self.mode {
            InspectMode::Diff => {
                if let Some((_, delta)) = self.diff {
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
                        "RGB 허용차 {}    ·    달라진 곳 {} px  ({percent})    ·    {region}{offset_note}",
                        self.tolerance, delta.changed
                    );
                }
                String::new()
            }
            InspectMode::Onion => {
                let pct = (u32::from(self.onion_alpha) * 100 + 127) / 255;
                format!(
                    "겹쳐 보기  B {pct}%    ·    드래그 또는 ← → 투명도    ·    휠 확대{offset_note}"
                )
            }
            InspectMode::Flicker => {
                let showing = if self.flicker_b {
                    "B 참고 화면"
                } else {
                    "A 대상 화면"
                };
                format!(
                    "번갈아 보기: {showing}    ·    클릭 · Space · F로 전환    ·    휠 확대{offset_note}"
                )
            }
            InspectMode::Split => {
                let sides = if self.horizontal {
                    "위 A / 아래 B"
                } else {
                    "왼쪽 A / 오른쪽 B"
                };
                let mode = if self.exact {
                    "Space 차이 강조  ·  G 자동 맞춤  ·  Alt+방향키 1px 정렬"
                } else {
                    "크기가 달라 가운데 정렬한 미리보기입니다"
                };
                format!("{sides}    ·    드래그 또는 ← →    ·    {mode}{offset_note}")
            }
        }
    }

    pub fn position(&mut self, pos: i32) {
        self.split = pos.clamp(0, self.axis_len());
    }

    /// Map `split` through the current zoom `source` rectangle onto `view`.
    pub fn boundary(&self, view: Area, source: Area) -> Option<i32> {
        if self.horizontal {
            if self.split < source.y || self.split > source.bottom() {
                return None;
            }
            let rel = self.split - source.y;
            Some(
                view.y
                    + ((rel as i64 * view.h as i64 + source.h as i64 / 2) / source.h.max(1) as i64)
                        as i32,
            )
        } else {
            if self.split < source.x || self.split > source.right() {
                return None;
            }
            let rel = self.split - source.x;
            Some(
                view.x
                    + ((rel as i64 * view.w as i64 + source.w as i64 / 2) / source.w.max(1) as i64)
                        as i32,
            )
        }
    }
}
