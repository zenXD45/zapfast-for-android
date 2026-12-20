//! Desktop/Android notification eligibility, throttling, sound choice,
//! privacy redaction behind the app lock, and click-target routing.

use crate::model::Chat;
use crate::model::{Action, Message};
use crate::settings::{NotificationSound, Settings};

use super::App;

impl App {
    /// Queues a notification clicked before Android's first window existed.
    #[cfg(target_os = "android")]
    pub fn queue_notification_open(&self, target: crate::notify::NotificationTarget) {
        self.notification_opens
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(target.into());
    }

    /// Opens the messages announced by clicked notifications, creating a
    /// window when needed. The click carries the message, so the reader lands
    /// on what the notification showed, not on the end of the chat, and the
    /// activation token for the window that comes up (the latest click's).
    pub(super) fn handle_notification_opens(&mut self) {
        let opened: Vec<crate::notify::Click> = std::mem::take(
            &mut *self
                .notification_opens
                .lock()
                .unwrap_or_else(|p| p.into_inner()),
        );
        for crate::notify::Click { target, activation } in opened {
            if activation.is_some() {
                self.window_activation.set(activation);
            }
            // Behind the app lock nothing changes yet: the message, with its
            // account, opens once unlocked.
            if self.app_lock.is_locked() {
                self.app_lock
                    .defer(crate::app_lock::Deferred::Message(target));
                self.actions.push(Action::ShowWindow);
                continue;
            }
            self.switch_account(&target.account);
            match target.message {
                Some(message) => self.actions.push(Action::OpenMessage {
                    chat: target.chat,
                    message,
                }),
                // A call's notification brings the window up, where the call
                // is waiting.
                None => self.actions.push(Action::ReturnToCall),
            }
            self.actions.push(Action::ShowWindow);
        }
    }

    /// The activation token for the window about to be made, once: the
    /// token of the notification click that asked for it, if any.
    pub fn take_window_activation(&self) -> Option<crate::notify::ActivationToken> {
        self.window_activation.take()
    }

    pub(super) fn clear_chat_notifications(&mut self, chat: &str) {
        let account = self.account().id.clone();
        self.notifications.clear(&account, chat);
    }

    /// The chat was looked at, so its next message may notify at once.
    pub(super) fn reset_notification_throttle(&mut self, chat: &str) {
        let account = self.account().id.clone();
        self.notifications.reset_throttle(&account, chat);
    }

    /// Sends a desktop notification for an unseen incoming message.
    pub(super) fn maybe_notify(&mut self, chat_id: &str, message: &Message) {
        if !self.account().settings.notifications || self.power.conditions().display_off {
            return;
        }
        let Some(chat) = self.chat(chat_id) else {
            return;
        };
        let now = crate::util::now();
        if !notification_eligible(chat, now, message.timestamp) {
            return;
        }
        let reading = !self.events_hidden
            && !self.window_hidden
            && self.window_focused
            && self.chat_view()
            && self.open_chat.as_deref() == Some(chat_id);
        if reading {
            return;
        }
        // A limited chat notifies once, then waits; opening it ends the wait.
        // A mention of us or a reply to us always notifies and leaves the wait alone.
        let for_us = chat.is_group() && self.addresses_us(message);
        let limited = !for_us
            && self
                .account()
                .settings
                .limit_notifications
                .applies(chat.is_group());
        let account = self.account().id.clone();
        if !self
            .notifications
            .allow(&account, chat_id, std::time::Instant::now(), limited)
        {
            return;
        }
        let Some(chat) = self.chat(chat_id) else {
            return;
        };
        if self.app_lock.is_locked() || !self.settings.notification_content {
            self.notify_without_content(chat_id, chat.is_group(), &message.id, limited);
            return;
        }
        let (name, is_group) = (self.chat_title(chat), chat.is_group());
        let chat_sound = chat.notification_sound.clone();
        let sender = self.display_name_or(&message.sender, message.sender_name.as_deref());
        // With several numbers linked, say which one was written to.
        let account = self
            .has_several_accounts()
            .then(|| self.account().display_label(self.locale));
        let (title, body) = crate::notify::lines(
            self.locale,
            &name,
            is_group,
            &sender,
            &self.message_text(message),
            account.as_deref(),
        );
        // Prefer the chat picture, then the sender picture. Cached files work
        // before the chat list loads; new requests help later notifications.
        let sender = message.sender.clone();
        let picture = self
            .avatar(chat_id)
            .or_else(|| self.cached_avatar(chat_id))
            .or_else(|| self.avatar(&sender))
            .or_else(|| self.cached_avatar(&sender));
        let waker = self.waker.clone();
        let sound = notification_sound(&self.settings, chat_sound, is_group, for_us);
        self.notifications.show(
            self.locale,
            title,
            body,
            picture,
            sound,
            crate::notify::NotificationTarget {
                account: self.account().id.clone(),
                chat: chat_id.to_owned(),
                message: Some(message.id.clone()),
            },
            std::sync::Arc::clone(&self.notification_opens),
            move || waker.wake(),
            limited,
        );
    }

    /// Announces a message while the app lock is on, or with notification
    /// content turned off: "New message" from ZapFast, without the chat, the
    /// sender, the text or a picture, so the desktop shows nothing the lock
    /// screen hides. A chat's own sound and the mention sound would tell who
    /// wrote, so only the message sound plays, still silent for groups when
    /// group sounds are off. The click target stays inside ZapFast: it opens
    /// the message, once unlocked behind the lock.
    pub(super) fn notify_without_content(
        &mut self,
        chat_id: &str,
        is_group: bool,
        message: &str,
        limited: bool,
    ) {
        let (title, body) = crate::notify::locked_lines(self.locale);
        let sound = notification_sound(&self.settings, None, is_group, false);
        let waker = self.waker.clone();
        self.notifications.show(
            self.locale,
            title,
            body,
            None,
            sound,
            crate::notify::NotificationTarget {
                account: self.account().id.clone(),
                chat: chat_id.to_owned(),
                message: Some(message.to_owned()),
            },
            std::sync::Arc::clone(&self.notification_opens),
            move || waker.wake(),
            limited,
        );
    }

    /// Every id a member list may name us by: the phone number and, before
    /// the worker knows the pair, the privacy id.
    pub fn our_ids(&self) -> Vec<&str> {
        [self.me.as_deref(), self.me_lid.as_deref()]
            .into_iter()
            .flatten()
            .collect()
    }

    /// Whether a message mentions us or replies to one of our messages. A
    /// mention may name us by phone number or by privacy id; the worker files
    /// both under the phone number once it knows the pair, and the raw token
    /// keeps the privacy id recognisable before then.
    pub(super) fn addresses_us(&self, message: &Message) -> bool {
        let ours: Vec<&str> = [self.me.as_deref(), self.me_lid.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        let is_us = |id: &str| ours.contains(&id);
        let mentioned = message
            .mentions
            .iter()
            .any(|mention| crate::mentions::names_us(mention, &ours));
        mentioned
            || message
                .quoted
                .as_ref()
                .is_some_and(|quoted| is_us(&quoted.sender))
    }
}

pub(super) fn notification_sound(
    settings: &Settings,
    chat_sound: Option<NotificationSound>,
    is_group: bool,
    for_us: bool,
) -> NotificationSound {
    match chat_sound {
        Some(sound) => sound,
        None if for_us => settings.mention_sound.clone(),
        None if is_group && !settings.group_sounds => NotificationSound::None,
        None => settings.message_sound.clone(),
    }
}

pub(super) fn notification_eligible(chat: &Chat, now: i64, message_at: i64) -> bool {
    if chat.archived || chat.unread == 0 || chat.muted(now) || chat.locked {
        return false;
    }
    now - message_at <= 60
}
