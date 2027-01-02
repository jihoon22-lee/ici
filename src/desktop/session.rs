use super::draw::{card_with_layout, card_with_options, recommend_vertical, thumbnail};
use ici::{
    canvas::Icon,
    edit::{Handle, Intent, Mark, Shot, Tool},
    image::{Area, Image, Point},
    inspect::{Inspect, InspectMode},
    marks::Ink,
};
use std::{
    cell::{Cell, OnceCell, RefCell},
    sync::Arc,
};
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Hidden,
    Select,
    Edit,
    Pair,
    Inspect,
    Ocr,
    Note,
    Callout,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Copy,
    Save,
    Pin,
    Color,
    Ocr,
    OcrAuto,
    OcrLang(usize),
    Format(usize),
    Boost,
    Mark(Tool),
    Undo,
    Redo,
    InkColor,
    Weight,
    Reference,
    Accept,
    Note,
    Back,
    Preset(Intent),
    Swap,
    PairLayout,
    Inspect,
    Split,
    SplitAxis,
    Onion,
    Flicker,
    AutoAlign,
    Highlight,
    Tolerance,
    CommonCrop,
    Text,
    ZoomCycle,
    ExportIdkClip,
    PublishMcp,
    CodeBlock,
    AiRefine,
    Help,
    Close,
}

#[derive(Clone, Copy)]
pub struct Button {
    pub area: Area,
    pub label: &'static str,
    pub shortcut: &'static str,
    pub icon: Option<Icon>,
    pub action: Action,
}
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Quick {
    #[default]
    Edit,
    Copy,
    Text,
    Pin,
}
impl Quick {
    pub fn next(self) -> Self {
        match self {
            Self::Edit => Self::Copy,
            Self::Copy => Self::Text,
            Self::Text => Self::Pin,
            Self::Pin => Self::Edit,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Edit => "편집",
            Self::Copy => "즉시 복사",
            Self::Text => "글자 읽기",
            Self::Pin => "즉시 고정",
        }
    }
    pub fn action(self) -> Option<Action> {
        match self {
            Self::Edit => None,
            Self::Copy => Some(Action::Copy),
            Self::Text => Some(Action::Ocr),
            Self::Pin => Some(Action::Pin),
        }
    }
}
pub struct Session {
    pub page: Page,
    pub input: Option<Image>,
    pub shots: Vec<Shot>,
    pub active_idx: usize,
    pub editing_from_pair: bool,
    pub monitor_count: usize,
    pub preview: Option<Arc<Image>>,
    pub ocr_format: usize,
    pub ocr_drafts: [String; 4],
    pub ocr_originals: [String; 4],
    pub ocr_words: Vec<ici::ocr::Word>,
    pub ocr_selected_word: Option<usize>,
    pub ocr_drag_rect: Option<Area>,
    pub ocr_langs: Vec<(String, String)>,
    pub language: String,
    pub quick: Quick,
    pub lens: bool,
    pub zoom: super::zoom::Zoom,
    pub match_size: bool,
    pub windows: Vec<Area>,
    pub snap_mode: ici::uia::SnapMode,
    /// Ephemeral Stage-1 UIA snapshot (metadata only). ALWAYS discarded alongside `input = None`.
    pub uia_snapshot: Option<ici::uia::UiaSnapshot>,
    pub last_uia_hwnd: isize,
    pub same_rect: Option<Area>,
    pub last_crop: Option<Area>,
    pub inspect: Option<Inspect>,
    pub shade: OnceCell<super::draw::Surface>,
    pub scaled: RefCell<Option<Image>>,
    pub scaled_dirty: Cell<bool>,
    pub drag_buf: RefCell<Option<Image>>,
    pub ink: Ink,
    pub references: Option<(Image, Image)>,
    pub pair_vertical: Option<bool>,
    pub tool: Tool,
    pub mask_match_bg: bool,
    pub highlight_spotlight: bool,
    pub shift_held: bool,
    pub alt_held: bool,
    pub move_origin: Option<Point>,
    pub active_handle: Option<Handle>,
    pub callout_at: Option<Point>,
    pub callout_tail: Option<Point>,
    pub editing_callout_idx: Option<usize>,
    pub intent: Intent,
    pub cursor: Point,
    pub down: Option<Point>,
    pub buttons: Vec<Button>,
    pub docks: Vec<Area>,
    pub view: Area,
    pub hint: String,
    pub toast: Option<(String, bool)>,
    pub swatch: Option<u32>,
    pub show_help: bool,
    pub focused_btn: Option<usize>,
    pub select_chips: [(Area, Quick); 4],
    pub redact_chips: Cell<Option<(Area, Area)>>,
    pub ocr_loading: bool,
    pub ocr_boosted: bool,
    pub ocr_source_label: &'static str,
    pub mcp_banner: Option<String>,
    pub ai_configured: bool,
    pub entry: Area,
    pub entry_frame: Area,
    pub scale: f64,
    pub screen: Area,
}
impl Default for Session {
    fn default() -> Self {
        Self {
            page: Page::Hidden,
            input: None,
            shots: vec![],
            active_idx: 0,
            editing_from_pair: false,
            monitor_count: 1,
            preview: None,
            ocr_drafts: Default::default(),
            ocr_originals: Default::default(),
            ocr_words: vec![],
            ocr_selected_word: None,
            ocr_drag_rect: None,
            ocr_langs: vec![
                ("ko".into(), "한국어".into()),
                ("en-US".into(), "English".into()),
            ],
            ocr_format: 0,
            language: String::new(),
            quick: Quick::Edit,
            lens: false,
            zoom: Default::default(),
            match_size: false,
            windows: vec![],
            snap_mode: ici::uia::SnapMode::Off,
            uia_snapshot: None,
            last_uia_hwnd: 0,
            same_rect: None,
            last_crop: None,
            inspect: None,
            shade: OnceCell::new(),
            scaled: RefCell::new(None),
            scaled_dirty: Cell::new(true),
            drag_buf: RefCell::new(None),
            ink: Ink::default(),
            references: None,
            pair_vertical: None,
            tool: Tool::Arrow,
            mask_match_bg: false,
            highlight_spotlight: false,
            shift_held: false,
            alt_held: false,
            move_origin: None,
            active_handle: None,
            callout_at: None,
            callout_tail: None,
            editing_callout_idx: None,
            intent: Intent::default(),
            cursor: Point::default(),
            down: None,
            buttons: vec![],
            docks: vec![],
            view: Area::default(),
            hint: String::new(),
            toast: None,
            swatch: None,
            show_help: false,
            focused_btn: None,
            select_chips: [
                (Area::default(), Quick::Edit),
                (Area::default(), Quick::Copy),
                (Area::default(), Quick::Text),
                (Area::default(), Quick::Pin),
            ],
            redact_chips: Cell::new(None),
            ocr_loading: false,
            ocr_boosted: false,
            ocr_source_label: "",
            mcp_banner: None,
            ai_configured: false,
            entry: Area::default(),
            entry_frame: Area::default(),
            scale: 1.,
            screen: Area::default(),
        }
    }
}
impl Session {
    pub fn compute_scale(screen: Area, dpi: u32) -> f64 {
        (dpi as f64 / 96.)
            .min(screen.w as f64 / 700.)
            .min(screen.h as f64 / 480.)
            .max(0.5)
    }
    pub fn save_prefix(&self) -> &'static str {
        match self.page {
            Page::Pair => "ici-pair",
            Page::Inspect => "ici-diff",
            _ => "ici",
        }
    }
    pub fn px(&self, n: i32) -> i32 {
        (n as f64 * self.scale).round() as i32
    }
    pub fn pending(&self) -> bool {
        self.page == Page::Hidden && !self.shots.is_empty()
    }
    pub fn active_shot(&self) -> Option<&Shot> {
        if self.shots.is_empty() {
            return None;
        }
        let idx = self.active_idx.min(self.shots.len() - 1);
        self.shots.get(idx)
    }
    pub fn active_shot_mut(&mut self) -> Option<&mut Shot> {
        if self.shots.is_empty() {
            return None;
        }
        let idx = self.active_idx.min(self.shots.len() - 1);
        self.shots.get_mut(idx)
    }
    /// Safely drop any shared `preview` handle before mutating the active `Shot`
    /// so `Arc::get_mut` can update pixels in-place without cloning 4K buffers.
    pub fn mutate_active_shot<R>(&mut self, f: impl FnOnce(&mut Shot) -> R) -> Option<R> {
        self.preview.take();
        self.active_shot_mut().map(f)
    }
    pub fn edit_shot(&mut self, idx: usize, from_pair: bool) -> Result<(), String> {
        if idx >= self.shots.len() {
            return Ok(());
        }
        self.active_idx = idx;
        self.editing_from_pair = from_pair;
        self.references = None;
        self.show(Page::Edit)
    }
    pub fn invalidate_scaled(&self) {
        self.scaled_dirty.set(true);
    }
    pub fn begin(&mut self, img: Image, screen: Area, dpi: u32) {
        self.references = None;
        self.scaled.borrow_mut().take();
        self.scaled_dirty.set(true);
        self.drag_buf.borrow_mut().take();
        self.shade.take();
        self.quick = Quick::Edit;
        self.lens = false;
        self.zoom = Default::default();
        self.match_size = false;
        self.windows.clear();
        self.snap_mode = ici::uia::SnapMode::Off;
        self.uia_snapshot = None;
        self.last_uia_hwnd = 0;
        self.same_rect = None;
        self.inspect = None;
        self.cursor = Point::new(screen.w / 2, screen.h / 2);
        self.input = Some(img);
        self.down = None;
        self.scale = Self::compute_scale(screen, dpi);
        self.screen = screen;
        self.page = Page::Select;
        self.hint.clear();
        self.toast = None;
        self.swatch = None;
        self.show_help = false;
        self.focused_btn = None;
        self.layout()
    }
    pub fn nudge(&mut self, dx: i32, dy: i32) {
        self.lens = true;
        let end = i32::from(self.down.is_none() || self.match_size);
        let max_x = (self.view.right() - end).max(self.view.x);
        let max_y = (self.view.bottom() - end).max(self.view.y);
        self.cursor.x = (self.cursor.x + dx).clamp(self.view.x, max_x);
        self.cursor.y = (self.cursor.y + dy).clamp(self.view.y, max_y);
    }
    pub fn hovered_snap(&self) -> Option<(Area, Option<&'static str>)> {
        if self.page != Page::Select
            || self.snap_mode == ici::uia::SnapMode::Off
            || self.down.is_some()
            || self.match_size
        {
            return None;
        }
        let img = self.input.as_ref()?;
        if !self.view.contains(self.cursor) {
            return None;
        }
        let pt = self.view.map(self.cursor, img.w, img.h);
        if self.snap_mode == ici::uia::SnapMode::Element
            && let Some(el) = self
                .uia_snapshot
                .as_ref()
                .and_then(|u| u.hit_test(pt.x, pt.y))
            && el.bounds.w < img.w.max(1)
        {
            return Some((el.bounds, Some(el.kind.pill_label())));
        }
        self.windows
            .iter()
            .copied()
            .find(|w| w.contains(pt))
            .map(|r| (r, None))
    }
    pub fn hovered_window(&self) -> Option<Area> {
        self.hovered_snap().map(|(area, _)| area)
    }
    pub fn selection(&self) -> Option<Area> {
        let img = self.input.as_ref()?;
        let map = |p| self.view.map(p, img.w, img.h);
        if self.match_size {
            let (w, h) = self.shots.first()?.size();
            if w > img.w || h > img.h {
                return None;
            }
            let p = map(self.cursor);
            return Some(Area::new(
                (p.x - w / 2).clamp(0, img.w - w),
                (p.y - h / 2).clamp(0, img.h - h),
                w,
                h,
            ));
        }
        let a = map(self.down?);
        let mut b = map(self.cursor);
        if self.shift_held {
            let side = (b.x - a.x).abs().max((b.y - a.y).abs());
            b = Point::new(
                (a.x + if b.x >= a.x { side } else { -side }).clamp(0, img.w),
                (a.y + if b.y >= a.y { side } else { -side }).clamp(0, img.h),
            );
        }
        Area::span(a, b).clip(img.bounds())
    }
    pub fn select_same_rect(&mut self) -> Result<bool, String> {
        let Some(rect) = self.same_rect else {
            return Ok(false);
        };
        let Some(shot) = self.input.as_ref().and_then(|img| img.crop(rect)) else {
            return Ok(false);
        };
        self.last_uia_hwnd = self.uia_snapshot.as_ref().map_or(0, |u| u.source_hwnd);
        self.input = None;
        self.uia_snapshot = None;
        self.down = None;
        self.last_crop = Some(rect);
        self.shots.push(Shot::new(shot));
        self.active_idx = self.shots.len() - 1;
        self.editing_from_pair = false;
        self.tool = Tool::Arrow;
        self.show(Page::Edit)?;
        Ok(true)
    }
    pub fn toggle_size(&mut self) {
        if self.shots.is_empty() || self.down.is_some() {
            return;
        }
        self.match_size = !self.match_size;
        self.hint.clear();
        if self.match_size && self.selection().is_none() {
            self.match_size = false;
            self.hint = "A가 이 화면보다 큽니다. B를 직접 드래그하세요.".into();
        }
    }
    pub fn recommended_pair_vertical(&self) -> bool {
        if let Some((a, b)) = &self.references {
            return recommend_vertical(a, b);
        }
        if let [a, b] = self.shots.as_slice() {
            return recommend_vertical(&a.visible(), &b.visible());
        }
        false
    }
    pub fn is_pair_vertical(&self) -> bool {
        self.pair_vertical
            .unwrap_or_else(|| self.recommended_pair_vertical())
    }
    pub fn move_split(&mut self) {
        if let Some(state) = &mut self.inspect {
            match state.mode {
                InspectMode::Split => {
                    let mapped = self.zoom.map(self.view, state.right.bounds(), self.cursor);
                    state.position(if state.horizontal { mapped.y } else { mapped.x });
                }
                InspectMode::Onion => {
                    let frac = ((self.cursor.x - self.view.x).clamp(0, self.view.w) as i64 * 255)
                        / self.view.w.max(1) as i64;
                    state.set_onion_alpha(frac as u8);
                }
                _ => {}
            }
        }
    }
    pub fn inspect_set_mode(&mut self, mode: InspectMode, step_tol: bool) {
        if let Some(view) = &mut self.inspect {
            if let Err(e) = view.set_mode(mode, step_tol) {
                self.hint = e;
                return;
            }
            self.hint.clear();
            self.preview = Some(view.view());
            self.invalidate_scaled();
        }
    }
    pub fn inspect_mode(&mut self, highlight: bool, next: bool) {
        self.inspect_set_mode(
            if highlight {
                InspectMode::Diff
            } else {
                InspectMode::Split
            },
            next,
        );
    }
    pub fn finish_drag(&mut self) -> Result<(), String> {
        if self.down.is_none() {
            return Ok(());
        }
        if self.page == Page::Select {
            let raw_span = self.down.map(|d| Area::span(d, self.cursor));
            let snapped = if !self.match_size
                && self.snap_mode != ici::uia::SnapMode::Off
                && raw_span.is_some_and(|r| r.w < 4 && r.h < 4)
            {
                let prev_down = self.down.take();
                let win = self.hovered_window();
                self.down = prev_down;
                win
            } else {
                None
            };
            let region = snapped.or_else(|| self.selection());
            self.down = None;
            let Some(rect) = region else {
                return Ok(());
            };
            let Some(shot) = self.input.as_ref().and_then(|img| img.crop(rect)) else {
                return Ok(());
            };
            // The only copy of the full frame AND full-monitor UIA snapshot are discarded immediately.
            self.last_uia_hwnd = self.uia_snapshot.as_ref().map_or(0, |u| u.source_hwnd);
            self.input = None;
            self.uia_snapshot = None;
            self.last_crop = Some(rect);
            self.shots.push(Shot::new(shot));
            self.active_idx = self.shots.len() - 1;
            self.editing_from_pair = false;
            self.tool = Tool::Arrow;
            self.show(Page::Edit)?;
        } else if self.page == Page::Inspect {
            self.move_split();
            self.down = None;
        } else if self.page == Page::Edit {
            if self.tool == Tool::Move {
                if let Some(handle) = self.active_handle.take() {
                    let Some((w, h)) = self.active_shot().map(Shot::size) else {
                        self.down = None;
                        return Ok(());
                    };
                    let end = self.zoom.map(self.view, Area::new(0, 0, w, h), self.cursor);
                    let shift = self.shift_held;
                    self.down = None;
                    self.move_origin = None;
                    self.preview.take();
                    if let Some(shot) = self.active_shot_mut() {
                        let _ = shot.modify_selected(|m, _| {
                            m.apply_handle(handle, end, shift);
                            true
                        });
                    }
                    self.refresh_edit_preview();
                    return Ok(());
                }
                let Some(origin) = self.move_origin.take() else {
                    self.down = None;
                    return Ok(());
                };
                let Some((w, h)) = self.active_shot().map(Shot::size) else {
                    self.down = None;
                    return Ok(());
                };
                let end = self.zoom.map(self.view, Area::new(0, 0, w, h), self.cursor);
                self.down = None;
                let (dx, dy) = (end.x - origin.x, end.y - origin.y);
                if dx != 0 || dy != 0 {
                    self.preview.take();
                    if let Some(shot) = self.active_shot_mut() {
                        // Each completed mouse drag is its own Undo step; arrow nudges still coalesce.
                        let _ = shot.move_selected_with_coalesce(dx, dy, false);
                    }
                    self.refresh_edit_preview();
                }
                return Ok(());
            }
            if self.tool == Tool::Callout {
                self.down = None;
                return Ok(());
            }
            let Some(mut mark) = self.drag_mark() else {
                self.down = None;
                return Ok(());
            };
            if mark.tool == Tool::Ruler {
                let r = Area::span(mark.a, mark.b);
                if r.w.max(r.h) < 4
                    && let Some(vis) = self.active_shot().map(Shot::visible)
                {
                    let auto_span = ici::edit::smart_measure_span_axis(&vis, mark.a, None);
                    let chosen = if self.alt_held
                        && let Some((aa, ab)) = auto_span
                    {
                        let was_vertical = (aa.x - ab.x).abs() < (aa.y - ab.y).abs();
                        ici::edit::smart_measure_span_axis(&vis, mark.a, Some(!was_vertical))
                            .or(auto_span)
                    } else {
                        auto_span
                    };
                    if let Some((sa, sb)) = chosen {
                        mark = Mark::simple(Tool::Ruler, sa, sb);
                    }
                }
            }
            let summary =
                (mark.tool == Tool::Ruler).then(|| ici::edit::ruler_summary(mark.a, mark.b));
            // Release the view's Arc before editing for in-place changes.
            self.preview.take();
            let ink = self.ink;
            let applied = self
                .active_shot_mut()
                .is_some_and(|shot| shot.commit(mark, ink));
            self.show(Page::Edit)?;
            if applied && self.tool == Tool::Trim {
                self.tool = Tool::Arrow;
            }
            if applied && let Some(msg) = summary {
                self.hint = msg;
            } else if !applied {
                self.hint = "변경이 없습니다. 영역 크기 또는 표시 수 한도를 확인하세요.".into()
            }
        }
        Ok(())
    }
    pub fn drag_mark(&self) -> Option<Mark> {
        if matches!(self.tool, Tool::Move | Tool::Callout) {
            return None;
        }
        let (w, h) = self.active_shot()?.size();
        let map = |p| self.zoom.map(self.view, Area::new(0, 0, w, h), p);
        let a = map(self.down?);
        let mut b = map(self.cursor);
        if self.shift_held {
            b = ici::edit::constrain_drag(self.tool, a, b);
            b = Point::new(b.x.clamp(0, w), b.y.clamp(0, h));
        }
        let mut mark = Mark::simple(self.tool, a, b);
        if self.tool == Tool::Mask && (self.mask_match_bg || self.alt_held) {
            mark.match_bg = true;
        }
        if self.tool == Tool::Highlight && (self.highlight_spotlight || self.alt_held) {
            mark.spotlight = true;
        }
        Some(mark)
    }
    pub fn request(&self) -> String {
        let Some(first) = self.shots.first() else {
            return String::new();
        };
        first.request((self.shots.len() == 2).then_some(self.intent))
    }
    pub fn show(&mut self, page: Page) -> Result<(), String> {
        self.invalidate_scaled();
        if page == Page::Hidden {
            self.scaled.borrow_mut().take();
            self.drag_buf.borrow_mut().take();
        }
        if matches!(page, Page::Pair | Page::Inspect) {
            for shot in &mut self.shots {
                shot.clear_checkpoints();
            }
        }
        if page != Page::Pair {
            self.references = None;
        }
        let preview = match page {
            Page::Hidden | Page::Select => None,
            Page::Inspect => {
                let [a, b] = self.shots.as_slice() else {
                    return Err("비교할 두 화면이 필요합니다.".into());
                };
                let state = Inspect::new(a.visible(), b.visible())?;
                let view = state.view();
                self.inspect = Some(state);
                Some(view)
            }
            Page::Pair => {
                if self.references.is_none() {
                    let [a, b] = self.shots.as_slice() else {
                        return Err("비교할 두 화면이 필요합니다.".into());
                    };
                    self.references = Some((thumbnail(&a.visible())?, thumbnail(&b.visible())?));
                }
                let vertical = self.is_pair_vertical();
                let Some((a, b)) = self.references.as_ref() else {
                    return Err("미리보기 생성 오류".into());
                };
                let titles = if self.intent == Intent::Compare {
                    ("비교 대상", "비교 기준")
                } else {
                    ("대상 화면", "참고 화면")
                };
                Some(Arc::new(card_with_options(
                    a,
                    Some(b),
                    &self.request(),
                    vertical,
                    titles,
                )?))
            }
            _ => Some(
                self.active_shot()
                    .ok_or("영역을 먼저 선택하세요.")?
                    .visible(),
            ),
        };
        if page != Page::Inspect {
            self.inspect = None;
        }
        self.shade.take();
        self.input = None;
        self.uia_snapshot = None;
        self.windows.clear();
        self.snap_mode = ici::uia::SnapMode::Off;
        self.redact_chips.set(None);
        if matches!(page, Page::Edit | Page::Inspect | Page::Ocr) {
            if let Some(pic) = &preview {
                self.zoom.reset_if_changed(pic.bounds());
            }
        } else {
            self.zoom = Default::default();
        }
        self.preview = preview;
        self.down = None;
        self.page = page;
        self.hint.clear();
        self.show_help = false;
        self.focused_btn = None;
        self.layout();
        Ok(())
    }
    /// Lightweight Edit refresh when mark coordinates changed without resizing the shot.
    pub fn refresh_edit_preview(&mut self) {
        if let Some(shot) = self.active_shot() {
            self.preview = Some(shot.visible());
            self.invalidate_scaled();
        }
    }
    /// Zero-copy `Arc<Image>` output when no composite card or inspect wipe is required.
    pub fn output_arc(&self) -> Result<Arc<Image>, String> {
        let img = self.preview.as_ref().ok_or("영역을 먼저 선택하세요.")?;
        if let Some(view) = &self.inspect
            && matches!(view.mode, InspectMode::Split | InspectMode::Onion)
        {
            return Ok(Arc::new(view.output()?));
        }
        if self.page == Page::Edit
            && let Some(shot) = self.active_shot()
            && !shot.note.trim().is_empty()
        {
            Ok(Arc::new(card_with_layout(img, None, &shot.note, false)?))
        } else {
            Ok(img.clone())
        }
    }
    pub fn output(&self) -> Result<std::borrow::Cow<'_, Image>, String> {
        let img = self.preview.as_deref().ok_or("영역을 먼저 선택하세요.")?;
        if let Some(view) = &self.inspect
            && matches!(view.mode, InspectMode::Split | InspectMode::Onion)
        {
            return Ok(std::borrow::Cow::Owned(view.output()?));
        }
        if self.page == Page::Edit
            && let Some(shot) = self.active_shot()
            && !shot.note.trim().is_empty()
        {
            Ok(std::borrow::Cow::Owned(card_with_layout(
                img, None, &shot.note, false,
            )?))
        } else {
            Ok(std::borrow::Cow::Borrowed(img))
        }
    }
    pub fn is_enabled(&self, action: Action) -> bool {
        match action {
            Action::Undo => self.active_shot().is_some_and(|s| s.count() > 0),
            Action::Redo => self.active_shot().is_some_and(|s| s.can_redo()),
            Action::Format(2) | Action::Format(3) => !self.ocr_drafts[2].is_empty(),
            Action::Highlight | Action::Tolerance | Action::AutoAlign => {
                self.inspect.as_ref().is_some_and(Inspect::can_measure)
            }
            Action::ExportIdkClip => !self.shots.is_empty(),
            Action::PublishMcp => !self.shots.is_empty(),
            Action::CodeBlock => !self.ocr_drafts[0].is_empty(),
            Action::AiRefine => self.ai_configured && !self.shots.is_empty(),
            _ => true,
        }
    }
    pub fn hit(&self, p: Point) -> Option<Action> {
        if self.show_help {
            return None;
        }
        self.buttons
            .iter()
            .find(|b| b.area.contains(p))
            .map(|b| b.action)
    }
    pub fn redact_chip_hit(&self, p: Point) -> Option<bool> {
        if self.page != Page::Edit || self.show_help {
            return None;
        }
        let (apply, dismiss) = self.redact_chips.get()?;
        if apply.contains(p) {
            Some(true)
        } else if dismiss.contains(p) {
            Some(false)
        } else {
            None
        }
    }
    pub fn select_chip_hit(&self, p: Point) -> Option<Quick> {
        if self.page != Page::Select
            || !self.shots.is_empty()
            || self.down.is_some()
            || self.match_size
            || self.show_help
        {
            return None;
        }
        self.select_chips
            .iter()
            .find(|(a, _)| a.contains(p))
            .map(|&(_, q)| q)
    }
    pub fn cycle_focus(&mut self, backwards: bool) {
        if self.buttons.is_empty() {
            self.focused_btn = None;
            return;
        }
        let len = self.buttons.len();
        let start = match self.focused_btn {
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
        for step in 0..len {
            let idx = if backwards {
                (start + len - step) % len
            } else {
                (start + step) % len
            };
            if self.is_enabled(self.buttons[idx].action) {
                self.focused_btn = Some(idx);
                return;
            }
        }
        self.focused_btn = None;
    }
    pub fn visible_ocr_lang_indices(&self) -> Vec<usize> {
        let n = self.ocr_langs.len();
        if n <= 3 {
            return (0..n).collect();
        }
        // Always include the currently active language among the 3 visible slots.
        let mut out = vec![0, 1, 2];
        if let Some(active) = self
            .ocr_langs
            .iter()
            .position(|(tag, _)| !self.language.is_empty() && tag == &self.language)
            && !out.contains(&active)
        {
            out[2] = active;
        }
        out
    }
    pub fn is_input(&self) -> bool {
        matches!(self.page, Page::Ocr | Page::Note | Page::Callout)
    }
    pub fn layout(&mut self) {
        use Action::*;
        let w = self.screen.w;
        let h = self.screen.h;
        self.buttons.clear();
        self.docks.clear();
        if self.page == Page::Hidden {
            return;
        }
        if self.page == Page::Select {
            let full = Area::new(0, 0, w, h);
            let chip_w = self.px(78).min((w - self.px(44)) / 4).max(self.px(52));
            let chip_h = self.px(30);
            let chip_gap = self.px(5);
            let total_w = chip_w * 4 + chip_gap * 3;
            let start_x = (w - total_w) / 2;
            let y = self.px(16);
            let modes = [Quick::Edit, Quick::Copy, Quick::Text, Quick::Pin];
            for (i, mode) in modes.into_iter().enumerate() {
                self.select_chips[i] = (
                    Area::new(start_x + i as i32 * (chip_w + chip_gap), y, chip_w, chip_h),
                    mode,
                );
            }
            let Some(img) = self.input.as_ref() else {
                return;
            };
            self.view = if img.w == w && img.h == h {
                full
            } else {
                full.fit(img.w, img.h, 1.5)
            };
            return;
        }
        type Spec = (&'static str, &'static str, Option<Icon>, Action);
        let mut groups: Vec<Vec<Spec>> = vec![];
        match self.page {
            Page::Edit => {
                // Decision #2: 8 drawing tools + ink color (V) & weight (W) unified on row 1;
                // Trim (X) moves to row 2 so top-right chrome shrinks cleanly from 6 -> 4 buttons.
                groups.push(vec![
                    ("선택", "E", Some(Icon::Move), Mark(Tool::Move)),
                    ("화살표", "A", Some(Icon::Arrow), Mark(Tool::Arrow)),
                    ("강조", "B", Some(Icon::Highlight), Mark(Tool::Highlight)),
                    ("형광펜", "H", Some(Icon::Marker), Mark(Tool::Marker)),
                    ("가림", "R", Some(Icon::Mask), Mark(Tool::Mask)),
                    ("번호", "N", Some(Icon::Number), Mark(Tool::Number)),
                    ("말풍선", "K", Some(Icon::Callout), Mark(Tool::Callout)),
                    ("측정", "G", Some(Icon::Ruler), Mark(Tool::Ruler)),
                    ("색", "V", None, InkColor),
                    ("선", "W", None, Weight),
                ]);
                groups.push(if self.shots.len() == 2 {
                    vec![
                        ("나란히 보기", "↵", Some(Icon::Accept), Accept),
                        ("자르기", "X", Some(Icon::Trim), Mark(Tool::Trim)),
                        ("참고 취소", "", Some(Icon::Back), Back),
                        ("취소", "Z", Some(Icon::Undo), Undo),
                        ("다시", "Y", Some(Icon::Redo), Redo),
                    ]
                } else {
                    vec![
                        ("복사", "↵", Some(Icon::Copy), Copy),
                        ("글자", "T", Some(Icon::Ocr), Ocr),
                        ("고정", "P", Some(Icon::Pin), Pin),
                        ("메모", "M", Some(Icon::Note), Note),
                        ("참고 +", "F", Some(Icon::Reference), Reference),
                        ("자르기", "X", Some(Icon::Trim), Mark(Tool::Trim)),
                        ("PNG", "S", Some(Icon::Save), Save),
                        ("취소", "Z", Some(Icon::Undo), Undo),
                        ("다시", "Y", Some(Icon::Redo), Redo),
                    ]
                })
            }
            Page::Pair => {
                let mut intents: Vec<Spec> = Intent::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(i, (intent, label))| {
                        let key = ["1", "2", "3", "4", "5"][i];
                        (label, key, None, Preset(intent))
                    })
                    .collect();
                intents.push(("대조", "D", Some(Icon::Inspect), Inspect));
                groups.push(intents);
                groups.push(vec![
                    ("복사", "↵", Some(Icon::Copy), Copy),
                    ("문장 복사", "T", Some(Icon::Text), Text),
                    ("A ↔ B", "X", Some(Icon::Swap), Swap),
                    ("배치", "L", Some(Icon::StackLayout), PairLayout),
                    ("메모", "M", Some(Icon::Note), Note),
                    ("PNG", "S", Some(Icon::Save), Save),
                    ("클립", "^⇧E", Some(Icon::Text), ExportIdkClip),
                    ("B 편집", "", Some(Icon::Back), Back),
                ])
            }
            Page::Inspect => {
                let mut modes: Vec<Spec> = vec![
                    ("분할 보기", "V", Some(Icon::Split), Split),
                    ("겹쳐 보기", "O", Some(Icon::Onion), Onion),
                    ("번갈아", "F", Some(Icon::Flicker), Flicker),
                ];
                if self
                    .inspect
                    .as_ref()
                    .is_some_and(ici::inspect::Inspect::can_measure)
                {
                    modes.extend([
                        ("차이 보기", "D", Some(Icon::Diff), Highlight),
                        ("허용차", "T", Some(Icon::Tolerance), Tolerance),
                        ("자동 맞춤", "G", Some(Icon::Align), AutoAlign),
                    ]);
                }
                if self.inspect.as_ref().is_some_and(|i| !i.exact) {
                    modes.push(("공통 영역", "C", Some(Icon::Trim), CommonCrop));
                }
                groups.push(modes);
                groups.push(vec![
                    ("복사", "↵", Some(Icon::Copy), Copy),
                    ("고정", "P", Some(Icon::Pin), Pin),
                    ("PNG", "S", Some(Icon::Save), Save),
                    ("클립", "^⇧E", Some(Icon::Text), ExportIdkClip),
                    ("축 전환", "H", Some(Icon::StackLayout), SplitAxis),
                    ("나란히", "", Some(Icon::Back), Back),
                ]);
            }
            Page::Ocr => {
                groups.push(vec![
                    ("원문", "^1", None, Format(0)),
                    ("한 줄", "^2", None, Format(1)),
                    ("표 · TSV", "^3", None, Format(2)),
                    ("Markdown", "^4", None, Format(3)),
                    ("작은 글씨 2×", "^B", Some(Icon::Boost), Boost),
                ]);
                let mut row2: Vec<Spec> = vec![
                    ("글자 복사", "^↵", Some(Icon::Copy), Copy),
                    ("자동", "", None, OcrAuto),
                ];
                let visible_langs = self.visible_ocr_lang_indices();
                for i in visible_langs {
                    row2.push(("", "", None, OcrLang(i)));
                }
                if self.ai_configured {
                    row2.push(("AI 정돈", "^I", Some(Icon::Boost), AiRefine));
                }
                row2.push(("돌아가기", "", Some(Icon::Back), Back));
                groups.push(row2)
            }
            Page::Note => groups.push(vec![
                ("메모 적용", "^↵", Some(Icon::Accept), Accept),
                ("취소", "", Some(Icon::Back), Back),
            ]),
            // Decision #3: plain Enter immediately places a callout.
            Page::Callout => groups.push(vec![
                ("말풍선 배치", "↵", Some(Icon::Accept), Accept),
                ("취소", "", Some(Icon::Back), Back),
            ]),
            _ => {}
        }
        let gap = self.px(6);
        let btn_h = self.px(38);
        let dock_pad_x = self.px(7);
        let dock_pad_y = self.px(5);
        let row_pitch = btn_h + dock_pad_y * 2 + self.px(6);
        let bottom = h - self.px(44) - groups.len() as i32 * row_pitch;
        let max_row_w = (w - self.px(36)).max(self.px(240));
        let logical_text_dp = |s: &str| -> i32 {
            s.chars()
                .map(|ch| {
                    if ch.is_ascii() {
                        8
                    } else if matches!(ch, '·' | '×' | '↔') {
                        10
                    } else {
                        14
                    }
                })
                .sum()
        };
        for (j, buttons) in groups.iter().enumerate() {
            let count = buttons.len() as i32;
            let extra_gap =
                if self.page == Page::Edit && ((j == 0 && count >= 10) || (j == 1 && count >= 5)) {
                    self.px(8)
                } else {
                    0
                };
            let sep_index = if self.page == Page::Edit && j == 0 {
                Some(8usize)
            } else if self.page == Page::Edit && j == 1 {
                Some(buttons.len().saturating_sub(2))
            } else {
                None
            };
            let ideal: Vec<i32> = buttons
                .iter()
                .map(|&(label, shortcut, icon, action)| {
                    let dyn_label = match action {
                        OcrLang(idx) => self
                            .ocr_langs
                            .get(idx)
                            .map(|(_, l)| l.as_str())
                            .unwrap_or("언어"),
                        Tolerance => "허용차 24",
                        _ => label,
                    };
                    let icon_dp = if icon.is_some() || matches!(action, InkColor | Weight) {
                        24
                    } else {
                        4
                    };
                    let key_dp = if shortcut.is_empty() {
                        0
                    } else {
                        (shortcut.chars().count() as i32 * 7 + 16).clamp(24, 42)
                    };
                    let dp = (icon_dp + logical_text_dp(dyn_label) + key_dp + 18).clamp(64, 168);
                    self.px(dp)
                })
                .collect();
            let total_gaps = (count - 1).max(0) * gap + extra_gap;
            let sum_ideal: i32 = ideal.iter().sum();
            let avail = (max_row_w - total_gaps).max(count * 24);
            let widths: Vec<i32> = if sum_ideal <= avail {
                ideal
            } else {
                // Proportional shrink so labels stay balanced on 150-250% DPI or portrait displays.
                let mut scaled: Vec<i32> = ideal
                    .iter()
                    .map(|&bw| {
                        ((bw as i64 * avail as i64) / sum_ideal.max(1) as i64).max(24) as i32
                    })
                    .collect();
                let mut cur_sum: i32 = scaled.iter().sum();
                while cur_sum > avail {
                    if let Some(max_slot) = scaled.iter_mut().max() {
                        if *max_slot <= 24 {
                            break;
                        }
                        *max_slot -= 1;
                        cur_sum -= 1;
                    } else {
                        break;
                    }
                }
                scaled
            };
            let row_w = widths.iter().sum::<i32>() + total_gaps;
            let row_x = ((w - row_w) / 2).max(self.px(12));
            let row_y = bottom + row_pitch * j as i32 + dock_pad_y;
            self.docks.push(Area::new(
                (row_x - dock_pad_x).max(self.px(8)),
                row_y - dock_pad_y,
                (row_w + dock_pad_x * 2).min(w - self.px(16)),
                btn_h + dock_pad_y * 2,
            ));
            let mut x = row_x;
            for (i, (&(label, shortcut, icon, action), bw)) in
                buttons.iter().zip(widths).enumerate()
            {
                if sep_index == Some(i) {
                    x += extra_gap;
                }
                let area = Area::new(x, row_y, bw, btn_h);
                self.buttons.push(Button {
                    area,
                    label,
                    shortcut,
                    icon,
                    action,
                });
                x += bw + gap;
            }
        }
        let scale = self.scale;
        let top_px = |n: i32| (n as f64 * scale).round() as i32;
        let top_y = top_px(15);
        let top_h = top_px(34);
        let top_gap = top_px(7);
        let mut rx = w - top_px(20);
        let mut push_top = |label: &'static str,
                            shortcut: &'static str,
                            icon: Option<Icon>,
                            action: Action,
                            bw_logical: i32| {
            let bw = top_px(bw_logical);
            rx -= bw;
            self.buttons.push(Button {
                area: Area::new(rx, top_y, bw, top_h),
                label,
                shortcut,
                icon,
                action,
            });
            rx -= top_gap;
        };
        let is_close = self.page == Page::Edit && self.shots.len() == 1;
        push_top(
            if is_close { "닫기" } else { "뒤로" },
            "Esc",
            Some(if is_close { Icon::Close } else { Icon::Back }),
            Close,
            106,
        );
        push_top("", "F1", Some(Icon::Help), Help, 56);
        if self.page == Page::Edit {
            push_top("추출", "C", Some(Icon::Pipette), Color, 126);
            push_top("배율", "", Some(Icon::Zoom), ZoomCycle, 84);
        } else if matches!(self.page, Page::Inspect | Page::Ocr) {
            push_top("배율", "", Some(Icon::Zoom), ZoomCycle, 84);
        }
        let top = self.px(68);
        let mut space = Area::new(
            self.px(28),
            top,
            w - self.px(56),
            bottom - top - self.px(20),
        );
        let Some(pic) = self.preview.as_ref() else {
            self.entry_frame = Area::default();
            return;
        };
        if self.is_input() {
            let pad = self.px(8).max(4);
            let side_by_side = self.page == Page::Ocr
                && space.w >= self.px(1080)
                && (pic.h as f64 / pic.w.max(1) as f64) > 0.65;
            if side_by_side {
                let split_gap = self.px(20);
                let left_w = ((space.w - split_gap) * 52) / 100;
                let right_w = (space.w - split_gap - left_w).min(self.px(760));
                let left_space = Area::new(space.x, space.y, left_w, space.h);
                let frame = Area::new(left_space.right() + split_gap, space.y, right_w, space.h);
                self.entry_frame = frame;
                self.entry = Area::new(
                    frame.x + pad,
                    frame.y + pad,
                    (frame.w - pad * 2).max(1),
                    (frame.h - pad * 2).max(1),
                );
                self.view = left_space.fit(pic.w, pic.h, 2.);
                return;
            }
            let entry_h = if self.page == Page::Callout {
                self.px(58).min((space.h / 3).max(self.px(44)))
            } else {
                (space.h / 3).clamp(self.px(84), self.px(250))
            };
            let max_entry_w = if self.page == Page::Callout {
                self.px(640).min(space.w)
            } else {
                self.px(960).min(space.w)
            };
            let frame_x = space.x + (space.w - max_entry_w) / 2;
            let frame = Area::new(frame_x, space.bottom() - entry_h, max_entry_w, entry_h);
            self.entry_frame = frame;
            self.entry = Area::new(
                frame.x + pad,
                frame.y + pad,
                (frame.w - pad * 2).max(1),
                (frame.h - pad * 2).max(1),
            );
            space.h -= entry_h + self.px(16);
        } else {
            self.entry_frame = Area::default();
        }
        self.view = space.fit(pic.w, pic.h, 2.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_selections_without_frame_retention() {
        let mut s = Session::default();
        for n in 1..=2 {
            s.begin(
                Image::new(1400, 960, 0x112244).unwrap(),
                Area::new(-1400, 0, 1400, 960),
                144,
            );
            s.down = Some(Point::new(25, 40));
            s.cursor = Point::new(225, 100);
            s.finish_drag().unwrap();
            assert!(s.input.is_none());
            assert_eq!(s.shots.len(), n);
            assert_eq!(s.shots.last().unwrap().size(), (200, 60));
            for b in &s.buttons {
                assert!(
                    b.area.x >= 0 && b.area.right() <= s.screen.w && b.area.bottom() <= s.screen.h
                )
            }
            s.show(Page::Hidden).unwrap();
            assert!(s.pending());
        }
        s.show(Page::Pair).unwrap();
        assert!(s.output().unwrap().w > 400)
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    #[test]
    fn toolbar_fits_small_and_scaled_desktops() {
        for (w, h, dpi) in [
            (1024, 768, 96),
            (1280, 720, 120),
            (1366, 768, 144),
            (1920, 1080, 192),
            (1920, 1080, 240),
            (1080, 1920, 144),
            (3440, 1440, 96),
        ] {
            let display = Area::new(-w, -h, w, h);
            let mut s = Session::default();
            for i in 0..2 {
                s.begin(Image::new(960, 600, 0x123456).unwrap(), display, dpi);
                s.down = Some(Point::new(s.view.x, s.view.y));
                s.cursor = Point::new(s.view.right(), s.view.bottom());
                s.finish_drag().unwrap();
                for page in [
                    Page::Edit,
                    Page::Ocr,
                    Page::Note,
                    Page::Callout,
                    Page::Pair,
                    Page::Inspect,
                ] {
                    if matches!(page, Page::Pair | Page::Inspect) && i == 0 {
                        continue;
                    }
                    s.show(page).unwrap();
                    let mut occupied = vec![s.view];
                    if s.is_input() {
                        occupied.push(s.entry)
                    }
                    for b in &s.buttons {
                        let center = Point::new(b.area.x + b.area.w / 2, b.area.y + b.area.h / 2);
                        assert_eq!(s.hit(center), Some(b.action));
                        occupied.push(b.area)
                    }
                    for (n, area) in occupied.iter().enumerate() {
                        assert_eq!(area.clip(Area::new(0, 0, w, h)), Some(*area));
                        assert!(occupied[..n].iter().all(|a| a.clip(*area).is_none()));
                    }
                }
                s.show(Page::Hidden).unwrap();
            }
        }
    }

    #[test]
    fn cancelled_or_empty_drag_keeps_the_selection_step() {
        let mut s = Session::default();
        s.begin(
            Image::new(1200, 500, 0xabcdef).unwrap(),
            Area::new(0, 0, 1280, 960),
            96,
        );
        s.cursor = Point::new(110, 450);
        s.down = Some(s.cursor);
        s.finish_drag().unwrap();
        assert_eq!(s.page, Page::Select);
        assert!(s.shots.is_empty());
        s.show(Page::Hidden).unwrap();
        assert!(s.input.is_none());
    }
}

#[cfg(test)]
mod precision {
    use super::*;

    #[test]
    fn pointer_stops_on_last_pixel_or_exclusive_edge() {
        let mut s = Session::default();
        s.begin(
            Image::new(300, 200, 0x336699).unwrap(),
            Area::new(-900, -400, 300, 200),
            96,
        );
        s.nudge(400, 400);
        assert_eq!(s.cursor, Point::new(299, 199));
        s.down = Some(s.cursor);
        s.nudge(1, 1);
        assert_eq!(s.selection(), Some(Area::new(299, 199, 1, 1)));
        let buf = super::super::draw::Surface::new(300, 200).unwrap();
        s.paint(&buf);
        assert!(s.shade.get().is_some());
        s.finish_drag().unwrap();
        assert!(s.input.is_none() && s.shade.get().is_none());
        assert_eq!(s.shots[0].size(), (1, 1));
    }
    #[test]
    fn quick_intent_lasts_one_selection() {
        let mut s = Session::default();
        let r = Area::new(0, 0, 1366, 768);
        s.begin(Image::new(800, 500, 0).unwrap(), r, 120);
        for action in [
            Some(Action::Copy),
            Some(Action::Ocr),
            Some(Action::Pin),
            None,
        ] {
            s.quick = s.quick.next();
            assert_eq!(s.quick.action(), action)
        }
        s.quick = Quick::Copy;
        s.show(Page::Hidden).unwrap();
        s.begin(Image::new(800, 500, 0).unwrap(), r, 120);
        assert_eq!(s.quick.action(), None)
    }

    #[test]
    fn same_size_second_shot_clamps_to_source_and_exports_current_view() {
        let mut s = Session::default();
        s.shots
            .push(Shot::new(Image::new(317, 118, 0x001122).unwrap()));
        s.begin(
            Image::new(450, 251, 0x445566).unwrap(),
            Area::new(-1250, 0, 1250, 750),
            120,
        );
        s.toggle_size();
        s.cursor = Point::new(1200, 700);
        s.down = Some(s.cursor);
        assert_eq!(s.selection(), Some(Area::new(133, 133, 317, 118)));
        s.finish_drag().unwrap();
        assert!(s.input.is_none());
        s.show(Page::Inspect).unwrap();
        s.down = Some(s.cursor);
        s.cursor = Point::new(s.view.right(), s.view.y);
        s.finish_drag().unwrap();
        assert_eq!(s.output().unwrap().pixels, s.shots[0].visible().pixels);
        s.inspect_mode(true, false);
        assert!(
            s.output()
                .unwrap()
                .pixels
                .iter()
                .all(|&p| ((p >> 16) & 0xff) > 180)
        );
        s.inspect_mode(true, true);
        assert_eq!(s.inspect.as_ref().unwrap().tolerance, 8);
        s.show(Page::Pair).unwrap();
        assert!(s.inspect.is_none());
    }

    #[test]
    fn too_small_reference_is_never_given_a_pixel_percentage() {
        let mut s = Session::default();
        s.shots
            .push(Shot::new(Image::new(317, 118, 0x001122).unwrap()));
        s.begin(
            Image::new(300, 250, 0x445566).unwrap(),
            Area::new(0, 0, 1250, 750),
            120,
        );
        s.toggle_size();
        assert!(!s.match_size);
        s.down = Some(Point::new(s.view.x, s.view.y));
        s.cursor = Point::new(s.view.right(), s.view.bottom());
        s.finish_drag().unwrap();
        s.show(Page::Inspect).unwrap();
        assert!(!s.buttons.iter().any(|b| b.action == Action::Highlight));
        s.inspect_mode(true, false);
        assert!(!s.inspect.as_ref().unwrap().is_diff());
        assert!(!s.hint.contains('%'));
    }
}
