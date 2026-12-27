//! DJ lives beside the other player tools, not over the current page.

use egui::{Align, Color32, Frame, Layout, Margin, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

mod mark;
mod set;

use self::mark::Motion;
use crate::app::App;
use crate::bidi;
use crate::dj::URI;
use crate::dj::chat::Reply;
use crate::i18n::gettext;
use crate::model::Action;
use crate::motion;
use crate::theme::{self, Icon};

use super::widgets;

// The DJ mark has its own colours, like the Liked Songs cover. The panel
// underneath uses the listener's palette, including custom and light themes.
const BLUE: Color32 = Color32::from_rgb(12, 88, 179);
const MINT: Color32 = Color32::from_rgb(58, 252, 173);
const PROMPT_LIMIT: usize = 200;
const INPUT_HEIGHT: f32 = 50.0;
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

pub(crate) fn side_panel(app: &mut App, ui: &mut Ui) {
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
            mark::backdrop(app, ui, ui.max_rect().expand(14.0));
            let motion = Motion::read(app, ui);
            let controls =
                super::window_controls_reservation(ui.ctx(), true, false, ui.available_width());
            ui.add_space(controls.queue_top);
            header(app, ui);
            ui.add_space(10.0);
            let height = (ui.available_height() - INPUT_HEIGHT - 16.0).max(0.0);
            egui::ScrollArea::vertical()
                .id_salt(("dj-conversation", empty))
                .auto_shrink([false, false])
                .max_height(height)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if empty {
                        welcome(app, ui, height, &motion);
                    } else {
                        messages(app, ui, &motion);
                        // Follow new replies, not the extra rows of an expanded set.
                        let key = ui.scope_id().with("last-turn");
                        let end = key.with((
                            app.dj_chat.turns.len(),
                            app.dj_chat.waiting(),
                            app.dj_chat.turns.back().map(|t| &t.prompt),
                        ));
                        if ui.data(|d| d.get_temp::<egui::Id>(key)) != Some(end) {
                            ui.data_mut(|d| d.insert_temp(key, end));
                            ui.scroll_to_rect(
                                Rect::from_min_size(ui.cursor().min, Vec2::ZERO),
                                Some(Align::Max),
                            );
                        }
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
    let width = ui.available_width();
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
            // Keep the fresh-set action reachable even below a long answer.
            if !app.dj_chat.waiting() {
                let label = gettext(app.locale, "Let DJ pick");
                let play = if theme::soft_button_width(ui, &label) + 145.0 <= width {
                    theme::soft_button(ui, &p, Some(Icon::PlayFilled), &label, false)
                } else {
                    theme::icon_button(ui, Icon::PlayFilled, 16.0, p.secondary, p.text, &label)
                };
                if play.clicked() {
                    app.actions.push(choose_set());
                }
            }
        },
    );
}

fn welcome(app: &mut App, ui: &mut Ui, height: f32, motion: &Motion) {
    let p = app.palette;
    let locale = app.locale;
    let width = ui.available_width();
    let title = gettext(locale, "What are you in the mood for?");
    let title = bidi::layout(
        ui.painter(),
        &title,
        theme::bold(25.0),
        p.text,
        width,
        3,
        Some(bidi::ELLIPSIS),
    );
    let ideas: Vec<_> = app
        .dj_chat
        .suggestions
        .iter()
        .take(3)
        .map(|prompt| {
            let text = bidi::layout(
                ui.painter(),
                prompt,
                theme::medium(14.0),
                p.text,
                width - 58.0,
                3,
                Some(bidi::ELLIPSIS),
            );
            let height = (text.size().y + 22.0).max(46.0);
            (prompt, text, height)
        })
        .collect();
    let list_height = ideas.iter().map(|(_, _, height)| height + 6.0).sum::<f32>();
    let room = height - list_height - title.size().y - 85.0;
    let diameter = (room * 0.52).clamp(54.0, 108.0);
    let spare = (room - diameter).max(0.0);
    ui.add_space(spare * 0.42);
    let (art, _) = ui.allocate_exact_size(vec2(width, diameter), Sense::hover());
    mark::draw(ui, art.center(), diameter * 0.4, motion);
    ui.add_space(12.0);
    let (line, label) = ui.allocate_exact_size(vec2(width, title.size().y), Sense::hover());
    label.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, title.text()));
    let bounds = Rect::from_center_size(line.center(), title.size());
    ui.painter()
        .galley(bidi::galley_pos(bounds, &title), title, p.text);
    ui.add_space(16.0);
    ui.vertical_centered(|ui| {
        let pick = gettext(locale, "Let DJ pick");
        let label = bidi::layout(
            ui.painter(),
            &pick,
            theme::semibold(13.5),
            p.panel,
            width - 52.0,
            1,
            Some(bidi::ELLIPSIS),
        );
        let (pill, response) =
            ui.allocate_exact_size(vec2(label.size().x + 52.0, 38.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, pick.as_ref()));
        ui.painter().rect_filled(
            pill,
            19,
            if response.hovered() {
                p.text_hover()
            } else {
                p.text
            },
        );
        theme::paint_icon(
            ui,
            Icon::PlayFilled,
            Rect::from_center_size(pill.left_center() + vec2(22.0, 0.0), Vec2::splat(16.0)),
            15.0,
            p.panel,
        );
        let rect = Rect::from_center_size(pill.center() + vec2(9.0, 0.0), label.size());
        ui.painter()
            .galley(bidi::galley_pos(rect, &label), label, p.panel);
        theme::focus_ring(ui, &response);
        if response.clicked() {
            app.actions.push(choose_set());
        }
    });
    ui.add_space(18.0 + spare * 0.46);
    let reveal = ui.ctx().animate_bool_with_time(
        ui.scope_id().with("dj-ideas"),
        !ideas.is_empty(),
        motion::seconds(ui.ctx(), 0.24),
    );
    for (prompt, text, height) in ideas {
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, prompt.as_str()));
        let hovered = response.hovered() || response.has_focus();
        let mut painter = ui.painter().clone();
        painter.multiply_opacity(reveal);
        let shifted = rect.translate(vec2(0.0, 6.0 * (1.0 - reveal)));
        painter.rect_filled(
            shifted,
            11,
            if hovered { p.surface_hover } else { p.surface },
        );
        let body = Rect::from_min_size(
            shifted.left_center() + vec2(14.0, -text.size().y * 0.5),
            vec2(width - 58.0, text.size().y),
        );
        let elided = text.elided;
        painter.galley(bidi::galley_pos(body, &text), text, p.text);
        let color = if hovered { p.text } else { p.secondary };
        let start = shifted.right_center() + vec2(-26.0, 4.0);
        painter.arrow(start, vec2(8.0, -8.0), Stroke::new(1.5, color));
        theme::focus_ring(ui, &response);
        if response.clicked() {
            app.actions.push(Action::AskDj {
                prompt: prompt.clone(),
                suggested: true,
            });
        }
        if elided {
            response.on_hover_text(prompt);
        }
        ui.add_space(6.0);
    }
}

fn messages(app: &mut App, ui: &mut Ui, motion: &Motion) {
    let p = app.palette;
    let locale = app.locale;
    let now = app.now_playing();
    // A track may occur in multiple DJ answers. Only the most recent
    // matching set owns the pause control and can consume the live queue.
    let active = now.as_ref().and_then(|song| {
        app.dj_chat.turns.iter().rposition(
            |t| matches!(&t.reply, Reply::Answer { tracks, .. } if tracks.contains(&song.uri)),
        )
    });
    let mut play = None;
    for (index, turn) in app.dj_chat.turns.iter().enumerate() {
        let latest = index + 1 == app.dj_chat.turns.len();
        if index > 0 {
            ui.add_space(24.0);
        }
        // Right-align the request. The DJ's text and set share the full left margin.
        let text = bidi::layout(
            ui.painter(),
            &turn.prompt,
            theme::medium(14.0),
            p.text,
            ui.available_width() * 0.88 - 26.0,
            usize::MAX,
            None,
        );
        let (line, request) = ui.allocate_exact_size(
            vec2(ui.available_width(), text.size().y + 20.0),
            Sense::hover(),
        );
        request.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &turn.prompt));
        let prompt = Rect::from_min_max(
            pos2(line.right() - text.size().x - 26.0, line.top()),
            line.max,
        );
        ui.painter().rect_filled(prompt, 12, p.surface_active);
        let body = prompt.shrink2(vec2(13.0, 10.0));
        ui.painter()
            .galley(bidi::galley_pos(body, &text), text, p.text);
        ui.add_space(18.0);
        let (line, status) =
            ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        let idle = Motion::default();
        mark::draw(
            ui,
            line.left_center() + vec2(13.0, 0.0),
            10.0,
            if latest { motion } else { &idle },
        );
        let title = bidi::paint_line(
            ui.painter(),
            line.left() + 33.0,
            line.right(),
            line.center().y,
            "DJ",
            theme::bold(15.0),
            p.text,
        );
        match &turn.reply {
            Reply::Waiting => {
                let waiting = gettext(locale, "Waiting for DJ…");
                status.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Label, true, waiting.as_ref())
                });
                bidi::paint_line(
                    ui.painter(),
                    title.right() + 10.0,
                    line.right(),
                    line.center().y,
                    &waiting,
                    theme::regular(13.0),
                    p.secondary,
                );
            }
            Reply::Failed(error) => {
                ui.add_space(8.0);
                reply_text(ui, error, p.danger);
            }
            Reply::Cancelled => {
                ui.add_space(8.0);
                reply_text(ui, &gettext(locale, "Request cancelled."), p.secondary);
            }
            Reply::Answer { text, tracks } => {
                let count = locale.song_count(tracks.len() as u32);
                status.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Label, true, format!("DJ: {count}"))
                });
                bidi::paint_line(
                    ui.painter(),
                    title.right() + 10.0,
                    line.right(),
                    line.center().y,
                    &count,
                    theme::regular(13.0),
                    p.secondary,
                );
                if !text.trim().is_empty() {
                    ui.add_space(8.0);
                    reply_text(ui, text, p.text);
                }
                ui.add_space(13.0);
                let chosen = ui.push_id((index, &turn.prompt), |ui| {
                    set::show(
                        app,
                        ui,
                        tracks,
                        now.as_ref().filter(|_| active == Some(index)),
                    )
                });
                if let Some(action) = chosen.inner {
                    play = Some(action);
                }
            }
        }
    }
    if let Some(action) = play {
        app.actions.push(action);
    }
    if let Some(turn) = app.dj_chat.turns.back()
        && matches!(turn.reply, Reply::Failed(_) | Reply::Cancelled)
        && !turn.prompt.is_empty()
    {
        ui.add_space(12.0);
        if theme::soft_button(
            ui,
            &p,
            Some(Icon::Refresh),
            &gettext(locale, "Try again"),
            false,
        )
        .clicked()
        {
            app.actions.push(Action::AskDj {
                prompt: turn.prompt.clone(),
                suggested: false,
            });
        }
    }
    ui.add_space(4.0);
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
    ui.painter().rect_filled(rect, 16, p.surface);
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
    let focus = ui.ctx().animate_bool_with_time(
        edit.id.with("focused"),
        edit.has_focus(),
        motion::seconds(ui.ctx(), 0.14),
    );
    let outline = p.outline.lerp_to_gamma(p.secondary, focus * 0.68);
    ui.painter().rect_stroke(
        rect,
        16,
        Stroke::new(1.0, outline),
        egui::StrokeKind::Inside,
    );
    let enabled = can_send(&chat.draft, busy);
    let cell = Rect::from_center_size(rect.right_center() - vec2(25.0, 0.0), Vec2::splat(36.0));
    let mut button = ui.new_child(egui::UiBuilder::new().max_rect(cell));
    if !enabled {
        button.disable();
    }
    let send = theme::circle_button_in_cell(
        &button,
        edit.id.with("send"),
        cell,
        Icon::ArrowRight,
        32.0,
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
