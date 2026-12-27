//! The same Spotify DJ context and change-of-set action as the library entry.

use egui::{Color32, Rect, Sense, Stroke, Ui, Vec2};

use crate::app::App;
use crate::dj::URI;
use crate::i18n::gettext;
use crate::model::Action;
use crate::theme;

const BLUE: Color32 = Color32::from_rgb(12, 88, 179);
const MINT: Color32 = Color32::from_rgb(58, 252, 173);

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
    let active = app.playing_context_uri().as_deref() == Some(URI);
    let tip = if active {
        gettext(app.locale, "Change DJ set")
    } else {
        gettext(app.locale, "Play Spotify DJ")
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip.as_ref()));
    let radius = if response.hovered() { 15.0 } else { 14.0 };
    ui.painter().circle_filled(rect.center(), radius, BLUE);
    ring(ui, rect.center(), 7.7);
    if active {
        ui.painter()
            .circle_stroke(rect.center(), radius, Stroke::new(1.5, MINT));
    }
    theme::focus_ring(ui, &response);
    if response.clicked() && !response.double_clicked() {
        app.actions.push(Action::PlayContext {
            uri: URI.to_owned(),
            offset_uri: None,
            offset_index: None,
        });
    }
    response.on_hover_text(tip);
}
