//! Send real window messages exclusively to our own synthetic editor windows
//! on a private desktop. Never switch the user's input desktop or inject input.
use super::*;
use windows_sys::Win32::System::{StationsAndDesktops::*, Threading::GetCurrentThreadId};

thread_local! {
    static FAILURES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn errors(message: &str) {
    FAILURES.with(|errors| errors.borrow_mut().push(message.into()));
}

fn with_app<T>(read: impl FnOnce(&mut App) -> T) -> T {
    APP.with(|slot| read(slot.borrow_mut().as_mut().unwrap()))
}

fn message(hwnd: HWND, msg: u32, wp: usize, lp: isize) {
    unsafe {
        SendMessageW(hwnd, msg, wp, lp);
    }
    FAILURES.with(|errors| assert!(errors.borrow().is_empty(), "{:?}", errors.borrow()));
}

fn point(p: Point) -> isize {
    ((p.x & 0xffff) | (p.y << 16)) as isize
}

struct TestDesktop {
    original: HDESK,
    desk: HDESK,
    hwnd: HWND,
    entry: HWND,
}

static UI_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl TestDesktop {
    fn run(tag: &str, f: impl FnOnce(&TestDesktop) + Send + 'static) {
        // Win32 RegisterClassW("IciPoint") is process-global; serialize isolated desktop suites.
        let _serial = UI_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tag = tag.to_string();
        std::thread::spawn(move || unsafe {
            FAILURES.with(|e| e.borrow_mut().clear());
            let name = wide(&format!(
                "ici-ui-{tag}-{}-{}",
                std::process::id(),
                GetCurrentThreadId()
            ));
            let original = GetThreadDesktop(GetCurrentThreadId());
            let desk = CreateDesktopW(
                name.as_ptr(),
                null(),
                null(),
                0,
                DESKTOP_CREATEWINDOW
                    | DESKTOP_CREATEMENU
                    | DESKTOP_READOBJECTS
                    | DESKTOP_WRITEOBJECTS
                    | DESKTOP_ENUMERATE,
                null(),
            );
            assert!(!desk.is_null(), "{}", std::io::Error::last_os_error());
            assert_ne!(SetThreadDesktop(desk), 0);
            let app = create_app().unwrap();
            let ctx = TestDesktop {
                original,
                desk,
                hwnd: app.hwnd,
                entry: app.entry,
            };
            APP.with(|slot| slot.replace(Some(app)));
            f(&ctx);
        })
        .join()
        .unwrap();
    }

    fn key(&self, k: u16) {
        message(self.hwnd, WM_KEYDOWN, k as usize, 0);
    }

    fn page(&self) -> Page {
        with_app(|a| a.s.page)
    }

    fn sample(&self) {
        with_app(|a| a.call(Source::Sample).unwrap());
    }
}

impl Drop for TestDesktop {
    fn drop(&mut self) {
        unsafe {
            if let Some(app) = APP.with(|slot| slot.take()) {
                destroy_app(app);
            }
            let _ = SetThreadDesktop(self.original);
            let _ = CloseDesktop(self.desk);
        }
    }
}

#[test]
fn select_delay_drag_pan_and_chips() {
    TestDesktop::run("select", |t| {
        with_app(|a| {
            a.delayed().unwrap();
            assert!(a.waiting());
            assert!(a.timer_active);
        });
        message(t.hwnd, WM_HOTKEY, 0, 0);
        with_app(|a| {
            assert!(!a.waiting());
            assert!(!a.timer_active);
        });

        t.sample();
        assert_eq!(t.page(), Page::Select);
        // Inline F1 help works on Select as well.
        t.key(VK_F1);
        with_app(|a| assert!(a.s.show_help));
        t.key(VK_ESCAPE);
        with_app(|a| assert!(!a.s.show_help));
        assert_eq!(t.page(), Page::Select);

        // Clicking a quick mode chip switches mode without starting drag.
        let copy_chip = with_app(|a| a.s.select_chips[1].0);
        let chip_pt = Point::new(copy_chip.x + copy_chip.w / 2, copy_chip.y + copy_chip.h / 2);
        message(t.hwnd, WM_LBUTTONDOWN, 1, point(chip_pt));
        message(t.hwnd, WM_LBUTTONUP, 0, point(chip_pt));
        with_app(|a| assert_eq!(a.s.quick, Quick::Copy));
        t.key(0x31);
        with_app(|a| assert_eq!(a.s.quick, Quick::Edit));

        // Holding Space during a mouse drag in Select must not commit the selection early.
        let sv = with_app(|a| a.s.view);
        let sa = Point::new(sv.x + 20, sv.y + 20);
        let sb = Point::new(sv.x + 180, sv.y + 120);
        message(t.hwnd, WM_LBUTTONDOWN, 1, point(sa));
        message(t.hwnd, WM_MOUSEMOVE, 1, point(sb));
        t.key(VK_SPACE);
        assert_eq!(t.page(), Page::Select);
        t.key(VK_ESCAPE);
        assert_eq!(t.page(), Page::Select);

        // Keyboard-only Space -> arrows -> Space still selects cleanly.
        t.key(VK_SPACE);
        t.key(VK_RIGHT);
        t.key(VK_DOWN);
        t.key(VK_SPACE);
        assert_eq!(t.page(), Page::Edit);
        t.key(VK_ESCAPE);
        assert_eq!(t.page(), Page::Hidden);
    });
}

#[test]
fn edit_annotations_handles_callout_and_undo_redo() {
    TestDesktop::run("edit", |t| unsafe {
        t.sample();
        t.key(VK_RETURN);
        assert_eq!(t.page(), Page::Edit);
        t.key(VK_F1);
        with_app(|app| assert!(app.s.show_help));
        UpdateWindow(t.hwnd);
        t.key(VK_ESCAPE);
        with_app(|app| assert!(!app.s.show_help));
        assert_eq!(t.page(), Page::Edit);
        // Key-repeat Enter is ignored.
        message(t.hwnd, WM_KEYDOWN, VK_RETURN as usize, 1 << 30);
        assert_eq!(t.page(), Page::Edit);

        // Zoom + middle-button pan + reset.
        t.key(VK_ADD);
        with_app(|app| assert_eq!(app.s.zoom.level, 1));
        let view = with_app(|app| app.s.view);
        let centre = Point::new(view.x + view.w / 2, view.y + view.h / 2);
        message(t.hwnd, WM_MBUTTONDOWN, 0, point(centre));
        message(t.hwnd, WM_MOUSEMOVE, 0, point(Point::new(view.x, view.y)));
        message(t.hwnd, WM_MBUTTONUP, 0, point(Point::new(view.x, view.y)));
        UpdateWindow(t.hwnd);
        t.key(0x30);
        with_app(|app| assert_eq!(app.s.zoom.level, 0));

        // Mask + undo/redo + Smart Mask toggle (double R).
        t.key(b'R' as u16);
        let v = with_app(|a| a.s.view);
        let a = Point::new(v.x + v.w / 4, v.y + v.h / 4);
        let b = Point::new(v.x + v.w * 3 / 4, v.y + v.h * 3 / 4);
        message(t.hwnd, WM_LBUTTONDOWN, 1, point(a));
        message(t.hwnd, WM_MOUSEMOVE, 1, point(b));
        UpdateWindow(t.hwnd);
        message(t.hwnd, WM_LBUTTONUP, 0, point(b));
        with_app(|app| {
            assert_eq!(app.s.shots[0].count(), 1);
            assert_eq!(
                app.s.shots[0].visible().pixel(Point::new(420, 230)),
                Some(0x151925)
            );
        });
        t.key(b'Z' as u16);
        with_app(|app| assert_eq!(app.s.shots[0].count(), 0));
        t.key(b'Y' as u16);
        t.key(b'R' as u16);
        with_app(|app| assert!(app.s.mask_match_bg));

        // Marker + Callout click + plain Enter confirm + E select/recolor/delete + Note.
        t.key(b'H' as u16);
        message(t.hwnd, WM_LBUTTONDOWN, 1, point(a));
        message(t.hwnd, WM_MOUSEMOVE, 1, point(b));
        message(t.hwnd, WM_LBUTTONUP, 0, point(b));
        t.key(b'K' as u16);
        message(t.hwnd, WM_LBUTTONDOWN, 1, point(a));
        message(t.hwnd, WM_LBUTTONUP, 0, point(a));
        assert_eq!(t.page(), Page::Callout);
        assert_ne!(SetWindowTextW(t.entry, wide("간격 16px").as_ptr()), 0);
        t.key(VK_RETURN);
        assert_eq!(t.page(), Page::Edit);

        t.key(b'E' as u16);
        message(t.hwnd, WM_LBUTTONDOWN, 1, point(a));
        message(t.hwnd, WM_LBUTTONUP, 0, point(a));
        t.key(b'V' as u16);
        t.key(VK_DELETE);

        t.key(b'M' as u16);
        assert_eq!(t.page(), Page::Note);
        assert_ne!(
            SetWindowTextW(t.entry, wide("수량과 날짜는 그대로").as_ptr()),
            0
        );
        t.key(VK_RETURN);
        with_app(|app| assert_eq!(app.s.shots[0].note, "수량과 날짜는 그대로"));
    });
}

#[test]
fn pair_direct_edit_swap_layout_and_inspect_modes() {
    TestDesktop::run("pair_inspect", |t| unsafe {
        t.sample();
        t.key(VK_RETURN);
        t.key(b'F' as u16);
        assert_eq!(t.page(), Page::Select);
        t.key(b'Q' as u16);
        t.key(VK_RETURN);
        t.key(VK_RETURN);
        assert_eq!(t.page(), Page::Pair);

        // Direct A editing from Pair returns to Pair on Enter or Esc.
        t.key(b'A' as u16);
        assert_eq!(t.page(), Page::Edit);
        with_app(|a| assert_eq!(a.s.active_idx, 0));
        t.key(VK_ESCAPE);
        assert_eq!(t.page(), Page::Pair);
        t.key(b'A' as u16);
        t.key(VK_RETURN);
        assert_eq!(t.page(), Page::Pair);

        // Swap + 3-state layout toggle.
        t.key(b'X' as u16);
        t.key(b'L' as u16);
        with_app(|a| assert!(a.s.pair_vertical.is_some()));

        // Inspect Diff, Onion, Flicker, Horizontal Split, AutoAlign, Zoom, Return.
        t.key(b'D' as u16);
        assert_eq!(t.page(), Page::Inspect);
        t.key(VK_SPACE);
        with_app(|a| assert!(a.s.inspect.as_ref().unwrap().is_diff()));
        t.key(b'O' as u16);
        with_app(|a| {
            assert_eq!(
                a.s.inspect.as_ref().unwrap().mode,
                inspect::InspectMode::Onion
            )
        });
        UpdateWindow(t.hwnd);
        t.key(VK_RIGHT);
        UpdateWindow(t.hwnd);
        with_app(|a| assert!(a.s.output().unwrap().w > 0));
        t.key(b'F' as u16);
        with_app(|a| {
            assert_eq!(
                a.s.inspect.as_ref().unwrap().mode,
                inspect::InspectMode::Flicker
            )
        });
        t.key(b'H' as u16);
        with_app(|a| assert!(a.s.inspect.as_ref().unwrap().horizontal));
        t.key(b'G' as u16);
        t.key(VK_ADD);
        with_app(|a| assert_eq!(a.s.zoom.level, 1));
        t.key(0x30);
        with_app(|a| assert_eq!(a.s.zoom.level, 0));
        t.key(VK_ESCAPE);
        assert_eq!(t.page(), Page::Pair);
        t.key(VK_ESCAPE);
        assert_eq!(t.page(), Page::Edit);
        t.key(VK_ESCAPE);
        assert_eq!(t.page(), Page::Edit);
        with_app(|a| assert_eq!(a.s.shots.len(), 1));
        t.key(VK_ESCAPE);
        assert_eq!(t.page(), Page::Hidden);
    });
}

#[test]
fn modal_paint_and_dark_edit_stay_live() {
    TestDesktop::run("modal", |t| unsafe {
        t.sample();
        t.key(VK_RETURN);
        with_app(|a| a.in_modal = true);
        invalidate(t.hwnd);
        UpdateWindow(t.hwnd);
        let dc = GetDC(t.hwnd);
        let edit_brush = SendMessageW(t.hwnd, WM_CTLCOLOREDIT, dc as usize, t.entry as isize);
        let static_brush = SendMessageW(t.hwnd, WM_CTLCOLORSTATIC, dc as usize, t.entry as isize);
        ReleaseDC(t.hwnd, dc);
        assert_ne!(edit_brush, 0);
        assert_ne!(static_brush, 0);
        with_app(|a| a.in_modal = false);
    });
}

#[test]
fn pins_lifecycle_collapse_click_through_and_keyboard() {
    TestDesktop::run("pins", |t| unsafe {
        // A second pin must not discard the first. All windows stay isolated.
        for _ in 0..2 {
            t.sample();
            t.key(0x34);
            t.key(VK_RETURN);
            assert_eq!(t.page(), Page::Hidden);
        }
        let handles = with_app(|a| a.pins.iter().map(|p| p.hwnd).collect::<Vec<_>>());
        assert_eq!(handles.len(), 2);
        message(handles[0], WM_MOUSEWHEEL, 120 << 16, 0);
        message(handles[0], WM_KEYDOWN, 0x31, 0); // '1' -> 100% scale snap
        message(handles[0], WM_KEYDOWN, VK_RIGHT as usize, 0);
        message(handles[0], WM_MBUTTONUP, 0, 0);
        message(handles[0], WM_LBUTTONDBLCLK, 0, 0);
        with_app(|a| assert!(a.pins[0].collapsed));
        message(handles[0], WM_LBUTTONDBLCLK, 0, 0);
        with_app(|a| {
            assert!(!a.pins[0].collapsed);
            a.pins[0].set_click_through(true);
            assert!(a.pins[0].click_through);
            a.pins[0].set_click_through(false);
        });
        message(handles[0], WM_KEYDOWN, VK_ESCAPE as usize, 0);
        assert_eq!(IsWindow(handles[0]), 0);
        assert_ne!(IsWindow(handles[1]), 0);

        // Opening a Pin directly while A is pending must replace pending A rather than appending as B.
        with_app(|a| {
            a.s.shots
                .push(ici::edit::Shot::new(Image::new(64, 48, 0x112233).unwrap()));
            a.s.page = Page::Hidden;
            let pin_img = Image::new(32, 24, 0x44aa88).unwrap();
            a.open_image_directly(pin_img, false, true).unwrap();
            assert_eq!(a.s.shots.len(), 1);
            assert_eq!(a.s.shots[0].size(), (32, 24));
        });
        t.key(VK_ESCAPE);
        assert_eq!(t.page(), Page::Hidden);
        message(handles[1], WM_CLOSE, 0, 0);
        with_app(|a| assert!(a.pins.is_empty()));
    });
}

#[test]
fn decoded_images_and_invalid_copydata_handled_safely() {
    TestDesktop::run("files", |t| {
        // Invalid WM_COPYDATA magic must be silently ignored.
        let bad = windows_sys::Win32::System::DataExchange::COPYDATASTRUCT {
            dwData: 0xdead_beef,
            cbData: 0,
            lpData: null_mut(),
        };
        message(t.hwnd, WM_COPYDATA, 0, (&raw const bad) as isize);
        assert_eq!(t.page(), Page::Hidden);

        // Opening 2 decoded images directly enters Page::Pair cleanly.
        with_app(|a| {
            let i1 = Image::new(100, 60, 0x112233).unwrap();
            let i2 = Image::new(100, 60, 0x445566).unwrap();
            a.open_decoded_images(vec![i1, i2]).unwrap();
        });
        assert_eq!(t.page(), Page::Pair);
        with_app(|a| assert_eq!(a.s.shots.len(), 2));
        t.key(VK_ESCAPE);
    });
}
