use super::*;
use std::{fs::File, io::BufReader};
use windows_sys::Win32::UI::Controls::{EM_EMPTYUNDOBUFFER, EM_SETLIMITTEXT, EM_SETSEL};
impl App {
    pub(super) fn waiting(&self) -> bool {
        self.frame.is_some() || self.delay.is_some()
    }
    pub(super) fn stop_capture(&mut self) {
        if self.waiting() {
            self.frame = None;
            self.delay = None;
            unsafe {
                KillTimer(self.hwnd, 1);
            }
            self.tray
                .update(false, self.s.pending(), "선택을 취소했습니다.");
        }
    }
    pub(super) fn delayed(&mut self) -> Result<(), String> {
        if self.s.page != Page::Hidden || self.waiting() {
            return Ok(());
        }
        self.timer()?;
        self.delay = Some(Instant::now() + Duration::from_secs(3));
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
                if let Some(path) = output::choose(self.hwnd, false)? {
                    let file = File::open(path).map_err(|e| e.to_string())?;
                    self.open(Image::read_png(BufReader::new(file))?, display)?
                }
            }
            Source::Sample => self.open(smoke::sample()?, display)?,
            Source::Monitor => {
                self.timer()?;
                self.frame = Some(task::Task::start(7, move |cancel| {
                    native::capture(display.handle, cancel).map(|img| (img, display))
                })?);
            }
        }
        Ok(())
    }
    fn timer(&self) -> Result<(), String> {
        if unsafe { SetTimer(self.hwnd, 1, 25, None) } == 0 {
            return Err("작업 타이머를 만들지 못했습니다.".into());
        }
        Ok(())
    }
    pub(super) fn poll(&mut self) -> Result<(), String> {
        if let Some(at) = self.delay {
            let Some(late) = Instant::now().checked_duration_since(at) else {
                return Ok(());
            };
            if late > Duration::from_secs(1) {
                self.stop_capture();
                return Ok(());
            }
            self.delay = None;
            return self.call(Source::Monitor);
        }
        if let Some(task) = &self.frame {
            let Some(result) = task.take() else {
                return Ok(());
            };
            self.frame = None;
            unsafe {
                KillTimer(self.hwnd, 1);
            }
            let (img, m) = result?;
            if img.w != m.area.w || img.h != m.area.h {
                return Err("화면 크기가 달라졌습니다. 다시 선택하세요.".into());
            }
            self.open(img, m)?
        }
        if let Some(task) = &self.text {
            let Some(result) = task.take() else {
                return Ok(());
            };
            self.text = None;
            unsafe {
                KillTimer(self.hwnd, 1);
            }
            unsafe {
                EnableWindow(self.entry, 1);
                SetFocus(self.entry);
            }
            match result {
                Ok(reading) if !reading.text.trim().is_empty() => {
                    self.set_entry(&reading.text);
                    self.s.ocr_format = 0;
                    let one = reading.one_line();
                    self.s.ocr_drafts = [reading.text, one, reading.table.unwrap_or_default()];
                    self.s.hint = "원본의 숫자와 문구를 확인하세요.   ·   Ctrl + Enter 복사".into();
                }
                Ok(_) => {
                    self.s.hint =
                        "읽은 글자가 없습니다. 다른 언어를 선택하거나 직접 입력하세요.".into()
                }
                Err(e) => {
                    self.s.hint =
                        "글자 인식 실패   ·   다른 언어나 이미지 복사를 사용하세요.".into();
                    return Err(e);
                }
            }
        }
        if self.frame.is_none() && self.text.is_none() {
            unsafe {
                KillTimer(self.hwnd, 1);
            }
        }
        Ok(())
    }
    pub(super) fn open(&mut self, img: Image, m: Monitor) -> Result<(), String> {
        self.swatch = None;
        self.s.begin(img, m.area, m.dpi);
        if self.practice {
            self.s.hint = if self.s.shots.is_empty() {
                "연습   ·   드래그하거나 Enter   →   T 글자 읽기   /   F 참고 화면"
            } else {
                "연습 B   ·   Q 같은 크기   /   Enter 전체   →   나란히 보기   →   D 대조"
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
        self.s.ocr_drafts = Default::default();
        self.s.ocr_format = 0;
        self.set_entry("");
        unsafe {
            ShowWindow(self.entry, SW_HIDE);
            EnableWindow(self.entry, 1);
            SetFocus(self.hwnd);
        }
    }
    fn entry_page(&mut self, page: Page, value: &str) -> Result<(), String> {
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
                if page == Page::Note { 160 } else { 65535 },
                0,
            );
            self.set_entry(value);
            SetWindowPos(self.entry, HWND_TOP, r.x, r.y, r.w, r.h, SWP_SHOWWINDOW);
            SetFocus(self.entry);
        }
        Ok(())
    }
    fn start_ocr(&mut self, tag: &'static str, boost: bool) -> Result<(), String> {
        if self.text.is_some() {
            return Ok(());
        }
        let existing = if self.s.page == Page::Ocr {
            self.read_entry()
        } else {
            String::new()
        };
        if (!existing.is_empty() || self.s.ocr_drafts.iter().any(|v| !v.is_empty()))
            && unsafe {
                MessageBoxW(
                    self.hwnd,
                    wide("다시 읽으면 모든 형식의 편집 내용이 바뀝니다. 계속할까요?").as_ptr(),
                    wide("ici").as_ptr(),
                    MB_OKCANCEL | MB_ICONQUESTION,
                )
            } != IDOK
        {
            return Ok(());
        }
        self.entry_page(Page::Ocr, &existing)?;
        self.s.language = tag;
        let image = self.s.shots[0].render(None);
        self.timer()?;
        self.text = Some(task::Task::start(16, move |cancel| {
            let input = if boost {
                ici::ocr::enhance(&image)?
            } else {
                image
            };
            native::recognize_layout(&input, tag, cancel)
        })?);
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
        self.practice = false;
        self.hidden();
        self.s = Session::default();
        self.tray.update(false, false, "");
    }
    pub(super) fn resume(&mut self) -> Result<(), String> {
        self.frame = None;
        self.swatch = None;
        self.paint_buffer.take();
        self.s.shots.truncate(1);
        let m = monitor()?;
        self.s.screen = m.area;
        self.s.scale = (m.dpi as f64 / 96.)
            .min(m.area.w as f64 / 700.)
            .min(m.area.h as f64 / 480.);
        self.s.show(Page::Edit)?;
        self.tray.update(false, false, "");
        self.display()
    }
    pub(super) fn escape(&mut self) -> Result<(), String> {
        if self.s.down.take().is_some() {
            unsafe {
                ReleaseCapture();
            }
            return Ok(());
        }
        match self.s.page {
            Page::Ocr | Page::Note => {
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
            Close => self.escape()?,
            Back => self.escape()?,
            Inspect => self.s.show(Page::Inspect)?,
            Split => self.s.inspect_mode(false, false),
            Highlight => self.s.inspect_mode(true, false),
            Tolerance => self.s.inspect_mode(true, true),
            Mark(tool) => {
                self.s.tool = tool;
                self.s.hint.clear()
            }
            InkColor => {
                let colors = ici::marks::PALETTE;
                let idx = colors
                    .iter()
                    .position(|c| *c == self.s.ink.color)
                    .unwrap_or(0);
                self.s.ink.color = colors[(idx + 1) % colors.len()];
                self.s.hint = "다음 화살표 · 강조 · 번호에 적용됩니다.".into()
            }
            Weight => {
                self.s.ink.weight = self.s.ink.weight % 3 + 1;
                self.s.hint = format!(
                    "선 굵기 {}단계  ·  다음 화살표와 강조에 적용됩니다.",
                    self.s.ink.weight
                );
            }
            Undo | Redo => {
                self.swatch = None;
                self.s.preview.take();
                let shot = self.s.shots.last_mut().unwrap();
                if action == Undo {
                    shot.undo()
                } else {
                    shot.redo()
                }
                self.s.show(Page::Edit)?
            }
            Reference if self.practice => self.open(smoke::reference()?, monitor()?)?,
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
            Accept if self.s.page == Page::Note => {
                let text = self.read_entry();
                self.s.shots[0].note = text;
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
            Preset(intent) => {
                self.s.intent = intent;
                self.s.show(Page::Pair)?;
                if intent == Intent::Custom {
                    self.act(Action::Note)?;
                }
            }
            Note => self.entry_page(Page::Note, &self.s.shots[0].note.clone())?,
            Ocr(tag) => self.start_ocr(tag, false)?,
            Boost => self.start_ocr(self.s.language, true)?,
            Format(index) => {
                if self.text.is_some() || index == self.s.ocr_format {
                    return Ok(());
                }
                if index == 2 && self.s.ocr_drafts[2].is_empty() {
                    self.s.hint = "표 열을 구분하기 어렵습니다. 원문을 확인해 주세요.".into();
                    return Ok(());
                }
                self.s.ocr_drafts[self.s.ocr_format] = self.read_entry();
                self.s.ocr_format = index;
                self.set_entry(&self.s.ocr_drafts[index]);
                unsafe {
                    SetFocus(self.entry);
                }
                self.s.hint = if index == 2 {
                    "추정한 표입니다. 열과 숫자를 확인한 뒤 복사하세요."
                } else {
                    "이 형식의 편집 내용이 별도로 유지됩니다."
                }
                .into()
            }
            Save => {
                if let Some(name) = output::choose(self.hwnd, true)? {
                    ici::save::save_png(&name, self.s.output()?.as_ref()).map_err(|e| {
                        format!("PNG를 저장하지 못했습니다. 다른 이름이나 폴더로 시도하세요.\n{e}")
                    })?;
                    self.finish();
                }
            }
            Pin => {
                let img = self.s.output()?.into_owned();
                let r = self.s.screen;
                let dst = Area::new(0, 0, r.w * 2 / 3, r.h * 2 / 3).fit(img.w, img.h, 1.);
                self.pinned = Some(img);
                self.finish();
                unsafe {
                    SetWindowPos(
                        self.pin,
                        HWND_TOPMOST,
                        r.x + 30,
                        r.y + 48,
                        dst.w,
                        dst.h,
                        SWP_SHOWWINDOW | SWP_NOACTIVATE,
                    );
                    invalidate(self.pin)
                }
                self.tray.update(
                    false,
                    false,
                    "드래그 이동   ·   휠 확대/축소   ·   오른쪽 클릭 닫기",
                );
            }
            Color => {
                let Some(rgb) = self.swatch else {
                    self.s.hint = "이미지 위에서 C 키를 눌러 색상을 복사하세요.".into();
                    return Ok(());
                };
                output::copy_text(self.hwnd, &format!("#{rgb:06X}"))?;
                self.finish()
            }
            Text => {
                output::copy_text(self.hwnd, &self.s.request())?;
                self.finish()
            }
            Copy => {
                if self.s.page == Page::Ocr {
                    if self.text.is_some() {
                        return Ok(());
                    }
                    output::copy_text(self.hwnd, &self.read_entry())?;
                } else {
                    output::copy_image(self.hwnd, self.s.output()?.as_ref())?
                }
                self.finish()
            }
        }
        Ok(())
    }
}
