//! Multi-account orchestration: switching, adding, removing, roster persistence,
//! and parking/restoring per-account composer state.
//!
//! Intentionally free of `egui` / `eframe` rendering dependencies.

use std::time::{Duration, Instant};

use crate::account::Account;
use crate::backend::Command;
use crate::model::{AccountId, ChatId, Page};

use super::{App, StickerShelf};

/// The least time between two switches of account by the wheel.
pub(super) const ACCOUNT_WHEEL_REST: Duration = Duration::from_millis(250);

/// The index `step` along from `active` among `len` accounts, wrapping round,
/// when there is another account to go to.
pub(super) fn cycled(active: usize, len: usize, step: i8) -> Option<usize> {
    (len > 1).then(|| (active + len).wrapping_add_signed(step.signum() as isize) % len)
}

impl App {
    pub fn account(&self) -> &Account {
        &self.accounts[self.active]
    }

    /// The region of the account's own number, whose dialling conventions
    /// read a number typed or clicked without a country code. `None` when
    /// the account is not linked or is known only by a privacy id.
    pub fn home_region(&self) -> Option<phonenumber::country::Id> {
        self.account()
            .me
            .as_deref()
            .and_then(crate::model::phone_of)
            .and_then(crate::util::home_region)
    }

    pub fn account_mut(&mut self) -> &mut Account {
        &mut self.accounts[self.active]
    }

    pub fn any_linked(&self) -> bool {
        self.accounts.iter().any(Account::is_linked)
    }

    /// Whether more than one number is (or is being) linked here, so the
    /// window names which one it shows.
    pub fn has_several_accounts(&self) -> bool {
        self.accounts.len() >= 2
    }

    /// Unread chats across every account, for the taskbar and the tray. A
    /// muted account is left out, as a muted chat is.
    pub fn unread_chat_count_everywhere(&self) -> u32 {
        self.accounts
            .iter()
            .filter(|account| account.settings.notifications)
            .map(Account::unread_chat_count)
            .fold(0, u32::saturating_add)
    }

    /// Unread chats in the accounts that are not on screen and not muted, for
    /// the mark on the account switcher.
    pub fn unread_chat_count_elsewhere(&self) -> u32 {
        self.accounts
            .iter()
            .enumerate()
            .filter(|(index, account)| *index != self.active && account.settings.notifications)
            .map(|(_, account)| account.unread_chat_count())
            .fold(0, u32::saturating_add)
    }

    pub(super) fn save_roster(&mut self) {
        self.roster.active = self.account().id.0.clone();
        self.roster.order = self
            .accounts
            .iter()
            .map(|account| account.id.0.clone())
            .collect();
        if let Err(error) = self.roster.save_to(&self.files, &self.dirs.accounts_file()) {
            log::warn!("could not save accounts.json: {error}");
        }
    }

    /// Text a link put in the composer, and the reader never changed. It is
    /// not their unsent text, so no path that saves the composer may keep it:
    /// the draft they wrote stays theirs.
    pub(super) fn is_untouched_prefill(&self, chat: &str, text: &str) -> bool {
        self.prefilled
            .as_ref()
            .is_some_and(|(prefilled_chat, prefilled)| prefilled_chat == chat && prefilled == text)
    }

    /// Parks the current account's text, mentions and attachments before switching accounts.
    /// Where a photo taken now would go: the open chat, in the account on
    /// screen.
    pub fn camera_target(&self) -> Option<(AccountId, ChatId)> {
        self.open_chat
            .clone()
            .map(|chat| (self.account().id.clone(), chat))
    }

    pub(super) fn park_composer(&mut self) {
        if let Some(previous) = self.open_chat.clone() {
            self.save_attachment_draft(&previous);
            let draft = std::mem::take(&mut self.composer);
            if self.is_untouched_prefill(&previous, &draft) {
                // A link's text is not the reader's, so the draft they wrote
                // stays exactly as it was.
                self.composer_mentions.clear();
            } else if self.editing.take().is_some() || draft.trim().is_empty() {
                self.drafts.remove(&previous);
                self.draft_mentions.remove(&previous);
                self.composer_mentions.clear();
            } else {
                let mentions = std::mem::take(&mut self.composer_mentions);
                self.drafts.insert(previous.clone(), draft);
                self.draft_mentions.insert(previous.clone(), mentions);
            }
            self.stop_composing(&previous);
            let text = self.drafts.get(&previous).map_or("", String::as_str);
            self.store_draft(&previous, text);
        }
        self.picker = None;
        self.pending.clear();
        self.pending_view_once = false;
        self.forget_unstaged_pictures();
        self.reply_to = None;
        self.editing = None;
        self.recording = None;
        self.camera = None;
        self.emoji_start = None;
        self.mention_start = None;
    }

    /// Restores the active account's remembered chat draft into the window composer.
    pub(super) fn restore_composer(&mut self) {
        // Whatever the composer held is not a link's text any more.
        self.prefilled = None;
        if let Some(id) = self.open_chat.clone() {
            self.open_draft_priority = self.parked_draft(&id);
            self.composer = self.drafts.remove(&id).unwrap_or_default();
            self.composer_mentions = self.draft_mentions.remove(&id).unwrap_or_default();
            let attachments = self.attachment_drafts.remove(&id).unwrap_or_default();
            self.pending = attachments.pending;
            self.pending_view_once = attachments.view_once;
            self.reply_to = attachments.quoting;
        } else {
            self.composer.clear();
            self.composer_mentions.clear();
            self.pending_view_once = false;
        }
        self.focus_composer = self.open_chat.is_some();
    }

    /// Moves one account along, at most once per [`ACCOUNT_WHEEL_REST`]: one
    /// turn of a wheel is several events, and a switch is heavy.
    pub(super) fn cycle_account(&mut self, step: i8, now: Instant) {
        if self
            .account_wheeled
            .is_some_and(|at| now.duration_since(at) < ACCOUNT_WHEEL_REST)
        {
            return;
        }
        let Some(next) = cycled(self.active, self.accounts.len(), step) else {
            return;
        };
        self.account_wheeled = Some(now);
        let id = self.accounts[next].id.clone();
        self.switch_account(&id);
    }

    pub(super) fn switch_account(&mut self, id: &AccountId) {
        let Some(index) = self.accounts.iter().position(|account| &account.id == id) else {
            return;
        };
        if index == self.active {
            return;
        }
        // An account left before it was linked was never really added.
        let abandoned =
            (self.adding_account && !self.is_linked()).then(|| self.account().id.clone());
        self.park_composer();
        self.clear_account_ui();
        self.active = index;
        self.adding_account = false;
        if let Some(abandoned) = abandoned {
            self.remove_account(abandoned);
        }
        self.restore_composer();
        // Labels belong to their account: show the one this account showed.
        self.label_filter = self.remembered_label();
        // The Calls tab stays open on the other account's calls.
        if self.page == Page::Calls {
            self.backend.send(Command::LoadCallLog);
        } else {
            self.page = Page::Chats;
        }
        self.save_roster();
        self.wallpaper_image.reload();
        self.report_presence();
        // Chats belong to the account that owns them; another account's chat
        // cannot be restored into this one.
        self.nav_history.clear();
    }

    /// Drops App-owned pointers into the previous account's chats and media.
    pub(super) fn clear_account_ui(&mut self) {
        self.invalidate_composer_undo();
        self.gif_request = self.gif_request.wrapping_add(1);
        self.gif_query.clear();
        self.gif_results.clear();
        self.gif_next_offset = None;
        self.gif_pending = false;
        self.gif_error = None;
        self.forward_recipients.clear();
        self.forward_reviewing = false;
        // The locked folder and the picker show the previous account's chats
        // and stickers.
        if self.locked_folder {
            self.close_locked_folder();
        }
        self.sticker_shelf = StickerShelf::default();
        self.sticker_view = None;
        self.sticker_emojis.clear();
        self.sticker_pack_created = None;
        self.account_menu = false;
        // The info panel shows the previous account's chat and its listing.
        self.close_info();
        self.chat_search_open = false;
        self.chat_search.clear();
        self.chat_search_hits.clear();
        self.chat_search_selected = None;
        self.chat_search_pending = false;
        self.selection = None;
        self.selection_anchor = None;
        self.sweep = None;
        self.reply_to = None;
        self.editing = None;
        self.reaction_target = None;
        self.reaction_anchor = None;
        self.picker = None;
        // GIF results and their cached previews belong to the account whose
        // backend fetched them.
        self.gif_query.clear();
        self.gif_results.clear();
        self.gif_requested.clear();
        self.gif_pending = false;
        self.gif_error = None;
        self.pending.clear();
        self.pending_view_once = false;
        self.forget_unstaged_pictures();
        self.invite = None;
        self.message_receipts = None;
        self.receipts_watch = None;
        self.unread_divider = None;
        self.scroll_anchor = None;
        self.dialog = None;
        self.player.stop();
        self.video.stop();
        self.video_chat = None;
        self.video_status = None;
        self.video_wanted = None;
        self.motion_playing = None;
        self.voice_chat = None;
        self.voice_clip_chat = None;
        self.voice_wanted = None;
        self.recording = None;
        self.camera = None;
        self.image_preview = None;
        self.viewer_media.clear();
        self.viewer_media_chat = None;
        self.viewer_media_state.clear();
        // The offline episode announced was the previous account's link.
        self.announced_offline = false;
        self.announced_connecting = false;
        // Messages and typing spoken for the previous account are not
        // left readable in the tree.
        self.announcer.forget_private();
        // A request for the message list to take focus was for the
        // previous account's chat.
        self.focus_messages = false;
        // So was a list focus waiting for a visible pass.
        self.list_focus_deferred = None;
        // Each chat's current message was the previous account's: accounts
        // can share a chat, and a hidden account's deletions do not move it.
        // The newest message the keys followed goes with it.
        self.message_cursor.clear();
        self.cursor_followed = None;
        // So was a message menu asked for and not drawn yet.
        self.open_message_menu = None;
        // A reaction picker the message list opened belongs to the chat
        // left behind.
        self.reaction_from_list = false;
        // So does a replied message still loading, as on a chat change.
        self.pending_follow = None;
    }

    pub(super) fn add_account(&mut self) {
        let id = self.roster.allocate();
        let account = if self
            .accounts
            .iter()
            .all(|account| account.backend.is_offline())
        {
            match Account::detached(&self.dirs, id, crate::settings::AccountSettings::default()) {
                Ok((account, _)) => account,
                Err(error) => {
                    self.toast_error(
                        crate::i18n::gettext(self.locale, "Could not add an account: {error}")
                            .replace("{error}", &error.to_string()),
                    );
                    return;
                }
            }
        } else {
            match Account::spawn(&self.dirs, id, &self.settings, &self.waker) {
                Ok(account) => account,
                Err(error) => {
                    self.toast_error(
                        crate::i18n::gettext(self.locale, "Could not add an account: {error}")
                            .replace("{error}", &error.to_string()),
                    );
                    return;
                }
            }
        };
        account.backend.send(Command::SetDownloadFolder(
            self.settings.download_folder.clone(),
        ));
        account
            .backend
            .send(Command::SetPreferredDevices(self.settings.devices.clone()));
        account.backend.send(Command::SetKeepChatsArchived(
            self.settings.keep_chats_archived,
        ));
        self.account_before_adding = Some(self.account().id.clone());
        self.park_composer();
        self.clear_account_ui();
        self.accounts.push(account);
        self.active = self.accounts.len() - 1;
        self.adding_account = true;
        self.page = Page::Chats;
        self.restore_composer();
        self.save_roster();
        self.report_presence();
        self.nav_history.clear();
    }

    /// Unlinks an account and, once its backend has stopped, deletes its
    /// folders. The last account is only unlinked: the window always shows
    /// one, even if it is waiting to be linked.
    pub(super) fn remove_account(&mut self, id: AccountId) {
        let Some(index) = self.accounts.iter().position(|account| account.id == id) else {
            return;
        };
        if self.accounts.len() <= 1 {
            self.accounts[index].backend.send(Command::Unlink);
            return;
        }
        self.accounts[index].backend.send(Command::RemoveAccount);
    }

    pub(super) fn finish_removed(&mut self, index: usize) {
        if self.accounts.len() <= 1 {
            // Another removal got there first. Keep this one listed and
            // linkable instead of leaving the window on a stopped backend.
            self.accounts[index].backend.send(Command::Unlink);
            return;
        }
        let removing_active = index == self.active;
        if removing_active {
            self.park_composer();
            self.clear_account_ui();
        }
        self.accounts[index].backend.shutdown();
        // The backend ends its call on the way out; the surface goes with it.
        let removed = self.accounts[index].id.clone();
        self.forget_call_of(&removed);
        let dirs = self.accounts[index].dirs.clone();
        // The key outlives the archive only by mistake: forget it once the
        // archive is gone, never before.
        let key = crate::archive::archive_key_identity(&dirs.archive_db()).ok();
        let state_error = std::fs::remove_dir_all(&dirs.state).err();
        let cache_error = std::fs::remove_dir_all(&dirs.cache)
            .err()
            .filter(|error| error.kind() != std::io::ErrorKind::NotFound);
        if let Some(identity) = key
            && !dirs.archive_db().exists()
            && cfg!(not(test))
            && let Err(error) = crate::archive::forget_archive_key(&identity)
        {
            log::warn!("could not delete a removed account's archive key: {error:#}");
        }
        self.accounts.remove(index);
        if !self.offers_all_unread_now() {
            // One number left: the rail offers that list no more.
            self.show_all_unread = false;
        }
        if index < self.active {
            self.active -= 1;
        } else if self.active >= self.accounts.len() {
            self.active = self.accounts.len() - 1;
        }
        if removing_active {
            self.adding_account = false;
            self.restore_composer();
            self.page = Page::Chats;
            self.wallpaper_image.reload();
            self.nav_history.clear();
        }
        self.save_roster();
        self.report_presence();
        if let Some(error) = state_error.or(cache_error) {
            let message =
                crate::i18n::gettext(self.locale, "Could not delete the removed account's files");
            self.toast_error(format!("{message}: {error}"));
        }
    }
}
