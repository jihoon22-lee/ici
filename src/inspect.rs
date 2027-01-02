//! Cross-platform multi-mode A/B inspection (split wipe, diff heatmap with
//! connected-component clusters, onion-skin, flicker, opt-in common-area diff,
//! and ±32px auto-alignment) with preview caches.
use crate::{
    align,
    compare::{self, Difference},
    image::{Area, Image},
};
use std::{cell::RefCell, sync::Arc};

pub const INSPECT_BG: u32 = 0x14171e;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InspectMode {
    Split,
    Diff,
    Onion,
    Flicker,
}

pub struct Inspect {
    orig_left: Arc<Image>,
    orig_right: Arc<Image>,
    left: Arc<Image>,
    pub right: Arc<Image>,
    pub right_aligned: Arc<Image>,
    pub left_preview: RefCell<Option<Image>>,
    pub right_preview: RefCell<Option<Image>>,
    pub diff_preview: RefCell<Option<Image>>,
    pub exact: bool,
    /// Opt-in top-left common-area crop comparison when A and B have different sizes.
    pub common_crop: bool,
    pub mode: InspectMode,
    pub horizontal: bool,
    pub split: i32,
    pub onion_alpha: u8,
    pub flicker_b: bool,
    pub offset: (i32, i32),
    pub tolerance: u8,
    pub active_region: Option<usize>,
    diff: Option<(Arc<Image>, Difference)>,
}

impl Inspect {
    pub fn new(orig_left: Arc<Image>, orig_right: Arc<Image>) -> Result<Self, String> {
        let exact = orig_left.bounds() == orig_right.bounds();
        let (left, right) = if exact {
            (orig_left.clone(), orig_right.clone())
        } else {
            let rect = Area::new(0, 0, 1680, 1080).fit(
                orig_left.w.max(orig_right.w),
                orig_left.h.max(orig_right.h),
                1.,
            );
            (
                Arc::new(orig_left.fit_on_bg(rect.w, rect.h, INSPECT_BG)?),
                Arc::new(orig_right.fit_on_bg(rect.w, rect.h, INSPECT_BG)?),
            )
        };
        Ok(Self {
            split: left.w / 2,
            right_aligned: right.clone(),
            orig_left,
            orig_right,
            left,
            right,
            left_preview: RefCell::new(None),
            right_preview: RefCell::new(None),
            diff_preview: RefCell::new(None),
            exact,
            common_crop: false,
            mode: InspectMode::Split,
            horizontal: false,
            onion_alpha: 128,
            flicker_b: false,
            offset: (0, 0),
            active_region: None,
            diff: None,
            tolerance: 0,
        })
    }

    /// Whether exact pixel diff / alignment is enabled (identical size or explicit opt-in common area).
    pub fn can_measure(&self) -> bool {
        self.exact || self.common_crop
    }

    pub fn common_dims(&self) -> (i32, i32) {
        (
            self.orig_left.w.min(self.orig_right.w),
            self.orig_left.h.min(self.orig_right.h),
        )
    }

    pub fn orig_sizes(&self) -> ((i32, i32), (i32, i32)) {
        (
            (self.orig_left.w, self.orig_left.h),
            (self.orig_right.w, self.orig_right.h),
        )
    }

    /// Return the current diff snapshot, computing it lazily when `can_measure()` is true.
    pub fn compute_diff_snapshot(&self) -> Option<Difference> {
        if !self.can_measure() {
            return None;
        }
        if let Some((_, d)) = &self.diff {
            return Some(d.clone());
        }
        compare::highlight_offset(&self.left, &self.right, self.tolerance, self.offset)
            .ok()
            .map(|(_, d)| d)
    }

    /// Explicitly set RGB tolerance (`0 | 8 | 24`), invalidating cached diff.
    pub fn set_tolerance(&mut self, tol: u8) -> Result<(), String> {
        if !matches!(tol, 0 | 8 | 24) {
            return Err("허용차는 0, 8, 24 중 하나여야 합니다.".into());
        }
        if self.tolerance == tol {
            return Ok(());
        }
        self.tolerance = tol;
        self.diff = None;
        self.active_region = None;
        self.diff_preview.borrow_mut().take();
        if self.mode == InspectMode::Diff && self.can_measure() {
            self.set_mode(InspectMode::Diff, false)?;
        }
        Ok(())
    }

    /// Toggle opt-in top-left common-area diff when A and B differ in size.
    pub fn toggle_common_crop(&mut self) -> Result<bool, String> {
        if self.exact {
            return Ok(false);
        }
        let next = !self.common_crop;
        if next {
            let (cw, ch) = self.common_dims();
            let rect = Area::new(0, 0, cw, ch);
            let l = self
                .orig_left
                .crop(rect)
                .ok_or("공통 영역을 만들 수 없습니다.")?;
            let r = self
                .orig_right
                .crop(rect)
                .ok_or("공통 영역을 만들 수 없습니다.")?;
            self.left = Arc::new(l);
            self.right = Arc::new(r);
            self.right_aligned = self.right.clone();
            self.common_crop = true;
            self.offset = (0, 0);
            self.split = self.axis_len() / 2;
            self.diff = None;
            self.active_region = None;
            self.invalidate_previews();
            self.set_mode(InspectMode::Diff, false)?;
        } else {
            let rect = Area::new(0, 0, 1680, 1080).fit(
                self.orig_left.w.max(self.orig_right.w),
                self.orig_left.h.max(self.orig_right.h),
                1.,
            );
            self.left = Arc::new(self.orig_left.fit_on_bg(rect.w, rect.h, INSPECT_BG)?);
            self.right = Arc::new(self.orig_right.fit_on_bg(rect.w, rect.h, INSPECT_BG)?);
            self.right_aligned = self.right.clone();
            self.common_crop = false;
            self.offset = (0, 0);
            self.split = self.axis_len() / 2;
            self.diff = None;
            self.active_region = None;
            self.mode = InspectMode::Split;
            self.invalidate_previews();
        }
        Ok(self.common_crop)
    }

    pub fn invalidate_previews(&self) {
        self.left_preview.borrow_mut().take();
        self.right_preview.borrow_mut().take();
        self.diff_preview.borrow_mut().take();
    }

    pub fn is_diff(&self) -> bool {
        self.mode == InspectMode::Diff
    }

    pub fn is_split(&self) -> bool {
        self.mode == InspectMode::Split
    }

    pub fn diff_info(&self) -> Option<&Difference> {
        self.diff.as_ref().map(|(_, d)| d)
    }

    pub fn diff_bounds(&self) -> Option<Area> {
        self.diff.as_ref().and_then(|(_, d)| d.bounds)
    }

    pub fn diff_regions(&self) -> &[Area] {
        self.diff
            .as_ref()
            .map_or(&[], |(_, d)| d.regions.as_slice())
    }

    pub fn step_region(&mut self, backwards: bool) -> Option<(usize, usize, Area)> {
        let regions = self.diff.as_ref().map(|(_, d)| d.regions.as_slice())?;
        if regions.is_empty() {
            self.active_region = None;
            return None;
        }
        let len = regions.len();
        let next = match self.active_region {
            Some(i) if i < len => {
                if backwards {
                    (i + len - 1) % len
                } else {
                    (i + 1) % len
                }
            }
            _ => {
                if backwards {
                    len - 1
                } else {
                    0
                }
            }
        };
        self.active_region = Some(next);
        Some((next, len, regions[next]))
    }

    pub fn axis_len(&self) -> i32 {
        if self.horizontal {
            self.left.h
        } else {
            self.left.w
        }
    }

    pub fn view(&self) -> Arc<Image> {
        match self.mode {
            InspectMode::Diff => self
                .diff
                .as_ref()
                .map_or_else(|| self.left.clone(), |(img, _)| img.clone()),
            InspectMode::Flicker => {
                if self.flicker_b {
                    self.right_aligned.clone()
                } else {
                    self.left.clone()
                }
            }
            InspectMode::Split | InspectMode::Onion => self.left.clone(),
        }
    }

    pub fn set_mode(&mut self, mode: InspectMode, step_tol: bool) -> Result<(), String> {
        if mode == InspectMode::Diff && !self.can_measure() {
            return Err(
                "크기가 다릅니다. C로 공통 영역 대조를 켜거나 B를 Q로 A 크기에 맞춰 보세요.".into(),
            );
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
                    self.diff = Some((Arc::new(img), delta));
                    self.active_region = None;
                    self.diff_preview.borrow_mut().take();
                    self.tolerance = tolerance;
                }
            }
            InspectMode::Flicker => {
                if self.mode == InspectMode::Flicker {
                    self.flicker_b = !self.flicker_b;
                } else {
                    self.flicker_b = true;
                }
            }
            InspectMode::Split | InspectMode::Onion => {}
        }
        self.mode = mode;
        Ok(())
    }

    pub fn toggle_axis(&mut self) {
        self.horizontal = !self.horizontal;
        self.split = self.axis_len() / 2;
        self.mode = InspectMode::Split;
    }

    pub fn set_onion_alpha(&mut self, alpha: u8) {
        self.onion_alpha = alpha;
        self.mode = InspectMode::Onion;
    }

    pub fn set_offset(&mut self, offset: (i32, i32)) -> Result<(), String> {
        if !self.can_measure() {
            return Err(
                "크기가 같거나 공통 영역 대조 상태에서만 픽셀 정렬을 사용할 수 있습니다.".into(),
            );
        }
        let clamped = (offset.0.clamp(-64, 64), offset.1.clamp(-64, 64));
        if clamped == self.offset {
            return Ok(());
        }
        self.offset = clamped;
        self.right_aligned = Arc::new(compare::shifted(&self.right, clamped, INSPECT_BG)?);
        self.right_preview.borrow_mut().take();
        self.diff_preview.borrow_mut().take();
        self.diff = None;
        self.active_region = None;
        if self.mode == InspectMode::Diff {
            self.set_mode(InspectMode::Diff, false)?;
        }
        Ok(())
    }

    pub fn reset_offset(&mut self) -> Result<(), String> {
        self.set_offset((0, 0))
    }

    pub fn nudge_offset(&mut self, dx: i32, dy: i32) -> Result<(), String> {
        self.set_offset((self.offset.0 + dx, self.offset.1 + dy))
    }

    /// Expanded ±32px multi-scale alignment (handles taller headers/margins).
    pub fn auto_align(&mut self) -> Result<(i32, i32), String> {
        if !self.can_measure() {
            return Err(
                "크기가 같거나 공통 영역 대조 상태에서만 자동 맞춤을 사용할 수 있습니다.".into(),
            );
        }
        let off = align::auto_align(&self.left, &self.right, 32);
        self.set_offset(off)?;
        Ok(off)
    }

    pub fn output(&self) -> Result<Image, String> {
        match self.mode {
            InspectMode::Split => compare::wipe_oriented(
                &self.left,
                &self.right,
                self.split,
                self.horizontal,
                self.offset,
            ),
            InspectMode::Onion => {
                compare::blend(&self.left, &self.right, self.onion_alpha, self.offset)
            }
            _ => Ok((*self.view()).clone()),
        }
    }

    /// Structured quantitative text summary for `Shift+C` (never fabricates `%` on unaligned sizes).
    pub fn summary_text(&self) -> String {
        if !self.can_measure() {
            return format!(
                "A ({}×{} px) vs B ({}×{} px) — 크기가 달라 픽셀 차이율은 계산하지 않았습니다.",
                self.orig_left.w, self.orig_left.h, self.orig_right.w, self.orig_right.h
            );
        }
        let scope = if self.common_crop {
            format!(
                "공통 영역(좌상단 {}×{} px, 원본 A {}×{} / B {}×{})",
                self.left.w,
                self.left.h,
                self.orig_left.w,
                self.orig_left.h,
                self.orig_right.w,
                self.orig_right.h
            )
        } else {
            format!("{}×{} px", self.left.w, self.left.h)
        };
        let align_note = if self.offset != (0, 0) {
            format!(", 정렬 ({:+}, {:+}) px", self.offset.0, self.offset.1)
        } else {
            String::new()
        };
        let delta_owned;
        let delta = if let Some((_, d)) = &self.diff {
            d
        } else if let Ok((_, d)) =
            compare::highlight_offset(&self.left, &self.right, self.tolerance, self.offset)
        {
            delta_owned = d;
            &delta_owned
        } else {
            return format!("A/B 대조 ({scope}{align_note})");
        };
        let pct = if delta.changed != 0 && delta.percent() < 0.01 {
            "<0.01%".to_string()
        } else {
            format!("{:.2}%", delta.percent())
        };
        let clusters = if delta.regions.is_empty() {
            "변경 영역 없음".to_string()
        } else {
            format!("변경 영역 {}곳", delta.regions.len())
        };
        format!(
            "A/B 대조 ({scope}{align_note}) · RGB 허용차 {} · 변경 {} px ({pct}) · {clusters}",
            self.tolerance,
            format_thousands(delta.changed)
        )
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
        let crop_note = if self.common_crop {
            format!("공통 {}×{}  ·  ", self.left.w, self.left.h)
        } else {
            String::new()
        };
        match self.mode {
            InspectMode::Diff => {
                if let Some((_, delta)) = &self.diff {
                    let region = if delta.regions.len() > 1 {
                        let cur = self.active_region.map_or(0, |i| i + 1);
                        if cur > 0 {
                            format!("영역 {cur}/{} (Tab 이동)", delta.regions.len())
                        } else {
                            format!("영역 {}곳 (Tab 이동)", delta.regions.len())
                        }
                    } else {
                        delta.bounds.map_or_else(
                            || "같음".to_string(),
                            |r| format!("범위 {} × {} px", r.w, r.h),
                        )
                    };
                    let percent = if delta.changed != 0 && delta.percent() < 0.01 {
                        "<0.01%".to_string()
                    } else {
                        format!("{:.2}%", delta.percent())
                    };
                    return format!(
                        "{crop_note}허용차 {}    ·    달라진 곳 {} px ({percent})    ·    {region}{offset_note}",
                        self.tolerance,
                        format_thousands(delta.changed)
                    );
                }
                String::new()
            }
            InspectMode::Onion => {
                let pct = (u32::from(self.onion_alpha) * 100 + 127) / 255;
                format!(
                    "{crop_note}겹쳐 보기  B {pct}%    ·    드래그 또는 ← → 투명도    ·    휠 확대{offset_note}"
                )
            }
            InspectMode::Flicker => {
                let showing = if self.flicker_b {
                    "B 참고 화면"
                } else {
                    "A 대상 화면"
                };
                format!(
                    "{crop_note}번갈아 보기: {showing}    ·    클릭 · Space · F 전환    ·    휠 확대{offset_note}"
                )
            }
            InspectMode::Split => {
                let sides = if self.horizontal {
                    "위 A / 아래 B"
                } else {
                    "왼쪽 A / 오른쪽 B"
                };
                let mode = if self.can_measure() {
                    "D 차이  ·  G 자동 맞춤(±32px)  ·  Shift+C 요약 복사"
                } else {
                    "크기가 달라 가운데 정렬 · C 공통 영역 대조 켜기"
                };
                format!("{crop_note}{sides}    ·    드래그 또는 ← →    ·    {mode}{offset_note}")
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

pub fn format_thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_and_inexact_inspect_modes_and_alignment_work_cross_platform() {
        let mut a = Image::new(200, 160, 0xf0f0f0).unwrap();
        a.fill(Area::new(60, 50, 40, 30), 0x223344);
        let mut b = Image::new(200, 160, 0xf0f0f0).unwrap();
        // Shifted by (-24, 18) -> tests expanded ±32px alignment!
        b.fill(Area::new(36, 68, 40, 30), 0x223344);
        let mut view = Inspect::new(Arc::new(a), Arc::new(b)).unwrap();
        assert!(view.exact);
        assert_eq!(view.auto_align().unwrap(), (24, -18));
        view.set_mode(InspectMode::Diff, false).unwrap();
        assert_eq!(view.diff_info().unwrap().changed, 0);
        view.reset_offset().unwrap();
        assert!(view.diff_info().unwrap().changed > 0);
        assert!(view.step_region(false).is_some());
        assert!(view.summary_text().contains("RGB 허용차 0"));
        view.set_mode(InspectMode::Onion, false).unwrap();
        assert_eq!(view.output().unwrap().bounds(), Area::new(0, 0, 200, 160));
        view.set_mode(InspectMode::Flicker, false).unwrap();
        assert!(view.flicker_b);
        view.set_mode(InspectMode::Flicker, false).unwrap();
        assert!(!view.flicker_b);

        // Inexact sizes default to honest preview (no %), with explicit opt-in common-area diff.
        let small = Arc::new(Image::new(40, 20, 0x112233).unwrap());
        let big = Arc::new(Image::new(80, 40, 0x445566).unwrap());
        let mut inexact = Inspect::new(small, big).unwrap();
        assert!(!inexact.exact);
        assert!(!inexact.can_measure());
        assert!(inexact.set_mode(InspectMode::Diff, false).is_err());
        assert!(!inexact.summary_text().contains('%'));
        assert!(inexact.toggle_common_crop().unwrap());
        assert!(inexact.can_measure());
        assert!(inexact.is_diff());
        assert_eq!(inexact.diff_info().unwrap().changed, 800);
        assert!(inexact.summary_text().contains("공통 영역"));
        assert!(!inexact.toggle_common_crop().unwrap());
        assert!(!inexact.can_measure());
        assert_eq!(format_thousands(61123), "61,123");
    }
}
