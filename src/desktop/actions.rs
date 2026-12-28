use super::*;
use windows_sys::Win32::UI::Controls::{EM_EMPTYUNDOBUFFER, EM_SETLIMITTEXT, EM_SETSEL};
impl App {
    pub(super) fn waiting(&self) -> bool {
        self.frame.is_some() || self.delay.is_some()
    }
    fn needs_timer(&self) -> bool {
        self.delay.is_some()
            || self.frame.is_some()
            || self.text.is_some()
            || self.toast_until.is_some()
    }
    pub(super) fn show_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.s.toast = Some((msg.into(), is_error));
        self.toast_until = Some(Instant::now() + Duration::from_millis(2600));
        let _ = self.sync_timer();
    }
    pub(super) fn sync_timer(&mut self) -> Result<(), String> {
        let want = self.needs_timer();
        if want && !self.timer_active {
            if unsafe { SetTimer(self.hwnd, 1, 25, None) } == 0 {
                return Err("작업 타이머를 만들지 못했습니다.".into());
            }
            self.timer_active = true;
        } else if !want && self.timer_active {
            unsafe {
                KillTimer(self.hwnd, 1);
            }
            self.timer_active = false;
        }
        Ok(())
    }
    pub(super) fn stop_capture(&mut self) {
        if self.waiting() {
            self.frame = None;
            self.delay = None;
            let _ = self.sync_timer();
            self.tray
                .update(false, self.s.pending(), "선택을 취소했습니다.");
        }
    }
    pub(super) fn delayed(&mut self) -> Result<(), String> {
        if self.s.page != Page::Hidden || self.waiting() {
            return Ok(());
        }
        self.delay = Some(Instant::now() + Duration::from_secs(3));
        if let Err(e) = self.sync_timer() {
            self.delay = None;
            return Err(e);
        }
        self.tray.update(
            false,
            self.s.pending(),
            "3초 후 포인터가 있는 화면을 선택합니다. 단축키나 트레이 클릭으로 취소하세요.",
        );
        Ok(())
    }
    pub(super) fn call(&mut self, source: Source) -> Result<(), String> {
        if self.s.page != Page::Hidden {
            unsafe {
                SetForegroundWindow(self.hwnd);
            }
            return Ok(());
        }
        if self.waiting() {
            self.stop_capture();
            return Ok(());
        }
        self.previous = unsafe { GetForegroundWindow() };
        let display = monitor()?;
        self.practice = matches!(source, Source::Sample);
        match source {
            Source::Png => {
                self.pending_modal = Some(Modal::OpenFile {
                    owner: self.hwnd,
                    display,
                });
            }
            Source::Clipboard => {
                let img = output::read_image(self.hwnd)?;
                self.open_image_directly(img, false, false)?
            }
            Source::Sample => self.open(smoke::sample()?, display, vec![], None)?,
            Source::Monitor | Source::Repeat => {
                let auto_crop = if matches!(source, Source::Repeat) {
                    let Some((mon, rect)) = self.last_region else {
                        return Err("다시 선택할 이전 영역이 없습니다.".into());
                    };
                    if mon != display.handle {
                        return Err(
                            "포인터를 이전 선택과 같은 모니터에 두고 다시 시도하세요.".into()
                        );
                    }
                    Some(rect)
                } else {
                    None
                };
                let windows = if auto_crop.is_none() {
                    native::visible_windows(display.area, self.hwnd as isize)
                } else {
                    vec![]
                };
                self.frame = Some(task::Task::start(7, move |cancel| {
                    native::capture(display.handle, cancel).map(|image| CaptureFrame {
                        image,
                        monitor: display,
                        windows,
                        auto_crop,
                    })
                })?);
                if let Err(e) = self.sync_timer() {
                    self.frame = None;
                    return Err(e);
                }
            }
        }
        Ok(())
    }
    pub(super) fn poll(&mut self) -> Result<(), String> {
        if let Some(until) = self.toast_until
            && Instant::now() >= until
        {
            self.toast_until = None;
            self.s.toast = None;
            let _ = self.sync_timer();
            invalidate(self.hwnd);
        }
        if let Some(at) = self.delay {
            let Some(late) = Instant::now().checked_duration_since(at) else {
                return Ok(());
            };
            if late > Duration::from_secs(1) {
                self.stop_capture();
                return Ok(());
            }
            self.delay = None;
            let _ = self.sync_timer();
            return self.call(Source::Monitor);
        }
        if let Some(task) = &self.frame {
            let Some(result) = task.take() else {
                return Ok(());
            };
            self.frame = None;
            let _ = self.sync_timer();
            let CaptureFrame {
                image: img,
                monitor: m,
                windows,
                auto_crop,
            } = result?;
            if img.w != m.area.w || img.h != m.area.h {
                return Err("화면 크기가 달라졌습니다. 다시 선택하세요.".into());
            }
            self.open(img, m, windows, auto_crop)?
        }
        if let Some(task) = &self.text {
            let Some(result) = task.take() else {
                return Ok(());
            };
            self.text = None;
            let _ = self.sync_timer();
            unsafe {
                EnableWindow(self.entry, 1);
                SetFocus(self.entry);
            }
            match result {
                Ok(mut reading) if !reading.text.trim().is_empty() => {
                    if self.ocr_boosted {
                        for w in &mut reading.words {
                            w.bounds = Area::new(
                                w.bounds.x / 2,
                                w.bounds.y / 2,
                                (w.bounds.w / 2).max(1),
                                (w.bounds.h / 2).max(1),
                            );
                        }
                    }
                    self.set_entry(&reading.text);
                    self.s.ocr_format = 0;
                    let one = reading.one_line();
                    self.s.ocr_words = reading.words;
                    self.s.ocr_drafts = [
                        reading.text,
                        one,
                        reading.table.unwrap_or_default(),
                        reading.markdown_table.unwrap_or_default(),
                    ];
                    self.s.hint =
                        "원본의 밑줄 표시와 문구를 확인하세요.   ·   Ctrl+1~4 형식   ·   Ctrl+Enter 복사"
                            .into();
                }
                Ok(_) => {
                    self.s.ocr_words.clear();
                    self.s.hint =
                        "읽은 글자가 없습니다. 다른 언어를 선택하거나 직접 입력하세요.".into()
                }
                Err(e) => {
                    self.s.ocr_words.clear();
                    self.s.hint =
                        "글자 인식 실패   ·   다른 언어나 이미지 복사를 사용하세요.".into();
                    return Err(e);
                }
            }
        }
        let _ = self.sync_timer();
        Ok(())
    }
    pub(super) fn tray_action(&mut self, action: u32) -> Result<(), String> {
        match action {
            tray::EXIT => unsafe { PostQuitMessage(0) },
            tray::CANCEL => self.resume()?,
            tray::CALL => self.call(Source::Monitor)?,
            tray::REPEAT => self.call(Source::Repeat)?,
            tray::PASTE => self.call(Source::Clipboard)?,
            tray::OPEN => self.call(Source::Png)?,
            tray::SAMPLE => self.call(Source::Sample)?,
            tray::DELAY => self.delayed()?,
            tray::STOP => self.stop_capture(),
            tray::HELP => self.help(),
            tray::RESTORE_PINS => {
                for pin in &mut self.pins {
                    pin.set_click_through(false);
                }
                self.tray
                    .update(false, self.s.pending(), "고정 창 클릭 투과를 해제했습니다.");
            }
            tray::CLEAR_PINS => self.pins.clear(),
            i if i >= tray::KEY => {
                let idx = (i - tray::KEY) as usize;
                if !self.tray.set_key(idx) {
                    return Err("이미 사용 중인 단축키입니다.".into());
                }
                self.config.shortcut = Some(idx);
                self.save_config();
                self.tray.update(
                    false,
                    self.s.pending(),
                    &format!("화면 선택   {}", self.tray.shortcut()),
                );
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn finish_modal(&mut self, outcome: ModalResult) -> Result<(), String> {
        match outcome {
            ModalResult::TrayMenu(action) if action != 0 => self.tray_action(action)?,
            ModalResult::PinMenu(hwnd, cmd) if cmd != 0 => self.pin_action_by_hwnd(hwnd, cmd)?,
            ModalResult::OpenFile(display, Some(path)) => {
                let img = native::read_image_file(&path)?;
                self.open(img, display, vec![], None)?;
            }
            ModalResult::SaveFile(Some(pin_hwnd), Some(name)) => {
                if let Some(pin) = self.pins.iter().find(|p| p.hwnd == pin_hwnd) {
                    ici::save::save_png(&name, &pin.image)?;
                    self.tray
                        .update(false, self.s.pending(), "고정 이미지를 PNG로 저장했습니다.");
                }
            }
            ModalResult::SaveFile(None, Some(name)) => {
                ici::save::save_png(&name, self.s.output()?.as_ref()).map_err(|e| {
                    format!("PNG를 저장하지 못했습니다. 다른 이름이나 폴더로 시도하세요.\n{e}")
                })?;
                self.finish();
                self.tray.update(false, false, "PNG로 저장했습니다.");
            }
            ModalResult::ConfirmOcr(true, tag, boost) => {
                self.start_ocr(tag, boost, true)?;
            }
            _ => {}
        }
        invalidate(self.hwnd);
        Ok(())
    }

    pub(super) fn open_image_directly(
        &mut self,
        img: Image,
        ocr: bool,
        replace_session: bool,
    ) -> Result<(), String> {
        if self.s.page != Page::Hidden
            || (replace_session && !self.s.shots.is_empty())
            || self.s.shots.len() >= 2
        {
            self.finish();
        }
        self.previous = unsafe { GetForegroundWindow() };
        let m = monitor()?;
        self.swatch = None;
        self.current_monitor = 0;
        self.s.screen = m.area;
        self.s.scale = Session::compute_scale(m.area, m.dpi);
        self.s.shots.push(ici::edit::Shot::new(img));
        self.s.tool = ici::edit::Tool::Arrow;
        self.s.show(Page::Edit)?;
        self.display()?;
        if ocr {
            self.act(Action::Ocr)?;
        }
        Ok(())
    }
    pub(super) fn open(
        &mut self,
        img: Image,
        m: Monitor,
        windows: Vec<Area>,
        auto_crop: Option<Area>,
    ) -> Result<(), String> {
        self.swatch = None;
        self.current_monitor = if self.practice { 0 } else { m.handle };
        self.s.begin(img, m.area, m.dpi);
        self.s.windows = windows;
        self.s.window_snap = !self.s.windows.is_empty();
        if let Some((mon, rect)) = self.last_region
            && (self.practice || mon == m.handle)
            && self
                .s
                .input
                .as_ref()
                .is_some_and(|i| i.bounds().clip(rect) == Some(rect))
        {
            self.s.same_rect = Some(rect);
        }
        if let Some(rect) = auto_crop {
            self.s.same_rect = Some(rect);
            if self.s.select_same_rect()? {
                self.paint_buffer.take();
                return self.display();
            }
        }
        if self.practice {
            self.s.hint = if self.s.shots.is_empty() {
                "연습   ·   드래그하거나 Enter   →   T 글자 읽기   /   F 참고 화면"
            } else {
                "연습 B   ·   G 같은 위치   /   Q 같은 크기   /   Enter 전체   →   나란히 보기   →   D 대조"
            }
            .into();
        }
        let p = cursor();
        let local = Point::new(p.x - m.area.x, p.y - m.area.y);
        if self.s.view.contains(local) {
            self.s.cursor = local
        }
        self.display()
    }
    fn display(&self) -> Result<(), String> {
        let r = self.s.screen;
        unsafe {
            if SetWindowPos(self.hwnd, HWND_TOPMOST, r.x, r.y, r.w, r.h, SWP_SHOWWINDOW) == 0 {
                return Err("화면 표시 오류".into());
            }
            SetForegroundWindow(self.hwnd);
            SetFocus(self.hwnd);
            invalidate(self.hwnd)
        }
        Ok(())
    }
    fn set_entry(&self, text: &str) {
        unsafe {
            SetWindowTextW(self.entry, wide(text).as_ptr());
            SendMessageW(self.entry, EM_EMPTYUNDOBUFFER, 0, 0);
            SendMessageW(self.entry, EM_SETSEL, 0, -1);
        }
    }
    fn read_entry(&self) -> String {
        unsafe {
            let mut buf = vec![0; GetWindowTextLengthW(self.entry) as usize + 1];
            let n = GetWindowTextW(self.entry, buf.as_mut_ptr(), buf.len() as _);
            String::from_utf16_lossy(&buf[..n as usize])
        }
    }
    fn hide_entry(&mut self) {
        self.text = None;
        let _ = self.sync_timer();
        self.s.ocr_drafts = Default::default();
        self.s.ocr_words.clear();
        self.s.ocr_format = 0;
        self.s.callout_at = None;
        self.set_entry("");
        unsafe {
            ShowWindow(self.entry, SW_HIDE);
            EnableWindow(self.entry, 1);
            SetFocus(self.hwnd);
        }
    }
    pub(super) fn entry_page(&mut self, page: Page, value: &str) -> Result<(), String> {
        if !self.s.is_input() {
            self.back = self.s.page
        }
        self.s.show(page)?;
        let r = self.s.entry;
        unsafe {
            let font = draw::font(self.s.px(20), false);
            SendMessageW(self.entry, WM_SETFONT, font as usize, 1);
            if !self.entry_font.is_null() {
                DeleteObject(self.entry_font);
            }
            self.entry_font = font;
            SendMessageW(
                self.entry,
                EM_SETLIMITTEXT,
                match page {
                    Page::Callout => 64,
                    Page::Note => 160,
                    _ => 65535,
                },
                0,
            );
            self.set_entry(value);
            SetWindowPos(self.entry, HWND_TOP, r.x, r.y, r.w, r.h, SWP_SHOWWINDOW);
            SetFocus(self.entry);
        }
        Ok(())
    }
    fn start_ocr(&mut self, tag: String, boost: bool, confirmed: bool) -> Result<(), String> {
        if self.text.is_some() {
            return Ok(());
        }
        let Some(shot) = self.s.active_shot() else {
            return Ok(());
        };
        if !cfg!(test) {
            let langs = native::available_ocr_languages();
            if !langs.is_empty() {
                self.s.ocr_langs = langs;
            }
        }
        if boost {
            let (w, h) = shot.size();
            if w > 2048 || h > 2048 {
                self.s.hint =
                    "작은 글자 확대는 2048 × 2048 이내에서 사용할 수 있습니다. X로 더 좁게 잘라 주세요."
                        .into();
                return Ok(());
            }
        }
        let existing = if self.s.page == Page::Ocr {
            self.read_entry()
        } else {
            String::new()
        };
        if !confirmed && (!existing.is_empty() || self.s.ocr_drafts.iter().any(|v| !v.is_empty())) {
            self.pending_modal = Some(Modal::ConfirmOcr {
                owner: self.hwnd,
                tag,
                boost,
            });
            return Ok(());
        }
        self.entry_page(Page::Ocr, &existing)?;
        self.s.language = tag.clone();
        self.ocr_boosted = boost;
        let Some(shot) = self.s.active_shot() else {
            return Ok(());
        };
        let image = shot.render(None);
        self.text = Some(task::Task::start(16, move |cancel| {
            let input = if boost {
                ici::ocr::enhance(&image)?
            } else {
                image
            };
            native::recognize_layout(&input, &tag, cancel)
        })?);
        if let Err(e) = self.sync_timer() {
            self.text = None;
            return Err(e);
        }
        unsafe {
            EnableWindow(self.entry, 0);
            SetFocus(self.hwnd);
        }
        self.s.hint = "기기에서 글자를 읽고 있습니다…".into();
        Ok(())
    }
    fn hidden(&mut self) {
        self.paint_buffer.take();
        self.hide_entry();
        self.pressed = None;
        self.swatch = None;
        unsafe {
            ReleaseCapture();
            ShowWindow(self.hwnd, SW_HIDE);
            if IsWindow(self.previous) != 0 {
                SetForegroundWindow(self.previous);
            }
        }
    }
    pub(super) fn finish(&mut self) {
        self.stop_capture();
        self.toast_until = None;
        self.practice = false;
        self.mouse_select_drag = false;
        self.select_pan_mouse = None;
        self.hidden();
        self.s = Session::default();
        self.apply_preferences();
        let _ = self.sync_timer();
        self.tray.update(false, false, "");
    }
    pub(super) fn resume(&mut self) -> Result<(), String> {
        self.frame = None;
        let _ = self.sync_timer();
        self.swatch = None;
        self.paint_buffer.take();
        self.s.shots.truncate(1);
        let m = monitor()?;
        self.s.screen = m.area;
        self.s.scale = Session::compute_scale(m.area, m.dpi);
        self.s.show(Page::Edit)?;
        self.tray.update(false, false, "");
        self.display()
    }
    pub(super) fn escape(&mut self) -> Result<(), String> {
        if self.s.show_help {
            self.set_help(false);
            return Ok(());
        }
        if self.s.down.take().is_some() || self.s.zoom.pan.take().is_some() {
            self.s.move_origin = None;
            self.mouse_select_drag = false;
            self.select_pan_mouse = None;
            unsafe {
                ReleaseCapture();
            }
            return Ok(());
        }
        match self.s.page {
            Page::Ocr | Page::Note | Page::Callout => {
                self.hide_entry();
                self.s.show(self.back)?
            }
            Page::Select if !self.s.shots.is_empty() => self.resume()?,
            Page::Edit if self.s.shots.len() == 2 => self.resume()?,
            Page::Inspect => self.s.show(Page::Pair)?,
            Page::Pair => self.s.show(Page::Edit)?,
            _ => self.finish(),
        }
        Ok(())
    }

    pub(super) fn act(&mut self, action: Action) -> Result<(), String> {
        use Action::*;
        match action {
            Close | Back => self.escape()?,
            Help => self.help(),
            ZoomCycle => {
                let next = if self.s.zoom.level >= 3 { 0 } else { 1 };
                let center = Point::new(
                    self.s.view.x + self.s.view.w / 2,
                    self.s.view.y + self.s.view.h / 2,
                );
                self.s.magnify(next, center);
                self.swatch = None;
                self.s.swatch = None;
            }
            Inspect => self.s.show(Page::Inspect)?,
            Split => self.s.inspect_set_mode(inspect::InspectMode::Split, false),
            Onion => self.s.inspect_set_mode(inspect::InspectMode::Onion, false),
            Flicker => self
                .s
                .inspect_set_mode(inspect::InspectMode::Flicker, false),
            SplitAxis => {
                if let Some(view) = &mut self.s.inspect {
                    view.toggle_axis();
                    self.s.preview = Some(view.view());
                    self.s.scaled.take();
                }
            }
            AutoAlign => {
                if let Some(view) = &mut self.s.inspect {
                    match view.auto_align() {
                        Ok((dx, dy)) => {
                            self.s.preview = Some(view.view());
                            self.s.scaled.take();
                            if (dx, dy) == (0, 0) {
                                self.show_toast("이미 픽셀 위치가 일치합니다.", false);
                            } else {
                                self.show_toast(
                                    format!("자동 맞춤 완료 ({dx:+}, {dy:+} px)"),
                                    false,
                                );
                            }
                        }
                        Err(e) => self.show_toast(e, true),
                    }
                }
            }
            Highlight => self.s.inspect_set_mode(inspect::InspectMode::Diff, false),
            Tolerance => self.s.inspect_set_mode(inspect::InspectMode::Diff, true),
            Mark(tool) => {
                self.s.tool = tool;
                if tool != ici::edit::Tool::Move
                    && let Some(shot) = self.s.active_shot_mut()
                {
                    shot.select(None);
                }
                self.s.hint.clear()
            }
            InkColor => {
                let colors = ici::marks::PALETTE;
                let idx = colors
                    .iter()
                    .position(|c| *c == self.s.ink.color)
                    .unwrap_or(0);
                self.s.ink.color = colors[(idx + 1) % colors.len()];
                self.config.ink_color = Some(self.s.ink.color);
                self.save_config();
                self.show_toast("다음 화살표 · 강조 · 번호에 색상이 적용됩니다.", false);
            }
            Weight => {
                self.s.ink.weight = self.s.ink.weight % 3 + 1;
                self.config.ink_weight = Some(self.s.ink.weight);
                self.save_config();
                self.show_toast(
                    format!("선 굵기 {}단계로 변경했습니다.", self.s.ink.weight),
                    false,
                );
            }
            Undo | Redo => {
                self.swatch = None;
                self.s.preview.take();
                let Some(shot) = self.s.active_shot_mut() else {
                    return Ok(());
                };
                let changed = if action == Undo {
                    shot.undo()
                } else {
                    shot.redo()
                };
                self.s.show(Page::Edit)?;
                if !changed {
                    self.s.hint = if action == Undo {
                        "되돌릴 수 없습니다."
                    } else {
                        "다시 실행할 수 없습니다."
                    }
                    .into();
                }
            }
            Reference if self.practice => {
                self.open(smoke::reference()?, monitor()?, vec![], None)?
            }
            Reference => {
                self.s.show(Page::Hidden)?;
                self.hidden();
                self.tray.update(
                    false,
                    true,
                    &format!(
                        "A를 잠시 보관합니다. 다른 창에서 {} 로 B를 선택하세요.",
                        self.tray.shortcut()
                    ),
                );
            }
            Accept if self.s.page == Page::Callout => {
                let text = self.read_entry();
                let at = self.s.callout_at.take().unwrap_or(Point::new(24, 24));
                self.hide_entry();
                if !text.trim().is_empty()
                    && let Some((w, h)) = self.s.active_shot().map(ici::edit::Shot::size)
                {
                    let stamp = draw::render_callout_stamp(&text, self.s.ink, w.max(h))
                        .map(std::rc::Rc::new);
                    let pos = if let Some(st) = &stamp {
                        Point::new(
                            (at.x - st.w / 2).clamp(0, (w - st.w).max(0)),
                            (at.y - st.h / 2).clamp(0, (h - st.h).max(0)),
                        )
                    } else {
                        at
                    };
                    self.s.preview.take();
                    let mark = ici::edit::Mark::callout(pos, text.trim(), stamp);
                    if let Some(shot) = self.s.active_shot_mut() {
                        shot.commit(mark, self.s.ink);
                    }
                }
                self.s.show(Page::Edit)?;
            }
            Accept if self.s.page == Page::Note => {
                let text = self.read_entry();
                if let Some(first) = self.s.shots.first_mut() {
                    first.note = text;
                }
                self.hide_entry();
                self.s.show(self.back)?;
            }
            Accept => self.s.show(Page::Pair)?,
            Swap => {
                let [a, b] = self.s.shots.as_mut_slice() else {
                    return Ok(());
                };
                std::mem::swap(&mut a.note, &mut b.note);
                self.s.shots.swap(0, 1);
                self.s.references = None;
                self.s.show(Page::Pair)?
            }
            PairLayout => {
                let next = !self.s.is_pair_vertical();
                self.s.pair_vertical = Some(next);
                self.config.pair_vertical = Some(next);
                self.save_config();
                self.s.show(Page::Pair)?;
            }
            Preset(intent) => {
                self.s.intent = intent;
                self.s.show(Page::Pair)?;
                if intent == Intent::Custom {
                    self.act(Action::Note)?;
                }
            }
            Note => {
                let current = self
                    .s
                    .shots
                    .first()
                    .map(|s| s.note.clone())
                    .unwrap_or_default();
                self.entry_page(Page::Note, &current)?
            }
            Ocr => {
                let lang = self.s.language.clone();
                self.start_ocr(lang, false, false)?
            }
            OcrLang(idx) => {
                if let Some((tag, _)) = self.s.ocr_langs.get(idx).cloned() {
                    self.config.ocr_lang = Some(tag.clone());
                    self.save_config();
                    self.start_ocr(tag, false, false)?
                }
            }
            Boost => {
                let lang = self.s.language.clone();
                self.start_ocr(lang, true, false)?
            }
            Format(index) => {
                if self.text.is_some() || index == self.s.ocr_format || index >= 4 {
                    return Ok(());
                }
                if matches!(index, 2 | 3) && self.s.ocr_drafts[index].is_empty() {
                    self.s.hint = "표 열을 구분하기 어렵습니다. 원문을 확인해 주세요.".into();
                    return Ok(());
                }
                self.s.ocr_drafts[self.s.ocr_format] = self.read_entry();
                self.s.ocr_format = index;
                self.set_entry(&self.s.ocr_drafts[index]);
                unsafe {
                    SetFocus(self.entry);
                }
                self.s.hint = match index {
                    2 => "추정한 탭 구분 표입니다. 열과 숫자를 확인한 뒤 복사하세요.",
                    3 => "추정한 Markdown 표입니다. 열과 문구를 확인한 뒤 복사하세요.",
                    _ => "이 형식의 편집 내용이 별도로 유지됩니다.",
                }
                .into()
            }
            Save => {
                self.pending_modal = Some(Modal::SaveFile {
                    owner: self.hwnd,
                    prefix: self.s.save_prefix(),
                    pin_hwnd: None,
                });
            }
            Pin => self.add_pin()?,
            Color => {
                let Some(rgb) = self.swatch else {
                    self.s.hint = "이미지 위에서 C 키를 눌러 색상을 복사하세요.".into();
                    return Ok(());
                };
                let hex = format!("#{rgb:06X}");
                output::copy_text(self.hwnd, &hex)?;
                self.finish();
                self.tray
                    .update(false, false, &format!("{hex} 색상을 복사했습니다."));
            }
            Text => {
                output::copy_text(self.hwnd, &self.s.request())?;
                self.finish();
                self.tray.update(false, false, "요청 문장을 복사했습니다.");
            }
            Copy => {
                let is_ocr = self.s.page == Page::Ocr;
                if is_ocr {
                    if self.text.is_some() {
                        return Ok(());
                    }
                    output::copy_text(self.hwnd, &self.read_entry())?;
                } else {
                    output::copy_image(self.hwnd, self.s.output()?.as_ref())?
                }
                self.finish();
                self.tray.update(
                    false,
                    false,
                    if is_ocr {
                        "글자를 복사했습니다."
                    } else {
                        "이미지를 복사했습니다."
                    },
                );
            }
        }
        Ok(())
    }
}
