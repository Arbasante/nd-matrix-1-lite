//! The row under the names (D325): a bank button under each channel and SAVE under the organ.

use super::column::{Column, BANK, STRIP_W};
use super::widgets::{button, Canvas};
use crate::banks::BANKS;
use egui::Ui;
use nord_gui::style::{LED_ACCENT, LED_AMBER};

/// What the window tells the row: the bank in the hand and the banks with changes SAVE has not
/// written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BankView {
    pub current: usize,
    pub unsaved: [bool; BANKS],
}

/// What was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankPress {
    Switch(usize),
    Save,
}

/// Label of bank `i`: its number, with a star while it has changes that are not saved.
pub fn label(i: usize, unsaved: bool) -> String {
    if unsaved {
        format!("B{}*", i + 1)
    } else {
        format!("B{}", i + 1)
    }
}

/// Draws the button of column `n`: bank `n` under a channel, SAVE under the organ.
pub fn show(ui: &Ui, c: &Canvas, n: usize, view: &BankView) -> Option<BankPress> {
    let col = Column { ui, c, n };
    let r = col.rect(4.0, BANK, STRIP_W - 8.0);
    let id = col.id("bank");
    if n < BANKS {
        let lit = (view.current == n).then_some(LED_ACCENT);
        let tip = format!(
            "Bank {}: all eight channels and the synth as this bank has them{}",
            n + 1,
            if view.unsaved[n] {
                "\n* changed since SAVE"
            } else {
                ""
            }
        );
        let resp = button(ui, c, r, id, &label(n, view.unsaved[n]), lit);
        resp.on_hover_text(tip)
            .clicked()
            .then_some(BankPress::Switch(n))
    } else {
        let changed = view.unsaved[view.current.min(BANKS - 1)];
        let lit = changed.then_some(LED_AMBER);
        let tip = format!(
            "Save bank {}: the channels, their sounds and the synth with its edits.\n\
             The sound files of the library stay as they are",
            view.current + 1
        );
        let resp = button(ui, c, r, id, "SAVE", lit);
        resp.on_hover_text(tip).clicked().then_some(BankPress::Save)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bank_with_changes_has_a_star() {
        assert_eq!(label(0, false), "B1");
        assert_eq!(label(7, true), "B8*");
        assert_eq!(BankView::default().current, 0);
    }
}
