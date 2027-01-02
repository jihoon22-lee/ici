use super::*;
use windows_sys::Win32::UI::Controls::{EM_EMPTYUNDOBUFFER, EM_SETLIMITTEXT, EM_SETSEL};
impl App {
    pub(super) fn waiting(&self) -> bool {
        self.frame.is_some() || self.delay.is_some()
    }
    fn next_timer_ms(&self) -> Option<u32> {
        let now = Instant::now();
        let mut soonest: Option<u32> = None;
        let mut consider = |ms: u32| {
            let clamped = ms.max(15);
            soonest = Some(soonest.map_or(clamped, |cur| cur.min(clamped)));
        };
        if let Some(until) = self.toast_until {
            let rem = until.saturating_duration_since(now).as_millis() as u32;
            consider(rem.saturating_add(16));
        }
        if let Some(at) = self.delay {
            let rem = at.saturating_duration_since(now).as_millis() as u32;
            consider(rem.min(250).saturating_add(16));
        }
        // Background tasks wake immediately via WM_APP_TASK; timer only guards timeouts.
        if self.frame.is_some()
            || self.text.is_some()
            || self.decode.is_some()
            || self.uia_task.is_some()
            || self.uia_stage2_task.is_some()
            || self.ai_task.is_some()
        {
            consider(250);
        }
        soonest
    }
    pub(super) fn show_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.s.toast = Some((msg.into(), is_error));
        self.toast_until = Some(Instant::now() + Duration::from_millis(2600));
        let _ = self.sync_timer();
    }
    pub(super) fn sync_timer(&mut self) -> Result<(), String> {
        let want = self.next_timer_ms();
        if let Some(ms) = want {
            if unsafe { SetTimer(self.hwnd, 1, ms, None) } == 0 {
                return Err("작업 타이머를 만들지 못했습니다.".into());
            }
            self.timer_active = true;
        } else if self.timer_active {
            unsafe {
                KillTimer(self.hwnd, 1);
            }
            self.timer_active = false;
        }
        Ok(())
    }
    pub(super) fn destroy_countdown(&mut self) {
        if !self.countdown_hwnd.is_null() {
            unsafe {
                if IsWindow(self.countdown_hwnd) != 0 {
                    DestroyWindow(self.countdown_hwnd);
                }
            }
            self.countdown_hwnd = null_mut();
        }
    }
    fn show_countdown_badge(&mut self, display: Monitor, secs: u32) {
        if cfg!(test) {
            return;
        }
        self.destroy_countdown();
        let dpx = |n: i32| ((n as f64 * display.dpi as f64) / 96.0).round() as i32;
        let w = dpx(76);
        let h = dpx(44);
        let x = display.area.right() - w - dpx(24);
        let y = display.area.y + dpx(24);
        self.countdown_secs = secs;
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                wide("IciPoint").as_ptr(),
                wide("ici. 대기").as_ptr(),
                WS_POPUP,
                x,
                y,
                w,
                h,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            )
        };
        if !hwnd.is_null() {
            self.countdown_hwnd = hwnd;
            unsafe {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                invalidate(hwnd);
            }
        }
    }
    pub(super) fn stop_capture(&mut self) {
        if self.waiting() || self.uia_task.is_some() {
            self.capture_purpose = CapturePurpose::Normal;
            self.frame = None;
            self.uia_task = None;
            self.uia_stage2_task = None;
            self.s.uia_snapshot = None;
            self.delay = None;
            self.pending_quick = None;
            self.destroy_countdown();
            let _ = self.sync_timer();
            self.tray
                .update(false, self.s.pending(), "선택을 취소했습니다.");
        }
    }
    pub(super) fn delayed(&mut self) -> Result<(), String> {
        if self.s.page != Page::Hidden || self.waiting() {
            return Ok(());
        }
        let secs = self.config.delay_sec.unwrap_or(3).clamp(1, 10);
        let display = monitor()?;
        self.delay = Some(Instant::now() + Duration::from_secs(u64::from(secs)));
        if let Err(e) = self.sync_timer() {
            self.delay = None;
            return Err(e);
        }
        self.show_countdown_badge(display, secs);
        self.tray.update(
            false,
            self.s.pending(),
            &format!(
                "{secs}초 후 포인터가 있는 화면을 선택합니다. 단축키나 트레이 클릭으로 취소하세요."
            ),
        );
        Ok(())
    }
    pub(super) fn start_monitor_capture(
        &mut self,
        display: Monitor,
        auto_crop: Option<Area>,
    ) -> Result<(), String> {
        let notify_hwnd = self.hwnd as isize;
        self.frame = Some(task::Task::start_with_notify(
            task::TaskKind::Capture,
            7,
            move || unsafe {
                PostMessageW(notify_hwnd as HWND, WM_APP_TASK, 0, 0);
            },
            move |cancel| {
                native::capture(display.handle, cancel).map(|image| CaptureFrame {
                    image,
                    monitor: display,
                    auto_crop,
                })
            },
        )?);
        self.pending_windows = if auto_crop.is_none() {
            native::visible_windows(display.area, self.hwnd as isize)
        } else {
            vec![]
        };
        // Launch Stage-1 UIA metadata snapshot in parallel (non-blocking, ≤25ms, no Name/Value read).
        if auto_crop.is_none() && self.config.resolved_snap_mode() != ici::uia::SnapMode::Off {
            let skip = self.hwnd as isize;
            let mon_area = display.area;
            self.uia_task = task::Task::start_with_notify(
                task::TaskKind::Uia,
                2,
                move || unsafe {
                    PostMessageW(notify_hwnd as HWND, WM_APP_TASK, 0, 0);
                },
                move |cancel| Ok(uia::collect_stage1(mon_area, skip, cancel)),
            )
            .ok();
        } else {
            self.uia_task = None;
        }
        if let Err(e) = self.sync_timer() {
            self.frame = None;
            self.uia_task = None;
            self.pending_windows.clear();
            return Err(e);
        }
        Ok(())
    }
    pub(super) fn start_uia_stage2(&mut self, crop_local: Area) {
        let CaptureOrigin::Monitor(_) = self.capture_origin else {
            return;
        };
        let mon = self.s.screen;
        let crop_screen = Area::new(
            mon.x + crop_local.x,
            mon.y + crop_local.y,
            crop_local.w,
            crop_local.h,
        );
        let hwnd_hint = self.s.last_uia_hwnd;
        let skip = self.hwnd as isize;
        let notify_hwnd = self.hwnd as isize;
        self.uia_stage2_task = task::Task::start_with_notify(
            task::TaskKind::Uia,
            2,
            move || unsafe {
                PostMessageW(notify_hwnd as HWND, WM_APP_TASK, 0, 0);
            },
            move |cancel| Ok(uia::enrich_stage2(crop_screen, hwnd_hint, skip, cancel)),
        )
        .ok();
        let _ = self.sync_timer();
    }
    pub(super) fn switch_select_monitor(&mut self) -> Result<(), String> {
        if self.s.page != Page::Select || self.s.down.is_some() || self.waiting() {
            return Ok(());
        }
        let CaptureOrigin::Monitor(cur_handle) = self.capture_origin else {
            return Ok(());
        };
        let monitors = enum_monitors();
        if monitors.len() <= 1 {
            return Ok(());
        }
        let cur_idx = monitors
            .iter()
            .position(|m| m.handle == cur_handle)
            .unwrap_or(0);
        let next_mon = monitors[(cur_idx + 1) % monitors.len()];
        // Immediately discard the current monitor's full-screen frame and UIA snapshot before switching.
        self.s.input = None;
        self.s.uia_snapshot = None;
        self.uia_task = None;
        self.s.shade.take();
        self.s.windows.clear();
        self.s.page = Page::Hidden;
        self.hidden();
        self.start_monitor_capture(next_mon, None)
    }
    pub(super) fn open_files_async(&mut self, paths: Vec<PathBuf>) -> Result<(), String> {
        self.open_files_async_with_options(paths, None)
    }
    pub(super) fn open_files_async_with_options(
        &mut self,
        paths: Vec<PathBuf>,
        options: Option<ici::launch::LaunchOptions>,
    ) -> Result<(), String> {
        if paths.is_empty() || self.decode.is_some() {
            return Ok(());
        }
        let paths: Vec<PathBuf> = paths.into_iter().take(2).collect();
        self.pending_launch = options;
        let notify_hwnd = self.hwnd as isize;
        self.decode = Some(task::Task::start_with_notify(
            task::TaskKind::Decode,
            15,
            move || unsafe {
                PostMessageW(notify_hwnd as HWND, WM_APP_TASK, 0, 0);
            },
            move |cancel| {
                let mut imgs = Vec::with_capacity(paths.len());
                for path in paths {
                    if cancel.load(std::sync::atomic::Ordering::Acquire) {
                        return Err("이미지 열기 취소".into());
                    }
                    imgs.push(native::read_image_file(&path)?);
                }
                Ok(imgs)
            },
        )?);
        let _ = self.sync_timer();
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
                    owner: null_mut(),
                    display,
                });
            }
            Source::Clipboard => {
                let img = output::read_image(self.hwnd)?;
                self.open_image_directly(img, false, false)?
            }
            Source::Sample => {
                self.open(smoke::sample()?, display, vec![], None, CaptureOrigin::Demo)?
            }
            Source::Monitor => {
                self.start_monitor_capture(display, None)?;
            }
            Source::Repeat | Source::StitchSnap | Source::LoopSnap => {
                let Some((mon_handle, rect)) = self.last_region else {
                    return Err("다시 선택할 이전 영역이 없습니다.".into());
                };
                // Capture the saved monitor directly regardless of where the cursor currently sits.
                let target_mon = enum_monitors()
                    .into_iter()
                    .find(|m| m.handle == mon_handle)
                    .ok_or("이전 영역의 모니터를 찾을 수 없습니다. 새로 선택해 주세요.")?;
                self.capture_purpose = match source {
                    Source::StitchSnap => CapturePurpose::Stitch,
                    Source::LoopSnap => CapturePurpose::Loop,
                    _ => CapturePurpose::Normal,
                };
                self.start_monitor_capture(target_mon, Some(rect))?;
            }
        }
        Ok(())
    }
    pub(super) fn poll(&mut self) -> Result<bool, String> {
        let mut dirty = false;
        if let Some(until) = self.toast_until
            && Instant::now() >= until
        {
            self.toast_until = None;
            self.s.toast = None;
            let _ = self.sync_timer();
            dirty = true;
        }
        if let Some(at) = self.delay {
            let now = Instant::now();
            let Some(late) = now.checked_duration_since(at) else {
                let rem_secs = (at.saturating_duration_since(now).as_millis() as u32)
                    .div_ceil(1000)
                    .max(1);
                if rem_secs != self.countdown_secs {
                    self.countdown_secs = rem_secs;
                    if !self.countdown_hwnd.is_null() {
                        invalidate(self.countdown_hwnd);
                    }
                }
                return Ok(dirty);
            };
            self.destroy_countdown();
            if late > Duration::from_secs(1) {
                self.stop_capture();
                return Ok(dirty);
            }
            self.delay = None;
            let _ = self.sync_timer();
            self.call(Source::Monitor)?;
            return Ok(true);
        }
        if let Some(task) = &self.decode
            && let Some(result) = task.take()
        {
            self.decode = None;
            let opts = self.pending_launch.take();
            let _ = self.sync_timer();
            let imgs = result?;
            self.open_decoded_images_with_options(imgs, opts)?;
            dirty = true;
        }
        if let Some(task) = &self.frame {
            let Some(result) = task.take() else {
                return Ok(dirty);
            };
            self.frame = None;
            let _ = self.sync_timer();
            if self.s.page != Page::Hidden {
                // Discard stale frame if another mode (e.g. Pin Edit/OCR) opened while waiting.
                return Ok(dirty);
            }
            let CaptureFrame {
                image: img,
                monitor: m,
                auto_crop,
            } = result?;
            let purpose = std::mem::replace(&mut self.capture_purpose, CapturePurpose::Normal);
            let windows = std::mem::take(&mut self.pending_windows);
            if img.w != m.area.w || img.h != m.area.h {
                return Err("화면 크기가 달라졌습니다. 다시 선택하세요.".into());
            }
            if purpose != CapturePurpose::Normal
                && let Some(rect) = auto_crop
                && let Some(crop) = img.crop(rect)
            {
                // Full-screen frame (`img`) drops at end of this block immediately.
                match purpose {
                    CapturePurpose::Stitch => {
                        let st = self
                            .stitcher
                            .get_or_insert_with(ici::stitch::ScrollStitcher::new);
                        match st.push_frame(crop)? {
                            ici::stitch::StitchStep::Added {
                                total_height,
                                frames,
                                ..
                            } => {
                                self.tray.update(
                                    false,
                                    false,
                                    &format!("수동 스크롤 {frames}장 · {total_height}px — 직접 스크롤 후 트레이에서 추가하세요."),
                                );
                            }
                            ici::stitch::StitchStep::Duplicate => {
                                self.tray.update(
                                    false,
                                    false,
                                    "이전과 같은 화면이라 건너뛰었습니다.",
                                );
                            }
                            ici::stitch::StitchStep::Reversed => {
                                self.tray.update(
                                    false,
                                    false,
                                    "위로 되돌아간 화면이라 건너뛰었습니다.",
                                );
                            }
                            ici::stitch::StitchStep::LowConfidence => {
                                self.tray.update(
                                    false,
                                    false,
                                    "겹치는 영역을 찾지 못했습니다. 조금 덜 스크롤해 보세요.",
                                );
                            }
                            ici::stitch::StitchStep::LimitReached => {
                                self.tray.update(
                                    false,
                                    false,
                                    "최대 높이(24,000px) 또는 픽셀 한도에 도달했습니다.",
                                );
                            }
                        }
                    }
                    CapturePurpose::Loop => {
                        let origin = *self.loop_origin.get_or_insert_with(Instant::now);
                        let ts = origin.elapsed().as_millis() as u64;
                        if self.loop_buf.push(crop, ts) {
                            let n = self.loop_buf.len();
                            let kb = self.loop_buf.used_bytes().div_ceil(1024);
                            self.tray.update(
                                false,
                                false,
                                &format!("루프 프레임 {n}장 (RAM 약 {kb} KB · 디스크 0바이트)"),
                            );
                        } else {
                            self.tray.update(
                                false,
                                false,
                                "프레임이 96 MiB RAM 한도를 초과했습니다.",
                            );
                        }
                    }
                    CapturePurpose::Normal => {}
                }
                return Ok(true);
            }
            self.open(img, m, windows, auto_crop, CaptureOrigin::Monitor(m.handle))?;
            dirty = true;
        }
        if let Some(task) = &self.uia_task
            && let Some(result) = task.take()
        {
            self.uia_task = None;
            let _ = self.sync_timer();
            if self.s.page == Page::Select
                && let Ok(snap) = result
            {
                self.s.uia_snapshot = Some(snap);
                dirty = true;
            }
            // Otherwise drop immediately (never retain full-monitor UIA after Select).
        }
        if let Some(task) = &self.uia_stage2_task
            && let Some(result) = task.take()
        {
            self.uia_stage2_task = None;
            let _ = self.sync_timer();
            if matches!(self.s.page, Page::Edit | Page::Ocr)
                && let Ok(snap) = result
                && let Some(shot) = self.s.active_shot_mut()
            {
                let hints = ici::uia::detect_privacy_hints(Some(&snap), None);
                shot.uia = Some(snap);
                shot.redact_hints = hints;
                shot.redact_dismissed = false;
                dirty = true;
            }
        }
        if let Some(task) = &self.ai_task
            && let Some(result) = task.take()
        {
            self.ai_task = None;
            self.s.ocr_loading = false;
            let _ = self.sync_timer();
            dirty = true;
            if self.s.page == Page::Ocr {
                unsafe {
                    ShowWindow(self.entry, SW_SHOW);
                    EnableWindow(self.entry, 1);
                    if !self.s.show_help {
                        SetFocus(self.entry);
                    }
                }
                match result {
                    Ok(ai_res) => {
                        if let Some(text) = ai_res.text {
                            self.set_entry(&text);
                            self.s.ocr_source_label = "AI 추정 — 원문과 대조 후 사용";
                            self.s.hint = "AI 추정 결과입니다. 반드시 원본 화면과 대조해 수정한 뒤 복사하세요.".into();
                        }
                    }
                    Err(e) => {
                        self.s.hint = "로컬 AI 처리 실패 · 기존 원문을 유지합니다.".into();
                        return Err(e);
                    }
                }
            }
        }
        if let Some(task) = &self.text {
            let Some(result) = task.take() else {
                return Ok(dirty);
            };
            self.text = None;
            self.s.ocr_loading = false;
            let _ = self.sync_timer();
            if self.s.page != Page::Ocr {
                return Ok(dirty);
            }
            dirty = true;
            unsafe {
                ShowWindow(self.entry, SW_SHOW);
                EnableWindow(self.entry, 1);
                if !self.s.show_help {
                    SetFocus(self.entry);
                }
            }
            if let Some(langs) = native::cached_ocr_languages()
                && !langs.is_empty()
                && self.s.ocr_langs != langs
            {
                self.s.ocr_langs = langs;
                self.s.layout();
            }
            match result {
                Ok(mut reading) if !reading.text.trim().is_empty() => {
                    let sub_offset = self.ocr_sub_offset.take();
                    if self.ocr_boosted {
                        reading.words.retain(|w| w.bounds.w > 0 && w.bounds.h > 0);
                        for w in &mut reading.words {
                            w.bounds = Area::new(
                                w.bounds.x / 2,
                                w.bounds.y / 2,
                                (w.bounds.w / 2).max(1),
                                (w.bounds.h / 2).max(1),
                            );
                        }
                    }
                    if let Some((ox, oy)) = sub_offset {
                        for w in &mut reading.words {
                            w.bounds.x += ox;
                            w.bounds.y += oy;
                        }
                    }
                    self.set_entry(&reading.text);
                    self.s.ocr_format = 0;
                    self.s.ocr_selected_word = None;
                    let one = reading.one_line();
                    self.s.ocr_words = reading.words;
                    let drafts = [
                        reading.text,
                        one,
                        reading.table.unwrap_or_default(),
                        reading.markdown_table.unwrap_or_default(),
                    ];
                    self.s.ocr_originals = drafts.clone();
                    self.s.ocr_drafts = drafts;
                    self.s.ocr_source_label = "Windows OCR";
                    let ocr_reading = ici::ocr::Reading {
                        text: self.s.ocr_drafts[0].clone(),
                        table: None,
                        markdown_table: None,
                        words: self.s.ocr_words.clone(),
                    };
                    if let Some(shot) = self.s.active_shot_mut() {
                        let hints =
                            ici::uia::detect_privacy_hints(shot.uia.as_ref(), Some(&ocr_reading));
                        if !hints.is_empty() {
                            shot.redact_hints = hints;
                            shot.redact_dismissed = false;
                        }
                    }
                    self.s.hint =
                        "원본 단어 클릭(Ctrl+클릭 즉시 복사) · 드래그 추출 · Shift+드래그 부분 재인식"
                            .into();
                }
                Ok(_) => {
                    self.ocr_sub_offset = None;
                    self.s.ocr_words.clear();
                    self.s.ocr_selected_word = None;
                    let max_boost = native::ocr_max_dimension() / 2;
                    let can_boost = !self.ocr_boosted
                        && self
                            .s
                            .active_shot()
                            .is_some_and(|s| s.size().0 <= max_boost && s.size().1 <= max_boost);
                    self.s.hint = if can_boost {
                        "읽은 글자가 없습니다. Ctrl+B(작은 글씨 2×)로 다시 시도하거나 언어를 바꿔 보세요."
                    } else {
                        "읽은 글자가 없습니다. 다른 언어를 선택하거나 직접 입력하세요."
                    }
                    .into()
                }
                Err(e) => {
                    self.ocr_sub_offset = None;
                    self.s.ocr_words.clear();
                    self.s.ocr_selected_word = None;
                    self.s.hint =
                        "글자 인식 실패   ·   다른 언어나 이미지 복사를 사용하세요.".into();
                    return Err(e);
                }
            }
        }
        let _ = self.sync_timer();
        Ok(dirty)
    }
    pub(super) fn tray_action(&mut self, action: u32) -> Result<(), String> {
        match action {
            tray::EXIT => unsafe { PostQuitMessage(0) },
            tray::CANCEL => self.resume()?,
            tray::CALL => self.call(Source::Monitor)?,
            tray::REPEAT => self.call(Source::Repeat)?,
            tray::STITCH_SNAP => self.call(Source::StitchSnap)?,
            tray::STITCH_FINISH => {
                if let Some(st) = self.stitcher.take()
                    && let Some(img) = st.finish()
                {
                    self.open_image_directly(img, false, true)?;
                }
            }
            tray::LOOP_SNAP => self.call(Source::LoopSnap)?,
            tray::LOOP_INSPECT => {
                let n = self.loop_buf.len();
                if n >= 2
                    && let Some((a, b)) = self.loop_buf.extract_pair(0, n - 1)
                {
                    let opts = ici::launch::LaunchOptions {
                        page: ici::launch::LaunchPage::Inspect,
                        intent: Some(Intent::Compare),
                        diff: true,
                        auto_align: false,
                        tolerance: None,
                        common_crop: false,
                    };
                    self.open_decoded_images_with_options(vec![a, b], Some(opts))?;
                }
            }
            tray::LOOP_SAVE_APNG => {
                if self.loop_buf.len() >= 2 {
                    self.pending_modal = Some(Modal::SaveApng { owner: self.hwnd });
                }
            }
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
            tray::TOGGLE_PINS => {
                self.pins_hidden = !self.pins_hidden;
                let show = !self.pins_hidden;
                for pin in &self.pins {
                    pin.set_visible(show);
                }
                self.tray.update(
                    false,
                    self.s.pending(),
                    if self.pins_hidden {
                        "모든 고정 창을 잠시 숨겼습니다."
                    } else {
                        "고정 창을 다시 표시했습니다."
                    },
                );
            }
            tray::CLEAR_PINS => {
                self.editing_pin = None;
                self.pins_hidden = false;
                self.pins.clear();
            }
            i if i >= tray::KEY => {
                let idx = (i - tray::KEY) as usize;
                if !self.tray.set_key(idx) {
                    return Err("이미 사용 중인 단축키입니다.".into());
                }
                self.config.shortcut = Some(idx);
                self.config.hotkey = None;
                self.save_config();
                let shortcut_str = self.tray.shortcut().to_string();
                self.tray.update(
                    false,
                    self.s.pending(),
                    &format!("화면 선택   {shortcut_str}"),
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
                self.open(img, display, vec![], None, CaptureOrigin::File)?;
            }
            ModalResult::SaveFile(Some(pin_hwnd), Some(name), _) => {
                if let Some(pin) = self.pins.iter().find(|p| p.hwnd == pin_hwnd) {
                    ici::save::save_png(&name, &pin.image).map_err(|e| {
                        format!("PNG를 저장하지 못했습니다. 다른 이름이나 폴더로 시도하세요.\n{e}")
                    })?;
                    self.tray
                        .update(false, self.s.pending(), "고정 이미지를 PNG로 저장했습니다.");
                }
            }
            ModalResult::SaveFile(None, Some(name), keep_open) => {
                ici::save::save_png(&name, self.s.output()?.as_ref()).map_err(|e| {
                    format!("PNG를 저장하지 못했습니다. 다른 이름이나 폴더로 시도하세요.\n{e}")
                })?;
                if keep_open {
                    self.show_toast("PNG로 저장했습니다 · 계속 작업", false);
                } else {
                    self.finish();
                    self.tray.update(false, false, "PNG로 저장했습니다.");
                }
            }
            ModalResult::SaveIdkClip(Some(name)) => {
                let json = self.build_idk_clip()?;
                ici::context::save_idk_clip(&name, &json).map_err(|e| {
                    format!(
                        ".idk.clip.json 파일을 저장하지 못했습니다. 다른 이름이나 폴더로 시도하세요.\n{e}"
                    )
                })?;
                self.show_toast("idk 클립(.idk.clip.json)을 저장했습니다.", false);
            }
            ModalResult::SaveApng(Some(name)) => {
                ici::loop_buf::save_apng(&name, &self.loop_buf).map_err(|e| {
                    format!("APNG를 저장하지 못했습니다. 다른 이름이나 폴더로 시도하세요.\n{e}")
                })?;
                self.tray
                    .update(false, false, "마이크로 루프를 APNG로 저장했습니다.");
            }
            ModalResult::ConfirmPublishMcp(true, context_json) => {
                if let Some(req) = self.active_point_req.take() {
                    let resp = ici::mcp::context_tool_response(&req.req.id, &context_json);
                    req.reply(resp);
                    self.s.mcp_banner = None;
                    self.finish();
                    self.tray
                        .update(false, false, "요청한 MCP 클라이언트에 1회 전송했습니다.");
                } else if let Some(server) = &self.mcp {
                    server.publish_context(context_json);
                    self.show_toast("MCP 1회용 슬롯(120초)에 발행했습니다.", false);
                }
            }
            ModalResult::ConfirmOcr(true, tag, boost, persist_lang) => {
                self.start_ocr(tag, boost, true, persist_lang)?;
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
        self.open_image_arc_directly(std::sync::Arc::new(img), ocr, replace_session)
    }

    #[cfg(test)]
    pub(super) fn open_decoded_images(&mut self, imgs: Vec<Image>) -> Result<(), String> {
        self.open_decoded_images_with_options(imgs, None)
    }

    pub(super) fn open_decoded_images_with_options(
        &mut self,
        imgs: Vec<Image>,
        options: Option<ici::launch::LaunchOptions>,
    ) -> Result<(), String> {
        let mut iter = imgs.into_iter();
        let Some(first) = iter.next() else {
            return Ok(());
        };
        if let Some(second) = iter.next() {
            self.finish();
            self.previous = unsafe { GetForegroundWindow() };
            let m = monitor()?;
            self.s.screen = m.area;
            self.s.scale = Session::compute_scale(m.area, m.dpi);
            self.s.shots.push(ici::edit::Shot::new(first));
            self.s.shots.push(ici::edit::Shot::new(second));
            self.s.active_idx = 1;
            let opts = options.unwrap_or_default();
            if let Some(intent) = opts.intent {
                self.s.intent = intent;
            }
            if opts.wants_inspect() {
                self.s.show(Page::Inspect)?;
                if let Some(view) = &mut self.s.inspect {
                    if opts.common_crop && !view.exact {
                        let _ = view.toggle_common_crop();
                    }
                    if let Some(tol) = opts.tolerance {
                        let _ = view.set_tolerance(tol);
                    }
                    if opts.auto_align && view.can_measure() {
                        let _ = view.auto_align();
                    }
                    if opts.diff && view.can_measure() {
                        let _ = view.set_mode(inspect::InspectMode::Diff, false);
                    }
                    self.s.preview = Some(view.view());
                    self.s.zoom = Default::default();
                    self.s.invalidate_scaled();
                    self.s.layout();
                }
            } else {
                self.s.show(Page::Pair)?;
            }
            self.display()?;
            return Ok(());
        }
        if self.s.page == Page::Edit && self.s.shots.len() == 1 {
            self.s.shots.push(ici::edit::Shot::new(first));
            self.s.active_idx = 1;
            if let Err(e) = self.s.show(Page::Pair) {
                self.s.shots.pop();
                self.s.active_idx = 0;
                return Err(e);
            }
            self.show_toast("이미지 파일을 B 참고 화면으로 열었습니다.", false);
            return Ok(());
        }
        self.open_image_directly(first, false, true)
    }

    pub(super) fn open_image_arc_directly(
        &mut self,
        img: std::sync::Arc<Image>,
        ocr: bool,
        replace_session: bool,
    ) -> Result<(), String> {
        self.stop_capture();
        if self.s.page != Page::Hidden
            || (replace_session && !self.s.shots.is_empty())
            || self.s.shots.len() >= 2
        {
            self.finish();
        }
        self.previous = unsafe { GetForegroundWindow() };
        let m = monitor()?;
        self.swatch = None;
        self.capture_origin = CaptureOrigin::None;
        self.s.screen = m.area;
        self.s.scale = Session::compute_scale(m.area, m.dpi);
        self.s.shots.push(ici::edit::Shot::from_arc(img));
        self.s.active_idx = self.s.shots.len() - 1;
        self.s.editing_from_pair = false;
        self.s.tool = ici::edit::Tool::Arrow;
        if let Err(e) = self.s.show(Page::Edit) {
            self.finish();
            return Err(e);
        }
        self.tray.update(false, false, "");
        if let Err(e) = self.display() {
            self.finish();
            return Err(e);
        }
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
        origin: CaptureOrigin,
    ) -> Result<(), String> {
        self.hide_entry();
        self.swatch = None;
        self.capture_origin = origin;
        self.s.begin(img, m.area, m.dpi);
        self.s.monitor_count = if matches!(origin, CaptureOrigin::Monitor(_)) {
            enum_monitors().len().max(1)
        } else {
            1
        };
        if self.s.shots.is_empty() {
            if let Some(q) = self.pending_quick.take() {
                self.s.quick = q;
            } else if let Some(dq) = self.config.default_quick {
                self.s.quick = match dq {
                    ici::config::DefaultQuick::Edit => Quick::Edit,
                    ici::config::DefaultQuick::Copy => Quick::Copy,
                    ici::config::DefaultQuick::Text => Quick::Text,
                    ici::config::DefaultQuick::Pin => Quick::Pin,
                };
            }
        }
        self.s.windows = windows;
        self.s.snap_mode = if self.s.windows.is_empty() && self.uia_task.is_none() {
            ici::uia::SnapMode::Off
        } else {
            self.config.resolved_snap_mode()
        };
        let candidate_same = match origin {
            CaptureOrigin::Demo => self.demo_last_crop,
            CaptureOrigin::Monitor(handle) => self
                .last_region
                .and_then(|(mon, rect)| (mon == handle).then_some(rect)),
            CaptureOrigin::File | CaptureOrigin::None => None,
        };
        if let Some(rect) = candidate_same
            && self
                .s
                .input
                .as_ref()
                .is_some_and(|i| i.bounds().clip(rect) == Some(rect))
        {
            self.s.same_rect = Some(rect);
        }
        if let Some(rect) = auto_crop
            && self
                .s
                .input
                .as_ref()
                .is_some_and(|i| i.bounds().clip(rect) == Some(rect))
        {
            self.s.same_rect = Some(rect);
            if self.s.select_same_rect()? {
                self.paint_buffer.take();
                if let Err(e) = self.display() {
                    self.finish();
                    return Err(e);
                }
                return Ok(());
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
        if let Err(e) = self.display() {
            self.finish();
            return Err(e);
        }
        Ok(())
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
            let len = GetWindowTextLengthW(self.entry);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; len as usize + 1];
            let n = GetWindowTextW(self.entry, buf.as_mut_ptr(), buf.len() as _);
            if n <= 0 {
                return String::new();
            }
            String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())])
        }
    }
    fn hide_entry(&mut self) {
        self.text = None;
        self.ocr_sub_offset = None;
        self.s.ocr_loading = false;
        self.s.ocr_boosted = false;
        self.s.ocr_source_label = "";
        CALLOUT_PLAIN_ENTER.with(|c| c.set(false));
        let _ = self.sync_timer();
        self.s.ocr_drafts = Default::default();
        self.s.ocr_originals = Default::default();
        self.s.ocr_words.clear();
        self.s.ocr_selected_word = None;
        self.s.ocr_drag_rect = None;
        self.s.ocr_format = 0;
        self.s.callout_at = None;
        self.s.callout_tail = None;
        self.s.editing_callout_idx = None;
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
        CALLOUT_PLAIN_ENTER.with(|c| c.set(page == Page::Callout));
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
                    Page::Callout => 96,
                    Page::Note => 500,
                    _ => 512 * 1024,
                },
                0,
            );
            self.set_entry(value);
            SetWindowPos(self.entry, HWND_TOP, r.x, r.y, r.w, r.h, SWP_SHOWWINDOW);
            SetFocus(self.entry);
        }
        Ok(())
    }
    fn ocr_is_dirty(&self, current_text: &str) -> bool {
        if self.s.page != Page::Ocr {
            return false;
        }
        if current_text != self.s.ocr_originals[self.s.ocr_format] {
            return true;
        }
        (0..4).any(|i| i != self.s.ocr_format && self.s.ocr_drafts[i] != self.s.ocr_originals[i])
    }
    pub(super) fn start_ocr_region(&mut self, crop: Area) -> Result<(), String> {
        if self.text.is_some() {
            return Ok(());
        }
        let Some(full) = self.s.active_shot().map(ici::edit::Shot::visible) else {
            return Ok(());
        };
        let Some(sub) = full.crop(crop) else {
            return Ok(());
        };
        self.ocr_sub_offset = Some((crop.x, crop.y));
        self.ocr_boosted = false;
        self.s.ocr_boosted = false;
        self.s.ocr_loading = true;
        let tag = self.s.language.clone();
        let notify_hwnd = self.hwnd as isize;
        self.text = Some(task::Task::start_with_notify(
            task::TaskKind::Ocr,
            16,
            move || unsafe {
                PostMessageW(notify_hwnd as HWND, WM_APP_TASK, 0, 0);
            },
            move |cancel| native::recognize_layout(&sub, &tag, cancel),
        )?);
        if let Err(e) = self.sync_timer() {
            self.text = None;
            self.ocr_sub_offset = None;
            self.s.ocr_loading = false;
            return Err(e);
        }
        unsafe {
            ShowWindow(self.entry, SW_HIDE);
            EnableWindow(self.entry, 0);
            SetFocus(self.hwnd);
        }
        self.s.hint = "선택한 부분만 다시 읽고 있습니다…".into();
        Ok(())
    }
    fn start_ocr(
        &mut self,
        tag: String,
        boost: bool,
        confirmed: bool,
        persist_lang: bool,
    ) -> Result<(), String> {
        if self.text.is_some() {
            return Ok(());
        }
        let Some((w, h)) = self.s.active_shot().map(ici::edit::Shot::size) else {
            return Ok(());
        };
        if let Some(langs) = native::cached_ocr_languages()
            && !langs.is_empty()
        {
            self.s.ocr_langs = langs;
        }
        let boost_limit = (native::ocr_max_dimension() / 2).min(2048);
        if boost && (w > boost_limit || h > boost_limit) {
            self.s.hint = format!(
                "작은 글자 확대는 {boost_limit} × {boost_limit} 이내에서 사용할 수 있습니다. X로 더 좁게 잘라 주세요."
            );
            return Ok(());
        }
        let existing = if self.s.page == Page::Ocr {
            self.read_entry()
        } else {
            String::new()
        };
        // Zero-modal instant language/2× switch whenever the user has not edited the text.
        if !confirmed && self.ocr_is_dirty(&existing) {
            self.pending_modal = Some(Modal::ConfirmOcr {
                owner: self.hwnd,
                tag,
                boost,
                persist_lang,
            });
            return Ok(());
        }
        if persist_lang {
            self.config.ocr_lang = (!tag.is_empty()).then(|| tag.clone());
            self.save_config();
        }
        // Try Zero-OCR lossless extraction from post-crop Stage-2 UIA first (<1ms).
        if !boost
            && self.s.page != Page::Ocr
            && let Some(uia_snap) = self.s.active_shot().and_then(|s| s.uia.as_ref())
            && let Some(reading) = uia_snap.extract_reading()
        {
            let excluded = uia_snap.password_fields_excluded;
            self.ocr_sub_offset = None;
            self.ocr_boosted = false;
            self.s.ocr_boosted = false;
            self.s.ocr_loading = false;
            self.s.ocr_source_label = "UIA 원본";
            self.entry_page(Page::Ocr, &reading.text)?;
            self.set_entry(&reading.text);
            self.s.ocr_format = 0;
            self.s.ocr_selected_word = None;
            let one = reading.one_line();
            self.s.ocr_words = reading.words.clone();
            let drafts = [
                reading.text.clone(),
                one,
                reading.table.clone().unwrap_or_default(),
                reading.markdown_table.clone().unwrap_or_default(),
            ];
            self.s.ocr_originals = drafts.clone();
            self.s.ocr_drafts = drafts;
            if let Some(shot) = self.s.active_shot_mut() {
                let hints = ici::uia::detect_privacy_hints(shot.uia.as_ref(), Some(&reading));
                if !hints.is_empty() {
                    shot.redact_hints = hints;
                    shot.redact_dismissed = false;
                }
            }
            self.s.hint = if excluded > 0 {
                format!(
                    "UIA 원본 추출 (비밀번호 입력칸 {excluded}곳 제외됨) · Ctrl+B로 Windows OCR 2× 전환"
                )
            } else {
                "UIA 원본 추출 (무손실) · Ctrl+B로 Windows OCR 2× 전환".into()
            };
            return Ok(());
        }
        self.ocr_sub_offset = None;
        self.s.ocr_source_label = "";
        self.entry_page(Page::Ocr, &existing)?;
        self.s.language = tag.clone();
        self.s.layout();
        self.ocr_boosted = boost;
        self.s.ocr_boosted = boost;
        self.s.ocr_loading = true;
        let Some(shot) = self.s.active_shot() else {
            self.s.ocr_loading = false;
            return Ok(());
        };
        let image = shot.visible();
        let notify_hwnd = self.hwnd as isize;
        self.text = Some(task::Task::start_with_notify(
            task::TaskKind::Ocr,
            16,
            move || unsafe {
                PostMessageW(notify_hwnd as HWND, WM_APP_TASK, 0, 0);
            },
            move |cancel| {
                if boost {
                    let enhanced = ici::ocr::enhance(&image)?;
                    native::recognize_layout(&enhanced, &tag, cancel)
                } else {
                    native::recognize_layout(&image, &tag, cancel)
                }
            },
        )?);
        if let Err(e) = self.sync_timer() {
            self.text = None;
            self.s.ocr_loading = false;
            return Err(e);
        }
        unsafe {
            ShowWindow(self.entry, SW_HIDE);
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
            // Shrink to 1x1 while hidden so DWM releases any 4K redirection surface when idle.
            SetWindowPos(
                self.hwnd,
                null_mut(),
                0,
                0,
                1,
                1,
                SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if IsWindow(self.previous) != 0 {
                SetForegroundWindow(self.previous);
            }
        }
    }
    pub(super) fn finish(&mut self) {
        if let Some(req) = self.active_point_req.take() {
            req.cancel();
        }
        self.s.mcp_banner = None;
        self.stop_capture();
        self.decode = None;
        self.uia_task = None;
        self.uia_stage2_task = None;
        self.ai_task = None;
        self.pending_launch = None;
        self.editing_pin = None;
        self.toast_until = None;
        self.practice = false;
        self.capture_origin = CaptureOrigin::None;
        self.demo_last_crop = None;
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
        self.uia_task = None;
        self.uia_stage2_task = None;
        let _ = self.sync_timer();
        self.s.input = None;
        self.s.uia_snapshot = None;
        self.s.shade.take();
        self.s.windows.clear();
        self.swatch = None;
        self.paint_buffer.take();
        self.s.shots.truncate(1);
        self.s.active_idx = 0;
        self.s.editing_from_pair = false;
        let m = match monitor() {
            Ok(m) => m,
            Err(e) => {
                self.finish();
                return Err(e);
            }
        };
        self.s.screen = m.area;
        self.s.scale = Session::compute_scale(m.area, m.dpi);
        if let Err(e) = self.s.show(Page::Edit) {
            self.finish();
            return Err(e);
        }
        self.tray.update(false, false, "");
        if let Err(e) = self.display() {
            self.finish();
            return Err(e);
        }
        Ok(())
    }
    pub(super) fn escape(&mut self) -> Result<(), String> {
        self.pressed = None;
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
        unsafe {
            ReleaseCapture();
        }
        match self.s.page {
            Page::Ocr | Page::Note | Page::Callout => {
                self.hide_entry();
                self.s.show(self.back)?
            }
            Page::Select if !self.s.shots.is_empty() => self.resume()?,
            Page::Edit if self.s.shots.len() == 2 && self.s.editing_from_pair => {
                self.s.editing_from_pair = false;
                self.s.references = None;
                self.s.show(Page::Pair)?
            }
            Page::Edit if self.s.shots.len() == 2 => self.resume()?,
            Page::Inspect => self.s.show(Page::Pair)?,
            Page::Pair => self.s.edit_shot(1, false)?,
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
                    self.s.invalidate_scaled();
                }
            }
            AutoAlign => {
                if let Some(view) = &mut self.s.inspect {
                    match view.auto_align() {
                        Ok((dx, dy)) => {
                            self.s.preview = Some(view.view());
                            self.s.invalidate_scaled();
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
            CommonCrop => {
                let changed = if let Some(view) = &mut self.s.inspect {
                    let on = view.toggle_common_crop()?;
                    let pic = view.view();
                    let (cw, ch) = view.common_dims();
                    Some((on, pic, cw, ch))
                } else {
                    None
                };
                if let Some((on, pic, cw, ch)) = changed {
                    self.s.preview = Some(pic);
                    self.s.zoom = Default::default();
                    self.s.invalidate_scaled();
                    self.s.layout();
                    self.show_toast(
                        if on {
                            format!("공통 영역(좌상단 {cw}×{ch} px) 정밀 대조를 켰습니다.")
                        } else {
                            "원본 비율 가운데 정렬 미리보기로 돌아갔습니다.".into()
                        },
                        false,
                    );
                }
            }
            Mark(tool) => {
                if tool == ici::edit::Tool::Mask && self.s.tool == ici::edit::Tool::Mask {
                    self.s.mask_match_bg = !self.s.mask_match_bg;
                    self.show_toast(
                        if self.s.mask_match_bg {
                            "가림 모드: 주변 배경색 맞춤"
                        } else {
                            "가림 모드: 진한 단색"
                        },
                        false,
                    );
                } else if tool == ici::edit::Tool::Highlight
                    && self.s.tool == ici::edit::Tool::Highlight
                {
                    self.s.highlight_spotlight = !self.s.highlight_spotlight;
                    self.show_toast(
                        if self.s.highlight_spotlight {
                            "강조 모드: 주변 어둡게 (스포트라이트)"
                        } else {
                            "강조 모드: 테두리 강조"
                        },
                        false,
                    );
                }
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
                let next = (idx + 1) % colors.len();
                let new_color = colors[next];
                self.s.ink.color = new_color;
                self.config.ink_color = Some(new_color);
                self.save_config();
                if self.s.page == Page::Edit
                    && let Some((w, h)) = self.s.active_shot().map(ici::edit::Shot::size)
                    && self.s.active_shot().is_some_and(|s| s.selected().is_some())
                {
                    let updated = self.s.mutate_active_shot(|shot| {
                        shot.modify_selected(|m, ink| {
                            ink.color = new_color;
                            if m.tool == ici::edit::Tool::Callout
                                && let Some(txt) = m.label.as_deref()
                            {
                                m.stamp = draw::render_callout_stamp(txt, *ink, w, h)
                                    .map(std::sync::Arc::new);
                            }
                            true
                        })
                    });
                    self.s.refresh_edit_preview();
                    if updated == Some(true) {
                        self.show_toast(
                            format!(
                                "선택 표시 색 변경: {} ({}/{})",
                                ici::marks::ink_name(new_color),
                                next + 1,
                                colors.len()
                            ),
                            false,
                        );
                        return Ok(());
                    }
                }
                self.show_toast(
                    format!(
                        "잉크 색: {} ({}/{})",
                        ici::marks::ink_name(new_color),
                        next + 1,
                        colors.len()
                    ),
                    false,
                );
            }
            Weight => {
                let new_weight = self.s.ink.weight % 3 + 1;
                self.s.ink.weight = new_weight;
                self.config.ink_weight = Some(new_weight);
                self.save_config();
                if self.s.page == Page::Edit
                    && let Some((w, h)) = self.s.active_shot().map(ici::edit::Shot::size)
                    && self.s.active_shot().is_some_and(|s| s.selected().is_some())
                {
                    let updated = self.s.mutate_active_shot(|shot| {
                        shot.modify_selected(|m, ink| {
                            ink.weight = new_weight;
                            if m.tool == ici::edit::Tool::Callout
                                && let Some(txt) = m.label.as_deref()
                            {
                                m.stamp = draw::render_callout_stamp(txt, *ink, w, h)
                                    .map(std::sync::Arc::new);
                            }
                            true
                        })
                    });
                    self.s.refresh_edit_preview();
                    if updated == Some(true) {
                        self.show_toast(
                            format!("선택 표시 굵기 {}단계로 변경했습니다.", new_weight),
                            false,
                        );
                        return Ok(());
                    }
                }
                self.show_toast(format!("선 굵기 {}단계로 변경했습니다.", new_weight), false);
            }
            Undo | Redo => {
                self.swatch = None;
                let Some(changed) = self.s.mutate_active_shot(|shot| {
                    if action == Undo {
                        shot.undo()
                    } else {
                        shot.redo()
                    }
                }) else {
                    return Ok(());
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
            Reference if self.practice => self.open(
                smoke::reference()?,
                monitor()?,
                vec![],
                None,
                CaptureOrigin::Demo,
            )?,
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
                let tail = self.s.callout_tail.take();
                let editing_idx = self.s.editing_callout_idx.take();
                self.hide_entry();
                if !text.trim().is_empty()
                    && let Some((w, h)) = self.s.active_shot().map(ici::edit::Shot::size)
                {
                    let trimmed = text.trim();
                    if let Some(idx) = editing_idx {
                        self.s.preview.take();
                        if let Some(shot) = self.s.active_shot_mut() {
                            shot.select(Some(idx));
                            let _ = shot.modify_selected(|m, ink| {
                                m.label = Some(trimmed.into());
                                m.stamp = draw::render_callout_stamp(trimmed, *ink, w, h)
                                    .map(std::sync::Arc::new);
                                true
                            });
                        }
                    } else {
                        let stamp = draw::render_callout_stamp(trimmed, self.s.ink, w, h)
                            .map(std::sync::Arc::new);
                        let pos = if let Some(st) = &stamp {
                            Point::new(
                                (at.x - st.w / 2).clamp(0, (w - st.w).max(0)),
                                (at.y - st.h / 2).clamp(0, (h - st.h).max(0)),
                            )
                        } else {
                            at
                        };
                        self.s.preview.take();
                        let mark = ici::edit::Mark::callout_with_tail(pos, tail, trimmed, stamp);
                        let ink = self.s.ink;
                        if let Some(shot) = self.s.active_shot_mut() {
                            shot.commit(mark, ink);
                        }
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
            Accept => {
                self.s.editing_from_pair = false;
                self.s.references = None;
                self.s.show(Page::Pair)?
            }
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
                let auto = self.s.recommended_pair_vertical();
                let next = match self.s.pair_vertical {
                    None => Some(!auto),
                    Some(v) if v != auto => Some(auto),
                    Some(_) => None,
                };
                self.s.pair_vertical = next;
                self.config.pair_vertical = next;
                self.save_config();
                self.s.show(Page::Pair)?;
                let label = match next {
                    Some(true) => "위·아래 세로 배치",
                    Some(false) => "좌·우 가로 배치",
                    None => "자동 배치 추천으로 복원했습니다.",
                };
                self.show_toast(label, false);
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
                self.start_ocr(lang, false, false, false)?
            }
            OcrAuto => self.start_ocr(String::new(), false, false, true)?,
            OcrLang(idx) => {
                if let Some((tag, _)) = self.s.ocr_langs.get(idx).cloned() {
                    self.start_ocr(tag, false, false, true)?
                }
            }
            Boost => {
                let lang = self.s.language.clone();
                self.start_ocr(lang, !self.ocr_boosted, false, false)?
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
            Save => self.save_current(false),
            ExportIdkClip => self.export_idk_clip_prompt(),
            PublishMcp => self.publish_mcp_prompt()?,
            CodeBlock => {
                if self.s.page == Page::Ocr && !self.s.ocr_drafts[0].is_empty() {
                    let reading = ici::ocr::Reading {
                        text: self.s.ocr_drafts[0].clone(),
                        table: None,
                        markdown_table: None,
                        words: self.s.ocr_words.clone(),
                    };
                    let fenced = reading.format_code_block();
                    self.set_entry(&fenced);
                    self.s.hint =
                        "들여쓰기를 추정한 코드 블록입니다. 원본과 비교한 뒤 복사하세요.".into();
                }
            }
            AiRefine => self.start_ai_refine()?,
            Pin => self.add_pin()?,
            Color => {
                let force_rgb =
                    self.s.page == Page::Edit && unsafe { GetKeyState(VK_SHIFT as _) < 0 };
                self.copy_color(self.s.page == Page::Edit, force_rgb)?
            }
            Text => {
                output::copy_text(self.hwnd, &self.s.request())?;
                self.finish();
                self.tray.update(false, false, "요청 문장을 복사했습니다.");
            }
            Copy => self.copy_current(false)?,
        }
        Ok(())
    }

    pub(super) fn copy_color(&mut self, keep_open: bool, force_rgb: bool) -> Result<(), String> {
        let Some(rgb) = self.swatch else {
            self.s.hint = "이미지 위에서 C 키를 눌러 색상을 복사하세요.".into();
            return Ok(());
        };
        let fmt = if force_rgb {
            ici::config::ColorFormat::Rgb
        } else {
            self.config.color_format.unwrap_or_default()
        };
        let text = fmt.format(rgb);
        output::copy_text(self.hwnd, &text)?;
        if keep_open {
            self.show_toast(format!("{text} 색상을 복사했습니다 · 계속 작업"), false);
        } else {
            self.finish();
            self.tray
                .update(false, false, &format!("{text} 색상을 복사했습니다."));
        }
        Ok(())
    }

    pub(super) fn save_current(&mut self, keep_open: bool) {
        self.pending_modal = Some(Modal::SaveFile {
            owner: self.hwnd,
            prefix: self.s.save_prefix(),
            pin_hwnd: None,
            keep_open,
        });
    }

    pub(super) fn publish_mcp_prompt(&mut self) -> Result<(), String> {
        if self.mcp.is_none() && self.active_point_req.is_none() {
            self.show_toast(
                "MCP가 꺼져 있습니다. ici.ini에서 mcp_enabled = true로 켜세요.",
                true,
            );
            return Ok(());
        }
        let (context_json, summary, has_warning) = self.build_current_context_packet()?;
        self.pending_modal = Some(Modal::ConfirmPublishMcp {
            owner: self.hwnd,
            context_json,
            summary,
            has_warning,
        });
        Ok(())
    }

    fn build_current_context_packet(&self) -> Result<(String, String, bool), String> {
        let shot = self.s.active_shot().ok_or("전송할 화면이 없습니다.")?;
        let img = shot.visible();
        let png = img.png()?;
        let sha = ici::context::sha256_hex(&png);
        let b64 = ici::context::base64_encode(&png);
        let uia_export = shot
            .uia
            .as_ref()
            .map(ici::uia::UiaSnapshot::to_context_export);
        let ocr_reading =
            (self.s.page == Page::Ocr && !self.s.ocr_drafts[0].is_empty()).then(|| {
                ici::ocr::Reading {
                    text: self.s.ocr_drafts[0].clone(),
                    table: (!self.s.ocr_drafts[2].is_empty()).then(|| self.s.ocr_drafts[2].clone()),
                    markdown_table: (!self.s.ocr_drafts[3].is_empty())
                        .then(|| self.s.ocr_drafts[3].clone()),
                    words: self.s.ocr_words.clone(),
                }
            });
        let ocr_source = if self.s.ocr_source_label == "UIA 원본" {
            ici::context::OcrSource::Uia
        } else if self.s.ocr_source_label.starts_with("AI 추정") {
            ici::context::OcrSource::LocalAi
        } else {
            ici::context::OcrSource::WinrtOcr
        };
        let ocr_export = ocr_reading.as_ref().map(|r| ici::context::OcrExport {
            source: ocr_source,
            language: &self.s.language,
            reading: r,
        });
        let unapplied = shot.unapplied_redact_count();
        let pw_excluded = shot.uia.as_ref().map_or(0, |u| u.password_fields_excluded);
        let masked_count = shot
            .editable_marks()
            .filter(|(m, _)| m.tool == ici::edit::Tool::Mask)
            .count();
        let diff_spec = self.s.inspect.as_ref().map(|insp| {
            ici::context::DiffSpec::from_inspect(insp, self.s.intent, &self.s.request())
        });
        let now = output::utc_now_rfc3339();
        let json = ici::context::build_context_packet_json(
            shot,
            &ici::context::ContextPacketOptions {
                packet_id: None,
                created_at_utc: &now,
                intent: (self.s.shots.len() >= 2).then_some(self.s.intent),
                note: &shot.note,
                image_w: img.w,
                image_h: img.h,
                image_sha256: &sha,
                delivery: ici::context::ImageDelivery::InlineBase64(&b64),
                privacy_hints: ici::context::PrivacyHintsSummary {
                    unapplied_redact_hints: unapplied,
                    password_fields_excluded: pw_excluded,
                },
                uia: uia_export.as_ref(),
                ocr: ocr_export,
                diff: diff_spec.as_ref(),
            },
        );
        let kb = json.len().div_ceil(1024);
        let target = if let Some(req) = &self.active_point_req {
            format!("{} (PID {})", req.req.client_name, req.req.client_pid)
        } else {
            "MCP 1회용 슬롯 (120초 TTL)".to_string()
        };
        let warn_line = if unapplied > 0 {
            format!("\n\n⚠ 미적용 개인정보 가림 제안 {unapplied}곳이 남아 있습니다.")
        } else {
            String::new()
        };
        let summary = format!(
            "대상: {target}\n크기: {}×{} px (약 {kb} KB)\n적용된 가림: {masked_count}곳 · 비밀번호 제외: {pw_excluded}곳{warn_line}\n\n이 내용만 1회 전송합니다. 계속할까요?",
            img.w, img.h
        );
        Ok((json, summary, unapplied > 0))
    }

    pub(super) fn start_ai_refine(&mut self) -> Result<(), String> {
        if self.ai_task.is_some() {
            return Ok(());
        }
        let Some(endpoint) = self.config.ai_endpoint.clone() else {
            self.show_toast(
                "로컬 AI가 꺼져 있습니다. ici.ini에서 ai_endpoint(루프백)를 설정하세요.",
                true,
            );
            return Ok(());
        };
        let model = self.config.ai_model.clone().unwrap_or_default();
        let Some(shot) = self.s.active_shot() else {
            return Ok(());
        };
        let img = shot.visible();
        let notify_hwnd = self.hwnd as isize;
        let provider = ai::FoundryLocalProvider { endpoint, model };
        let task_kind = if self.s.ocr_format == 3 {
            ici::ai::AiTask::ComplexTableMarkdown
        } else {
            ici::ai::AiTask::CodeBlock
        };
        self.s.ocr_loading = true;
        self.ai_task = Some(task::Task::start_with_notify(
            task::TaskKind::Ai,
            25,
            move || unsafe {
                PostMessageW(notify_hwnd as HWND, WM_APP_TASK, 0, 0);
            },
            move |cancel| {
                use ici::ai::LocalAiProvider;
                provider.run(task_kind, &img, cancel)
            },
        )?);
        let _ = self.sync_timer();
        Ok(())
    }

    pub(super) fn export_idk_clip_prompt(&mut self) {
        if self.s.shots.is_empty() {
            return;
        }
        self.pending_modal = Some(Modal::SaveIdkClip {
            owner: self.hwnd,
            prefix: self.s.save_prefix(),
        });
    }

    pub(super) fn apply_redact_hints(&mut self) {
        let match_bg = self.s.mask_match_bg;
        let ink = self.s.ink;
        let applied = self
            .s
            .mutate_active_shot(|shot| {
                let masks: Vec<Area> = shot
                    .editable_marks()
                    .filter(|(m, _)| m.tool == ici::edit::Tool::Mask)
                    .map(|(m, _)| Area::span(m.a, m.b))
                    .collect();
                let to_apply: Vec<Area> = shot
                    .redact_hints
                    .iter()
                    .filter(|h| masks.iter().all(|m| m.clip(h.bounds).is_none()))
                    .map(|h| h.bounds)
                    .collect();
                let mut count = 0usize;
                for r in to_apply {
                    let mut m = ici::edit::Mark::simple(
                        ici::edit::Tool::Mask,
                        Point::new(r.x, r.y),
                        Point::new(r.right(), r.bottom()),
                    );
                    m.match_bg = match_bg;
                    if shot.commit(m, ink) {
                        count += 1;
                    }
                }
                shot.redact_dismissed = true;
                count
            })
            .unwrap_or(0);
        self.s.refresh_edit_preview();
        if applied > 0 {
            self.show_toast(
                format!("가림 제안 {applied}곳을 불투명 가림으로 적용했습니다."),
                false,
            );
        }
    }

    pub(super) fn dismiss_redact_hints(&mut self) {
        if let Some(shot) = self.s.active_shot_mut() {
            shot.redact_dismissed = true;
        }
        self.s.redact_chips.set(None);
    }

    fn build_idk_clip(&self) -> Result<String, String> {
        let now = output::utc_now_rfc3339();
        if self.s.shots.len() >= 2 {
            let shot_a = &self.s.shots[0];
            let shot_b = &self.s.shots[1];
            let img_a = shot_a.visible();
            let img_b = shot_b.visible();
            let uia_a = shot_a
                .uia
                .as_ref()
                .map(ici::uia::UiaSnapshot::to_context_export);
            let uia_b = shot_b
                .uia
                .as_ref()
                .map(ici::uia::UiaSnapshot::to_context_export);
            let hints_a = ici::context::PrivacyHintsSummary {
                unapplied_redact_hints: shot_a.unapplied_redact_count(),
                password_fields_excluded: shot_a
                    .uia
                    .as_ref()
                    .map_or(0, |u| u.password_fields_excluded),
            };
            let hints_b = ici::context::PrivacyHintsSummary {
                unapplied_redact_hints: shot_b.unapplied_redact_count(),
                password_fields_excluded: shot_b
                    .uia
                    .as_ref()
                    .map_or(0, |u| u.password_fields_excluded),
            };
            let goal = self.s.request();
            let diff_spec = if let Some(insp) = &self.s.inspect {
                Some(ici::context::DiffSpec::from_inspect(
                    insp,
                    self.s.intent,
                    &goal,
                ))
            } else {
                inspect::Inspect::new(img_a.clone(), img_b.clone())
                    .ok()
                    .map(|insp| ici::context::DiffSpec::from_inspect(&insp, self.s.intent, &goal))
            };
            ici::context::build_idk_clip_json(
                &[
                    ici::context::IdkClipItemInput {
                        id: "A",
                        label: "대상 화면",
                        shot: shot_a,
                        image: img_a.as_ref(),
                        include_context_packet: true,
                        ocr: None,
                        uia: uia_a.as_ref(),
                        privacy_hints: hints_a,
                    },
                    ici::context::IdkClipItemInput {
                        id: "B",
                        label: "참고 화면",
                        shot: shot_b,
                        image: img_b.as_ref(),
                        include_context_packet: true,
                        ocr: None,
                        uia: uia_b.as_ref(),
                        privacy_hints: hints_b,
                    },
                ],
                &ici::context::IdkClipOptions {
                    source_version: env!("CARGO_PKG_VERSION"),
                    created_at: &now,
                    title: "ici A/B 비교 클립",
                    goal: &goal,
                    intent: self.s.intent,
                    diff_spec: diff_spec.as_ref(),
                },
            )
        } else {
            let shot = self.s.active_shot().ok_or("내보낼 화면이 없습니다.")?;
            let img = shot.visible();
            let uia_a = shot
                .uia
                .as_ref()
                .map(ici::uia::UiaSnapshot::to_context_export);
            let hints_a = ici::context::PrivacyHintsSummary {
                unapplied_redact_hints: shot.unapplied_redact_count(),
                password_fields_excluded: shot
                    .uia
                    .as_ref()
                    .map_or(0, |u| u.password_fields_excluded),
            };
            ici::context::build_idk_clip_json(
                &[ici::context::IdkClipItemInput {
                    id: "A",
                    label: "선택 화면",
                    shot,
                    image: img.as_ref(),
                    include_context_packet: true,
                    ocr: None,
                    uia: uia_a.as_ref(),
                    privacy_hints: hints_a,
                }],
                &ici::context::IdkClipOptions {
                    source_version: env!("CARGO_PKG_VERSION"),
                    created_at: &now,
                    title: "ici 화면 클립",
                    goal: shot.note.trim(),
                    intent: self.s.intent,
                    diff_spec: None,
                },
            )
        }
    }

    pub(super) fn copy_current(&mut self, keep_open: bool) -> Result<(), String> {
        let is_ocr = self.s.page == Page::Ocr;
        if is_ocr {
            if self.text.is_some() {
                return Ok(());
            }
            output::copy_text(self.hwnd, &self.read_entry())?;
        } else {
            output::copy_image(self.hwnd, self.s.output()?.as_ref())?
        }
        if keep_open {
            self.show_toast(
                if is_ocr {
                    "글자를 복사했습니다 · 계속 작업"
                } else {
                    "이미지를 복사했습니다 · 계속 작업"
                },
                false,
            );
        } else {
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
        Ok(())
    }
}
