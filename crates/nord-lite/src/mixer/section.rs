//! The organ as a column of the LIVE mixer, after the channels (D316). The synth plays on a channel
//! since D324, see `synth_strip.rs`.

use super::column::{Column, Switches, FADER, METER, NAME, STRIP_W};
use super::name::plate;
use super::widgets::{fader, meter, DIM};
use crate::effects::focus;
use crate::loader::CHANNELS;
use crate::patches::PatchKind;
use crate::tabs::{Hand, Tab};
use egui::{Rect, Ui};
use nord_gui::style::OLED_FG;

/// Number of the organ column.
pub const ORGAN: usize = CHANNELS;

/// What the column did.
#[derive(Default)]
pub struct Done {
    pub open: Option<Tab>,
    /// The list is to open beside the name.
    pub list: bool,
    pub name: Option<Rect>,
}

/// Draws the organ column and applies what the user does.
pub fn show(ui: &Ui, c: &super::Canvas, hand: &mut Hand) -> Done {
    let col = Column { ui, c, n: ORGAN };
    let mut done = Done::default();
    col.panel(false);
    if col.title("ORGAN", (9.5, STRIP_W - 4.0), false) {
        done.open = Some(Tab::Organ);
    }
    let peaks = crate::signal::peaks(hand.audio);
    let r = col.rect(4.0, METER, STRIP_W - 8.0);
    meter(
        c,
        r,
        crate::signal::loudest(&peaks, crate::signal::ORGAN),
        None,
    );
    let tip = "What the organ sounds now, after its effects and faders";
    ui.interact(r, col.id("meter"), egui::Sense::hover())
        .on_hover_text(tip);

    let organ = &mut hand.sections.organ;
    let volume = organ.state.volume;
    let mut to = volume;
    let r = col.rect(4.0, FADER, 20.0);
    let tip = format!("Volume: {:.0} %", volume * 100.0);
    fader(ui, c, r, col.id("fader"), &mut to, 1.0).on_hover_text(tip);
    if to != volume {
        let before = organ.state.clone();
        organ.state.volume = to;
        organ.send_changes(&before, hand.audio);
    }

    let chain = focus::ORGAN;
    let fx = hand.effects.chains[chain].all_on;
    let hit = col.buttons(&Switches {
        mute: !organ.state.on,
        solo: organ.solo,
        fx,
        fx_tip: "Effects: lit, the organ goes through its effects; off, it stays dry",
    });
    if hit.mute {
        organ.press(3, false);
    } else if hit.solo {
        organ.press(3, true);
    }
    if hit.fx {
        let mut c = hand.effects.chains[chain].clone();
        c.all_on = !fx;
        hand.effects.set(chain, c, hand.audio);
    }
    let s = &mut *hand.sections;
    if let Some(forward) = hit.step {
        s.step(PatchKind::Organ, forward, hand.sources);
    }

    let now = s.current(PatchKind::Organ).map(|p| p.title.clone());
    let (text, ink) = match &now {
        Some(title) => (title.as_str(), OLED_FG),
        None => ("Choose a sound", DIM),
    };
    let r = col.rect(2.5, NAME, STRIP_W - 5.0);
    let tip = format!("{text}\nClick to choose another organ, or a program for its organ");
    done.list = plate(ui, c, r, col.id("name"), (text, ink), tip);
    done.name = Some(r);
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_organ_column_follows_the_channels() {
        assert_eq!(ORGAN, CHANNELS);
        assert!(focus::ORGAN != focus::PIANO && !focus::SYNTH.contains(&focus::ORGAN));
    }
}
