//! The navigation rail on the left of the chat list, as WhatsApp's desktop
//! clients have it: Chats, Calls, Updates and Communities at the top;
//! Starred, Archived and Locked chats (while there are any), Settings and our
//! own avatar (the account switcher) at the bottom. While the chat list is
//! hidden, the chats'
//! avatars fill the rail between the two, so every chat is still one click
//! away. Beside the list they would only repeat it.

use egui::{Frame, Margin, Rect, Sense, Vec2, vec2};

use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, Page};
use crate::theme::{self, Icon, Palette};

use super::focus::{Stop, TabStop};
use super::widgets;

/// Width of the rail, on every platform.
pub const WIDTH: f32 = 52.0;
/// Height of the floating bottom navigation capsule on Android.
pub const BOTTOM_HEIGHT: f32 = 60.0;
/// Horizontal inset from the screen edges for the floating bottom capsule.
pub const BOTTOM_MARGIN_X: f32 = 14.0;
/// Vertical gap above the bottom safe area for the floating bottom capsule.
pub const BOTTOM_MARGIN_Y: f32 = 10.0;
/// Bottom padding reserved inside scrolling lists so the last row clears the
/// floating navigation capsule while still scrolling underneath it.
pub const BOTTOM_FLOATING_RESERVE: f32 = BOTTOM_HEIGHT + BOTTOM_MARGIN_Y + 14.0;
/// Pill behind the active icon in the bottom navigation bar.
const BOTTOM_PILL: Vec2 = vec2(48.0, 28.0);
/// Height of the cell that holds the button bringing the chat list back.
const CELL: f32 = 48.0;
/// The lit square behind a destination's icon.
const PLATE: f32 = 36.0;
/// A destination's icon.
const ICON: f32 = 20.0;
/// Our avatar at the foot of the rail.
const AVATAR: f32 = 32.0;
/// Room around every plate: above the first, between each and the next, below
/// the avatar, and beside each (the rail is a plate and twice this wide), so a
/// plate sits as far from the window's top and bottom as from its side.
const GAP: f32 = 8.0;
/// The least room between a destination's count and the rail's right edge.
const BADGE_MARGIN: f32 = 2.0;
/// The least height the chats' avatars take. If the rail cannot fit this
/// and both groups, the whole rail scrolls below the window buttons.
const MIN_AVATARS: f32 = 64.0;
/// Width of the line between the destinations and the chats' avatars.
const DIVIDER: f32 = 24.0;
/// The left margin of the chat list's and the conversation's headers.
const HEADER_MARGIN: f32 = 14.0;

/// Where the rail was laid out, for layout tests.
pub(crate) fn rect_id() -> egui::Id {
    egui::Id::unique("nav-rail")
}

/// Stable id of a destination's button, for tests and the demo.
pub fn destination_id(destination: Destination) -> egui::Id {
    egui::Id::unique(("nav-rail-destination", destination as u8))
}

/// How far the macOS traffic lights reach past the rail: what a header
/// beside the rail leaves free at its left. Zero elsewhere and in full
/// screen. The caption buttons ZapFast draws on the left (GNOME) are not
/// counted here: headers measure their room from `ui::caption_room`.
pub fn lights_overhang(ctx: &egui::Context) -> f32 {
    lights_past(ctx, WIDTH)
}

/// How far the macOS traffic lights reach into a header that starts `left`
/// points from the window's edge, past the header's own margin. Their
/// footprint already ends AppKit's gap after the zoom button, so the margin
/// is not added to it.
pub(crate) fn lights_past(ctx: &egui::Context, left: f32) -> f32 {
    if !theme::macos_chrome(ctx) {
        return 0.0;
    }
    (theme::traffic_light_inset(ctx) - left - HEADER_MARGIN).max(0.0)
}

/// Where a destination's count was drawn, for layout tests.
pub(crate) fn badge_rect_id(destination: Destination) -> egui::Id {
    egui::Id::unique(("nav-rail-badge", destination as u8))
}

/// The height of the window buttons' row over the rail's top. The first
/// plate starts [`GAP`] under it, as far as every plate sits from the rail's
/// side. Beside the list the row is the title bar the buttons share with the
/// headers. With the list hidden, macOS's lights have a strip of their own
/// above the rail instead ([`super::macos_title_strip`]), and the caption
/// buttons ZapFast draws on the left (GNOME's) their own row. Zero when no
/// buttons sit over the rail.
pub(crate) fn buttons_row(ctx: &egui::Context, hidden: bool, strip: bool) -> f32 {
    if strip || theme::traffic_light_inset(ctx) <= 0.0 {
        0.0
    } else if !hidden || theme::macos_chrome(ctx) {
        theme::TOP_BAR_HEIGHT
    } else {
        theme::caption_footprint(ctx).height
    }
}

/// A place the rail leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Chats,
    Calls,
    Updates,
    Communities,
    /// The unread chats of every account, with a second account linked.
    AllUnread,
    Starred,
    Archived,
    Locked,
    Settings,
}

impl Destination {
    /// Whether the window shows this destination now: its icon is lit.
    pub fn lit(self, app: &App) -> bool {
        let every = app.page == Page::Chats && app.show_all_unread;
        let chats = app.page == Page::Chats && !app.show_starred && !every;
        match self {
            Self::Chats => chats && !app.show_archived && !app.locked_folder_open(),
            Self::Calls => app.page == Page::Calls,
            Self::Updates => app.page == Page::Updates,
            Self::Communities => app.page == Page::Communities,
            Self::AllUnread => every,
            Self::Starred => app.page == Page::Chats && app.show_starred && !every,
            Self::Archived => chats && app.show_archived,
            Self::Locked => chats && app.locked_folder_open(),
            Self::Settings => {
                matches!(
                    app.page,
                    Page::Settings | Page::Wallpaper | Page::ThemeEditor
                )
            }
        }
    }

    /// Whether the rail offers this destination: Archived while chats are
    /// archived and Locked while chats are locked, as their chips used to.
    pub fn offered(self, app: &App) -> bool {
        match self {
            Self::AllUnread => app.offers_all_unread(),
            Self::Archived => app.archived_count() > 0 || app.show_archived,
            Self::Locked => app.locked_count() > 0 || app.locked_folder_open(),
            _ => true,
        }
    }

    /// The actions that bring the window here. None of the destinations is
    /// a toggle but Settings, whose button closes it again as Escape does.
    pub fn actions(self, app: &App) -> Vec<Action> {
        let mut actions = Vec::new();
        // Every other destination but Settings leaves every account's
        // unread chats, which are not a toggle either.
        if app.show_all_unread && !matches!(self, Self::AllUnread | Self::Settings) {
            actions.push(Action::ShowAllUnread(false));
        }
        let to_chats = |actions: &mut Vec<Action>| {
            if app.page != Page::Chats {
                actions.push(Action::Open(Page::Chats));
            }
            if app.show_starred {
                actions.push(Action::ToggleStarred);
            }
        };
        match self {
            Self::Chats => {
                to_chats(&mut actions);
                if app.show_archived {
                    actions.push(Action::ShowArchived(false));
                }
                if app.locked_folder {
                    actions.push(Action::CloseLockedFolder);
                }
            }
            Self::Calls => {
                if app.page != Page::Calls {
                    actions.push(Action::Open(Page::Calls));
                }
            }
            Self::Updates => {
                if app.page != Page::Updates {
                    actions.push(Action::Open(Page::Updates));
                }
            }
            Self::Communities => {
                if app.page != Page::Communities {
                    actions.push(Action::Open(Page::Communities));
                }
            }
            Self::AllUnread => {
                if !self.lit(app) {
                    actions.push(Action::ShowAllUnread(true));
                }
            }
            Self::Starred => {
                if app.page != Page::Chats {
                    actions.push(Action::Open(Page::Chats));
                }
                if !app.show_starred {
                    actions.push(Action::ToggleStarred);
                }
            }
            Self::Archived => {
                if !self.lit(app) {
                    to_chats(&mut actions);
                    // The archive opens in the list column, as it did.
                    if !app.sidebar_visible {
                        actions.push(Action::ToggleSidebar);
                    }
                    actions.push(Action::ShowArchived(true));
                }
            }
            Self::Locked => {
                if !self.lit(app) {
                    to_chats(&mut actions);
                    actions.push(Action::OpenLockedFolder);
                }
            }
            Self::Settings => actions.push(Action::ToggleSettings),
        }
        actions
    }
}

/// The rail as a fixed panel on the left, with the chats' avatars between
/// its two groups. `hidden` says the chat list is hidden: the rail then
/// offers to show it again and stands beside the conversation.
pub fn show(app: &mut App, ui: &mut egui::Ui, hidden: bool) {
    let palette = app.palette;
    let strip = super::macos_title_strip(app, ui.ctx());
    // Beside the list, the window's buttons over the rail (the traffic
    // lights, or the caption buttons ZapFast draws on the left) sit in one
    // title bar with the headers, so the rail's top takes the list's colour.
    let title_bar = !hidden && buttons_row(ui.ctx(), hidden, strip) > 0.0;
    // Its own panel id: sharing the list's would hand that resizable panel
    // this narrow width, and it would save it as the list's width.
    let panel = egui::Panel::left("chat-rail")
        .resizable(false)
        .exact_size(WIDTH)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(if title_bar {
                    egui::Color32::TRANSPARENT
                } else {
                    palette.rail()
                })
                .inner_margin(Margin::ZERO),
        );
    let response = panel.show(ui, |ui| {
        if title_bar {
            // Side by side, never one over the other: a translucent palette
            // would show both.
            let rect = ui.max_rect();
            let (bar, rest) = rect.split_top_bottom_at_y(rect.top() + theme::TOP_BAR_HEIGHT);
            ui.painter().rect_filled(bar, 0.0, palette.sidebar());
            ui.painter().rect_filled(rest, 0.0, palette.rail());
        }
        // The avatars keep the spacing they always had; the rest is tight.
        let row_gap = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        let above = buttons_row(ui.ctx(), hidden, strip);
        if above > 0.0 || strip {
            // The window's buttons take the rail's top, or the strip above
            // it: the first plate starts as far under them as it sits from
            // the rail's side, and the room above it drags the window.
            let (top, _) = ui.allocate_exact_size(vec2(width, above + GAP), Sense::hover());
            super::titlebar_drag(ui, top);
        } else {
            ui.add_space(GAP);
        }
        let bottom: Vec<Destination> = [
            Destination::AllUnread,
            Destination::Starred,
            Destination::Archived,
            Destination::Locked,
            Destination::Settings,
        ]
        .into_iter()
        .filter(|destination| destination.offered(app))
        .collect();
        let foot = bottom.len() as f32 * (PLATE + GAP) + GAP + AVATAR + GAP;
        let top = [
            Destination::Chats,
            Destination::Calls,
            Destination::Updates,
            Destination::Communities,
        ];
        let minimum = top.len() as f32 * PLATE
            + (top.len() - 1) as f32 * GAP
            + foot
            + if hidden {
                CELL + GAP + MIN_AVATARS
            } else {
                0.0
            };
        // Only a window too short for the rail scrolls it. One that fits
        // holds it still, so a touchpad over it cannot nudge the top plate
        // under the edge.
        let fits = ui.available_height() >= minimum;
        let height = ui.available_height().max(minimum);
        let mut area = egui::ScrollArea::vertical()
            .id_salt("navigation-rail")
            .auto_shrink([false, false])
            .min_scrolled_height(0.0)
            .vscroll(!fits);
        if fits {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show(ui, |ui| {
            // Keep the usual spacing in a tall window. In a short one
            // the content keeps its minimum height and scrolls instead
            // of leaving the bottom buttons beyond the window.
            ui.set_height(height);
            for (index, destination) in top.into_iter().enumerate() {
                if index > 0 {
                    ui.add_space(GAP);
                }
                destination_button(app, ui, &palette, destination, PLATE);
            }
            if hidden {
                // A cell of its own under the top buttons: nothing above it moves
                // when the list comes and goes.
                show_list_button(app, ui, &palette);
                ui.add_space(GAP / 2.0);
                let line = Rect::from_center_size(
                    ui.cursor().min + vec2(width / 2.0, 0.0),
                    vec2(DIVIDER, 1.0),
                );
                ui.painter().rect_filled(line, 0.0, palette.outline);
                ui.add_space(GAP / 2.0);
                let middle = (ui.available_height() - foot).max(MIN_AVATARS);
                ui.allocate_ui_with_layout(
                    vec2(width, middle),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = row_gap;
                        super::chats::compact_list(app, ui);
                    },
                );
            }
            let rest = (ui.available_height() - foot).max(0.0);
            ui.add_space(rest);
            for destination in bottom {
                ui.add_space(GAP);
                destination_button(app, ui, &palette, destination, PLATE);
            }
            ui.add_space(GAP);
            ui.vertical_centered(|ui| {
                super::accounts::avatar_button(app, ui, AVATAR).tab_stop(Stop::Profile);
            });
        });
    });
    let rect = response.response.rect;
    ui.ctx().data_mut(|data| data.insert_temp(rect_id(), rect));
    // No line between the rail and the list, whose shades tell them apart;
    // beside the conversation the rail ends as the list does.
    if hidden {
        widgets::paint_edge_beside(ui, &palette, rect);
    }
}

/// Floating transparent liquid-glass navigation capsule drawn at the bottom
/// of the main screen on Android over the scrolling list. Five equal-width
/// slots: Chats, Groups, Updates (with Communities), Calls, and Profile.
pub fn show_bottom(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let content = ui.max_rect();
    let max_w = (content.width() - BOTTOM_MARGIN_X * 2.0).max(220.0);
    let pill_rect = Rect::from_min_size(
        egui::pos2(
            content.center().x - max_w * 0.5,
            content.bottom() - BOTTOM_MARGIN_Y - BOTTOM_HEIGHT,
        ),
        vec2(max_w, BOTTOM_HEIGHT),
    );
    let radius = BOTTOM_HEIGHT * 0.5;
    let corners = egui::CornerRadius::from(radius);
    let area = egui::Area::new(egui::Id::unique("floating-bottom-nav"))
        .order(egui::Order::Middle)
        .constrain(false)
        .fixed_pos(pill_rect.min)
        .show(ui.ctx(), |ui| {
            ui.set_min_size(pill_rect.size());
            ui.set_max_size(pill_rect.size());
            let full = ui.max_rect();
            // Soft floating shadow beneath the capsule.
            let shadow = palette.float_shadow().as_shape(full, corners);
            ui.painter().add(shadow);
            if palette.glass && !app.settings.advanced.lite_mode {
                // Real GPU liquid-glass blur & refraction over scrolling rows below.
                let tint = if palette.dark {
                    egui::Color32::from_rgba_unmultiplied(18, 24, 32, 90)
                } else {
                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 118)
                };
                ui.painter()
                    .add(super::glass::liquid_shape(full, radius, tint, palette.dark));
                // Light translucent wash so icons remain readable over bright rows.
                ui.painter()
                    .rect_filled(full, corners, tint.gamma_multiply(0.32));
                // Crisp specular rim edge.
                ui.painter().rect_stroke(
                    full,
                    corners,
                    egui::Stroke::new(
                        1.1,
                        if palette.dark {
                            egui::Color32::from_white_alpha(78)
                        } else {
                            egui::Color32::from_white_alpha(215)
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
            } else {
                // Solid floating capsule when Liquid Glass is turned off.
                ui.painter().rect_filled(full, corners, palette.rail());
                ui.painter().rect_stroke(
                    full,
                    corners,
                    egui::Stroke::new(1.0, palette.outline),
                    egui::StrokeKind::Inside,
                );
            }
            let tabs = [
                BottomTab::Chats,
                BottomTab::Groups,
                BottomTab::Updates,
                BottomTab::Calls,
            ];
            let slot_width = full.width() / 5.0;
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for tab in tabs {
                    bottom_tab_button(app, ui, &palette, tab, slot_width);
                }
                bottom_profile_button(app, ui, &palette, slot_width);
            });
        });
    let rect = area.response.rect;
    ui.ctx().data_mut(|data| data.insert_temp(rect_id(), rect));
}

/// Tabs shown in the Android bottom navigation bar, in left-to-right order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BottomTab {
    Chats,
    Groups,
    /// Combines Updates and Communities behind one tab on Android.
    Updates,
    Calls,
}

impl BottomTab {
    fn lit(self, app: &App) -> bool {
        match self {
            Self::Chats => {
                Destination::Chats.lit(app) && app.chat_filter != crate::model::ChatFilter::Groups
            }
            Self::Groups => {
                Destination::Chats.lit(app) && app.chat_filter == crate::model::ChatFilter::Groups
            }
            Self::Updates => matches!(app.page, Page::Updates | Page::Communities),
            Self::Calls => Destination::Calls.lit(app),
        }
    }

    fn meta(self, app: &App) -> (Icon, String, u32) {
        match self {
            Self::Chats => (
                Icon::MessageCircle,
                gettext(app.locale, "Chats").into_owned(),
                0,
            ),
            Self::Groups => (Icon::Users, gettext(app.locale, "Groups").into_owned(), 0),
            Self::Updates => {
                let badge = app
                    .communities
                    .iter()
                    .map(|c| app.community_unread(c))
                    .sum::<usize>() as u32;
                (
                    Icon::CircleDashed,
                    gettext(app.locale, "Updates").into_owned(),
                    badge,
                )
            }
            Self::Calls => (Icon::Phone, gettext(app.locale, "Calls").into_owned(), 0),
        }
    }

    fn actions(self, app: &App) -> Vec<Action> {
        match self {
            Self::Chats => {
                let mut actions = Destination::Chats.actions(app);
                if app.chat_filter == crate::model::ChatFilter::Groups {
                    actions.push(Action::SetChatFilter(crate::model::ChatFilter::All));
                }
                actions
            }
            Self::Groups => {
                let mut actions = Destination::Chats.actions(app);
                if app.chat_filter != crate::model::ChatFilter::Groups {
                    actions.push(Action::SetChatFilter(crate::model::ChatFilter::Groups));
                }
                actions
            }
            Self::Updates => {
                let mut actions = Vec::new();
                if app.show_all_unread {
                    actions.push(Action::ShowAllUnread(false));
                }
                if !matches!(app.page, Page::Updates | Page::Communities) {
                    actions.push(Action::Open(Page::Updates));
                }
                actions
            }
            Self::Calls => Destination::Calls.actions(app),
        }
    }
}

/// Short icon-and-label metadata for a destination in the bottom bar.
fn bottom_meta(app: &App, destination: Destination) -> (Icon, String, u32) {
    match destination {
        Destination::Chats => (
            Icon::MessageCircle,
            gettext(app.locale, "Chats").into_owned(),
            0,
        ),
        Destination::Calls => (Icon::Phone, gettext(app.locale, "Calls").into_owned(), 0),
        Destination::Updates => (
            Icon::CircleDashed,
            gettext(app.locale, "Updates").into_owned(),
            0,
        ),
        Destination::Communities => {
            let badge = app
                .communities
                .iter()
                .map(|c| app.community_unread(c))
                .sum::<usize>() as u32;
            (
                Icon::Users,
                gettext(app.locale, "Communities").into_owned(),
                badge,
            )
        }
        Destination::AllUnread => (
            Icon::Inbox,
            gettext(app.locale, "Unread in every account").into_owned(),
            app.unread_chat_count_everywhere(),
        ),
        Destination::Starred => (
            Icon::Star,
            gettext(app.locale, "Starred messages").into_owned(),
            0,
        ),
        Destination::Archived => (
            Icon::Archive,
            gettext(app.locale, "Archived").into_owned(),
            app.archived_unread() as u32,
        ),
        Destination::Locked => (Icon::Lock, gettext(app.locale, "Locked").into_owned(), 0),
        Destination::Settings => (
            Icon::Settings,
            gettext(app.locale, "Settings").into_owned(),
            0,
        ),
    }
}

/// One tab in the bottom navigation bar.
fn bottom_tab_button(
    app: &mut App,
    ui: &mut egui::Ui,
    palette: &Palette,
    tab: BottomTab,
    width: f32,
) {
    let lit = tab.lit(app);
    let (icon, label, badge) = tab.meta(app);
    let (cell, response) = ui.allocate_exact_size(vec2(width, BOTTOM_HEIGHT), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    theme::reveal_focus(&response);
    let spoken = if badge > 0 {
        format!("{label}, {badge}")
    } else {
        label.clone()
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), lit, spoken.as_str())
    });
    if ui.is_rect_visible(cell) {
        let hovered = response.hovered() || response.has_focus();
        let pill =
            Rect::from_center_size(egui::pos2(cell.center().x, cell.top() + 22.0), BOTTOM_PILL);
        if lit {
            ui.painter()
                .rect_filled(pill, pill.height() / 2.0, palette.surface_active);
        } else if hovered {
            ui.painter()
                .rect_filled(pill, pill.height() / 2.0, palette.surface_hover);
        }
        let tint = if lit || hovered {
            palette.text
        } else {
            palette.secondary
        };
        let scale = if response.is_pointer_button_down_on() {
            0.92
        } else {
            1.0
        };
        theme::paint_icon(ui, icon, pill, ICON * scale, tint);
        if badge > 0 {
            widgets::unread_indicator(
                ui,
                palette,
                pill.right_top() + vec2(-2.0, 4.0),
                badge,
                false,
                false,
            );
        }
        let font = if lit {
            theme::semibold(10.5)
        } else {
            theme::regular(10.5)
        };
        let text = widgets::line(ui, &label, font, tint, (width - 6.0).max(0.0), 1);
        text.paint(
            ui,
            egui::pos2(cell.center().x - text.size().x / 2.0, pill.bottom() + 4.0),
            tint,
        );
    }
    if response.clicked() {
        app.actions.extend(tab.actions(app));
    }
}

/// Fifth bottom-bar slot: our account avatar centered identically to the four
/// navigation tabs with a matching "Profile" label underneath.
fn bottom_profile_button(app: &mut App, ui: &mut egui::Ui, palette: &Palette, width: f32) {
    let label = gettext(app.locale, "Profile");
    let (cell, _) = ui.allocate_exact_size(vec2(width, BOTTOM_HEIGHT), Sense::hover());
    let avatar_size = 24.0;
    let pill = Rect::from_center_size(egui::pos2(cell.center().x, cell.top() + 22.0), BOTTOM_PILL);
    let avatar_rect = Rect::from_center_size(pill.center(), egui::Vec2::splat(avatar_size));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(avatar_rect)
            .layout(egui::Layout::centered_and_justified(
                egui::Direction::LeftToRight,
            )),
        |ui| {
            super::accounts::avatar_button(app, ui, avatar_size).tab_stop(Stop::Profile);
        },
    );
    if ui.is_rect_visible(cell) {
        let text = widgets::line(
            ui,
            label.as_ref(),
            theme::regular(10.5),
            palette.secondary,
            (width - 6.0).max(0.0),
            1,
        );
        text.paint(
            ui,
            egui::pos2(cell.center().x - text.size().x / 2.0, pill.bottom() + 4.0),
            palette.secondary,
        );
    }
}

/// Stable id of the header More menu popup on Android.
pub(super) fn more_menu_id() -> egui::Id {
    egui::Id::unique("header-more-menu")
}

/// The More menu anchored to the top-right header button on Android: holds
/// secondary folders (All unread, Starred, Archived, Locked) and Settings.
/// `egui::Popup::menu` handles toggling on click itself — do not also call
/// `Popup::toggle_id` or the same click would open and immediately close it.
pub(super) fn more_menu(app: &mut App, response: &egui::Response) {
    let palette = app.palette;
    let folders: Vec<Destination> = [
        Destination::AllUnread,
        Destination::Starred,
        Destination::Archived,
        Destination::Locked,
    ]
    .into_iter()
    .filter(|destination| destination.offered(app))
    .collect();
    let max_w = (response.ctx.content_rect().width() - 16.0).clamp(160.0, 220.0);
    egui::Popup::menu(response)
        .id(more_menu_id())
        .width(max_w)
        .frame(widgets::menu_frame(&palette))
        .show(|ui| {
            for destination in folders {
                let (icon, name, count) = bottom_meta(app, destination);
                let text = if count > 0 {
                    format!("{name} ({count})")
                } else {
                    name
                };
                if widgets::menu_item(ui, &palette, Some(icon), &text) {
                    app.actions.extend(destination.actions(app));
                }
            }
            widgets::menu_separator(ui, &palette);
            let (icon, name, _) = bottom_meta(app, Destination::Settings);
            if widgets::menu_item(ui, &palette, Some(icon), &name) {
                app.actions.extend(Destination::Settings.actions(app));
            }
        });
}

/// The button that brings the hidden chat list back.
fn show_list_button(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), CELL),
        egui::Layout::centered_and_justified(egui::Direction::TopDown),
        |ui| {
            if theme::icon_button(
                ui,
                Icon::PanelLeft,
                18.0,
                palette.secondary,
                palette.text,
                &super::keys::label(&crate::i18n::gettext(
                    app.locale,
                    "Show the chat list (Ctrl+B)",
                )),
            )
            .tab_stop(Stop::Sidebar)
            .clicked()
            {
                app.actions.push(Action::ToggleSidebar);
            }
        },
    );
}

/// One destination: its icon on a rounded plate, lit as the selected chat
/// row is while the window shows it, with its name and shortcut in the
/// tooltip, in a cell `height` points tall.
fn destination_button(
    app: &mut App,
    ui: &mut egui::Ui,
    palette: &Palette,
    destination: Destination,
    height: f32,
) {
    let lit = destination.lit(app);
    let mut badge = 0;
    let (icon, stop, label) = match destination {
        Destination::Chats => (
            Icon::MessageCircle,
            Stop::Chats,
            format!(
                "{} ({})",
                gettext(app.locale, "Chats"),
                super::keys::label("Ctrl+Shift+1")
            ),
        ),
        Destination::Calls => (
            Icon::Phone,
            Stop::Calls,
            format!(
                "{} ({})",
                gettext(app.locale, "Calls"),
                super::keys::label("Ctrl+Shift+2")
            ),
        ),
        Destination::Updates => (
            Icon::CircleDashed,
            Stop::Updates,
            format!(
                "{} ({})",
                gettext(app.locale, "Updates"),
                super::keys::label("Ctrl+Shift+3")
            ),
        ),
        Destination::Communities => {
            badge = app
                .communities
                .iter()
                .map(|c| app.community_unread(c))
                .sum::<usize>() as u32;
            (
                Icon::Users,
                Stop::Communities,
                format!(
                    "{} ({})",
                    gettext(app.locale, "Communities"),
                    super::keys::label("Ctrl+Shift+4")
                ),
            )
        }
        Destination::AllUnread => {
            // As the app icon counts them: a muted number's chats stay out.
            badge = app.unread_chat_count_everywhere();
            (
                Icon::Inbox,
                Stop::AllUnread,
                gettext(app.locale, "Unread in every account").into_owned(),
            )
        }
        Destination::Starred => (
            Icon::Star,
            Stop::Starred,
            gettext(app.locale, "Starred messages").into_owned(),
        ),
        Destination::Archived => {
            // The count the Archived chip carried: archived chats unread.
            badge = app.archived_unread() as u32;
            (
                Icon::Archive,
                Stop::Archived,
                gettext(app.locale, "Archived").into_owned(),
            )
        }
        Destination::Locked => (
            Icon::Lock,
            Stop::Locked,
            gettext(app.locale, "Locked").into_owned(),
        ),
        // Same as before the rail: the label says what the click does now.
        Destination::Settings => {
            let text = if lit {
                crate::i18n::gettext(app.locale, "Close settings (Ctrl+,)")
            } else {
                crate::i18n::gettext(app.locale, "Settings (Ctrl+,)")
            };
            (Icon::Settings, Stop::Settings, super::keys::label(&text))
        }
    };
    let (cell, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let plate = Rect::from_center_size(cell.center(), Vec2::splat(PLATE));
    let response = ui
        .interact(plate, destination_id(destination), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    theme::reveal_focus(&response);
    let spoken = if badge > 0 {
        format!("{label}, {badge}")
    } else {
        label.clone()
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), lit, spoken.as_str())
    });
    if ui.is_rect_visible(plate) {
        let hovered = response.hovered() || response.has_focus();
        if lit {
            widgets::highlight_card(ui, palette, plate, palette.surface_active);
        } else if hovered {
            widgets::highlight_card(ui, palette, plate, palette.surface_hover);
        }
        let tint = if lit || hovered {
            palette.text
        } else {
            palette.secondary
        };
        let scale = if response.is_pointer_button_down_on() {
            0.92
        } else {
            1.0
        };
        theme::paint_icon(ui, icon, plate, ICON * scale, tint);
        if badge > 0 {
            // Ringed in what lies behind it, mostly the plate when it is
            // lit. A vibrant window's tint, or a translucent rail, would
            // paint that colour a second time, so the badge has no ring there.
            let behind = if lit {
                palette.surface_active
            } else if hovered {
                palette.surface_hover
            } else {
                palette.rail()
            };
            let ring =
                (behind.is_opaque() && !(palette.vibrant() && (lit || hovered))).then_some(behind);
            // Inside the rail however wide the count.
            let drawn = widgets::icon_badge(
                ui,
                palette,
                Rect::from_center_size(plate.center(), Vec2::splat(ICON)),
                badge,
                ring,
                cell.right() - BADGE_MARGIN,
            );
            ui.ctx()
                .data_mut(|data| data.insert_temp(badge_rect_id(destination), drawn));
        }
    }
    let response = response.on_hover_text(label).tab_stop(stop);
    if response.clicked() {
        let actions = destination.actions(app);
        app.actions.extend(actions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> (tempfile::TempDir, App) {
        let root = tempfile::tempdir().unwrap();
        let app = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        )
        .0;
        (root, app)
    }

    #[test]
    fn one_destination_is_lit_at_a_time() {
        let (_root, mut app) = app();
        let lit = |app: &App| {
            [
                Destination::Chats,
                Destination::Calls,
                Destination::Updates,
                Destination::Communities,
                Destination::AllUnread,
                Destination::Starred,
                Destination::Archived,
                Destination::Locked,
                Destination::Settings,
            ]
            .into_iter()
            .filter(|destination| destination.lit(app))
            .collect::<Vec<_>>()
        };
        assert_eq!(lit(&app), [Destination::Chats]);
        app.show_archived = true;
        assert_eq!(lit(&app), [Destination::Archived]);
        app.show_archived = false;
        app.show_starred = true;
        assert_eq!(lit(&app), [Destination::Starred]);
        app.page = Page::Calls;
        assert_eq!(lit(&app), [Destination::Calls]);
        app.page = Page::Wallpaper;
        assert_eq!(lit(&app), [Destination::Settings]);
    }

    #[test]
    fn calls_and_starred_are_left_through_chats_not_toggled() {
        let (_root, mut app) = app();
        app.page = Page::Calls;
        assert!(
            Destination::Calls.actions(&app).is_empty(),
            "Calls is not a toggle"
        );
        assert!(matches!(
            Destination::Chats.actions(&app).as_slice(),
            [Action::Open(Page::Chats)]
        ));
        assert!(matches!(
            Destination::Starred.actions(&app).as_slice(),
            [Action::Open(Page::Chats), Action::ToggleStarred]
        ));
        app.page = Page::Chats;
        app.show_starred = true;
        assert!(Destination::Starred.actions(&app).is_empty());
        assert!(matches!(
            Destination::Chats.actions(&app).as_slice(),
            [Action::ToggleStarred]
        ));
    }

    /// Every account's unread chats are offered once a second account is
    /// linked, lit alone while shown, and left through any other
    /// destination but Settings.
    #[test]
    fn every_accounts_unread_needs_a_second_account() {
        let (root, mut app) = app();
        assert!(!Destination::AllUnread.offered(&app));
        let mut second = crate::account::Account::detached(
            &crate::paths::AppDirs::under(root.path()),
            crate::model::AccountId::parse("2").unwrap(),
            crate::settings::AccountSettings::default(),
        )
        .unwrap()
        .0;
        second.link = crate::backend::LinkStatus::Connected;
        app.accounts[0].link = crate::backend::LinkStatus::Connected;
        app.accounts.push(second);
        assert!(Destination::AllUnread.offered(&app));
        assert!(matches!(
            Destination::AllUnread.actions(&app).as_slice(),
            [Action::ShowAllUnread(true)]
        ));
        app.show_all_unread = true;
        assert!(Destination::AllUnread.lit(&app));
        assert!(!Destination::Chats.lit(&app));
        assert!(Destination::AllUnread.actions(&app).is_empty());
        assert!(matches!(
            Destination::Chats.actions(&app).as_slice(),
            [Action::ShowAllUnread(false)]
        ));
        assert!(matches!(
            Destination::Calls.actions(&app).as_slice(),
            [Action::ShowAllUnread(false), Action::Open(Page::Calls)]
        ));
        assert!(matches!(
            Destination::Settings.actions(&app).as_slice(),
            [Action::ToggleSettings]
        ));
    }

    /// Archived opens the archive in the list column, bringing a hidden
    /// list back, and Chats leaves it; it is offered only while chats are
    /// archived.
    #[test]
    fn archived_opens_in_the_list_and_chats_leaves_it() {
        let (_root, mut app) = app();
        assert!(!Destination::Archived.offered(&app));
        assert!(!Destination::Locked.offered(&app));
        let mut chat = crate::model::Chat::new("1@s.whatsapp.net".into(), "Ada".into());
        chat.archived = true;
        chat.last_activity = 1;
        app.chats.push(chat);
        assert!(Destination::Archived.offered(&app));
        app.sidebar_visible = false;
        assert!(matches!(
            Destination::Archived.actions(&app).as_slice(),
            [Action::ToggleSidebar, Action::ShowArchived(true)]
        ));
        app.sidebar_visible = true;
        app.show_archived = true;
        assert!(Destination::Archived.actions(&app).is_empty());
        assert!(matches!(
            Destination::Chats.actions(&app).as_slice(),
            [Action::ShowArchived(false)]
        ));
    }

    #[test]
    fn bottom_bar_lays_out_along_the_bottom_of_a_phone_screen() {
        let (_root, mut app) = app();
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(360.0, 780.0))),
                ..Default::default()
            },
            |ui| show_bottom(&mut app, ui),
        );
        output.textures_delta.clear();
        let rect = ctx
            .data(|data| data.get_temp::<Rect>(rect_id()))
            .expect("the bottom bar records its rect");
        let expected_w = 360.0 - BOTTOM_MARGIN_X * 2.0;
        assert!(
            (rect.width() - expected_w).abs() < 1.0,
            "floating inset width {expected_w}: {rect:?}"
        );
        assert!(
            (rect.height() - BOTTOM_HEIGHT).abs() < 1.0,
            "expected height {BOTTOM_HEIGHT}: {rect:?}"
        );
        assert!(
            (rect.bottom() - (780.0 - BOTTOM_MARGIN_Y)).abs() < 1.0,
            "floating above bottom edge: {rect:?}"
        );
    }

    #[test]
    fn more_menu_opens_on_click() {
        let (_root, mut app) = app();
        let ctx = egui::Context::default();
        let mut step = |events: Vec<egui::Event>| -> Rect {
            let mut button_rect = Rect::NOTHING;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(360.0, 780.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = theme::icon_button(
                        ui,
                        Icon::Ellipsis,
                        18.0,
                        app.palette.secondary,
                        app.palette.text,
                        "More",
                    );
                    button_rect = response.rect;
                    more_menu(&mut app, &response);
                },
            );
            output.textures_delta.clear();
            button_rect
        };
        let button_rect = step(Vec::new());
        assert!(!egui::Popup::is_id_open(&ctx, more_menu_id()));
        let center = button_rect.center();
        let click = |pressed| egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        step(vec![egui::Event::PointerMoved(center), click(true)]);
        step(vec![click(false)]);
        step(Vec::new());
        assert!(
            egui::Popup::is_id_open(&ctx, more_menu_id()),
            "clicking More must open the popup menu"
        );
    }

    #[test]
    fn bottom_tabs_separate_groups_and_combine_updates_and_communities() {
        let (_root, mut app) = app();
        let lit = |app: &App| {
            [
                BottomTab::Chats,
                BottomTab::Groups,
                BottomTab::Updates,
                BottomTab::Calls,
            ]
            .into_iter()
            .filter(|tab| tab.lit(app))
            .collect::<Vec<_>>()
        };
        assert_eq!(lit(&app), [BottomTab::Chats]);
        assert!(matches!(
            BottomTab::Groups.actions(&app).as_slice(),
            [Action::SetChatFilter(crate::model::ChatFilter::Groups)]
        ));
        app.chat_filter = crate::model::ChatFilter::Groups;
        assert_eq!(lit(&app), [BottomTab::Groups]);
        assert!(matches!(
            BottomTab::Chats.actions(&app).as_slice(),
            [Action::SetChatFilter(crate::model::ChatFilter::All)]
        ));
        app.page = Page::Updates;
        assert_eq!(lit(&app), [BottomTab::Updates]);
        assert!(BottomTab::Updates.actions(&app).is_empty());
        app.page = Page::Communities;
        assert_eq!(lit(&app), [BottomTab::Updates]);
        assert!(BottomTab::Updates.actions(&app).is_empty());
        app.page = Page::Calls;
        assert_eq!(lit(&app), [BottomTab::Calls]);
    }
}
