//! DJ lives beside the other player tools, not over the current page.

use egui::{Align, Color32, Frame, Layout, Margin, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

use crate::api::models::{PlayableItem, Track};
use crate::app::App;
use crate::bidi;
use crate::dj::URI;
use crate::dj::chat::Reply;
use crate::i18n::gettext;
use crate::model::Action;
use crate::theme::{self, Icon};

use super::widgets;

// The DJ mark has its own colours, like the Liked Songs cover. The panel
// underneath uses the listener's palette, including custom and light themes.
const BLUE: Color32 = Color32::from_rgb(12, 88, 179);
const MINT: Color32 = Color32::from_rgb(58, 252, 173);
const PROMPT_LIMIT: usize = 200;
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
    if response.clicked() && !response.double_clicked() {
        app.actions.push(Action::ToggleDjPanel);
    }
    response.on_hover_text(tip);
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
            let height = (ui.available_height() - INPUT_HEIGHT - 16.0).max(0.0);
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

fn choose_set() -> Action {
    Action::PlayContext {
        uri: URI.to_owned(),
        offset_uri: None,
        offset_index: None,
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
            if app.dj_chat.turns.is_empty() {
                return;
            }
            let clear = if app.dj_chat.waiting() {
                gettext(app.locale, "Cancel request and clear chat")
            } else {
                gettext(app.locale, "Clear DJ chat")
            };
            if theme::icon_button(ui, Icon::Trash, 16.0, p.secondary, p.text, &clear).clicked() {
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
        let pick_label = gettext(locale, "Let DJ pick");
        let labels = std::iter::once(pick_label.as_ref())
            .chain(app.dj_chat.suggestions.iter().take(3).map(String::as_str));
        for (index, label) in labels.enumerate() {
            let pick = index == 0;
            let text = egui::RichText::new(label)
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
                    app.actions.push(choose_set());
                } else {
                    app.actions.push(Action::AskDj {
                        prompt: label.to_owned(),
                        suggested: true,
                    });
                }
            }
        }
    });
}

fn messages(app: &mut App, ui: &mut Ui) {
    let p = app.palette;
    let locale = app.locale;
    let now = app.now_playing();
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
        let body = bubble.shrink2(vec2(12.0, 9.0));
        ui.painter()
            .galley(bidi::galley_pos(body, &text), text, p.text);
        ui.add_space(8.0);
        ui.horizontal_top(|ui| {
            match &turn.reply {
                Reply::Waiting => {
                    theme::spinner(ui, 22.0, p.accent);
                }
                Reply::Failed(_) => {
                    theme::icon(ui, Icon::CircleAlert, 22.0, p.danger);
                }
                Reply::Cancelled => {
                    theme::icon(ui, Icon::CircleX, 22.0, p.secondary);
                }
                Reply::Answer { .. } => {
                    let (icon, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                    ui.painter().circle_filled(icon.center(), 11.0, BLUE);
                    ring(ui, icon.center(), 6.5);
                }
            }
            ui.vertical(|ui| {
                ui.spacing_mut().interact_size.y = 0.0;
                ui.add_space(2.0);
                match &turn.reply {
                    Reply::Waiting => {
                        reply_text(ui, &gettext(locale, "Waiting for DJ…"), p.secondary)
                    }
                    Reply::Cancelled => {
                        reply_text(ui, &gettext(locale, "Request cancelled."), p.secondary)
                    }
                    Reply::Failed(error) => reply_text(ui, error, p.danger),
                    Reply::Answer { text, tracks } => {
                        if !text.trim().is_empty() {
                            reply_text(ui, text, p.text);
                        }
                        if !tracks.is_empty() || text.trim().is_empty() {
                            theme::text(
                                ui,
                                locale.song_count(tracks.len() as u32),
                                theme::medium(13.0),
                                p.secondary,
                            );
                        }
                    }
                }
            });
        });
        if let Reply::Answer { tracks, .. } = &turn.reply {
            let song = |ui: &mut Ui, uri: &String| {
                if let Some(current) = now.as_ref().filter(|song| song.uri == *uri) {
                    song_row(
                        app,
                        ui,
                        &current.title,
                        &current.subtitle,
                        current.art_small.as_deref().or(current.art_url.as_deref()),
                        true,
                    );
                } else if let Some(track) = known_track(app, uri) {
                    song_row(
                        app,
                        ui,
                        &track.name,
                        &track.artist_names(),
                        track.image(80),
                        false,
                    );
                }
            };
            // Keep the DJ's words on screen even for a long set.
            let (preview, more) = tracks.split_at(tracks.len().min(3));
            for uri in preview {
                song(ui, uri);
            }
            if !more.is_empty() {
                ui.push_id((tracks.first(), &turn.prompt), |ui| {
                    ui.collapsing(
                        format!("+ {}", locale.song_count(more.len() as u32)),
                        |ui| {
                            for uri in more {
                                song(ui, uri);
                            }
                        },
                    );
                });
            }
        }
        ui.add_space(16.0);
    }
    if app.dj_chat.waiting() {
        return;
    }
    if let Some(turn) = app.dj_chat.turns.back() {
        ui.horizontal_wrapped(|ui| {
            if !matches!(turn.reply, Reply::Answer { .. })
                && !turn.prompt.is_empty()
                && theme::pill_button(ui, &p, &gettext(locale, "Try again"), false).clicked()
            {
                app.actions.push(Action::AskDj {
                    prompt: turn.prompt.clone(),
                    suggested: false,
                });
            }
            if theme::pill_button(ui, &p, &gettext(locale, "Let DJ pick"), false).clicked() {
                app.actions.push(choose_set());
            }
        });
    }
}

fn reply_text(ui: &mut Ui, message: &str, color: Color32) {
    let text = bidi::layout(
        ui.painter(),
        message,
        theme::regular(14.0),
        color,
        ui.available_width(),
        usize::MAX,
        None,
    );
    ui.add(egui::Label::new(text).selectable(true));
}

// Only decorate URIs Spotify returned. An unrelated song already in the
// queue must never appear in the DJ's reply, even for one frame.
fn known_track<'a>(app: &'a App, uri: &str) -> Option<&'a Track> {
    let id = uri.strip_prefix("spotify:track:")?;
    if let Some(track) = app
        .track_cache
        .get(id)
        .filter(|track| !track.name.is_empty())
    {
        return Some(track);
    }
    let queue = app.queue.get()?;
    queue
        .currently_playing
        .iter()
        .chain(&queue.queue)
        .find_map(|item| match item {
            PlayableItem::Track(track) if track.uri == uri && !track.name.is_empty() => Some(track),
            _ => None,
        })
}

fn song_row(app: &App, ui: &mut Ui, title: &str, artist: &str, image: Option<&str>, current: bool) {
    let p = app.palette;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
    if !ui.is_rect_visible(row) {
        return;
    }
    ui.painter().rect_filled(row, 7, p.surface);
    let art = Rect::from_min_size(row.min + Vec2::splat(6.0), Vec2::splat(38.0));
    widgets::paint_cover(
        ui,
        &p,
        image,
        art,
        4.0,
        Icon::Music,
        Some(app.backend.art()),
    );
    let area = Rect::from_min_max(art.right_top() + vec2(10.0, 0.0), row.max - vec2(8.0, 6.0));
    let mut labels = ui.new_child(egui::UiBuilder::new().max_rect(area));
    labels.spacing_mut().item_spacing.y = 1.0;
    labels.spacing_mut().interact_size.y = 0.0;
    theme::text(
        &mut labels,
        title,
        theme::medium(14.0),
        if current { p.accent } else { p.text },
    );
    theme::text(&mut labels, artist, theme::regular(12.5), p.secondary);
}

fn composer(app: &mut App, ui: &mut Ui) {
    let p = app.palette;
    let locale = app.locale;
    // A chip and Enter can land in the same frame, before actions run.
    let busy = app.dj_chat.waiting()
        || app
            .actions
            .iter()
            .any(|action| matches!(action, Action::AskDj { .. } | Action::ClearDjChat));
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
            .char_limit(PROMPT_LIMIT)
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
    let enabled = can_send(&chat.draft, busy);
    let cell = Rect::from_center_size(rect.right_center() - vec2(25.0, 0.0), Vec2::splat(38.0));
    let mut button = ui.new_child(egui::UiBuilder::new().max_rect(cell));
    if !enabled {
        button.disable();
    }
    let send = theme::circle_button_in_cell(
        &button,
        edit.id.with("send"),
        cell,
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
            app.actions.push(Action::AskDj {
                prompt: std::mem::take(&mut chat.draft),
                suggested: false,
            });
        }
        edit.request_focus();
    }
}

fn can_send(draft: &str, busy: bool) -> bool {
    !busy && !draft.trim().is_empty() && draft.chars().count() <= PROMPT_LIMIT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dj_send_guard_counts_characters_and_blocks_a_second_request() {
        let prompt = "я".repeat(200);
        assert!(can_send(&prompt, false));
        assert!(!can_send(&prompt, true));
        assert!(!can_send(&format!("{prompt}!"), false));
        assert!(!can_send("  \t", false));
    }
}
