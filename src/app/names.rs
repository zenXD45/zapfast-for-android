//! Contact, group, mention, and message-preview formatting.
//!
//! Intentionally free of `egui` / `eframe` dependencies so any UI frontend or
//! notification formatter can reuse identical naming rules.

use std::collections::HashSet;

use crate::model::{Chat, Contact, Content, Message};

use super::App;

impl App {
    /// Resolves an address-book, push, phone-number, or fallback name.
    pub fn display_name(&self, id: &str) -> String {
        self.display_name_or(id, None)
    }

    /// Resolves a consistent display name using settings and an optional
    /// message-provided fallback. Our own id becomes "You".
    /// The short name WhatsApp shows where space is short (a group's member
    /// line, the sender before a group's last message) for `id`, whose full
    /// display name is `name`: the first name saved with the contact, whole,
    /// as it can hold several words. Without one (a profile name, or a
    /// contact the phone has not sent since first names were kept) the first
    /// word of the name; a phone number and our own "You" stay whole.
    pub fn short_name<'a>(&'a self, id: &str, name: &'a str) -> &'a str {
        if self.me.as_deref() == Some(id) || name.starts_with('+') {
            return name;
        }
        if let Some(first) = self.contacts.get(id).and_then(Contact::first_name) {
            return first;
        }
        name.split_whitespace().next().unwrap_or(name)
    }

    pub fn display_name_or(&self, id: &str, hint: Option<&str>) -> String {
        if self.me.as_deref() == Some(id) {
            return crate::i18n::gettext(self.locale, "You").into_owned();
        }
        self.person_name(id, hint)
    }

    /// Resolves a mention name without replacing our own name with "You".
    pub fn mention_name(&self, id: &str) -> String {
        if id == crate::mentions::ALL_ID {
            return crate::mentions::ALL_USER.to_owned();
        }
        if self.me.as_deref() == Some(id) {
            return self
                .me_name
                .clone()
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| crate::i18n::gettext(self.locale, "You").into_owned());
        }
        self.person_name(id, None)
    }

    /// Resolves the chat-list title.
    pub fn chat_title(&self, chat: &Chat) -> String {
        if chat.is_group()
            && (chat.name.trim().is_empty() || (chat.name == "Group" && !chat.group_subject_known))
        {
            let participants = self.participant_names(chat);
            return if participants.is_empty() {
                crate::i18n::gettext(self.locale, "Group").into_owned()
            } else {
                participants
            };
        }
        if self.me.as_deref() == Some(chat.id.as_str()) {
            return self.self_title();
        }
        if chat.is_group() {
            if self.is_community_announcements(chat)
                && chat.name.trim().eq_ignore_ascii_case("Announcements")
                && let Some(community) = self.community_of_chat(chat)
                && !community.name.trim().is_empty()
            {
                return format!(
                    "{} · {}",
                    community.name,
                    crate::i18n::gettext(self.locale, "Announcements")
                );
            }
            return chat.name.clone();
        }
        self.person_name_of(&chat.id, None, Some(chat))
    }

    /// The title of the chat `id`, as the chat list writes it, for places that
    /// hold only the id (a starred message). A chat not loaded falls back to
    /// the person's name.
    pub fn chat_title_of(&self, id: &str) -> String {
        match self.chat(id) {
            Some(chat) => self.chat_title(chat),
            None => self.display_name(id),
        }
    }

    /// Our own chat's title, "Name (You)" as on the phone, so searching for
    /// our own name finds it.
    pub fn self_title(&self) -> String {
        match self
            .me_name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
        {
            Some(name) => crate::i18n::gettext(self.locale, "{name} (You)").replace("{name}", name),
            None => crate::i18n::gettext(self.locale, "You").into_owned(),
        }
    }

    /// Whether a contact search for `needle`, already a search key, should
    /// offer the chat with ourselves: by our name, our number, "You" or
    /// "Message yourself", in English or the interface language.
    pub fn offers_self(&self, needle: &str) -> bool {
        let Some(me) = self.me.as_deref() else {
            return false;
        };
        // A locked chat stays out of every list but the locked one.
        if self.chat(me).is_some_and(|chat| chat.locked) {
            return false;
        }
        if needle.is_empty() {
            return true;
        }
        let yourself = crate::i18n::gettext(self.locale, "Message yourself");
        let you = crate::i18n::gettext(self.locale, "You");
        [
            self.self_title().as_str(),
            yourself.as_ref(),
            you.as_ref(),
            "Message yourself",
        ]
        .iter()
        .any(|text| crate::util::search_matches(&crate::util::search_key(text), needle))
            || crate::model::phone_of(me).is_some_and(|phone| phone.contains(needle))
    }

    pub(super) fn person_name(&self, id: &str, hint: Option<&str>) -> String {
        self.person_name_of(id, hint, None)
    }

    /// [`Self::person_name`] for a chat already at hand, which spares the
    /// lookup by id: the chat list asks for every chat's title on every frame
    /// while it searches, and that lookup walks the whole list.
    pub(super) fn person_name_of(
        &self,
        id: &str,
        hint: Option<&str>,
        chat: Option<&Chat>,
    ) -> String {
        let contact = self.contacts.get(id);
        let present = |name: Option<&str>| name.filter(|name| !name.is_empty()).map(str::to_owned);
        let saved = present(contact.and_then(|contact| contact.full_name.as_deref()));
        let called = present(contact.and_then(|contact| contact.push_name.as_deref()))
            .or_else(|| present(hint));
        // Saved names first, as WhatsApp does; a profile name wears a tilde.
        if let Some(name) = saved.or_else(|| called.map(|name| format!("~{name}"))) {
            return name;
        }
        // A name of digits alone is no name. When the id carries the number,
        // neither is one as `util::phone` grouped it when the chat was filed,
        // nor as WhatsApp masks it (`+233∙∙∙∙∙∙42`) for someone not in the
        // contacts: that is formatted afresh from the id.
        let phone = crate::model::phone_of(id);
        let number_only = |name: &str| match phone {
            Some(_) => crate::model::is_number_only(name),
            None => name.chars().all(|c| c.is_ascii_digit()),
        };
        if let Some(chat) = chat.or_else(|| self.chat(id))
            && !chat.name.is_empty()
            && !number_only(&chat.name)
        {
            return chat.name.clone();
        }
        match phone {
            Some(digits) => crate::util::phone(digits),
            // A bot whose profile has not named it yet (#1243).
            None if crate::model::is_bot(id) => {
                crate::i18n::gettext(self.locale, "AI assistant").into_owned()
            }
            None => crate::i18n::gettext(self.locale, "Unknown").into_owned(),
        }
    }

    /// Resolves message mentions for markup.
    pub fn mention_list(&self, message: &Message) -> Vec<crate::markup::Mention> {
        message
            .mentions
            .iter()
            .map(|mention| crate::markup::Mention {
                user: mention.user.clone(),
                name: self.mention_name(&mention.id),
            })
            .collect()
    }

    /// Resolves `@user` tokens in previews without mention metadata.
    pub fn resolve_mention_tokens(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find('@') {
            out.push_str(&rest[..at]);
            out.push('@');
            let after = &rest[at + 1..];
            let digits = after
                .char_indices()
                .find(|(_, c)| !c.is_ascii_digit())
                .map_or(after.len(), |(index, _)| index);
            let id = format!("{}@s.whatsapp.net", &after[..digits]);
            let known = digits >= 5
                && (self.me.as_deref() == Some(id.as_str())
                    || self.contacts.contains_key(&id)
                    || self.chat(&id).is_some());
            if known {
                out.push_str(&self.mention_name(&id));
                rest = &after[digits..];
            } else {
                rest = after;
            }
        }
        out.push_str(rest);
        out
    }

    /// One-line plain-text message summary with resolved mentions.
    pub fn message_text(&self, message: &Message) -> String {
        match &message.content {
            Content::Text { text, .. } | Content::Interactive { text, .. } => {
                crate::markup::plain(text, &self.mention_list(message))
            }
            _ => self.preview_line(&message.summary_in(self.locale), message),
        }
    }

    /// Plain text taken from `message` (a caption summary, a matched line)
    /// with its mentions named as its body names them, including privacy-id
    /// mentions the contact list cannot resolve on its own; any other
    /// `@number` token of a known person is named too.
    pub fn preview_line(&self, text: &str, message: &Message) -> String {
        self.resolve_mention_tokens(&crate::markup::plain(text, &self.mention_list(message)))
    }

    /// Whether a direct chat uses a saved address-book name.
    pub fn is_saved_contact(&self, id: &str) -> bool {
        self.contacts.get(id).is_some_and(|contact| {
            contact
                .full_name
                .as_deref()
                .is_some_and(|name| !name.is_empty())
        })
    }

    /// Group members sorted by name, then phone number, with our id last.
    pub fn participant_list(&self, chat: &Chat) -> Vec<(String, String)> {
        let me = self.me.as_deref();
        // A number without a name is told by the name this language gives it.
        let unknown = crate::i18n::gettext(self.locale, "Unknown");
        let mut named = Vec::new();
        let mut numbers = Vec::new();
        for id in chat
            .participants
            .iter()
            .filter(|id| Some(id.as_str()) != me)
        {
            let name = self.display_name(id);
            if name.starts_with('+') || name == unknown {
                numbers.push((id.clone(), name));
            } else {
                named.push((id.clone(), name));
            }
        }
        named.sort_by_key(|(_, name)| name.trim_start_matches('~').to_lowercase());
        numbers.sort_by(|a, b| a.1.cmp(&b.1));
        named.extend(numbers);
        if let Some(me) = me
            && chat.participants.iter().any(|id| id == me)
        {
            named.push((
                me.to_owned(),
                crate::i18n::gettext(self.locale, "You").into_owned(),
            ));
        }
        named
    }

    /// Group members matching the active composer mention query.
    ///
    /// Everyone is offered first when this group allows it and the query is a
    /// prefix of `@all` or of the language's own word.
    pub fn mention_candidates(&self, chat: &Chat, query: &str) -> Vec<(String, String)> {
        if !chat.is_group() {
            return Vec::new();
        }
        let typed = query.trim();
        let needle = crate::util::search_key(typed);
        let digits: String = query.chars().filter(char::is_ascii_digit).collect();
        let mut found: Vec<(String, String)> = self
            .participant_list(chat)
            .into_iter()
            .filter(|(id, name)| {
                if self.me.as_deref() == Some(id) {
                    return false;
                }
                if typed.is_empty() {
                    return true;
                }
                // A query of accents alone folds to nothing and must not match everyone.
                (!needle.is_empty() && self.text_matches(name.trim_start_matches('~'), &needle))
                    || (!digits.is_empty()
                        && id
                            .split('@')
                            .next()
                            .is_some_and(|user| user.contains(&digits)))
            })
            .collect();
        let alias = crate::mentions::everyone_alias(self.locale);
        if chat.can_mention_everyone() && crate::mentions::everyone_query_matches(query, &alias) {
            found.insert(
                0,
                (
                    crate::mentions::ALL_ID.to_owned(),
                    crate::mentions::ALL_USER.to_owned(),
                ),
            );
        }
        found
    }

    pub fn participant_names(&self, chat: &Chat) -> String {
        let me = self.me.as_deref();
        // A number without a name is told by the name this language gives it.
        let unknown = crate::i18n::gettext(self.locale, "Unknown");
        let mut names = Vec::new();
        let mut numbers = Vec::new();
        let mut seen = HashSet::new();
        for id in chat
            .participants
            .iter()
            .filter(|id| Some(id.as_str()) != me && seen.insert(id.as_str()))
        {
            let name = self.display_name(id);
            if name.starts_with('+') || name == unknown {
                numbers.push(name);
            } else {
                names.push(self.short_name(id, name.trim_start_matches('~')).to_owned());
            }
        }
        names.sort_by_key(|name| name.to_lowercase());
        let mut counted = Vec::new();
        let mut iter = names.into_iter().peekable();
        while let Some(name) = iter.next() {
            let mut count = 1;
            while iter
                .peek()
                .is_some_and(|next| next.to_lowercase() == name.to_lowercase())
            {
                iter.next();
                count += 1;
            }
            counted.push(if count == 1 {
                name
            } else {
                format!("{name} x{count}")
            });
        }
        numbers.sort();
        counted.extend(numbers);
        if chat.participants.iter().any(|id| Some(id.as_str()) == me) {
            counted.push(crate::i18n::gettext(self.locale, "You").into_owned());
        }
        counted.join(", ")
    }
}

/// Builds WhatsApp's full and short contact names. A first name is required.
pub(super) fn compose_name(first: &str, last: &str) -> (Option<String>, Option<String>) {
    let first = first.trim();
    let last = last.trim();
    if first.is_empty() && last.is_empty() {
        return (None, None);
    }
    let full = if last.is_empty() {
        first.to_owned()
    } else if first.is_empty() {
        last.to_owned()
    } else {
        format!("{first} {last}")
    };
    // A number-only name would read back as none: see `archive::saved_name`.
    if crate::model::is_number_only(&full) {
        return (None, None);
    }
    let short = (!first.is_empty()).then(|| first.to_owned());
    (Some(full), short)
}

pub(super) fn contains_mention_token(text: &str, user: &str) -> bool {
    let token = format!("@{user}");
    let mut rest = text;
    while let Some(at) = rest.find(&token) {
        let after = &rest[at + token.len()..];
        if after
            .chars()
            .next()
            .is_none_or(|character| !character.is_ascii_digit())
        {
            return true;
        }
        rest = &rest[at + 1..];
    }
    false
}

pub(super) fn find_named_mention(text: &str, token: &str) -> Option<usize> {
    text.match_indices(token).find_map(|(at, _)| {
        let after = &text[at + token.len()..];
        after
            .chars()
            .next()
            .is_none_or(|character| !character.is_alphanumeric())
            .then_some(at)
    })
}

pub(super) fn mention_refs(ids: &[String]) -> Vec<crate::model::MentionRef> {
    ids.iter()
        .filter_map(|id| {
            let user = id.split('@').next()?.to_owned();
            (!user.is_empty()).then(|| crate::model::MentionRef {
                user,
                id: id.clone(),
            })
        })
        .collect()
}
