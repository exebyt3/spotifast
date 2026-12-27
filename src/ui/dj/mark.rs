//! The DJ's ribbon is drawn in points. Sample the same pre-volume signal as
//! the player bar once per frame, even when a long conversation is visible.

use std::f32::consts::TAU;
use std::time::Duration;

use egui::{Color32, Mesh, Pos2, Rect, Shape, Ui, Vec2, pos2};

use crate::{app::App, motion};

#[derive(Default)]
pub(super) struct Motion {
    phase: f32,
    level: f32,
}

impl Motion {
    pub(super) fn read(app: &App, ui: &Ui) -> Self {
        let ctx = ui.ctx();
        if motion::reduced(ctx) {
            return Self::default();
        }
        let listening = app.visualizer_sounding(app.now_playing().as_ref());
        let waiting = app.dj_chat.waiting();
        if !listening && !waiting {
            return Self::default();
        }
        let speed = if waiting { 3.6 } else { 0.85 };
        let phase = ctx.input(|i| (i.time * speed % (TAU as f64 * 2.0)) as f32);
        let level = if listening {
            let samples = app.winamp.tap.window(768, app.visualizer_lag());
            let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32;
            (power.sqrt() * 3.0).min(1.0)
        } else {
            0.0
        };
        ctx.request_repaint_after(Duration::from_millis(33));
        Self { phase, level }
    }
}

pub(super) fn backdrop(app: &App, ui: &Ui, rect: Rect) {
    let p = app.palette;
    let cover = app.now_playing_tint().unwrap_or(p.accent);
    let tint = p.tint_from_art([cover.r(), cover.g(), cover.b()]);
    let strength = if app.dj_chat.turns.is_empty() {
        0.34
    } else {
        0.16
    };
    let top = p.panel.lerp_to_gamma(tint, strength);
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    let end = rect.top() + rect.height().min(360.0);
    mesh.colored_vertex(pos2(rect.right(), end), p.panel);
    mesh.colored_vertex(pos2(rect.left(), end), p.panel);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(mesh));
}

// The two edges meet at the base, then separate into a fold on the right.
// A narrow transparent edge on each side keeps the ribbon smooth at 1x DPI.
pub(super) fn draw(ui: &Ui, center: Pos2, radius: f32, motion: &Motion) {
    if !ui.is_rect_visible(Rect::from_center_size(center, Vec2::splat(3.0 * radius))) {
        return;
    }
    let large = radius > 20.0;
    let steps = if large { 96 } else { 36 };
    let phase = motion.phase;
    let light = !ui.visuals().dark_mode;
    let mint = if light {
        Color32::from_rgb(0, 175, 117)
    } else {
        super::MINT
    };
    let ice = if light {
        Color32::from_rgb(0, 127, 198)
    } else {
        Color32::from_rgb(104, 239, 255)
    };
    let blue = Color32::from_rgb(69, 98, 251);
    let mut mesh = Mesh::default();
    for i in 0..=steps {
        let a = TAU * i as f32 / steps as f32;
        let fold = ((a + 0.72 + 0.35 * phase.sin()).cos() * 0.5 + 0.5).powi(10);
        let wave = 0.045 * (3.0 * a + phase).sin() + 0.022 * (5.0 * a - phase).cos();
        let reach = radius * (1.0 + wave + motion.level * (0.065 + wave));
        let width = (radius * 0.15).max(1.7);
        let outer = reach + width * 0.5;
        let inner = reach - width * 0.5 - radius * fold * 0.33;
        let edge = (outer - width).max(inner + 0.35);
        let color = mint.lerp_to_gamma(ice, 0.5 + 0.5 * (a - 1.8 + phase * 0.5).cos());
        let base = mesh.vertices.len() as u32;
        let ray = Vec2::angled(a);
        let glow = if large && !light {
            color.gamma_multiply(0.16)
        } else {
            Color32::TRANSPARENT
        };
        for (r, ink) in [
            (inner - 2.6 * width, Color32::TRANSPARENT),
            (inner - 0.7, glow),
            (inner, color.lerp_to_gamma(blue, fold)),
            (edge, color.lerp_to_gamma(blue, fold * 0.46)),
            (outer, color),
            (outer + 0.8, glow),
            (outer + 2.8 * width, Color32::TRANSPARENT),
        ] {
            mesh.colored_vertex(center + ray * r.max(0.0), ink);
        }
        if i > 0 {
            for k in base..base + 6 {
                mesh.add_triangle(k - 7, k, k + 1);
                mesh.add_triangle(k - 7, k + 1, k - 6);
            }
        }
    }
    ui.painter().add(Shape::mesh(mesh));
}
