//! Clipboard paste shortcut tracking and platform file/image reading/writing.

use std::path::PathBuf;

use crate::model::{AccountId, ChatId};

/// How long after Ctrl/Cmd goes up a V release still completes the paste
/// shortcut: a quick tap often lets go of the modifier first (#494).
pub(super) const PASTE_RELEASE_GRACE: f64 = 0.5;

/// Follows the Ctrl/Cmd+V shortcut across frames.
///
/// egui-winit swallows the shortcut's key press and sends a `Paste` event
/// A paste the composer menu queued for the next frame. It only applies
/// while the same account, chat and edited message own the field.
pub(super) struct PendingPaste {
    pub(super) account: AccountId,
    pub(super) chat: Option<ChatId>,
    pub(super) editing: Option<String>,
    pub(super) event: egui::Event,
}

/// only when the clipboard holds text, so on Linux and Windows a picture or
/// file paste shows up only as the V release. That release carries the
/// modifiers of its own moment, which no longer include Ctrl when a quick tap
/// lets go of Ctrl first. So a V release is the shortcut when no V press of
/// its own reached us (a delivered press is typing) and Ctrl/Cmd was down at
/// most [`PASTE_RELEASE_GRACE`] before. macOS's Edit menu sends `Paste` for
/// Cmd+V whatever the clipboard holds, and its release is then ignored.
#[derive(Debug, Default)]
pub(super) struct PasteKeys {
    /// Ctrl/Cmd is down, as of the last event that said.
    command: bool,
    /// When Ctrl/Cmd was last seen down.
    command_at: Option<f64>,
    /// Shift is down, as of the last modifier event.
    shift: bool,
    /// When Ctrl/Cmd+Shift was last held, for an image-only clipboard's
    /// swallowed press whose modifiers may be released before V.
    plain_at: Option<f64>,
    /// A V press reached us since the last V release: typing, not a paste.
    typed_v: bool,
    /// This shortcut's `Paste` event was handled, so its release must not
    /// read the clipboard again, including after a plain-text paste.
    handled: bool,
    /// When a `Paste` event last arrived with Ctrl/Cmd held.
    held_paste_at: Option<f64>,
    /// A `Paste` arrived with Ctrl/Cmd held and V has not been released:
    /// further ones are the keyboard repeating that press (#1144).
    held: bool,
    /// The held press staged an attachment, so its repeats' text is dropped.
    staged: bool,
}

impl PasteKeys {
    /// Reads one frame's events, in order, and says whether they ask for an
    /// attachment paste: an unshifted `Paste` event, or the release of a
    /// swallowed Ctrl/Cmd+V. Ctrl/Cmd+Shift+V leaves text for its field,
    /// including the native macOS Option+Shift+Cmd+V combination.
    pub(super) fn read(&mut self, input: &egui::InputState) -> bool {
        let now = input.time;
        if !input.focused {
            *self = Self::default();
            return false;
        }
        if self.command {
            // Still held when this frame's events arrived.
            self.command_at = Some(now);
            if self.shift {
                self.plain_at = Some(now);
            }
        }
        let recent = |at: Option<f64>| at.is_some_and(|at| now - at <= PASTE_RELEASE_GRACE);
        let mut requested = false;
        for event in &input.events {
            match event {
                egui::Event::WindowFocused(_) => *self = Self::default(),
                egui::Event::ModifiersChanged(modifiers) => self.set_modifiers(*modifiers, now),
                egui::Event::Paste(_) => {
                    // egui-winit turns every repeat of a held Ctrl/Cmd+V
                    // into another `Paste`; only the first one asks.
                    if self.held {
                        continue;
                    }
                    self.held = self.command;
                    // egui-winit supplies text for Ctrl/Cmd+Shift+V too.
                    // Leave it for the text field instead of staging pixels.
                    requested |= !(self.command && self.shift);
                    // A menu paste has no key release to wait for. The Edit
                    // menu's Cmd+V may arrive after Cmd is already up.
                    self.handled = recent(self.command_at);
                    self.held_paste_at = self.command.then_some(now);
                }
                egui::Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } => {
                    self.set_modifiers(*modifiers, now);
                    if *key != egui::Key::V {
                        continue;
                    }
                    if *pressed {
                        self.typed_v = true;
                        continue;
                    }
                    requested |= !self.typed_v
                        && !self.handled
                        && recent(self.command_at)
                        && !recent(self.plain_at);
                    self.typed_v = false;
                    self.handled = false;
                    self.plain_at = None;
                    self.release_held();
                    if !self.command {
                        // The next release needs a Ctrl/Cmd of its own.
                        self.command_at = None;
                    }
                }
                _ => {}
            }
        }
        requested
    }

    fn set_modifiers(&mut self, modifiers: egui::Modifiers, now: f64) {
        let down = modifiers.command;
        if down {
            if !self.command {
                // A new press starts another shortcut, including after a
                // menu paste that had no V release. One right after a paste
                // with Ctrl/Cmd held is still that shortcut: Omarchy's
                // Super+V sends V down and up apart, with Control up in
                // between.
                let same_shortcut = self
                    .held_paste_at
                    .is_some_and(|at| now - at <= PASTE_RELEASE_GRACE);
                if !same_shortcut {
                    self.handled = false;
                }
                self.plain_at = None;
            }
            self.command_at = Some(now);
            if modifiers.shift {
                self.plain_at = Some(now);
            }
        }
        if !down {
            // Nothing repeats once Ctrl/Cmd is up.
            self.release_held();
        }
        self.command = down;
        self.shift = modifiers.shift;
    }

    fn release_held(&mut self) {
        self.held = false;
        self.staged = false;
    }

    /// The held press staged an attachment.
    pub(super) fn staged(&mut self) {
        self.staged = self.held;
    }

    /// A repeat of a press that staged an attachment: its text must not
    /// reach the composer either.
    pub(super) fn repeating_staged(&self) -> bool {
        self.held && self.staged
    }
}

/// What a paste into the composer stages.
#[derive(Debug)]
pub(super) enum ClipboardPaste {
    /// Files copied in a file manager, staged like dropped files.
    Files(Vec<PathBuf>),
    /// Picture data as width, height, and straight-alpha RGBA.
    Image {
        width: usize,
        height: usize,
        rgba: Vec<u8>,
    },
}

#[derive(Clone, Default)]
pub(super) struct ClipboardReader {
    #[cfg(target_os = "linux")]
    pub(super) wayland: Option<winit::platform::wayland::Clipboard>,
}

impl ClipboardReader {
    pub(super) fn files(&self) -> Result<Vec<PathBuf>, String> {
        #[cfg(target_os = "linux")]
        if let Some(clipboard) = &self.wayland {
            let bytes = clipboard
                .load_bytes("text/uri-list")
                .map_err(|error| error.to_string())?;
            return native_clipboard_files(&bytes);
        }
        clipboard_files()
    }

    pub(super) fn image(&self) -> Result<(usize, usize, Vec<u8>), String> {
        #[cfg(target_os = "linux")]
        if let Some(clipboard) = &self.wayland {
            let bytes = clipboard
                .load_bytes("image/png")
                .map_err(|error| error.to_string())?;
            return native_clipboard_image(&bytes);
        }
        clipboard_image()
    }
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn native_clipboard_files(bytes: &[u8]) -> Result<Vec<PathBuf>, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "the clipboard's file list is not UTF-8".to_owned())?;
    Ok(text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let url = reqwest::Url::parse(line).ok()?;
            if url.host_str().is_some_and(|host| host != "localhost") {
                return None;
            }
            url.to_file_path().ok()
        })
        .collect())
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn native_clipboard_image(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|error| error.to_string())?
        .to_rgba8();
    Ok((
        image.width() as usize,
        image.height() as usize,
        image.into_raw(),
    ))
}

/// Files copied to the clipboard by a file manager.
pub(super) fn clipboard_files() -> Result<Vec<PathBuf>, String> {
    #[cfg(not(target_os = "android"))]
    {
        let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
        clipboard
            .get()
            .file_list()
            .map_err(|error| error.to_string())
    }
    #[cfg(target_os = "android")]
    {
        Err("the clipboard is not available".to_owned())
    }
}

/// Clipboard image as width, height, and straight-alpha RGBA.
pub(super) fn clipboard_image() -> Result<(usize, usize, Vec<u8>), String> {
    #[cfg(not(target_os = "android"))]
    {
        let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
        let image = clipboard.get_image().map_err(|error| error.to_string())?;
        if image.width == 0 || image.height == 0 {
            return Err("the picture is empty".to_owned());
        }
        Ok((image.width, image.height, image.bytes.into_owned()))
    }
    #[cfg(target_os = "android")]
    {
        Err("the clipboard is not available".to_owned())
    }
}

/// Writes decoded straight-alpha RGBA image bytes to the system clipboard.
///
/// The handle stays open: on X11 the copying process serves the data, and
/// dropping arboard's last handle leaves the image only to a clipboard
/// manager, if there is one.
pub(super) fn write_clipboard_image(image: &crate::model::DecodedImage) -> Result<(), String> {
    #[cfg(not(target_os = "android"))]
    {
        thread_local! {
            static CLIPBOARD: std::cell::RefCell<Option<arboard::Clipboard>> =
                const { std::cell::RefCell::new(None) };
        }
        CLIPBOARD.with_borrow_mut(|slot| {
            let clipboard = match slot {
                Some(clipboard) => clipboard,
                None => slot.insert(arboard::Clipboard::new().map_err(|error| error.to_string())?),
            };
            clipboard
                .set_image(arboard::ImageData {
                    width: image.width,
                    height: image.height,
                    bytes: std::borrow::Cow::Borrowed(&image.bytes),
                })
                .map_err(|error| error.to_string())
        })
    }
    #[cfg(target_os = "android")]
    {
        let _ = image;
        Err("the clipboard is not available".to_owned())
    }
}
