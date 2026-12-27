//! A DJ answer stays playable after it has left the live queue.

use egui::{Frame, Margin, Rect, Sense, Ui, Vec2, vec2};

use super::{Icon, bidi, gettext, theme, widgets};
use crate::api::models::{PlayableItem, Track};
use crate::app::{App, NowPlaying};
use crate::model::{Action, RowContext};

const PREVIEW: usize = 3;

pub(super) fn show(
    app: &App,
    ui: &mut Ui,
    tracks: &[String],
    now: Option<&NowPlaying>,
) -> Option<Action> {
    if tracks.is_empty() {
        return None;
    }
    let p = app.palette;
    let id = ui.scope_id().with(("show-set", tracks.first()));
    let expanded = ui
        .data(|data| data.get_temp::<bool>(id))
        .unwrap_or_default();
    let current = now.and_then(|song| tracks.iter().position(|uri| *uri == song.uri));
    let mut selected = None;
    Frame::new()
        .fill(p.surface)
        .corner_radius(12)
        .inner_margin(Margin::same(5))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let count = if expanded { tracks.len() } else { PREVIEW };
            for (index, uri) in tracks.iter().enumerate().take(count) {
                if song(app, ui, now.filter(|_| current == Some(index)), uri, index) {
                    selected = Some(play(app, tracks, index, current));
                }
            }
            if tracks.len() <= PREVIEW {
                return;
            }
            let label = if expanded {
                gettext(app.locale, "Show less").into_owned()
            } else {
                format!(
                    "+ {}",
                    app.locale.song_count((tracks.len() - PREVIEW) as u32)
                )
            };
            let (row, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 33.0), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            let color = if response.hovered() {
                p.text
            } else {
                p.secondary
            };
            let galley = bidi::layout_line(ui.painter(), &label, theme::semibold(12.5), color);
            let origin = row.center() - (galley.size() + vec2(20.0, 0.0)) * 0.5;
            let chevron = Rect::from_center_size(
                row.center() + vec2(galley.size().x * 0.5 + 2.0, 0.0),
                Vec2::splat(16.0),
            );
            ui.painter().galley(origin, galley, color);
            theme::paint_icon(
                ui,
                if expanded {
                    Icon::ChevronUp
                } else {
                    Icon::ChevronDown
                },
                chevron,
                15.0,
                color,
            );
            theme::focus_ring(ui, &response);
            if response.clicked() {
                ui.data_mut(|data| data.insert_temp(id, !expanded));
            }
        });
    selected
}

// A live skip should keep both the DJ cursor and the remaining queue. Past
// answers instead play the original set, starting at the selected occurrence.
fn play(app: &App, tracks: &[String], index: usize, current: Option<usize>) -> Action {
    let uri = &tracks[index];
    if current == Some(index) {
        return Action::TogglePlay;
    }
    if let Some(at) = current
        && index > at
        && app.playing_context_uri().as_deref() == Some(super::URI)
        && let Some(queue) = app.queue.get()
        && queue
            .currently_playing
            .as_ref()
            .is_some_and(|current| current.uri() == tracks[at])
        && let Some(position) = queue
            .queue
            .iter()
            .enumerate()
            .filter(|(_, item)| item.uri() == uri)
            .nth(
                tracks[at + 1..index]
                    .iter()
                    .filter(|entry| *entry == uri)
                    .count(),
            )
            .map(|(position, _)| position)
    {
        return Action::PlayFromRow {
            context: RowContext::Queue,
            uri: uri.clone(),
            index: position as u32,
        };
    }
    Action::PlayUris {
        uris: tracks.to_vec(),
        index: index as u32,
    }
}

fn song(app: &App, ui: &mut Ui, now: Option<&NowPlaying>, uri: &str, index: usize) -> bool {
    let p = app.palette;
    let current = now.filter(|song| song.uri == uri);
    let playing = current.is_some_and(|song| song.playing);
    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click());
    let (title, artist, image) = if let Some(song) = current.filter(|song| !song.title.is_empty()) {
        (
            song.title.clone(),
            song.subtitle.clone(),
            app.small_art(song, 40.0),
        )
    } else if let Some(track) = known_track(app, uri) {
        (track.name.clone(), track.artist_names(), track.image(80))
    } else {
        // Metadata can arrive after the playable URI. Keep its slot stable.
        (format!("{:02}", index + 1), String::new(), None)
    };
    let verb = if playing {
        gettext(app.locale, "Pause")
    } else {
        gettext(app.locale, "Play")
    };
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            true,
            format!("{verb}: {title}, {artist}"),
        )
    });
    theme::focus_ring(ui, &response);
    if !ui.is_rect_visible(row) {
        return false;
    }
    let hovered = response.hovered() || response.has_focus();
    if hovered {
        ui.painter().rect_filled(row, 8, p.surface_hover);
    }
    let art = Rect::from_min_size(row.min + Vec2::splat(8.0), Vec2::splat(40.0));
    widgets::paint_cover(
        ui,
        &p,
        image,
        art,
        4.0,
        Icon::Music,
        Some(app.backend.art()),
    );
    let right = row.right_center() - vec2(22.0, 0.0);
    let left = art.right() + 10.0;
    let width = (right.x - left - 22.0).max(1.0);
    let active_ink = if ui.visuals().dark_mode {
        p.accent
    } else {
        p.accent.lerp_to_gamma(p.text, 0.38)
    };
    let mut truncated = false;
    for (text, offset, font, color) in [
        (
            &title,
            if artist.is_empty() { 0.0 } else { -9.0 },
            theme::semibold(14.0),
            if current.is_some() {
                active_ink
            } else {
                p.text
            },
        ),
        (&artist, 10.0, theme::regular(12.5), p.secondary),
    ] {
        let label = bidi::layout(
            ui.painter(),
            text,
            font,
            color,
            width,
            1,
            Some(bidi::ELLIPSIS),
        );
        truncated |= label.elided;
        let bounds = Rect::from_center_size(
            egui::pos2(left + width * 0.5, right.y + offset),
            vec2(width, label.size().y),
        );
        ui.painter()
            .galley(bidi::galley_pos(bounds, &label), label, color);
    }
    let control = Rect::from_center_size(right, Vec2::splat(28.0));
    let color = if current.is_some() || hovered {
        ui.painter().circle_filled(
            right,
            14.0,
            if current.is_some() {
                active_ink
            } else {
                p.text
            },
        );
        if current.is_some() {
            p.on_accent
        } else {
            p.panel
        }
    } else {
        p.secondary
    };
    theme::paint_icon(
        ui,
        if playing {
            Icon::PauseFilled
        } else {
            Icon::PlayFilled
        },
        control,
        15.0,
        color,
    );
    let clicked = response.clicked() && !response.double_clicked();
    if truncated {
        response.on_hover_text(format!("{title}\n{artist}"));
    }
    clicked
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
