//! Top bar of the borderless Lite window: sound sources, MIDI and audio, zoom, and the window buttons.

use crate::sources::Sources;
use crate::{layout, library};
use egui::{
    vec2, Color32, Context, CursorIcon, Rect, ResizeDirection, Sense, Stroke, Ui, ViewportCommand,
};
use nord_gui::panel::baked_zoom::{BakedZoom, ZoomRequest};

/// Bar height in points.
pub const HEIGHT: f32 = 24.0;
/// Start width of the window in points. ASSUMED: fits a 1366 point screen; the edges resize it.
pub const START_W: f32 = 1340.0;
/// Smallest width the panel can be read at. ASSUMED.
pub const MIN_W: f32 = 760.0;

/// Window size whose panel area is `width` wide without empty borders.
pub fn window_size(width: f32) -> [f32; 2] {
    [width, width * layout::lite_h() / layout::LITE_W + HEIGHT]
}

const INK: Color32 = Color32::from_rgb(236, 240, 244);
/// Grab width of the window edges.
const EDGE: f32 = 6.0;

/// The `OPEN SOUNDS` menu: where the sounds of the lists come from.
fn open_menu(ui: &mut Ui, sources: &mut Sources) {
    let text = egui::RichText::new("OPEN SOUNDS")
        .size(10.0)
        .strong()
        .color(INK);
    let menu = ui.menu_button(text, |ui| {
        if library::add_buttons(ui, sources, None) {
            ui.close_menu();
        }
        if !sources.places.is_empty() {
            ui.separator();
            library::clear_button(ui, sources);
            library::places(ui, sources);
        }
        if let Some(e) = &sources.error {
            ui.colored_label(crate::mixer::widgets::RED, e);
        }
    });
    let tip = "Where the sounds come from: a backup or bundle, a folder or a single file";
    menu.response.on_hover_text(tip);
}

/// A bar button.
fn pill(ui: &mut Ui, label: &str, tip: &str) -> egui::Response {
    let fill = Color32::from_rgba_unmultiplied(20, 22, 26, 200);
    let text = egui::RichText::new(label).size(10.0).strong().color(INK);
    let edge = Stroke::new(0.8_f32, Color32::from_white_alpha(45));
    ui.add(
        egui::Button::new(text)
            .fill(fill)
            .stroke(edge)
            .corner_radius(4.0),
    )
    .on_hover_cursor(CursorIcon::PointingHand)
    .on_hover_text(tip)
}

/// A small window button drawn by `paint` around its centre.
fn window_button(ui: &mut Ui, hover: Color32, paint: impl Fn(&egui::Painter, egui::Pos2)) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(24.0, 17.0), Sense::click());
    let fill = if resp.hovered() {
        hover
    } else {
        Color32::from_rgba_unmultiplied(20, 22, 26, 200)
    };
    ui.painter().rect_filled(rect, 4.0, fill);
    paint(ui.painter(), rect.center());
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// The buttons of the bar that open a window.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Clicked {
    /// MIDI / AUDIO, or ENGINE in a host.
    pub setup: bool,
    pub about: bool,
}

/// Draws the bar across the window and says which window buttons were clicked. In a host the
/// window, the keyboard and the sound card are the host's, so `hosted` leaves their buttons out.
pub fn show(ctx: &Context, zoom: &mut BakedZoom, sources: &mut Sources, hosted: bool) -> Clicked {
    let mut clicked = Clicked::default();
    egui::TopBottomPanel::top("lite_bar")
        .exact_height(HEIGHT)
        .show_separator_line(false)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.x = 5.0;
                open_menu(ui, sources);
                let (label, tip) = if hosted {
                    ("ENGINE", "How the pianos are played")
                } else {
                    ("MIDI / AUDIO", "MIDI keyboard, audio driver and latency")
                };
                clicked.setup = pill(ui, label, tip).clicked();
                clicked.about = pill(ui, "ABOUT", "Version and license").clicked();
                let percent = format!("{}%", zoom.percent());
                for (label, tip, req) in [
                    ("-", "Zoom out", ZoomRequest::Out),
                    (percent.as_str(), "Whole panel", ZoomRequest::Fit),
                    ("+", "Zoom in", ZoomRequest::In),
                ] {
                    if pill(ui, label, tip).clicked() {
                        zoom.request = Some(req);
                    }
                }
                let buttons = if hosted { 0.0 } else { 62.0 };
                let drag = (ui.available_width() - buttons).max(12.0);
                let (rect, resp) = ui.allocate_exact_size(vec2(drag, 17.0), Sense::drag());
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    crate::app::TITLE,
                    egui::FontId::proportional(11.0),
                    Color32::from_gray(150),
                );
                if hosted {
                    return;
                }
                if resp.drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                let line = Stroke::new(1.5_f32, INK);
                let grey = Color32::from_rgb(46, 50, 58);
                if window_button(ui, grey, |p, c| {
                    p.line_segment([c - vec2(4.5, 0.0), c + vec2(4.5, 0.0)], line);
                }) {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                }
                if window_button(ui, Color32::from_rgb(184, 37, 42), |p, c| {
                    p.line_segment([c - vec2(3.8, 3.8), c + vec2(3.8, 3.8)], line);
                    p.line_segment([c + vec2(-3.8, 3.8), c + vec2(3.8, -3.8)], line);
                }) {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            });
        });
    clicked
}

/// Edge under `p` that a press would resize.
fn edge_at(p: egui::Pos2, screen: Rect) -> Option<(ResizeDirection, CursorIcon)> {
    let right = p.x >= screen.right() - EDGE && p.y > screen.top() + HEIGHT;
    let bottom = p.y >= screen.bottom() - EDGE;
    match (right, bottom) {
        (true, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
        (true, false) => Some((ResizeDirection::East, CursorIcon::ResizeHorizontal)),
        (false, true) => Some((ResizeDirection::South, CursorIcon::ResizeVertical)),
        _ => None,
    }
}

/// Resizes the borderless window from its right and bottom edges.
pub fn resize_edges(ctx: &Context) {
    let screen = ctx.screen_rect();
    let (pos, pressed) = ctx.input(|i| (i.pointer.hover_pos(), i.pointer.primary_pressed()));
    if let Some((dir, icon)) = pos.and_then(|p| edge_at(p, screen)) {
        ctx.set_cursor_icon(icon);
        if pressed {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn only_the_right_and_bottom_edges_resize() {
        let s = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 400.0));
        let dir = |x, y| edge_at(pos2(x, y), s).map(|e| e.0);
        assert_eq!(dir(400.0, 200.0), None);
        assert_eq!(dir(798.0, 10.0), None, "the close button stays clickable");
        assert_eq!(dir(798.0, 200.0), Some(ResizeDirection::East));
        assert_eq!(dir(400.0, 399.0), Some(ResizeDirection::South));
        assert_eq!(dir(799.0, 399.0), Some(ResizeDirection::SouthEast));
    }

    #[test]
    fn the_bar_draws_without_actions() {
        let ctx = Context::default();
        let mut zoom = BakedZoom::default();
        let _ = ctx.run(Default::default(), |ctx| {
            for hosted in [false, true] {
                let clicked = show(ctx, &mut zoom, &mut Sources::default(), hosted);
                assert_eq!(clicked, Clicked::default());
            }
            resize_edges(ctx);
        });
        assert!(zoom.request.is_none());
    }
}
