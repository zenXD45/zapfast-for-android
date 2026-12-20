//! Zero-cost boundary traits separating ZapFast's core application state from
//! any concrete UI toolkit (`egui` today; native Android views, Compose, TUI,
//! or another toolkit later).
//!
//! Every trait in this module is designed for **static dispatch** (generics and
//! `#[inline]` forwarding rather than `dyn Trait` or heap boxing), so the
//! abstraction compiles away completely under optimization.
//!
//! This module intentionally does **not** depend on `egui` or `eframe`.

use std::time::Duration;

use crate::account::Account;
use crate::i18n::Locale;
use crate::model::{Action, Chat, Message};

/// Platform/UI-frontend services that the core application may ask for without
/// naming `egui`, `winit`, or Android APIs directly.
pub trait FrontendHost {
    /// Schedules a UI redraw on the next frame.
    fn request_repaint(&self);

    /// Schedules a UI redraw after at most `after`.
    fn request_repaint_after(&self, after: Duration);

    /// Places plain UTF-8 text on the system clipboard.
    fn copy_text(&self, text: &str);

    /// Updates the host window title (no-op on mobile / headless hosts).
    fn set_window_title(&self, title: &str);

    /// Updates whether the host's native Back gesture/button should step back
    /// inside ZapFast rather than leaving to the OS home screen.
    fn set_can_go_back(&self, can_go_back: bool);
}

/// Zero-sized no-op [`FrontendHost`] for headless execution, CLI tools, tests,
/// and non-graphical frontends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeadlessHost;

impl FrontendHost for HeadlessHost {
    #[inline]
    fn request_repaint(&self) {}

    #[inline]
    fn request_repaint_after(&self, _after: Duration) {}

    #[inline]
    fn copy_text(&self, _text: &str) {}

    #[inline]
    fn set_window_title(&self, _title: &str) {}

    #[inline]
    fn set_can_go_back(&self, _can_go_back: bool) {}
}

/// Write boundary from any UI layer back into the core application.
///
/// Views emit [`Action`] values instead of mutating core state directly;
/// monomorphized callers pay zero indirection cost.
pub trait ActionSink {
    /// Queues a single domain action for execution by the core.
    fn dispatch(&mut self, action: Action);

    /// Queues multiple domain actions in order.
    #[inline]
    fn dispatch_all(&mut self, actions: impl IntoIterator<Item = Action>) {
        for action in actions {
            self.dispatch(action);
        }
    }
}

/// Read-only, toolkit-agnostic view over core application state.
///
/// Alternative UI frontends can render chats, accounts, notifications, and
/// message summaries exclusively through this trait plus [`ActionSink`].
pub trait CoreView {
    fn locale(&self) -> Locale;
    fn account(&self) -> &Account;
    fn is_linked(&self) -> bool;
    fn is_connected(&self) -> bool;
    fn has_several_accounts(&self) -> bool;
    fn unread_chat_count_everywhere(&self) -> u32;
    fn unread_chat_count_elsewhere(&self) -> u32;
    fn current_chat(&self) -> Option<&Chat>;
    fn chat(&self, id: &str) -> Option<&Chat>;
    fn display_name(&self, id: &str) -> String;
    fn chat_title(&self, chat: &Chat) -> String;
    fn chat_title_of(&self, id: &str) -> String;
    fn message_text(&self, message: &Message) -> String;
}

impl ActionSink for super::App {
    #[inline]
    fn dispatch(&mut self, action: Action) {
        self.actions.push(action);
    }
}

impl CoreView for super::App {
    #[inline]
    fn locale(&self) -> Locale {
        self.locale
    }

    #[inline]
    fn account(&self) -> &Account {
        super::App::account(self)
    }

    #[inline]
    fn is_linked(&self) -> bool {
        super::App::is_linked(self)
    }

    #[inline]
    fn is_connected(&self) -> bool {
        super::App::is_connected(self)
    }

    #[inline]
    fn has_several_accounts(&self) -> bool {
        super::App::has_several_accounts(self)
    }

    #[inline]
    fn unread_chat_count_everywhere(&self) -> u32 {
        super::App::unread_chat_count_everywhere(self)
    }

    #[inline]
    fn unread_chat_count_elsewhere(&self) -> u32 {
        super::App::unread_chat_count_elsewhere(self)
    }

    #[inline]
    fn current_chat(&self) -> Option<&Chat> {
        super::App::current_chat(self)
    }

    #[inline]
    fn chat(&self, id: &str) -> Option<&Chat> {
        super::App::chat(self, id)
    }

    #[inline]
    fn display_name(&self, id: &str) -> String {
        super::App::display_name(self, id)
    }

    #[inline]
    fn chat_title(&self, chat: &Chat) -> String {
        super::App::chat_title(self, chat)
    }

    #[inline]
    fn chat_title_of(&self, id: &str) -> String {
        super::App::chat_title_of(self, id)
    }

    #[inline]
    fn message_text(&self, message: &Message) -> String {
        super::App::message_text(self, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ping_host<H: FrontendHost>(host: &H) {
        host.request_repaint();
        host.request_repaint_after(Duration::from_millis(16));
        host.copy_text("ok");
        host.set_window_title("ZapFast");
        host.set_can_go_back(true);
    }

    #[test]
    fn headless_host_is_zero_sized() {
        assert_eq!(std::mem::size_of::<HeadlessHost>(), 0);
        ping_host(&HeadlessHost);
    }
}
