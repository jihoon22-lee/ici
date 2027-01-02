//! OS-agnostic platform trait boundaries separating pure `ici` core logic from
//! native desktop shells (Windows 11 WGC/UIA/WinRT, future macOS ScreenCaptureKit/AX,
//! Linux Wayland Portal/AT-SPI2).

use crate::{
    edit::Stamp,
    image::{Area, Image},
    marks::Ink,
    ocr::Reading,
    uia::UiaSnapshot,
};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MonitorId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorInfo {
    pub id: MonitorId,
    pub bounds: Area,
    pub dpi: u32,
}

pub trait ScreenCapturer: Send {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>, String>;
    fn capture_monitor(&self, monitor: MonitorId, cancel: &AtomicBool) -> Result<Image, String>;
    fn list_visible_windows(&self, monitor: MonitorId) -> Vec<Area>;
}

pub trait SemanticProvider: Send {
    fn snapshot_stage1(&self, monitor: Area, deadline_ms: u64, cancel: &AtomicBool) -> UiaSnapshot;
    fn enrich_stage2(
        &self,
        crop_screen: Area,
        hwnd_hint: isize,
        cancel: &AtomicBool,
    ) -> UiaSnapshot;
}

pub trait OcrBackend: Send {
    fn cached_languages(&self) -> Option<Vec<(String, String)>>;
    fn max_dimension(&self) -> i32;
    fn recognize(
        &self,
        image: &Image,
        lang_tag: &str,
        cancel: &AtomicBool,
    ) -> Result<Reading, String>;
}

pub trait ClipboardBackend {
    fn copy_image_private(&self, img: &Image) -> Result<(), String>;
    fn copy_text_private(&self, text: &str) -> Result<(), String>;
    fn read_image(&self) -> Result<Image, String>;
}

pub trait FontRasterizer {
    fn render_callout_stamp(&self, text: &str, ink: Ink, max_w: i32, max_h: i32) -> Option<Stamp>;
    fn render_card(
        &self,
        a: &Image,
        b: Option<&Image>,
        request: &str,
        vertical: bool,
    ) -> Result<Image, String>;
}
