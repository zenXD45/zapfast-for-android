//! Telegram-style custom theme editor: live chat preview, curated free
//! presets, full colour editing (swatches, HSL sliders, hex input), bubble
//! style/radius, outgoing gradient, liquid glass toggle, save, copy & import.

use egui::{Align2, Color32, CornerRadius, Frame, Margin, Rect, Sense, Stroke, pos2, vec2};

use crate::app::App;
use crate::model::{Action, Page};
use crate::theme::{self, Icon, Palette};
use crate::ui::widgets;

/// Which palette colour slot is currently expanded for editing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ColorSlot {
    #[default]
    Accent,
    BubbleOut,
    BubbleOutEnd,
    BubbleIn,
    Chat,
    Panel,
    Surface,
    Text,
    Secondary,
    Link,
}

impl ColorSlot {
    const ALL: &[Self] = &[
        Self::Accent,
        Self::BubbleOut,
        Self::BubbleOutEnd,
        Self::BubbleIn,
        Self::Chat,
        Self::Panel,
        Self::Surface,
        Self::Text,
        Self::Secondary,
        Self::Link,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Accent => "Accent",
            Self::BubbleOut => "Outgoing",
            Self::BubbleOutEnd => "Out gradient",
            Self::BubbleIn => "Incoming",
            Self::Chat => "Chat BG",
            Self::Panel => "Panel",
            Self::Surface => "Surface",
            Self::Text => "Text",
            Self::Secondary => "Secondary",
            Self::Link => "Link / ticks",
        }
    }

    fn get(self, palette: &Palette) -> Color32 {
        match self {
            Self::Accent => palette.accent,
            Self::BubbleOut => palette.bubble_out,
            Self::BubbleOutEnd => palette.bubble_out_end.unwrap_or(palette.bubble_out),
            Self::BubbleIn => palette.bubble_in,
            Self::Chat => palette.chat,
            Self::Panel => palette.panel,
            Self::Surface => palette.surface,
            Self::Text => palette.text,
            Self::Secondary => palette.secondary,
            Self::Link => palette.link,
        }
    }

    fn set(self, palette: &mut Palette, color: Color32) {
        match self {
            Self::Accent => {
                palette.accent = color;
                palette.accent_hover = lighten(color, if palette.dark { 0.12 } else { -0.10 });
                palette.on_accent = contrast_ink(color);
            }
            Self::BubbleOut => palette.bubble_out = color,
            Self::BubbleOutEnd => palette.bubble_out_end = Some(color),
            Self::BubbleIn => palette.bubble_in = color,
            Self::Chat => {
                palette.chat = color;
                palette.window = color;
            }
            Self::Panel => {
                palette.panel = color;
                palette.overlay = lighten(color, if palette.dark { 0.04 } else { 0.0 });
            }
            Self::Surface => {
                palette.surface = color;
                palette.surface_hover = lighten(color, if palette.dark { 0.07 } else { -0.05 });
                palette.surface_active = lighten(color, if palette.dark { 0.13 } else { -0.10 });
            }
            Self::Text => palette.text = color,
            Self::Secondary => {
                palette.secondary = color;
                palette.dim = color.lerp_to_gamma(palette.panel, 0.2);
            }
            Self::Link => {
                palette.link = color;
                palette.read = color;
            }
        }
    }
}

/// Persistent editor draft stored in egui temporary memory while editing.
#[derive(Clone, Debug)]
struct EditorState {
    name: String,
    draft: Palette,
    slot: ColorSlot,
    hex: String,
}

impl EditorState {
    fn from_app(app: &App) -> Self {
        let name = app
            .settings
            .custom_theme
            .as_deref()
            .map(fastframe_theme::display_name)
            .unwrap_or("My theme")
            .to_owned();
        let draft = app.palette;
        let slot = ColorSlot::Accent;
        let hex = to_hex(slot.get(&draft));
        Self {
            name,
            draft,
            slot,
            hex,
        }
    }
}

fn state_id() -> egui::Id {
    egui::Id::unique("theme-editor-state")
}

/// Built-in Telegram-inspired free presets anyone can start from and customize.
pub fn curated_presets() -> Vec<(&'static str, Palette)> {
    vec![
        ("Ocean Glass", Palette::liquid_dark()),
        ("Daylight Glass", Palette::liquid_light()),
        (
            "Midnight Violet",
            Palette {
                dark: true,
                window: Color32::from_rgb(0x0f, 0x0b, 0x1a),
                panel: Color32::from_rgb(0x16, 0x11, 0x26),
                surface: Color32::from_rgb(0x22, 0x1a, 0x38),
                surface_hover: Color32::from_rgb(0x2c, 0x22, 0x47),
                surface_active: Color32::from_rgb(0x36, 0x2b, 0x56),
                outline: Color32::from_rgb(0x2c, 0x23, 0x45),
                text: Color32::from_rgb(0xf4, 0xf0, 0xff),
                secondary: Color32::from_rgb(0xb2, 0xa5, 0xd1),
                dim: Color32::from_rgb(0x8e, 0x80, 0xb0),
                accent: Color32::from_rgb(0x9b, 0x72, 0xff),
                accent_hover: Color32::from_rgb(0xb0, 0x8f, 0xff),
                on_accent: Color32::WHITE,
                danger: Color32::from_rgb(0xff, 0x5c, 0x8a),
                warning: Color32::from_rgb(0xff, 0xd1, 0x66),
                overlay: Color32::from_rgb(0x1c, 0x15, 0x30),
                shadow: Color32::from_black_alpha(160),
                chat: Color32::from_rgb(0x0f, 0x0b, 0x1a),
                bubble_in: Color32::from_rgb(0x1e, 0x17, 0x33),
                bubble_out: Color32::from_rgb(0x6b, 0x3f, 0xa0),
                link: Color32::from_rgb(0xc3, 0xa6, 0xff),
                read: Color32::from_rgb(0xee, 0x9b, 0xff),
                bubbles: theme::BubbleStyle::WhatsApp,
                glass: true,
                rounded_bubbles: true,
                bubble_out_end: Some(Color32::from_rgb(0x9c, 0x3d, 0x8f)),
                bubble_radius: Some(18),
            },
        ),
        (
            "Sakura",
            Palette {
                dark: false,
                window: Color32::from_rgb(0xfd, 0xf2, 0xf5),
                panel: Color32::from_rgb(0xff, 0xf9, 0xfb),
                surface: Color32::from_rgb(0xf7, 0xe6, 0xec),
                surface_hover: Color32::from_rgb(0xf1, 0xd8, 0xe1),
                surface_active: Color32::from_rgb(0xe8, 0xc8, 0xd4),
                outline: Color32::from_rgb(0xee, 0xd7, 0xe0),
                text: Color32::from_rgb(0x2d, 0x18, 0x22),
                secondary: Color32::from_rgb(0x75, 0x4e, 0x60),
                dim: Color32::from_rgb(0x8e, 0x66, 0x77),
                accent: Color32::from_rgb(0xd8, 0x4c, 0x7f),
                accent_hover: Color32::from_rgb(0xc1, 0x38, 0x6a),
                on_accent: Color32::WHITE,
                danger: Color32::from_rgb(0xd6, 0x28, 0x39),
                warning: Color32::from_rgb(0xa8, 0x64, 0x00),
                overlay: Color32::WHITE,
                shadow: Color32::from_black_alpha(48),
                chat: Color32::from_rgb(0xfa, 0xea, 0xf0),
                bubble_in: Color32::WHITE,
                bubble_out: Color32::from_rgb(0xfc, 0xd5, 0xe2),
                link: Color32::from_rgb(0xb8, 0x2e, 0x63),
                read: Color32::from_rgb(0xd8, 0x4c, 0x7f),
                bubbles: theme::BubbleStyle::WhatsApp,
                glass: true,
                rounded_bubbles: true,
                bubble_out_end: Some(Color32::from_rgb(0xf7, 0xc1, 0xd6)),
                bubble_radius: Some(18),
            },
        ),
        (
            "Emerald Night",
            Palette {
                dark: true,
                window: Color32::from_rgb(0x09, 0x14, 0x11),
                panel: Color32::from_rgb(0x0f, 0x1e, 0x19),
                surface: Color32::from_rgb(0x16, 0x2b, 0x24),
                surface_hover: Color32::from_rgb(0x1e, 0x38, 0x2f),
                surface_active: Color32::from_rgb(0x27, 0x45, 0x3b),
                outline: Color32::from_rgb(0x1d, 0x35, 0x2d),
                text: Color32::from_rgb(0xea, 0xf7, 0xf2),
                secondary: Color32::from_rgb(0x8e, 0xb8, 0xa8),
                dim: Color32::from_rgb(0x70, 0x99, 0x8a),
                accent: Color32::from_rgb(0x1f, 0xc7, 0x8e),
                accent_hover: Color32::from_rgb(0x3a, 0xdb, 0xa4),
                on_accent: Color32::from_rgb(0x06, 0x1a, 0x13),
                danger: Color32::from_rgb(0xff, 0x6b, 0x6b),
                warning: Color32::from_rgb(0xff, 0xd1, 0x66),
                overlay: Color32::from_rgb(0x14, 0x27, 0x20),
                shadow: Color32::from_black_alpha(150),
                chat: Color32::from_rgb(0x09, 0x14, 0x11),
                bubble_in: Color32::from_rgb(0x14, 0x26, 0x20),
                bubble_out: Color32::from_rgb(0x13, 0x5c, 0x47),
                link: Color32::from_rgb(0x5c, 0xe8, 0xb8),
                read: Color32::from_rgb(0x5c, 0xe8, 0xb8),
                bubbles: theme::BubbleStyle::WhatsApp,
                glass: true,
                rounded_bubbles: true,
                bubble_out_end: Some(Color32::from_rgb(0x0f, 0x4c, 0x5c)),
                bubble_radius: Some(16),
            },
        ),
        (
            "Sunset",
            Palette {
                dark: true,
                window: Color32::from_rgb(0x16, 0x11, 0x15),
                panel: Color32::from_rgb(0x21, 0x18, 0x1e),
                surface: Color32::from_rgb(0x2f, 0x22, 0x2a),
                surface_hover: Color32::from_rgb(0x3c, 0x2b, 0x35),
                surface_active: Color32::from_rgb(0x4a, 0x35, 0x41),
                outline: Color32::from_rgb(0x3a, 0x28, 0x33),
                text: Color32::from_rgb(0xfe, 0xf2, 0xec),
                secondary: Color32::from_rgb(0xc8, 0xa2, 0x9e),
                dim: Color32::from_rgb(0xa4, 0x80, 0x7e),
                accent: Color32::from_rgb(0xff, 0x7e, 0x5f),
                accent_hover: Color32::from_rgb(0xff, 0x99, 0x7e),
                on_accent: Color32::from_rgb(0x1f, 0x0d, 0x0d),
                danger: Color32::from_rgb(0xff, 0x4d, 0x6d),
                warning: Color32::from_rgb(0xff, 0xc8, 0x57),
                overlay: Color32::from_rgb(0x26, 0x1b, 0x22),
                shadow: Color32::from_black_alpha(155),
                chat: Color32::from_rgb(0x16, 0x11, 0x15),
                bubble_in: Color32::from_rgb(0x28, 0x1d, 0x24),
                bubble_out: Color32::from_rgb(0x8e, 0x3b, 0x46),
                link: Color32::from_rgb(0xff, 0xb0, 0x85),
                read: Color32::from_rgb(0xff, 0xc8, 0x57),
                bubbles: theme::BubbleStyle::WhatsApp,
                glass: true,
                rounded_bubbles: true,
                bubble_out_end: Some(Color32::from_rgb(0x5c, 0x2c, 0x51)),
                bubble_radius: Some(16),
            },
        ),
        (
            "Slate",
            Palette {
                dark: true,
                window: Color32::from_rgb(0x12, 0x14, 0x17),
                panel: Color32::from_rgb(0x1a, 0x1d, 0x21),
                surface: Color32::from_rgb(0x24, 0x28, 0x2e),
                surface_hover: Color32::from_rgb(0x2e, 0x33, 0x3a),
                surface_active: Color32::from_rgb(0x38, 0x3e, 0x47),
                outline: Color32::from_rgb(0x2b, 0x30, 0x38),
                text: Color32::from_rgb(0xe8, 0xec, 0xf2),
                secondary: Color32::from_rgb(0x9a, 0xa3, 0xb2),
                dim: Color32::from_rgb(0x7c, 0x86, 0x96),
                accent: Color32::from_rgb(0x60, 0xa5, 0xfa),
                accent_hover: Color32::from_rgb(0x93, 0xc5, 0xfd),
                on_accent: Color32::from_rgb(0x0b, 0x12, 0x20),
                danger: Color32::from_rgb(0xf8, 0x71, 0x71),
                warning: Color32::from_rgb(0xfb, 0xbf, 0x24),
                overlay: Color32::from_rgb(0x1e, 0x22, 0x28),
                shadow: Color32::from_black_alpha(140),
                chat: Color32::from_rgb(0x12, 0x14, 0x17),
                bubble_in: Color32::from_rgb(0x20, 0x24, 0x2a),
                bubble_out: Color32::from_rgb(0x2d, 0x3c, 0x52),
                link: Color32::from_rgb(0x93, 0xc5, 0xfd),
                read: Color32::from_rgb(0x60, 0xa5, 0xfa),
                bubbles: theme::BubbleStyle::WhatsApp,
                glass: false,
                rounded_bubbles: false,
                bubble_out_end: None,
                bubble_radius: Some(12),
            },
        ),
    ]
}

const SWATCHES: &[Color32] = &[
    Color32::from_rgb(0x33, 0x90, 0xec),
    Color32::from_rgb(0x00, 0xa8, 0x84),
    Color32::from_rgb(0x9b, 0x72, 0xff),
    Color32::from_rgb(0xd8, 0x4c, 0x7f),
    Color32::from_rgb(0xff, 0x7e, 0x5f),
    Color32::from_rgb(0xf5, 0x9e, 0x0b),
    Color32::from_rgb(0x18, 0x25, 0x33),
    Color32::from_rgb(0x2b, 0x52, 0x78),
    Color32::from_rgb(0x0e, 0x16, 0x21),
    Color32::from_rgb(0xe5, 0xed, 0xf5),
    Color32::from_rgb(0xff, 0xff, 0xff),
    Color32::from_rgb(0x11, 0x1b, 0x21),
];

/// Full-page custom theme editor routed from `Page::ThemeEditor`.
pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let locale = app.locale;
    let ui_palette = app.palette;
    let page = ui.max_rect();
    let side_margin = if cfg!(target_os = "android") {
        14.0
    } else {
        32.0
    };
    let card_side: i8 = if cfg!(target_os = "android") { 14 } else { 20 };
    let column_width = (page.width() - 2.0 * side_margin).clamp(0.0, 640.0);
    let room = super::caption_room(
        ui.ctx(),
        Rect::from_min_size(
            pos2(page.center().x - column_width / 2.0, page.top() + 24.0),
            vec2(column_width, 32.0),
        ),
        200.0,
    );

    let mut state = ui
        .ctx()
        .data(|data| data.get_temp::<EditorState>(state_id()))
        .unwrap_or_else(|| EditorState::from_app(app));

    widgets::slide_in(ui, "theme-editor", true, 1.0, |ui| {
        egui::ScrollArea::vertical()
            .id_salt("theme-editor-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
            // Match settings.rs: explicitly constrain the column inside the
            // ScrollArea so wrapped rows, previews, and right-aligned switches
            // never expand past the phone's viewport width.
            let full = ui.available_width();
            let width = (full - 2.0 * side_margin).clamp(0.0, 640.0);
            let column = Rect::from_min_size(
                ui.cursor().min + vec2((full - width) / 2.0, 24.0),
                vec2(width, ui.available_height()),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(column)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| {
                    ui.set_width(width);
                    ui.add_space(room.top);
                    ui.horizontal(|ui| {
                        ui.add_space(room.left);
                        if theme::icon_button(
                            ui,
                            Icon::ChevronLeft,
                            20.0,
                            ui_palette.secondary,
                            ui_palette.text,
                            &crate::i18n::gettext(locale, "Back"),
                        )
                        .clicked()
                        {
                            ui.ctx()
                                .data_mut(|data| data.remove::<EditorState>(state_id()));
                            app.actions.push(Action::Open(Page::Settings));
                        }
                        theme::text(
                            ui,
                            crate::i18n::gettext(locale, "Theme Studio"),
                            theme::bold(24.0),
                            ui_palette.text,
                        );
                    });
                    ui.add_space(4.0);
                    theme::paragraph(
                        ui,
                        crate::i18n::gettext(
                            locale,
                            "Build your own free theme with gradients, bubble shapes, liquid glass, and shareable codes.",
                        ),
                        theme::regular(13.5),
                        ui_palette.secondary,
                    );
                    ui.add_space(16.0);

                    // 1. Live preview
                    preview_card(ui, &state.draft, width);
                    ui.add_space(16.0);

                    // 2. Curated presets
                    section_label(ui, &ui_palette, "Presets");
                    card(ui, &ui_palette, card_side, width, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                            for (label, preset) in curated_presets() {
                                let (r, resp) = ui.allocate_exact_size(
                                    vec2(theme::soft_button_width(ui, label, false) + 20.0, 34.0),
                                    Sense::click(),
                                );
                                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                let bg = if resp.hovered() {
                                    ui_palette.surface_hover
                                } else {
                                    ui_palette.surface
                                };
                                ui.painter().rect_filled(r, 17.0, bg);
                                ui.painter().rect_stroke(
                                    r,
                                    17.0,
                                    Stroke::new(1.0, ui_palette.outline),
                                    egui::StrokeKind::Inside,
                                );
                                let dot = pos2(r.left() + 14.0, r.center().y);
                                ui.painter().circle_filled(dot, 7.0, preset.accent);
                                if let Some(end) = preset.bubble_out_end {
                                    ui.painter().circle_filled(dot + vec2(3.5, 2.0), 4.0, end);
                                }
                                ui.painter().text(
                                    pos2(r.left() + 28.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    label,
                                    theme::medium(12.5),
                                    ui_palette.text,
                                );
                                if resp.clicked() {
                                    state.draft = preset;
                                    state.name = label.to_owned();
                                    state.hex = to_hex(state.slot.get(&state.draft));
                                }
                            }
                        });
                    });
                    ui.add_space(16.0);

                    // 3. Appearance & Style
                    section_label(ui, &ui_palette, "Style");
                    card(ui, &ui_palette, card_side, width, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                            let dark_btn =
                                theme::soft_button(ui, &ui_palette, Some(Icon::Moon), "Dark", state.draft.dark);
                            if dark_btn.clicked() && !state.draft.dark {
                                state.draft.dark = true;
                            }
                            let light_btn =
                                theme::soft_button(ui, &ui_palette, Some(Icon::Sun), "Light", !state.draft.dark);
                            if light_btn.clicked() && state.draft.dark {
                                state.draft.dark = false;
                            }
                        });
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            theme::text(ui, "Liquid glass", theme::medium(14.0), ui_palette.text);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                widgets::switch(ui, &mut state.draft.glass);
                            });
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            theme::text(
                                ui,
                                "Rounded bubbles",
                                theme::medium(14.0),
                                ui_palette.text,
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                widgets::switch(ui, &mut state.draft.rounded_bubbles);
                            });
                        });
                        ui.add_space(6.0);
                        let mut has_grad = state.draft.bubble_out_end.is_some();
                        ui.horizontal(|ui| {
                            theme::text(
                                ui,
                                "Outgoing gradient",
                                theme::medium(14.0),
                                ui_palette.text,
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if widgets::switch(ui, &mut has_grad).changed() {
                                    state.draft.bubble_out_end = if has_grad {
                                        Some(lighten(state.draft.bubble_out, -0.18))
                                    } else {
                                        None
                                    };
                                }
                            });
                        });
                        if !state.draft.rounded_bubbles {
                            ui.add_space(8.0);
                            let mut radius = f32::from(state.draft.bubble_radius.unwrap_or(8));
                            ui.horizontal(|ui| {
                                theme::text(
                                    ui,
                                    format!("Corner radius: {:.0}", radius),
                                    theme::medium(13.5),
                                    ui_palette.text,
                                );
                                if ui
                                    .add(egui::Slider::new(&mut radius, 4.0..=24.0).show_value(false))
                                    .changed()
                                {
                                    state.draft.bubble_radius = Some(radius.round() as u8);
                                }
                            });
                        }
                    });
                    ui.add_space(16.0);

                    // 4. Full colour customizer
                    section_label(ui, &ui_palette, "Colours");
                    card(ui, &ui_palette, card_side, width, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for &slot in ColorSlot::ALL {
                                if slot == ColorSlot::BubbleOutEnd
                                    && state.draft.bubble_out_end.is_none()
                                {
                                    continue;
                                }
                                let active = state.slot == slot;
                                let color = slot.get(&state.draft);
                                let width = theme::soft_button_width(ui, slot.label(), false) + 20.0;
                                let (r, resp) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
                                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                ui.painter().rect_filled(
                                    r,
                                    16.0,
                                    if active {
                                        ui_palette.accent.gamma_multiply(0.20)
                                    } else {
                                        ui_palette.surface
                                    },
                                );
                                if active {
                                    ui.painter().rect_stroke(
                                        r,
                                        16.0,
                                        Stroke::new(1.5, ui_palette.accent),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                let dot = pos2(r.left() + 13.0, r.center().y);
                                ui.painter().circle_filled(dot, 7.0, color);
                                ui.painter().circle_stroke(
                                    dot,
                                    7.0,
                                    Stroke::new(1.0, ui_palette.outline),
                                );
                                ui.painter().text(
                                    pos2(r.left() + 26.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    slot.label(),
                                    theme::medium(12.0),
                                    if active {
                                        ui_palette.accent
                                    } else {
                                        ui_palette.text
                                    },
                                );
                                if resp.clicked() {
                                    state.slot = slot;
                                    state.hex = to_hex(color);
                                }
                            }
                        });
                        ui.add_space(12.0);
                        let mut current = state.slot.get(&state.draft);
                        let [mut h, mut s, mut l] = rgb_to_hsl(current);
                        let mut changed = false;
                        // Quick swatches
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                            for &swatch in SWATCHES {
                                let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                                ui.painter().circle_filled(r.center(), 12.0, swatch);
                                let stroke = if swatch == current {
                                    Stroke::new(2.0, ui_palette.accent)
                                } else {
                                    Stroke::new(1.0, ui_palette.outline)
                                };
                                ui.painter().circle_stroke(r.center(), 12.5, stroke);
                                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    current = swatch;
                                    [h, s, l] = rgb_to_hsl(current);
                                    changed = true;
                                }
                            }
                        });
                        ui.add_space(10.0);
                        changed |= slider_row(ui, &ui_palette, "Hue", &mut h, 0.0..=360.0);
                        changed |= slider_row(ui, &ui_palette, "Sat", &mut s, 0.0..=1.0);
                        changed |= slider_row(ui, &ui_palette, "Light", &mut l, 0.0..=1.0);
                        if changed {
                            current = hsl_to_rgb(h, s, l);
                            state.slot.set(&mut state.draft, current);
                            state.hex = to_hex(current);
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            theme::text(ui, "Hex", theme::medium(13.0), ui_palette.secondary);
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut state.hex)
                                    .desired_width(110.0)
                                    .font(theme::regular(13.0))
                                    .text_color(ui_palette.text),
                            );
                            if resp.changed()
                                && let Some(parsed) = parse_hex(&state.hex)
                            {
                                state.slot.set(&mut state.draft, parsed);
                            }
                            let (chip, _) = ui.allocate_exact_size(vec2(28.0, 22.0), Sense::hover());
                            ui.painter().rect_filled(chip, 6.0, current);
                            ui.painter().rect_stroke(
                                chip,
                                6.0,
                                Stroke::new(1.0, ui_palette.outline),
                                egui::StrokeKind::Inside,
                            );
                        });
                    });
                    ui.add_space(16.0);

                    // 5. Name, Save, Share & Import
                    section_label(ui, &ui_palette, "Save & share");
                    card(ui, &ui_palette, card_side, width, |ui| {
                        ui.horizontal(|ui| {
                            theme::text(ui, "Name", theme::medium(13.5), ui_palette.secondary);
                            ui.add(
                                egui::TextEdit::singleline(&mut state.name)
                                    .desired_width((ui.available_width() - 8.0).max(120.0))
                                    .hint_text("My Telegram theme")
                                    .font(theme::regular(13.5))
                                    .text_color(ui_palette.text),
                            );
                        });
                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                            if theme::pill_button(ui, &ui_palette, "Save & apply", true).clicked() {
                                let name = if state.name.trim().is_empty() {
                                    "My theme".to_owned()
                                } else {
                                    state.name.trim().to_owned()
                                };
                                app.actions.push(Action::SaveCustomTheme {
                                    name,
                                    palette: state.draft,
                                });
                            }
                            if theme::soft_button(
                                ui,
                                &ui_palette,
                                Some(Icon::Copy),
                                "Copy code",
                                false,
                            )
                            .clicked()
                                && let Ok(json) = serde_json::to_string_pretty(&state.draft)
                            {
                                app.actions.push(Action::CopyText(json));
                            }
                            if theme::soft_button(
                                ui,
                                &ui_palette,
                                Some(Icon::Download),
                                "Import clipboard",
                                false,
                            )
                            .clicked()
                                && let Some(clip) = clipboard_text()
                                && let Ok(parsed) = serde_json::from_str::<Palette>(&clip)
                            {
                                state.draft = parsed;
                                state.hex = to_hex(state.slot.get(&state.draft));
                            }
                        });
                    });
                    ui.add_space(32.0);
                },
            );
            ui.add_space(24.0);
        });
    });

    ui.ctx()
        .data_mut(|data| data.insert_temp(state_id(), state));
}

fn section_label(ui: &mut egui::Ui, palette: &Palette, text: &str) {
    theme::text(ui, text, theme::semibold(15.0), palette.text);
    ui.add_space(6.0);
}

fn card(
    ui: &mut egui::Ui,
    palette: &Palette,
    side: i8,
    width: f32,
    add: impl FnOnce(&mut egui::Ui),
) {
    let inner = (width - 2.0 * f32::from(side) - 2.0).max(80.0);
    Frame::new()
        .fill(palette.panel)
        .stroke(Stroke::new(1.0, palette.outline))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(side, 14))
        .show(ui, |ui| {
            ui.set_width(inner);
            ui.set_max_width(inner);
            add(ui);
        });
}

fn slider_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) -> bool {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(42.0, 20.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                theme::text(ui, label, theme::regular(12.5), palette.secondary);
            },
        );
        ui.add(egui::Slider::new(value, range).show_value(false))
            .changed()
    })
    .inner
}

/// Live Telegram-style chat preview showing the draft palette in action.
fn preview_card(ui: &mut egui::Ui, p: &Palette, width: f32) {
    let inner = (width - 26.0).max(80.0);
    let radius = p
        .effective_bubble_radius()
        .unwrap_or(if p.rounded_bubbles { 15 } else { 8 });
    let corners = CornerRadius::same(radius);
    let outline = if p.glass {
        Stroke::new(
            1.2,
            if p.dark {
                Color32::from_white_alpha(72)
            } else {
                Color32::from_white_alpha(220)
            },
        )
    } else {
        Stroke::new(1.0, p.outline)
    };
    Frame::new()
        .fill(p.chat)
        .stroke(outline)
        .corner_radius(CornerRadius::same(18))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(inner);
            ui.set_max_width(inner);
            // Mini header bar
            let hdr_fill = if p.glass {
                p.vibrant_pill(p.panel)
            } else {
                p.panel
            };
            Frame::new()
                .fill(hdr_fill)
                .stroke(if p.glass {
                    Stroke::new(
                        1.0,
                        Color32::from_white_alpha(if p.dark { 36 } else { 140 }),
                    )
                } else {
                    Stroke::NONE
                })
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (dot, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                        ui.painter().circle_filled(dot.center(), 13.0, p.accent);
                        ui.painter().text(
                            dot.center(),
                            Align2::CENTER_CENTER,
                            "A",
                            theme::semibold(12.0),
                            p.on_accent,
                        );
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            theme::text(ui, "Ada", theme::semibold(13.0), p.text);
                            theme::text(ui, "online", theme::regular(11.0), p.accent);
                        });
                    });
                });
            ui.add_space(10.0);
            // Incoming bubble
            Frame::new()
                .fill(p.bubble_in)
                .corner_radius(corners)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_max_width((inner - 44.0).max(80.0));
                    theme::paragraph(
                        ui,
                        "Looks so clean with liquid glass ✨",
                        theme::regular(13.5),
                        p.text,
                    );
                    theme::text(ui, "zapfast.rocks", theme::regular(12.0), p.link);
                });
            ui.add_space(6.0);
            // Outgoing bubble with live gradient preview
            ui.allocate_ui_with_layout(
                vec2(inner, 0.0),
                egui::Layout::right_to_left(egui::Align::Min),
                |ui| {
                    let out_palette = p.on_bubble(true);
                    let out_color = p
                        .bubble_out_end
                        .map(|end| p.bubble_out.lerp_to_gamma(end, 0.5))
                        .unwrap_or(p.bubble_out);
                    let resp = Frame::new()
                        .fill(out_color)
                        .corner_radius(corners)
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_max_width((inner - 44.0).max(80.0));
                            ui.horizontal_wrapped(|ui| {
                                theme::text(
                                    ui,
                                    "Custom gradient + glass!",
                                    theme::regular(13.5),
                                    out_palette.text,
                                );
                                theme::icon(ui, Icon::CheckCheck, 13.0, out_palette.read);
                                theme::text(ui, "12:41", theme::regular(10.5), out_palette.dim);
                            });
                        })
                        .response;
                    if let Some(end) = p.bubble_out_end {
                        // Subtle bottom accent stripe representing the top->bottom gradient
                        let r = Rect::from_min_max(
                            pos2(resp.rect.left() + 8.0, resp.rect.bottom() - 3.0),
                            pos2(resp.rect.right() - 8.0, resp.rect.bottom() - 1.0),
                        );
                        ui.painter().rect_filled(r, 1.0, end);
                    }
                },
            );
            ui.add_space(10.0);
            // Composer pill preview
            let comp_fill = if p.glass {
                p.vibrant_pill(p.bubble_in)
            } else {
                p.bubble_in
            };
            Frame::new()
                .fill(comp_fill)
                .stroke(if p.glass {
                    Stroke::new(
                        1.0,
                        Color32::from_white_alpha(if p.dark { 36 } else { 150 }),
                    )
                } else {
                    Stroke::NONE
                })
                .corner_radius(CornerRadius::same(18))
                .inner_margin(Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        theme::text(ui, "Message", theme::regular(12.5), p.dim);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (send, _) =
                                ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                            ui.painter().circle_filled(send.center(), 11.0, p.accent);
                            theme::paint_icon(ui, Icon::Send, send, 12.0, p.on_accent);
                        });
                    });
                });
        });
}

fn clipboard_text() -> Option<String> {
    #[cfg(target_os = "android")]
    {
        crate::android::clipboard_text()
    }
    #[cfg(not(target_os = "android"))]
    {
        arboard::Clipboard::new().ok()?.get_text().ok()
    }
}

pub fn sanitize_filename(name: &str) -> String {
    let mut slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else if c.is_whitespace() {
                '-'
            } else {
                '_'
            }
        })
        .collect();
    while slug.contains("--") {
        slug = slug.replace("--", "-");
    }
    let trimmed = slug.trim_matches(|c| c == '-' || c == '_');
    if trimmed.is_empty() {
        "custom-theme.json".to_owned()
    } else {
        format!("{trimmed}.json")
    }
}

fn to_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

fn parse_hex(raw: &str) -> Option<Color32> {
    let s = raw.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(Color32::from_rgb(r, g, b))
}

fn contrast_ink(bg: Color32) -> Color32 {
    let luma = 0.2126 * f32::from(bg.r()) + 0.7152 * f32::from(bg.g()) + 0.0722 * f32::from(bg.b());
    if luma > 155.0 {
        Color32::from_rgb(0x11, 0x18, 0x20)
    } else {
        Color32::WHITE
    }
}

fn lighten(color: Color32, delta: f32) -> Color32 {
    let [h, s, l] = rgb_to_hsl(color);
    hsl_to_rgb(h, s, (l + delta).clamp(0.0, 1.0))
}

fn rgb_to_hsl(c: Color32) -> [f32; 3] {
    let r = f32::from(c.r()) / 255.0;
    let g = f32::from(c.g()) / 255.0;
    let b = f32::from(c.b()) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d.abs() < 1e-6 {
        return [0.0, 0.0, l];
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if (max - r).abs() < 1e-6 {
        ((g - b) / d + if g < b { 6.0 } else { 0.0 }) * 60.0
    } else if (max - g).abs() < 1e-6 {
        ((b - r) / d + 2.0) * 60.0
    } else {
        ((r - g) / d + 4.0) * 60.0
    };
    [h, s, l]
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> Color32 {
    let [r, g, b] = theme::hsl_rgb(h.rem_euclid(360.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    Color32::from_rgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_filename_helpers_round_trip() {
        let color = Color32::from_rgb(0x33, 0x90, 0xec);
        assert_eq!(to_hex(color), "#3390ec");
        assert_eq!(parse_hex("#3390ec"), Some(color));
        assert_eq!(parse_hex("3390EC"), Some(color));
        assert_eq!(parse_hex("#12"), None);
        assert_eq!(sanitize_filename("Ocean Glass!"), "Ocean-Glass.json");
        assert_eq!(sanitize_filename("   "), "custom-theme.json");
    }

    #[test]
    fn palette_json_round_trips_telegram_theme_fields() {
        let palette = Palette::liquid_dark();
        let json = serde_json::to_string(&palette).unwrap();
        let back: Palette = serde_json::from_str(&json).unwrap();
        assert!(back.glass);
        assert!(back.rounded_bubbles);
        assert_eq!(back.bubble_out_end, palette.bubble_out_end);
        assert_eq!(back.bubble_radius, Some(16));
    }

    #[test]
    fn style_toggles_control_glass_rounded_and_gradient_rendering() {
        let mut p = Palette::dark();
        assert!(!p.glass);
        assert!(!p.rounded_bubbles);
        assert!(p.bubble_out_gradient().is_none());

        p.glass = true;
        assert!(p.vibrant());
        p.glass = false;
        assert!(!p.vibrant());

        p.rounded_bubbles = true;
        assert_eq!(
            p.effective_bubble_style(),
            crate::theme::BubbleStyle::Messages
        );
        p.rounded_bubbles = false;
        assert_eq!(
            p.effective_bubble_style(),
            crate::theme::BubbleStyle::WhatsApp
        );

        let end = Color32::from_rgb(0x10, 0x20, 0x30);
        p.bubble_out_end = Some(end);
        assert_eq!(p.bubble_out_gradient(), Some((p.bubble_out, end)));
        // Gradient mesh must work on non-rounded WhatsApp bubbles too.
        let shape = widgets::bubble_shape(
            &p,
            Rect::from_min_size(pos2(0.0, 0.0), vec2(120.0, 48.0)),
            p.bubble_out,
            None,
            2.0,
            egui::Rangef::new(0.0, 400.0),
        );
        assert!(matches!(shape, egui::Shape::Vec(_)));
        p.bubble_out_end = None;
        assert!(p.bubble_out_gradient().is_none());
    }
}
