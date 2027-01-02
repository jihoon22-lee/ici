//! Two-stage Windows UI Automation (UIA) collector running strictly inside
//! dedicated MTA worker threads (`TaskKind::Uia`).
//!
//! - **Stage 1** (parallel with `Source::Monitor` WGC capture, ≤25ms, ≤800 nodes, depth ≤12):
//!   Collects ONLY `{bounds, control_type, is_password, is_offscreen, is_enabled, z_order}`.
//!   Never reads `Name` / `Value` / `Text` outside the user's selected crop.
//! - **Stage 2** (strictly after crop confirmation):
//!   Reads `Name`, `ValuePattern`, and `GridItemPattern` ONLY for visible non-password
//!   elements intersecting the cropped rectangle.
//!   `IsPassword == true` elements NEVER have `Name`/`Value` queried or stored.

use ici::{
    image::Area,
    uia::{ControlKind, UiaElement, UiaSnapshot},
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
        UI::Accessibility::{
            CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest,
            IUIAutomationElement, IUIAutomationGridItemPattern, IUIAutomationTreeWalker,
            IUIAutomationValuePattern, TreeScope_Element, UIA_BoundingRectanglePropertyId,
            UIA_ControlTypePropertyId, UIA_GridItemPatternId, UIA_IsEnabledPropertyId,
            UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_NamePropertyId,
            UIA_ValuePatternId,
        },
    },
    core::Interface,
};

struct MtaGuard;
impl MtaGuard {
    fn enter() -> Option<Self> {
        // S_OK or S_FALSE both succeed and require paired RoUninitialize.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED).ok()? };
        Some(Self)
    }
}
impl Drop for MtaGuard {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

fn target_window_handles(monitor: Area, skip_hwnd: isize, max_count: usize) -> Vec<isize> {
    if cfg!(test) {
        return vec![];
    }
    use windows_sys::{
        Win32::{
            Foundation::{HWND as SYS_HWND, LPARAM, RECT as SYS_RECT},
            Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            UI::WindowsAndMessaging::{
                EnumWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowRect, IsIconic,
                IsWindowVisible, WS_EX_TOOLWINDOW,
            },
        },
        core::BOOL,
    };
    struct State {
        monitor: Area,
        skip: SYS_HWND,
        max_count: usize,
        out: Vec<isize>,
    }
    unsafe extern "system" fn visit(hwnd: SYS_HWND, lp: LPARAM) -> BOOL {
        let state = unsafe { &mut *(lp as *mut State) };
        if hwnd == state.skip
            || unsafe { IsWindowVisible(hwnd) } == 0
            || unsafe { IsIconic(hwnd) } != 0
        {
            return 1;
        }
        let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        if ex & WS_EX_TOOLWINDOW != 0 {
            return 1;
        }
        let mut quick = SYS_RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut quick) } != 0 {
            let m = state.monitor;
            if i64::from(quick.right) <= i64::from(m.x)
                || i64::from(quick.left) >= i64::from(m.x) + i64::from(m.w)
                || i64::from(quick.bottom) <= i64::from(m.y)
                || i64::from(quick.top) >= i64::from(m.y) + i64::from(m.h)
            {
                return 1;
            }
        }
        let mut cloaked = 0u32;
        let _ = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&raw mut cloaked).cast(),
                size_of::<u32>() as u32,
            )
        };
        if cloaked != 0 {
            return 1;
        }
        let mut rect = SYS_RECT::default();
        let ok = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&raw mut rect).cast(),
                size_of::<SYS_RECT>() as u32,
            )
        } >= 0
            || unsafe { GetWindowRect(hwnd, &mut rect) } != 0;
        if !ok {
            return 1;
        }
        let raw_w = i64::from(rect.right) - i64::from(rect.left);
        let raw_h = i64::from(rect.bottom) - i64::from(rect.top);
        if raw_w < 24 || raw_h < 24 || raw_w > i64::from(i32::MAX) || raw_h > i64::from(i32::MAX) {
            return 1;
        }
        let area = Area::new(rect.left, rect.top, raw_w as i32, raw_h as i32);
        if area.clip(state.monitor).is_some() {
            state.out.push(hwnd as isize);
        }
        if state.out.len() >= state.max_count {
            0
        } else {
            1
        }
    }
    let mut state = State {
        monitor,
        skip: skip_hwnd as SYS_HWND,
        max_count,
        out: Vec::new(),
    };
    unsafe {
        EnumWindows(Some(visit), (&raw mut state) as LPARAM);
    }
    state.out
}

fn create_automation() -> Option<IUIAutomation> {
    unsafe {
        let auto: IUIAutomation =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        if let Ok(a2) = auto.cast::<IUIAutomation2>() {
            let _ = a2.SetConnectionTimeout(20);
            let _ = a2.SetTransactionTimeout(20);
            let _ = a2.SetAutoSetFocus(false);
        }
        Some(auto)
    }
}

fn build_stage1_cache(auto: &IUIAutomation) -> Option<IUIAutomationCacheRequest> {
    unsafe {
        let req = auto.CreateCacheRequest().ok()?;
        let _ = req.AddProperty(UIA_BoundingRectanglePropertyId);
        let _ = req.AddProperty(UIA_ControlTypePropertyId);
        let _ = req.AddProperty(UIA_IsPasswordPropertyId);
        let _ = req.AddProperty(UIA_IsOffscreenPropertyId);
        let _ = req.AddProperty(UIA_IsEnabledPropertyId);
        let _ = req.SetTreeScope(TreeScope_Element);
        Some(req)
    }
}

fn build_stage2_cache(auto: &IUIAutomation) -> Option<IUIAutomationCacheRequest> {
    unsafe {
        let req = build_stage1_cache(auto)?;
        let _ = req.AddProperty(UIA_NamePropertyId);
        let _ = req.AddPattern(UIA_ValuePatternId);
        let _ = req.AddPattern(UIA_GridItemPatternId);
        Some(req)
    }
}

fn rect_to_local_area(rect: RECT, origin: Area) -> Option<Area> {
    let w = i64::from(rect.right) - i64::from(rect.left);
    let h = i64::from(rect.bottom) - i64::from(rect.top);
    if w <= 0 || h <= 0 || w > i64::from(i32::MAX) || h > i64::from(i32::MAX) {
        return None;
    }
    let screen = Area::new(rect.left, rect.top, w as i32, h as i32);
    let clipped = screen.clip(origin)?;
    Some(Area::new(
        clipped.x - origin.x,
        clipped.y - origin.y,
        clipped.w,
        clipped.h,
    ))
}

#[allow(clippy::too_many_arguments)]
fn walk_elements(
    walker: &IUIAutomationTreeWalker,
    cache: &IUIAutomationCacheRequest,
    root: IUIAutomationElement,
    origin: Area,
    z_order: u32,
    enrich_text: bool,
    max_nodes: usize,
    max_depth: u8,
    deadline: Instant,
    cancel: &AtomicBool,
    out: &mut UiaSnapshot,
) {
    let mut stack: Vec<(IUIAutomationElement, Option<u32>, u8)> = vec![(root, None, 0)];
    let mut visited = 0usize;
    while let Some((el, parent_id, depth)) = stack.pop() {
        if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
            out.truncated = true;
            break;
        }
        if out.elements.len() >= max_nodes || visited >= max_nodes.saturating_mul(4) {
            out.truncated = true;
            break;
        }
        visited += 1;

        let is_offscreen = unsafe { el.CachedIsOffscreen() }
            .map(|b| b.as_bool())
            .unwrap_or(false);
        if is_offscreen {
            continue;
        }
        let is_password = unsafe { el.CachedIsPassword() }
            .map(|b| b.as_bool())
            .unwrap_or(false);
        let is_enabled = unsafe { el.CachedIsEnabled() }
            .map(|b| b.as_bool())
            .unwrap_or(true);
        let kind = unsafe { el.CachedControlType() }
            .map(|id| ControlKind::from_uia_id(id.0 as u32))
            .unwrap_or(ControlKind::Other(0));
        let bounds = unsafe { el.CachedBoundingRectangle() }
            .ok()
            .and_then(|r| rect_to_local_area(r, origin));

        let mut this_id = parent_id;
        if let Some(area) = bounds {
            let (name, value, grid_pos) = if !enrich_text {
                (None, None, None)
            } else if is_password {
                // Strictly never read Name/Value/Text on password controls.
                out.password_fields_excluded += 1;
                (None, None, None)
            } else {
                let name = unsafe { el.CachedName() }
                    .ok()
                    .map(|b| b.to_string())
                    .filter(|s| !s.trim().is_empty());
                let value = unsafe {
                    el.GetCachedPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                        .ok()
                        .and_then(|p| p.CachedValue().ok())
                        .map(|b| b.to_string())
                        .filter(|s| !s.trim().is_empty())
                };
                let grid_pos = unsafe {
                    el.GetCachedPatternAs::<IUIAutomationGridItemPattern>(UIA_GridItemPatternId)
                        .ok()
                        .and_then(|g| {
                            let r = g.CachedRow().ok()?;
                            let c = g.CachedColumn().ok()?;
                            let rs = g.CachedRowSpan().ok().unwrap_or(1).max(1);
                            let cs = g.CachedColumnSpan().ok().unwrap_or(1).max(1);
                            (r >= 0 && c >= 0).then_some((r as u32, c as u32, rs as u32, cs as u32))
                        })
                };
                (name, value, grid_pos)
            };
            let id = out.elements.len() as u32;
            let mut item = UiaElement {
                id,
                parent: parent_id,
                depth,
                kind,
                bounds: area,
                name,
                value,
                is_password,
                is_offscreen,
                is_enabled,
                grid_pos,
                z_order,
            };
            item.sanitize_password();
            out.elements.push(item);
            this_id = Some(id);
        }

        if depth >= max_depth {
            continue;
        }
        // Push children in reverse order so DFS visits siblings top-to-bottom.
        let mut child = unsafe { walker.GetFirstChildElementBuildCache(&el, cache) }.ok();
        let mut children = Vec::new();
        while let Some(ch) = child {
            if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
                out.truncated = true;
                break;
            }
            if children.len() >= 128 {
                out.truncated = true;
                break;
            }
            let next = unsafe { walker.GetNextSiblingElementBuildCache(&ch, cache) }.ok();
            children.push(ch);
            child = next;
        }
        for ch in children.into_iter().rev() {
            stack.push((ch, this_id, depth + 1));
        }
    }
}

/// **Stage 1**: Fast metadata-only snapshot for `Page::Select` magnetic snap.
/// Budget: ≤25ms, ≤800 nodes, depth ≤12, top 3 windows on the active monitor.
pub fn collect_stage1(monitor: Area, skip_hwnd: isize, cancel: &AtomicBool) -> UiaSnapshot {
    if cfg!(test) {
        return UiaSnapshot::default();
    }
    let started = Instant::now();
    let deadline = started + Duration::from_millis(25);
    let mut out = UiaSnapshot {
        monitor_bounds: Area::new(0, 0, monitor.w.max(0), monitor.h.max(0)),
        ..Default::default()
    };
    let Some(_mta) = MtaGuard::enter() else {
        return out;
    };
    let Some(auto) = create_automation() else {
        return out;
    };
    let Some(cache) = build_stage1_cache(&auto) else {
        return out;
    };
    let Ok(walker) = (unsafe { auto.ControlViewWalker() }) else {
        return out;
    };
    let hwnds = target_window_handles(monitor, skip_hwnd, 3);
    if let Some(&first) = hwnds.first() {
        out.source_hwnd = first;
    }
    for (z_idx, hwnd) in hwnds.into_iter().enumerate() {
        if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
            out.truncated = true;
            break;
        }
        let Ok(root) = (unsafe { auto.ElementFromHandleBuildCache(HWND(hwnd as _), &cache) })
        else {
            continue;
        };
        walk_elements(
            &walker,
            &cache,
            root,
            monitor,
            z_idx as u32,
            false,
            800,
            12,
            deadline,
            cancel,
            &mut out,
        );
    }
    out.elapsed_ms = started.elapsed().as_millis() as u32;
    out
}

/// **Stage 2**: Post-crop semantic enrichment strictly inside `crop_screen`.
/// Reads `Name`, `ValuePattern`, and `GridItemPattern` ONLY for non-password
/// elements intersecting `crop_screen`.
pub fn enrich_stage2(
    crop_screen: Area,
    hwnd_hint: isize,
    skip_hwnd: isize,
    cancel: &AtomicBool,
) -> UiaSnapshot {
    if cfg!(test) {
        return UiaSnapshot::default();
    }
    let started = Instant::now();
    let deadline = started + Duration::from_millis(45);
    let mut out = UiaSnapshot {
        monitor_bounds: Area::new(0, 0, crop_screen.w.max(0), crop_screen.h.max(0)),
        source_hwnd: hwnd_hint,
        ..Default::default()
    };
    let Some(_mta) = MtaGuard::enter() else {
        return out;
    };
    let Some(auto) = create_automation() else {
        return out;
    };
    let Some(cache) = build_stage2_cache(&auto) else {
        return out;
    };
    let Ok(walker) = (unsafe { auto.ControlViewWalker() }) else {
        return out;
    };
    let hwnds = if hwnd_hint != 0 && hwnd_hint != skip_hwnd {
        vec![hwnd_hint]
    } else {
        target_window_handles(crop_screen, skip_hwnd, 2)
    };
    for (z_idx, hwnd) in hwnds.into_iter().enumerate() {
        if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
            out.truncated = true;
            break;
        }
        let Ok(root) = (unsafe { auto.ElementFromHandleBuildCache(HWND(hwnd as _), &cache) })
        else {
            continue;
        };
        walk_elements(
            &walker,
            &cache,
            root,
            crop_screen,
            z_idx as u32,
            true,
            300,
            14,
            deadline,
            cancel,
            &mut out,
        );
    }
    out.elapsed_ms = started.elapsed().as_millis() as u32;
    out
}
