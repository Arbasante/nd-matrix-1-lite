//! The parts the sound list and the bar share: buttons that add sounds or clear the library, and
//! the places the sounds are in.

use crate::mixer::widgets::RED;
use crate::sources::{SourceKind, Sources};
use egui::{RichText, Ui};

/// The button that empties the library. The first click asks, the second one does it.
pub fn clear_button(ui: &mut Ui, sources: &mut Sources) {
    if sources.places.is_empty() && !sources.is_scanning() && !sources.holding {
        return;
    }
    let asked = ui.id().with("clear_library");
    let sure = ui.data(|d| d.get_temp(asked).unwrap_or(false));
    let (label, tip) = if sure {
        (
            "Click again to clear",
            "Empties the list, the channels, the organ, the synth and the memory; no file is deleted",
        )
    } else {
        (
            "Clear library",
            "Takes every folder and bank off the list, and every sound off the channels, the organ \
             and the synth, and out of memory, to start with other ones. No file is deleted",
        )
    };
    let text = RichText::new(label);
    let button = ui.button(if sure { text.color(RED) } else { text });
    let next = if button.clicked() {
        if sure {
            sources.clear();
        }
        !sure
    } else {
        sure && button.contains_pointer()
    };
    ui.data_mut(|d| d.insert_temp(asked, next));
    button.on_hover_text(tip);
}

/// The buttons that add sounds; `true` when one was clicked. A single file goes to `channel`.
pub fn add_buttons(ui: &mut Ui, sources: &mut Sources, channel: Option<usize>) -> bool {
    let mut any = false;
    for kind in SourceKind::ALL {
        if ui.button(kind.label()).on_hover_text(kind.tip()).clicked() {
            sources.choose(kind, channel);
            any = true;
        }
    }
    any
}

/// The folders and backups of the library, each with a button that takes it off.
pub fn places(ui: &mut Ui, sources: &mut Sources) {
    let mut gone = None;
    for place in &sources.places {
        ui.horizontal(|ui| {
            let off = ui.small_button("x").on_hover_text("Take off the list");
            if off.clicked() {
                gone = Some(place.path.clone());
            }
            let text = format!("{}: {} sounds", place.path.display(), place.len());
            if place.is_empty() {
                ui.colored_label(RED, text);
            } else {
                ui.label(RichText::new(text).weak());
            }
        });
    }
    if let Some(path) = gone {
        sources.remove(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::Place;
    use egui::{pos2, vec2, Event, PointerButton, Rect};

    #[test]
    fn a_click_on_the_cross_takes_the_place_off() {
        let ctx = egui::Context::default();
        let mut s = Sources::default();
        for path in ["one", "two"] {
            s.places.push(Place {
                path: path.into(),
                items: Vec::new(),
                patches: Vec::new(),
            });
        }
        let mut run = |events: Vec<Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 300.0))),
                events,
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(!add_buttons(ui, &mut s, Some(1)));
                    places(ui, &mut s);
                });
            });
            let cross = out.shapes.iter().find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == "x" => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            });
            (cross, s.paths())
        };
        run(vec![]);
        let pos = run(vec![]).0.expect("the cross");
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        run(vec![Event::PointerMoved(pos), button(true)]);
        let left = run(vec![button(false)]).1;
        assert_eq!(left, [std::path::PathBuf::from("two")]);
    }

    #[test]
    fn the_library_is_cleared_with_the_second_click() {
        let ctx = egui::Context::default();
        let mut s = Sources::default();
        s.places.push(Place {
            path: "bank".into(),
            items: Vec::new(),
            patches: Vec::new(),
        });
        let mut run = |events: Vec<Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 300.0))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| clear_button(ui, &mut s));
            });
            s.places.len()
        };
        run(vec![]);
        let pos = pos2(20.0, 16.0);
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        run(vec![Event::PointerMoved(pos), button(true)]);
        assert_eq!(run(vec![button(false)]), 1, "asks first");
        run(vec![button(true)]);
        assert_eq!(run(vec![button(false)]), 0);
    }

    #[test]
    fn clear_stays_on_offer_while_sounds_are_loaded_with_no_place_left() {
        let ctx = egui::Context::default();
        let mut s = Sources::default();
        let shown = |s: &mut Sources| {
            let out = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| clear_button(ui, s));
            });
            out.shapes.iter().any(|c| match &c.shape {
                egui::Shape::Text(t) => t.galley.text() == "Clear library",
                _ => false,
            })
        };
        assert!(!shown(&mut s), "nothing to clear");
        s.holding = true;
        assert!(shown(&mut s));
        s.clear();
        assert!(!s.holding && s.take_cleared());
    }
}
