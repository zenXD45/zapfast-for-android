//! Zero-cost `egui` adapter implementing [`crate::app::port::FrontendHost`].
//!
//! `EguiHost<'a>` is `#[repr(transparent)]` over `&'a egui::Context` and every
//! method is `#[inline]`, so calling core code parameterized over `FrontendHost`
//! compiles to the exact same machine instructions as calling `egui::Context`
//! directly.

use std::time::Duration;

use crate::app::port::FrontendHost;

#[repr(transparent)]
pub struct EguiHost<'a>(pub &'a egui::Context);

impl<'a> EguiHost<'a> {
    #[inline]
    pub const fn new(ctx: &'a egui::Context) -> Self {
        Self(ctx)
    }
}

impl FrontendHost for EguiHost<'_> {
    #[inline]
    fn request_repaint(&self) {
        self.0.request_repaint();
    }

    #[inline]
    fn request_repaint_after(&self, after: Duration) {
        self.0.request_repaint_after(after);
    }

    #[inline]
    fn copy_text(&self, text: &str) {
        self.0.copy_text(text.to_owned());
    }

    #[inline]
    fn set_window_title(&self, title: &str) {
        self.0
            .send_viewport_cmd(egui::ViewportCommand::Title(title.to_owned()));
    }

    #[inline]
    fn set_can_go_back(&self, can_go_back: bool) {
        #[cfg(target_os = "android")]
        crate::android::set_can_go_back(can_go_back);
        #[cfg(not(target_os = "android"))]
        let _ = can_go_back;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn egui_host_has_zero_wrapper_overhead() {
        assert_eq!(
            std::mem::size_of::<EguiHost<'_>>(),
            std::mem::size_of::<&egui::Context>()
        );
    }
}
