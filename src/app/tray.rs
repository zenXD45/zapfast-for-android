//! Desktop system-tray and Dock lifecycle, menu sync, and icon tinting.
//!
//! Isolated from the core chat domain so mobile and non-tray frontends stay clean.

use std::time::{Duration, Instant};

use crate::model::Action;

use super::App;

pub(super) const TRAY_SHOW: &str = "show";
pub(super) const TRAY_LOCK: &str = "lock";
pub(super) const TRAY_QUIT: &str = "quit";

/// Whether the tray's `Event::Show` is a click on the tray icon, which should
/// toggle the window as Linux's left click does. Windows only: on macOS it is
/// a Dock click, which only ever shows it.
pub(super) const TRAY_CLICK_TOGGLES: bool = cfg!(windows);
/// Pressing the Windows tray icon takes the focus from the window before the
/// release reports the click, so a window that lost it this recently counts
/// as in front.
pub(super) const TRAY_FOCUS_GRACE: Duration = Duration::from_millis(600);
/// Windows reports each release of a double-click, one on either side of a
/// new window: the second one must not undo the first.
pub(super) const TRAY_DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// What a tray click asks for: a left click on Linux, or the menu's first
/// entry, toggles the window, and a left click on Windows does through
/// [`App::tray_click`]; a Dock click on macOS shows it. Clicking the macOS
/// menu-bar icon opens its menu.
pub(super) fn tray_action(event: fastframe_tray::Event, window_hidden: bool) -> Option<Action> {
    use fastframe_tray::Event;
    Some(match event {
        Event::Show => Action::ShowWindow,
        Event::Toggle | Event::Menu(TRAY_SHOW) if window_hidden => Action::ShowWindow,
        Event::Toggle | Event::Menu(TRAY_SHOW) => Action::HideWindow,
        Event::Menu(TRAY_LOCK) => Action::LockApp,
        Event::Menu(TRAY_QUIT) => Action::Quit,
        Event::Menu(_) => return None,
        _ => return None,
    })
}

/// The tray item: ZapFast's icon, and a menu to show or hide the window,
/// to lock it while an app lock password is set, and to quit. The title and
/// the menu never name a chat, so they are safe while locked.
///
/// "Lock ZapFast" is always in the menu, hidden without a password;
/// `App::sync_tray` shows or hides it as the password is set or removed, and
/// says the menu in the interface's language.
pub(super) fn tray_config(lockable: bool, locale: crate::i18n::Locale) -> fastframe_tray::Config {
    use crate::i18n::gettext;
    use fastframe_tray::MenuItem;
    fastframe_tray::Config {
        id: "zapfast",
        title: "ZapFast".into(),
        icon: crate::util::app_icon_rgba,
        template_icon: Some(crate::util::tray_template_rgba),
        // The icon changes with the unread count, which a host that has the
        // installed icon's name would draw instead.
        themed_icon: false,
        menu: vec![
            MenuItem::action(TRAY_SHOW, gettext(locale, "Show or hide ZapFast")),
            MenuItem::action(TRAY_LOCK, gettext(locale, "Lock ZapFast")).visible(lockable),
            MenuItem::Separator,
            MenuItem::action(TRAY_QUIT, gettext(locale, "Quit")),
        ],
    }
}

/// Whether the tray item should be made now. Turning the setting off leaves
/// an item already made until the next start: fastframe-tray removes one only
/// on Windows, and an item dropped elsewhere stays with a dead menu.
pub(super) fn wants_tray_item(allowed: bool, keep_running: bool, exists: bool) -> bool {
    allowed && keep_running && !exists
}

/// Whether closing the window keeps ZapFast running. On macOS the Dock
/// brings the window back, so closing it keeps ZapFast running as other Mac
/// apps do, and the setting decides only the menu-bar item. Elsewhere only a
/// tray item a panel shows can bring it back.
pub(super) fn closing_keeps_running(dock: bool, tray_shown: bool, keep_running: bool) -> bool {
    dock || (tray_shown && keep_running)
}

/// How often the panel's light or dark style is read again.
pub(super) const TRAY_COLOUR_EVERY: Duration = Duration::from_secs(3);

/// The tray icon's colour on a panel that is dark or light. An unknown panel
/// keeps the app's own full-colour icon, which reads on either; so does the
/// macOS menu bar, where it is the template the bar recolours.
pub(super) fn tray_colour(panel_dark: Option<bool>) -> fastframe_tray::IconColour {
    use fastframe_tray::IconColour;
    match panel_dark {
        Some(true) => IconColour::White,
        Some(false) => IconColour::Black,
        None => IconColour::Original,
    }
}

impl App {
    /// Whether closing the window keeps ZapFast running, hidden.
    pub fn keeps_running_on_close(&self) -> bool {
        closing_keeps_running(
            self.dock.is_some(),
            self.tray_shown(),
            self.settings.keep_running_in_background,
        )
    }

    /// Asks the compositor to bring the existing window forward, which niri
    /// can do on Wayland; see [`fastframe_shell::window::raise_on_compositor`].
    pub(super) fn raise_on_compositor(&self) -> bool {
        #[cfg(test)]
        return self.test_raised;
        #[cfg(not(test))]
        fastframe_shell::window::raise_on_compositor()
    }

    /// Whether a panel shows the tray item now, so a hidden window can be
    /// brought back from it. On Linux the item exists before a panel shows
    /// it (ZapFast started at login before the panel), and on a desktop
    /// without one it never is.
    pub(super) fn tray_shown(&self) -> bool {
        #[cfg(test)]
        if let Some(shown) = self.test_tray_shown {
            return shown;
        }
        self.tray
            .as_ref()
            .is_some_and(fastframe_tray::Tray::is_shown)
    }

    /// Whether there is a tray item at all, shown by a panel or not.
    pub(super) fn has_tray(&self) -> bool {
        #[cfg(test)]
        if self.test_tray_shown.is_some() {
            return true;
        }
        self.tray.is_some()
    }

    /// Ends a hidden start's wait for a panel: a panel showing the tray item
    /// keeps the window hidden, and none by the deadline shows it, since
    /// nothing else could bring it back.
    pub(super) fn check_tray_wait(&mut self, now: Instant) {
        let Some(deadline) = self.tray_wait else {
            return;
        };
        if self.tray_shown() {
            self.tray_wait = None;
        } else if now >= deadline {
            log::info!("no panel showed the tray item; showing the window");
            self.tray_wait = None;
            self.wants_show = true;
        }
    }

    pub(super) fn handle_tray(&mut self) {
        self.sync_tray();
        let hidden = self.window_hidden;
        // A Dock click on macOS only ever shows the window.
        if let Some(dock) = &self.dock {
            let events = dock.events();
            self.actions.extend(
                events
                    .into_iter()
                    .filter_map(|event| tray_action(event, hidden)),
            );
        }
        let Some(events) = self.tray.as_ref().map(fastframe_tray::Tray::events) else {
            return;
        };
        for event in events {
            let action = if TRAY_CLICK_TOGGLES && event == fastframe_tray::Event::Show {
                self.tray_click(Instant::now())
            } else {
                tray_action(event, hidden)
            };
            self.actions.extend(action);
        }
    }

    /// What a click on the Windows tray icon asks for: hide the window when
    /// it is in front, or else bring it up (also when it is open behind
    /// others). The second release of a double-click asks for nothing.
    pub(super) fn tray_click(&mut self, now: Instant) -> Option<Action> {
        if self
            .tray_clicked
            .is_some_and(|clicked| now.duration_since(clicked) < TRAY_DOUBLE_CLICK)
        {
            return None;
        }
        self.tray_clicked = Some(now);
        let lost_focus_just_now = self
            .focus_left
            .is_some_and(|left| now.duration_since(left) < TRAY_FOCUS_GRACE);
        Some(
            if !self.window_hidden && (self.has_focus || lost_focus_just_now) {
                Action::HideWindow
            } else {
                Action::ShowWindow
            },
        )
    }

    /// Makes the tray item once "Keep running when the window closes" asks
    /// for it: only then does it have a window to bring back (#457).
    pub(super) fn spawn_tray_if_wanted(&mut self) {
        if !self.settings.keep_running_in_background {
            self.tray_failed = false;
        }
        if self.tray_failed
            || !wants_tray_item(
                self.tray_allowed,
                self.settings.keep_running_in_background,
                self.tray.is_some(),
            )
        {
            return;
        }
        let waker = self.waker.clone();
        self.tray =
            fastframe_tray::Tray::spawn(tray_config(self.tray_lockable, self.locale), move || {
                waker.wake()
            });
        self.tray_locale = self.locale;
        // No session bus, say: asked again only if the setting is turned
        // back on, not on every frame.
        self.tray_failed = self.tray.is_none();
        self.tray_badge = 0;
        self.tray_colour_checked = None;
    }

    /// Offers "Lock ZapFast" in the tray exactly while an app lock password
    /// is set, so setting or removing one changes the menu at once, says the
    /// menu again when the interface's language changes, and makes the item
    /// when the setting that wants it is turned on.
    pub(super) fn sync_tray(&mut self) {
        if self.tray.is_none() {
            self.spawn_tray_if_wanted();
            if !self.window_hidden
                && let Some(tray) = &mut self.tray
            {
                // Makes the macOS item, which needs a running window.
                tray.attach();
            }
        }
        let lockable = self.settings.app_lock_hash.is_some();
        if lockable != self.tray_lockable {
            self.tray_lockable = lockable;
            if let Some(tray) = &mut self.tray {
                tray.set_visible(TRAY_LOCK, lockable);
            }
        }
        let locale = self.locale;
        if self.tray_locale != locale
            && let Some(tray) = &mut self.tray
        {
            tray.set_label(
                TRAY_SHOW,
                crate::i18n::gettext(locale, "Show or hide ZapFast"),
            );
            tray.set_label(TRAY_LOCK, crate::i18n::gettext(locale, "Lock ZapFast"));
            tray.set_label(TRAY_QUIT, crate::i18n::gettext(locale, "Quit"));
        }
        self.tray_locale = locale;
        self.sync_tray_colour(Instant::now());
        // The same count as the taskbar's; a new icon only when it shows.
        let count = self.unread_chat_count_everywhere();
        let level = crate::util::tray_badge_level(count);
        if level != self.tray_badge
            && let Some(tray) = &mut self.tray
        {
            let (icon, template) = crate::util::tray_icons(count);
            tray.set_icon(icon, Some(template));
            self.tray_badge = level;
        }
    }

    /// Keeps the tray icon monochrome against the panel, as the macOS menu
    /// bar does by itself (#518). Windows has no signal without a window, so
    /// this asks every few seconds.
    pub(super) fn sync_tray_colour(&mut self, now: Instant) {
        if self
            .tray_colour_checked
            .is_some_and(|checked| now.duration_since(checked) < TRAY_COLOUR_EVERY)
        {
            return;
        }
        self.tray_colour_checked = Some(now);
        let colour = tray_colour(self.panel_is_dark());
        if let Some(tray) = &mut self.tray {
            tray.set_icon_colour(colour);
        }
    }

    /// Whether the desktop's panel is dark, where that can be known. GNOME's
    /// top bar is dark in light mode too; other Linux panels follow the
    /// desktop's colour scheme.
    #[cfg(target_os = "linux")]
    pub(super) fn panel_is_dark(&self) -> Option<bool> {
        if fastframe_desktop::is_gnome() {
            return Some(true);
        }
        self.system_appearance.as_ref()?.dark()
    }

    /// Whether the taskbar is dark, which Windows sets apart from the apps'
    /// light or dark mode.
    #[cfg(windows)]
    pub(super) fn panel_is_dark(&self) -> Option<bool> {
        crate::util::windows_taskbar_dark()
    }

    /// The macOS menu bar recolours its template icon by itself.
    #[cfg(not(any(target_os = "linux", windows)))]
    pub(super) fn panel_is_dark(&self) -> Option<bool> {
        None
    }
}
