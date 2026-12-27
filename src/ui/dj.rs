//! DJ lives beside the other player tools, not over the current page.

use egui::{Align, Color32, Frame, Layout, Margin, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

use crate::api::models::{Playlist, pick_image};
use crate::app::App;
use crate::bidi;
use crate::dj::{URI, chat::Reply};
use crate::i18n::gettext;
use crate::model::{Action, Page};
use crate::theme::{self, Icon};

use super::widgets;

// The DJ mark has its own colours, like the Liked Songs cover. The panel
// underneath uses the listener's palette, including custom and light themes.
const BLUE: Color32 = Color32::from_rgb(12, 88, 179);
const MINT: Color32 = Color32::from_rgb(58, 252, 173);
const INPUT_HEIGHT: f32 = 48.0;
const PANEL: &str = "dj-panel";

fn ring(ui: &Ui, center: egui::Pos2, radius: f32) {
    // Two loops meet along the lower edge and fold inwards at the top right.
    let width = (radius * 0.145).max(1.45);
    for (depth, color) in [(0.0, MINT), (0.32, Color32::from_rgb(85, 238, 241))] {
        let points = (0..64)
            .map(|i| {
                let angle = std::f32::consts::TAU * i as f32 / 64.0;
                let fold = ((angle + 0.72).cos() * 0.5 + 0.5).powi(16);
                center + Vec2::angled(angle) * radius * (1.0 - depth * fold)
            })
            .collect();
        ui.painter()
            .add(egui::Shape::closed_line(points, Stroke::new(width, color)));
    }
}

pub(super) fn cover(ui: &Ui, rect: Rect) {
    ui.painter().rect_filled(rect, 6, BLUE);
    ring(ui, rect.center(), rect.width() * 0.29);
}

pub(super) fn button(app: &mut App, ui: &mut Ui) {
    let tip = gettext(app.locale, "DJ requests");
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip.as_ref()));
    let radius = if response.hovered() { 15.0 } else { 14.0 };
    ui.painter().circle_filled(rect.center(), radius, BLUE);
    ring(ui, rect.center(), 7.7);
    if app.dj_chat.open {
        ui.painter()
            .circle_stroke(rect.center(), radius, Stroke::new(1.5, MINT));
    }
    theme::focus_ring(ui, &response);
    if response.on_hover_text(tip).clicked() {
        app.actions.push(Action::ToggleDjPanel);
    }
}

pub(super) fn side_panel(app: &mut App, ui: &mut Ui) {
    let palette = app.palette;
    let fit = super::yielding_panel(
        ui,
        PANEL,
        theme::SIDE_PANEL_MIN_WIDTH..=560.0,
        app.settings.queue_width,
        ui.available_width() - super::topbar::least_width(ui.ctx()),
    );
    let response = egui::Panel::right(PANEL)
        .resizable(true)
        .default_size(app.settings.queue_width)
        .size_range(fit.range.clone())
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(palette.panel)
                .inner_margin(Margin::same(14)),
        )
        .show(ui, |ui| {
            let empty = app.dj_chat.turns.is_empty();
            if empty {
                let rect = ui.max_rect().expand(14.0);
                let tint = palette
                    .panel
                    .lerp_to_gamma(BLUE, if palette.dark { 0.72 } else { 0.22 });
                let mut mesh = egui::Mesh::default();
                mesh.colored_vertex(rect.left_top(), tint);
                mesh.colored_vertex(rect.right_top(), tint);
                mesh.colored_vertex(rect.right_bottom(), palette.panel);
                mesh.colored_vertex(rect.left_bottom(), palette.panel);
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(0, 2, 3);
                ui.painter().add(egui::Shape::mesh(mesh));
            }
            let controls =
                super::window_controls_reservation(ui.ctx(), true, false, ui.available_width());
            ui.add_space(controls.queue_top);
            header(app, ui);
            ui.add_space(8.0);
            let height = ui.available_height() - INPUT_HEIGHT - 16.0;
            egui::ScrollArea::vertical()
                .id_salt("dj-conversation")
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .max_height(height)
                .show(ui, |ui| {
                    if empty {
                        welcome(app, ui, height);
                    } else {
                        messages(app, ui);
                    }
                });
            ui.add_space(10.0);
            composer(app, ui);
        });
    let width = response.response.rect.width();
    if (width - app.settings.queue_width).abs() > 1.0 && super::panel_width_chosen(ui, PANEL, &fit)
    {
        app.settings.queue_width = width;
        app.actions.push(Action::SettingsChanged);
    }
}

fn header(app: &mut App, ui: &mut Ui) {
    let p = app.palette;
    egui::Sides::new().shrink_left().show(
        ui,
        |ui| {
            theme::text(ui, "DJ", theme::bold(19.0), p.text);
        },
        |ui| {
            if theme::icon_button(
                ui,
                Icon::X,
                18.0,
                p.text,
                p.text,
                &gettext(app.locale, "Close"),
            )
            .clicked()
            {
                app.actions.push(Action::ToggleDjPanel);
            }
            if !app.dj_chat.turns.is_empty()
                && theme::icon_button(
                    ui,
                    Icon::Trash,
                    16.0,
                    p.secondary,
                    p.text,
                    &gettext(app.locale, "Clear DJ chat"),
                )
                .clicked()
            {
                app.actions.push(Action::ClearDjChat);
            }
        },
    );
}

fn welcome(app: &mut App, ui: &mut Ui, height: f32) {
    let p = app.palette;
    let locale = app.locale;
    let diameter = (height * 0.24).clamp(54.0, 100.0);
    let title = gettext(locale, "What are you in the mood for?");
    ui.add_space(((height - diameter - 252.0) * 0.5).max(0.0));
    ui.vertical_centered(|ui| {
        let (art, _) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::hover());
        ui.painter()
            .circle_filled(art.center(), diameter / 2.0, BLUE);
        ring(ui, art.center(), diameter * 0.35);
        ui.add_space(14.0);
        ui.add(
            egui::Label::new(
                egui::RichText::new(title)
                    .font(theme::bold(23.0))
                    .color(p.text),
            )
            .wrap(),
        );
        ui.add_space(18.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        for (index, label) in [
            gettext(locale, "Let DJ pick"),
            gettext(locale, "Focus without vocals"),
            gettext(locale, "Upbeat indie rock"),
            gettext(locale, "Night drive"),
        ]
        .iter()
        .enumerate()
        {
            let pick = index == 0;
            let text = egui::RichText::new(label.as_ref())
                .font(theme::medium(14.0))
                .color(if pick { p.on_accent } else { p.text });
            let button = egui::Button::new(text)
                .corner_radius(22)
                .stroke(Stroke::NONE)
                .fill(if pick { p.accent } else { p.surface });
            if ui
                .add_sized(vec2(ui.available_width().min(300.0), 39.0), button)
                .clicked()
            {
                if pick {
                    app.actions.push(Action::PlayContext {
                        uri: URI.to_owned(),
                        offset_uri: None,
                        offset_index: None,
                    });
                } else {
                    app.actions.push(Action::AskDj(label.to_string()));
                }
            }
        }
    });
}

fn messages(app: &mut App, ui: &mut Ui) {
    let p = app.palette;
    let locale = app.locale;
    let current = app.playing_context_uri();
    for turn in &app.dj_chat.turns {
        let text = bidi::layout(
            ui.painter(),
            &turn.prompt,
            theme::regular(14.0),
            p.text,
            ui.available_width() * 0.85 - 24.0,
            usize::MAX,
            None,
        );
        let (row, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), text.size().y + 18.0),
            Sense::hover(),
        );
        let bubble =
            Rect::from_min_max(pos2(row.right() - text.size().x - 24.0, row.top()), row.max);
        ui.painter().rect_filled(bubble, 16, p.surface_active);
        ui.painter()
            .galley(bubble.min + vec2(12.0, 9.0), text, p.text);
        ui.add_space(8.0);
        let reply = match &turn.reply {
            Reply::Searching => gettext(locale, "Finding a playlist…"),
            Reply::Clarify => gettext(locale, "Try a mood, genre or artist."),
            Reply::NoMatch => gettext(locale, "No matching playlists. Try a shorter request."),
            Reply::Failed => gettext(locale, "I couldn't reach Spotify. Try again."),
            Reply::Cancelled => gettext(locale, "Request cancelled."),
            Reply::Pick(_) => gettext(locale, "Here's my pick"),
        };
        ui.horizontal_wrapped(|ui| {
            let (icon, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
            ui.painter().circle_filled(icon.center(), 11.0, BLUE);
            ring(ui, icon.center(), 6.5);
            ui.label(
                egui::RichText::new(reply)
                    .font(theme::medium(13.0))
                    .color(p.text),
            );
        });
        if let Reply::Pick(list) = &turn.reply {
            ui.add_space(3.0);
            if let Some(action) = playlist(app, ui, list, current.as_deref() == Some(&list.uri)) {
                app.actions.push(action);
            }
        }
        ui.add_space(16.0);
    }
    if let Some(turn) = app.dj_chat.turns.back() {
        ui.horizontal_wrapped(|ui| {
            if matches!(turn.reply, Reply::Pick(_)) {
                for label in [
                    gettext(locale, "More"),
                    gettext(locale, "Calmer"),
                    gettext(locale, "More energy"),
                ] {
                    if theme::pill_button(ui, &p, &label, false).clicked() {
                        app.actions.push(Action::AskDj(label.into_owned()));
                    }
                }
            } else if matches!(turn.reply, Reply::Failed | Reply::Cancelled)
                && theme::pill_button(ui, &p, &gettext(locale, "Try again"), false).clicked()
            {
                app.actions.push(Action::AskDj(turn.prompt.clone()));
            }
        });
    }
}

fn playlist(app: &App, ui: &mut Ui, list: &Playlist, current: bool) -> Option<Action> {
    let p = app.palette;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
    let link = ui.interact(
        Rect::from_min_max(rect.min, rect.max - vec2(48.0, 0.0)),
        ui.next_auto_id().with("playlist"),
        Sense::click(),
    );
    link.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &list.name));
    ui.painter().rect_filled(
        rect,
        8,
        if link.hovered() {
            p.surface_hover
        } else {
            p.surface
        },
    );
    theme::focus_ring(ui, &link);
    let art = Rect::from_min_size(rect.min + Vec2::splat(8.0), Vec2::splat(44.0));
    widgets::paint_cover(
        ui,
        &p,
        pick_image(&list.images, 96),
        art,
        4.0,
        Icon::Music,
        Some(app.backend.art()),
    );
    for (text, offset, font, color) in [
        (
            list.name.as_str(),
            -9.0,
            theme::bold(14.0),
            if current { p.accent } else { p.text },
        ),
        (list.owner_name(), 10.0, theme::regular(12.5), p.secondary),
    ] {
        let left = art.right() + 10.0;
        let galley = bidi::layout(
            ui.painter(),
            text,
            font,
            color,
            link.rect.right() - left,
            1,
            Some(bidi::ELLIPSIS),
        );
        ui.painter().galley(
            pos2(left, rect.center().y + offset - galley.size().y * 0.5),
            galley,
            color,
        );
    }
    let playing = current && app.believed_playing();
    let (icon, tip) = if playing {
        (Icon::PauseFilled, gettext(app.locale, "Pause"))
    } else {
        (Icon::PlayFilled, gettext(app.locale, "Play"))
    };
    let play = theme::circle_button_in_cell(
        ui,
        link.id.with("play"),
        Rect::from_center_size(rect.right_center() - vec2(25.0, 0.0), Vec2::splat(38.0)),
        icon,
        31.0,
        p.accent,
        p.accent_hover,
        p.on_accent,
        &tip,
    );
    if play.clicked() {
        Some(if current {
            Action::TogglePlay
        } else {
            Action::PlayContext {
                uri: list.uri.clone(),
                offset_uri: None,
                offset_index: None,
            }
        })
    } else if link.on_hover_text(&list.name).clicked() {
        Some(Action::Open(Page::Playlist(list.id.clone())))
    } else {
        None
    }
}

fn composer(app: &mut App, ui: &mut Ui) {
    let p = app.palette;
    let locale = app.locale;
    let chat = &mut app.dj_chat;
    let hint = gettext(locale, "Ask for some music");
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), INPUT_HEIGHT), Sense::hover());
    ui.painter().rect_filled(rect, 24, p.surface);
    let area = Rect::from_min_max(rect.min + vec2(14.0, 0.0), rect.max - vec2(50.0, 0.0));
    let mut field = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(area)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let edit = widgets::text_edit(
        &mut field,
        locale,
        egui::TextEdit::singleline(&mut chat.draft)
            .id(egui::Id::unique("dj-message"))
            .char_limit(240)
            .frame(Frame::NONE)
            .font(theme::regular(14.0))
            .text_color(p.text)
            .desired_width(area.width())
            .hint_text(egui::RichText::new(hint.as_ref()).color(p.secondary)),
    );
    ui.ctx()
        .accesskit_node_builder(edit.id, |node| node.set_label(hint.as_ref()));
    if std::mem::take(&mut chat.focus) {
        edit.request_focus();
    }
    if edit.has_focus() {
        ui.painter().rect_stroke(
            rect,
            24,
            Stroke::new(1.5, if p.dark { MINT } else { BLUE }),
            egui::StrokeKind::Inside,
        );
    }
    let enabled = !chat.draft.trim().is_empty();
    let send = theme::circle_button_in_cell(
        ui,
        edit.id.with("send"),
        Rect::from_center_size(rect.right_center() - vec2(25.0, 0.0), Vec2::splat(38.0)),
        Icon::ArrowRight,
        34.0,
        if enabled { p.accent } else { p.surface_active },
        if enabled {
            p.accent_hover
        } else {
            p.surface_active
        },
        if enabled { p.on_accent } else { p.dim },
        &gettext(locale, "Send request"),
    );
    if send.clicked()
        || (edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)))
    {
        if enabled {
            app.actions
                .push(Action::AskDj(chat.draft.trim().to_owned()));
            chat.draft.clear();
        }
        edit.request_focus();
    }
}
