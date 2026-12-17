//! The window inside the host: the panel of the program, with a corner to resize it.

use crate::shared::Shared;
use nih_plug::prelude::Editor;
use nih_plug_egui::egui::{self, Area, Context, Id, Order, Rect, Sense, Vec2};
use nih_plug_egui::resizable_window::paint_resize_corner;
use nih_plug_egui::{create_egui_editor, EguiState};
use nord_lite::app::LiteApp;
use nord_lite::bar::{window_size, MIN_W, START_W};
use std::sync::Arc;

/// Side of the corner that resizes the window, in points. ASSUMED: easy to catch with the mouse.
const CORNER: f32 = 18.0;

/// The whole panel without empty borders, `width` wide.
fn size_for(width: f32) -> (u32, u32) {
    let [w, h] = window_size(width.max(MIN_W));
    (w.round() as u32, h.round() as u32)
}

pub fn start_size() -> Arc<EguiState> {
    let (w, h) = size_for(START_W);
    EguiState::from_size(w, h)
}

pub fn create(state: Arc<EguiState>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    let size = Arc::clone(&state);
    create_egui_editor(
        state,
        shared,
        |ctx, shared| {
            LiteApp::dress(ctx);
            // A host may open the window before it asks for sound.
            shared.run();
        },
        move |ctx, _, shared| draw(ctx, shared, &size),
    )
}

fn draw(ctx: &Context, shared: &Shared, size: &EguiState) {
    if !shared.draw(ctx) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.centered_and_justified(|ui| ui.label("Loading..."));
        });
    }
    corner(ctx, size, ctx.screen_rect());
}

fn corner(ctx: &Context, size: &EguiState, window: Rect) {
    Area::new(Id::new("nd-matrix-1-lite-resize"))
        .order(Order::Foreground)
        .fixed_pos(window.max - Vec2::splat(CORNER))
        .constrain(false)
        .show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(Vec2::splat(CORNER), Sense::drag());
            if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged()) {
                size.set_requested_size(size_for(p.x - window.min.x + 0.5 * CORNER));
            }
            paint_resize_corner(ui, &resp);
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::Project;
    use nord_gui::audio::hosted::HostedAudio;

    #[test]
    fn the_window_keeps_the_shape_of_the_panel() {
        let (w, h) = start_size().size();
        assert_eq!((w, h), size_for(START_W));
        let [_, exact] = window_size(1000.0);
        assert!((size_for(1000.0).1 as f32 - exact).abs() <= 0.5);
        assert_eq!(size_for(10.0), size_for(MIN_W));
    }

    #[test]
    fn it_draws_before_there_is_an_app_and_the_corner_asks_for_a_size() {
        let host = HostedAudio::new();
        let shared = Shared::new(&host, Project::default(), None);
        let size = start_size();
        let (w, h) = size.size();
        let window = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32, h as f32));
        let ctx = Context::default();
        let frame = |events| {
            let input = egui::RawInput {
                screen_rect: Some(window),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| draw(ctx, &shared, &size));
        };
        let at = window.max - Vec2::splat(CORNER / 2.0);
        let to = at - egui::vec2(200.0, 50.0);
        frame(vec![]);
        frame(vec![egui::Event::PointerMoved(at)]);
        frame(vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        frame(vec![egui::Event::PointerMoved(to)]);
        assert_eq!(size.requested_size(), Some(size_for(w as f32 - 200.0)));
    }
}
