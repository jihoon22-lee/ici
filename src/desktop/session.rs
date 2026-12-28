use super::draw::{card, thumbnail};
use super::inspect::Inspect;
use ici::marks::Ink;
use ici::{
    edit::{Intent, Mark, Shot, Tool},
    image::{Area, Image, Point},
};
use std::{
    cell::{OnceCell, RefCell},
    rc::Rc,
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
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Copy,
    Save,
    Pin,
    Color,
    Ocr(&'static str),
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
    Inspect,
    Split,
    Highlight,
    Tolerance,
    Text,
    Close,
}

#[derive(Clone, Copy)]
pub struct Button {
    pub area: Area,
    pub label: &'static str,
    pub action: Action,
}
#[derive(Clone, Copy, Default, PartialEq)]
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
            Self::Text => Some(Action::Ocr("")),
            Self::Pin => Some(Action::Pin),
        }
    }
}
pub struct Session {
    pub page: Page,
    pub input: Option<Image>,
    pub shots: Vec<Shot>,
    pub preview: Option<Rc<Image>>,
    pub ocr_format: usize,
    pub ocr_drafts: [String; 3],
    pub language: &'static str,
    pub quick: Quick,
    pub lens: bool,
    pub zoom: super::zoom::Zoom,
    pub match_size: bool,
    pub inspect: Option<Inspect>,
    pub shade: OnceCell<super::draw::Surface>,
    pub scaled: OnceCell<Image>,
    pub drag_buf: RefCell<Option<Image>>,
    pub ink: Ink,
    pub references: Option<(Image, Image)>,
    pub tool: Tool,
    pub intent: Intent,
    pub cursor: Point,
    pub down: Option<Point>,
    pub buttons: Vec<Button>,
    pub view: Area,
    pub hint: String,
    pub entry: Area,
    pub scale: f64,
    pub screen: Area,
}
impl Default for Session {
    fn default() -> Self {
        Self {
            page: Page::Hidden,
            input: None,
            shots: vec![],
            preview: None,
            ocr_drafts: Default::default(),
            ocr_format: 0,
            language: "",
            quick: Quick::Edit,
            lens: false,
            zoom: Default::default(),
            match_size: false,
            inspect: None,
            shade: OnceCell::new(),
            scaled: OnceCell::new(),
            drag_buf: RefCell::new(None),
            ink: Ink::default(),
            references: None,
            tool: Tool::Arrow,
            intent: Intent::default(),
            cursor: Point::default(),
            down: None,
            buttons: vec![],
            view: Area::default(),
            hint: String::new(),
            entry: Area::default(),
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
    pub fn begin(&mut self, img: Image, screen: Area, dpi: u32) {
        self.references = None;
        self.scaled.take();
        self.drag_buf.borrow_mut().take();
        self.shade.take();
        self.quick = Quick::Edit;
        self.lens = false;
        self.zoom = Default::default();
        self.match_size = false;
        self.inspect = None;
        self.cursor = Point::new(screen.w / 2, screen.h / 2);
        self.input = Some(img);
        self.down = None;
        self.scale = Self::compute_scale(screen, dpi);
        self.screen = screen;
        self.page = Page::Select;
        self.hint.clear();
        self.layout()
    }
    pub fn nudge(&mut self, dx: i32, dy: i32) {
        self.lens = true;
        let end = i32::from(self.down.is_none() || self.match_size);
        self.cursor.x = (self.cursor.x + dx).clamp(self.view.x, self.view.right() - end);
        self.cursor.y = (self.cursor.y + dy).clamp(self.view.y, self.view.bottom() - end);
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
        Area::span(map(self.down?), map(self.cursor)).clip(img.bounds())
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
    pub fn move_split(&mut self) {
        if let Some(state) = &mut self.inspect
            && !state.highlights
        {
            state.position(self.view.map(self.cursor, state.right.w, state.right.h).x)
        }
    }
    pub fn inspect_mode(&mut self, highlight: bool, next: bool) {
        if let Some(view) = &mut self.inspect {
            if let Err(e) = view.update(highlight, next) {
                self.hint = e;
                return;
            }
            self.hint.clear();
            self.preview = Some(view.view());
            self.scaled.take();
        }
    }
    pub fn finish_drag(&mut self) -> Result<(), String> {
        if self.down.is_none() {
            return Ok(());
        }
        if self.page == Page::Select {
            let region = self.selection();
            self.down = None;
            let Some(shot) = region.and_then(|r| self.input.as_ref()?.crop(r)) else {
                return Ok(());
            };
            // The only copy of the full frame is discarded before editing or exporting.
            self.input = None;
            self.shots.push(Shot::new(shot));
            self.tool = Tool::Arrow;
            self.show(Page::Edit)?;
        } else if self.page == Page::Inspect {
            self.move_split();
            self.down = None;
        } else if self.page == Page::Edit {
            let mark = self.drag_mark().unwrap();
            // Release the view's Rc before editing for in-place changes.
            self.preview.take();
            let applied = self.shots.last_mut().unwrap().commit(mark, self.ink);
            self.show(Page::Edit)?;
            if applied && self.tool == Tool::Trim {
                self.tool = Tool::Arrow;
            }
            if !applied {
                self.hint = "변경이 없습니다. 영역 크기 또는 표시 수 한도를 확인하세요.".into()
            }
        }
        Ok(())
    }
    pub fn drag_mark(&self) -> Option<Mark> {
        let (w, h) = self.shots.last()?.size();
        let map = |p| self.zoom.map(self.view, Area::new(0, 0, w, h), p);
        Some(Mark {
            tool: self.tool,
            a: map(self.down?),
            b: map(self.cursor),
        })
    }
    pub fn request(&self) -> String {
        self.shots[0].request((self.shots.len() == 2).then_some(self.intent))
    }
    pub fn show(&mut self, page: Page) -> Result<(), String> {
        self.scaled.take();
        self.drag_buf.borrow_mut().take();
        if page != Page::Pair {
            self.references = None;
        }
        let preview = match page {
            Page::Hidden | Page::Select => None,
            Page::Inspect => {
                let state = Inspect::new(self.shots[0].visible(), self.shots[1].visible())?;
                let view = state.view();
                self.inspect = Some(state);
                Some(view)
            }
            Page::Pair => {
                if self.references.is_none() {
                    self.references = Some((
                        thumbnail(&self.shots[0].visible())?,
                        thumbnail(&self.shots[1].visible())?,
                    ));
                }
                let (a, b) = self.references.as_ref().unwrap();
                Some(Rc::new(card(a, Some(b), &self.request())?))
            }
            _ => Some(self.shots.last().unwrap().visible()),
        };
        if page != Page::Inspect {
            self.inspect = None;
        }
        self.shade.take();
        self.input = None;
        if page == Page::Edit {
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
        self.layout();
        Ok(())
    }
    pub fn output(&self) -> Result<std::borrow::Cow<'_, Image>, String> {
        let img = self.preview.as_deref().ok_or("영역을 먼저 선택하세요.")?;
        if let Some(view) = &self.inspect
            && !view.highlights
        {
            return Ok(std::borrow::Cow::Owned(view.output()?));
        }
        if self.page == Page::Edit && !self.shots.last().unwrap().note.trim().is_empty() {
            Ok(std::borrow::Cow::Owned(card(
                img,
                None,
                &self.shots.last().unwrap().note,
            )?))
        } else {
            Ok(std::borrow::Cow::Borrowed(img))
        }
    }
    pub fn hit(&self, p: Point) -> Option<Action> {
        self.buttons
            .iter()
            .find(|b| b.area.contains(p))
            .map(|b| b.action)
    }
    pub fn is_input(&self) -> bool {
        matches!(self.page, Page::Ocr | Page::Note)
    }
    pub fn layout(&mut self) {
        use Action::*;
        let w = self.screen.w;
        let h = self.screen.h;
        self.buttons.clear();
        if self.page == Page::Hidden {
            return;
        }
        if self.page == Page::Select {
            let full = Area::new(0, 0, w, h);
            let img = self.input.as_ref().unwrap();
            self.view = if img.w == w && img.h == h {
                full
            } else {
                full.fit(img.w, img.h, 1.5)
            };
            return;
        }
        let mut groups = vec![];
        match self.page {
            Page::Edit => {
                groups.push(vec![
                    ("화살표  A", Mark(Tool::Arrow)),
                    ("강조  B", Mark(Tool::Highlight)),
                    ("가림  R", Mark(Tool::Mask)),
                    ("번호  N", Mark(Tool::Number)),
                    ("자르기  X", Mark(Tool::Trim)),
                    ("취소  Z", Undo),
                    ("다시  Y", Redo),
                ]);
                groups.push(if self.shots.len() == 2 {
                    vec![("나란히 보기 ↵", Accept), ("참고 취소", Back)]
                } else {
                    vec![
                        ("복사 ↵", Copy),
                        ("글자  T", Ocr("")),
                        ("고정  P", Pin),
                        ("메모  M", Note),
                        ("참고 +  F", Reference),
                        ("PNG  S", Save),
                    ]
                })
            }
            Page::Pair => {
                let mut intents = Intent::ALL.map(|(i, label)| (label, Preset(i))).to_vec();
                intents.push(("대조  D", Inspect));
                groups.push(intents);
                groups.push(vec![
                    ("한 장 복사 ↵", Copy),
                    ("문장 복사", Text),
                    ("A ↔ B", Swap),
                    ("메모  M", Note),
                    ("PNG  S", Save),
                    ("B 편집", Back),
                ])
            }
            Page::Inspect => {
                let mut modes = vec![("분할 보기", Split)];
                if self.inspect.as_ref().is_some_and(|i| i.exact) {
                    modes.extend([("차이 강조", Highlight), ("허용차 전환", Tolerance)]);
                }
                modes.extend([("복사 ↵", Copy), ("PNG  S", Save), ("나란히", Back)]);
                groups.push(modes)
            }
            Page::Ocr => {
                groups.push(vec![
                    ("원문", Format(0)),
                    ("한 줄", Format(1)),
                    ("표 · TSV", Format(2)),
                    ("작은 글씨 2×", Boost),
                ]);
                groups.push(vec![
                    ("글자 복사", Copy),
                    ("한국어", Ocr("ko")),
                    ("English", Ocr("en-US")),
                    ("돌아가기", Back),
                ])
            }
            Page::Note => groups.push(vec![("메모 적용", Accept), ("취소", Back)]),
            _ => {}
        }
        let gap = self.px(7);
        let row = self.px(46);
        let bottom = h - self.px(48) - groups.len() as i32 * row;
        for (j, buttons) in groups.iter().enumerate() {
            let count = buttons.len() as i32;
            let width = ((w - self.px(40)) / count - gap).min(self.px(130));
            for (i, &(label, action)) in buttons.iter().enumerate() {
                let area = Area::new(
                    (w - count * (width + gap) + gap) / 2 + (width + gap) * i as i32,
                    bottom + row * j as i32,
                    width,
                    row - gap,
                );
                self.buttons.push(Button {
                    area,
                    label,
                    action,
                });
            }
        }
        if self.page == Page::Edit {
            for (i, (label, action)) in [("색  V", InkColor), ("선  W", Weight), ("추출  C", Color)]
                .into_iter()
                .enumerate()
            {
                self.buttons.push(Button {
                    area: Area::new(
                        w - self.px(365 - i as i32 * 85),
                        self.px(16),
                        self.px(78),
                        self.px(34),
                    ),
                    label,
                    action,
                });
            }
        }
        self.buttons.push(Button {
            area: Area::new(w - self.px(108), self.px(16), self.px(84), self.px(34)),
            label: if self.page == Page::Edit && self.shots.len() == 1 {
                "닫기  Esc"
            } else {
                "뒤로  Esc"
            },
            action: Close,
        });
        let top = self.px(75);
        let mut space = Area::new(
            self.px(28),
            top,
            w - self.px(56),
            bottom - top - self.px(26),
        );
        if self.is_input() {
            let entry_h = (space.h / 3).clamp(self.px(84), self.px(270));
            self.entry = Area::new(space.x, space.bottom() - entry_h, space.w, entry_h);
            space.h -= entry_h + self.px(18);
        }
        let pic = self.preview.as_ref().unwrap();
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
            (1080, 1920, 144),
        ] {
            let display = Area::new(-w, -h, w, h);
            let mut s = Session::default();
            for i in 0..2 {
                s.begin(Image::new(960, 600, 0x123456).unwrap(), display, dpi);
                s.down = Some(Point::new(s.view.x, s.view.y));
                s.cursor = Point::new(s.view.right(), s.view.bottom());
                s.finish_drag().unwrap();
                for page in [Page::Edit, Page::Ocr, Page::Note, Page::Pair, Page::Inspect] {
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
            Some(Action::Ocr("")),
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
        assert!(s.output().unwrap().pixels.iter().all(|p| *p == 0xffff5946));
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
        assert!(!s.inspect.as_ref().unwrap().highlights);
        assert!(!s.hint.contains('%'));
    }
}
