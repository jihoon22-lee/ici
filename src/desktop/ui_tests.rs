//! Send real window messages exclusively to our own synthetic editor windows
//! on a private desktop. Never switch the user's input desktop or inject input.
use super::*;
use windows_sys::Win32::System::{StationsAndDesktops::*, Threading::GetCurrentThreadId};

thread_local! {static FAILURES:RefCell<Vec<String>>=const{ RefCell::new(Vec::new()) }; }
pub(super) fn errors(message: &str) {
    FAILURES.with(|errors| errors.borrow_mut().push(message.into()))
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

#[test]
fn isolated_editor_messages() {
    std::thread::spawn(|| unsafe {
        let name = wide(&format!(
            "ici-ui-{}-{}",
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
        let hwnd = app.hwnd;
        let entry = app.entry;
        APP.with(|slot| slot.replace(Some(app)));
        let key = |k: u16| message(hwnd, WM_KEYDOWN, k as usize, 0);
        let page = || with_app(|a| a.s.page);
        let sample = || with_app(|a| a.call(Source::Sample).unwrap());
        with_app(|a| {
            a.delayed().unwrap();
            assert!(a.waiting());
            assert!(a.timer_active);
        });
        message(hwnd, WM_HOTKEY, 0, 0);
        with_app(|a| {
            assert!(!a.waiting());
            assert!(!a.timer_active);
        });
        sample();
        assert_eq!(page(), Page::Select);
        // Holding Space during a mouse drag in Select must not commit the selection early.
        let sv = with_app(|a| a.s.view);
        let sa = Point::new(sv.x + 20, sv.y + 20);
        let sb = Point::new(sv.x + 180, sv.y + 120);
        message(hwnd, WM_LBUTTONDOWN, 1, point(sa));
        message(hwnd, WM_MOUSEMOVE, 1, point(sb));
        key(VK_SPACE);
        assert_eq!(page(), Page::Select);
        key(VK_ESCAPE);
        assert_eq!(page(), Page::Select);
        // Keyboard-only Space -> arrows -> Space still selects cleanly.
        key(VK_SPACE);
        key(VK_RIGHT);
        key(VK_DOWN);
        key(VK_SPACE);
        assert_eq!(page(), Page::Edit);
        key(VK_ESCAPE);
        assert_eq!(page(), Page::Hidden);

        sample();
        assert_eq!(page(), Page::Select);
        key(VK_RETURN);
        assert_eq!(page(), Page::Edit);
        key(VK_F1);
        with_app(|app| assert!(app.s.show_help));
        UpdateWindow(hwnd);
        key(VK_ESCAPE);
        with_app(|app| assert!(!app.s.show_help));
        assert_eq!(page(), Page::Edit);
        message(hwnd, WM_KEYDOWN, VK_RETURN as usize, 1 << 30);
        assert_eq!(page(), Page::Edit);
        key(VK_ADD);
        with_app(|app| assert_eq!(app.s.zoom.level, 1));
        let view = with_app(|app| app.s.view);
        let centre = Point::new(view.x + view.w / 2, view.y + view.h / 2);
        message(hwnd, WM_MBUTTONDOWN, 0, point(centre));
        message(hwnd, WM_MOUSEMOVE, 0, point(Point::new(view.x, view.y)));
        message(hwnd, WM_MBUTTONUP, 0, point(Point::new(view.x, view.y)));
        UpdateWindow(hwnd);
        key(0x30);
        with_app(|app| assert_eq!(app.s.zoom.level, 0));
        key(b'R' as u16);
        let v = with_app(|a| a.s.view);
        let a = Point::new(v.x + v.w / 4, v.y + v.h / 4);
        let b = Point::new(v.x + v.w * 3 / 4, v.y + v.h * 3 / 4);
        message(hwnd, WM_LBUTTONDOWN, 1, point(a));
        message(hwnd, WM_MOUSEMOVE, 1, point(b));
        UpdateWindow(hwnd);
        message(hwnd, WM_LBUTTONUP, 0, point(b));
        with_app(|a| {
            assert_eq!(a.s.shots[0].count(), 1);
            assert_eq!(
                a.s.shots[0].visible().pixel(Point::new(420, 230)),
                Some(0x151925)
            );
        });
        key(b'Z' as u16);
        with_app(|a| assert_eq!(a.s.shots[0].count(), 0));
        key(b'Y' as u16);
        key(b'H' as u16);
        message(hwnd, WM_LBUTTONDOWN, 1, point(a));
        message(hwnd, WM_MOUSEMOVE, 1, point(b));
        message(hwnd, WM_LBUTTONUP, 0, point(b));
        key(b'K' as u16);
        message(hwnd, WM_LBUTTONDOWN, 1, point(a));
        message(hwnd, WM_LBUTTONUP, 0, point(a));
        assert_eq!(page(), Page::Callout);
        assert_ne!(SetWindowTextW(entry, wide("간격 16px").as_ptr()), 0);
        key(VK_RETURN);
        assert_eq!(page(), Page::Edit);
        key(b'E' as u16);
        message(hwnd, WM_LBUTTONDOWN, 1, point(a));
        message(hwnd, WM_LBUTTONUP, 0, point(a));
        key(VK_DELETE);
        key(b'M' as u16);
        assert_eq!(page(), Page::Note);
        assert_ne!(
            SetWindowTextW(entry, wide("수량과 날짜는 그대로").as_ptr()),
            0
        );
        key(VK_RETURN);
        with_app(|a| assert_eq!(a.s.shots[0].note, "수량과 날짜는 그대로"));
        key(b'F' as u16);
        assert_eq!(page(), Page::Select);
        key(b'Q' as u16);
        key(VK_RETURN);
        key(VK_RETURN);
        assert_eq!(page(), Page::Pair);
        key(b'L' as u16);
        with_app(|a| assert!(a.s.pair_vertical.is_some()));
        key(b'D' as u16);
        assert_eq!(page(), Page::Inspect);
        key(VK_SPACE);
        with_app(|a| assert!(a.s.inspect.as_ref().unwrap().is_diff()));
        key(b'O' as u16);
        with_app(|a| {
            assert_eq!(
                a.s.inspect.as_ref().unwrap().mode,
                inspect::InspectMode::Onion
            )
        });
        UpdateWindow(hwnd);
        key(VK_RIGHT);
        UpdateWindow(hwnd);
        with_app(|a| {
            assert!(a.s.output().unwrap().w > 0);
        });
        // WM_PAINT and WM_CTLCOLOREDIT must stay responsive while a modal is active.
        with_app(|a| a.in_modal = true);
        invalidate(hwnd);
        UpdateWindow(hwnd);
        let dc = GetDC(hwnd);
        let brush = SendMessageW(hwnd, WM_CTLCOLOREDIT, dc as usize, entry as isize);
        ReleaseDC(hwnd, dc);
        assert_ne!(brush, 0);
        with_app(|a| a.in_modal = false);
        key(b'F' as u16);
        with_app(|a| {
            assert_eq!(
                a.s.inspect.as_ref().unwrap().mode,
                inspect::InspectMode::Flicker
            )
        });
        key(b'H' as u16);
        with_app(|a| assert!(a.s.inspect.as_ref().unwrap().horizontal));
        key(b'G' as u16);
        key(VK_ADD);
        with_app(|a| assert_eq!(a.s.zoom.level, 1));
        key(0x30);
        with_app(|a| assert_eq!(a.s.zoom.level, 0));
        key(VK_ESCAPE);
        assert_eq!(page(), Page::Pair);
        key(VK_ESCAPE);
        key(VK_ESCAPE);
        assert_eq!(page(), Page::Edit);
        with_app(|a| assert_eq!(a.s.shots.len(), 1));
        key(VK_ESCAPE);
        assert_eq!(page(), Page::Hidden);
        // A second pin must not discard the first. All windows stay isolated.
        for _ in 0..2 {
            sample();
            key(0x34);
            key(VK_RETURN);
            assert_eq!(page(), Page::Hidden);
        }
        let handles = with_app(|a| a.pins.iter().map(|p| p.hwnd).collect::<Vec<_>>());
        assert_eq!(handles.len(), 2);
        message(handles[0], WM_MOUSEWHEEL, 120 << 16, 0);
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
        key(VK_ESCAPE);
        assert_eq!(page(), Page::Hidden);
        message(handles[1], WM_CLOSE, 0, 0);
        with_app(|a| assert!(a.pins.is_empty()));
        destroy_app(APP.with(|slot| slot.take().unwrap()));
        assert_ne!(SetThreadDesktop(original), 0);
        assert_ne!(CloseDesktop(desk), 0);
    })
    .join()
    .unwrap();
}
