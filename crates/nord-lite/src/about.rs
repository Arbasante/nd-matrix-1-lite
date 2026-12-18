//! The ABOUT window: version and license of the program.

use egui::{Context, RichText, ScrollArea};

/// Version of this build, from the workspace `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// License of the program; its full text is [`LICENSE_TEXT`].
pub const LICENSE: &str = "PolyForm Noncommercial License 1.0.0";
/// Notice the license requires every copy to carry (`README.md`).
pub const NOTICE: &str =
    "Required Notice: Copyright (c) 2026 ymatrix1 (https://github.com/ymatrix1/nord-stage-4-emulator)";
/// What [`ADDITIONAL`] allows on top of the license, in one line.
const MUSIC: &str = "Making, performing, recording and streaming music is allowed, also in paid \
performances and commercial recordings. Selling or distributing the program for a fee is not.";
pub const LICENSE_TEXT: &str = include_str!("../../../LICENSE");
pub const ADDITIONAL: &str = include_str!("../../../ADDITIONAL-PERMISSIONS.md");

/// The first line of the window, with name, version and target.
pub fn headline() -> String {
    format!(
        "{} {VERSION} ({} {})",
        crate::app::TITLE,
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

/// Draws the window while `open`; its close button clears `open`.
pub fn show(ctx: &Context, open: &mut bool) {
    egui::Window::new("About")
        .open(open)
        .collapsible(false)
        .resizable(false)
        .default_pos([120.0, 60.0])
        .show(ctx, |ui| {
            ui.set_max_width(520.0);
            ui.label(RichText::new(headline()).strong().size(15.0));
            ui.add_space(6.0);
            ui.label(format!("License: {LICENSE}, with additional permissions."));
            ui.label(MUSIC);
            ui.add_space(4.0);
            ui.label(RichText::new(NOTICE).small());
            ui.add_space(6.0);
            for (title, text) in [
                ("License", LICENSE_TEXT),
                ("Additional permissions", ADDITIONAL),
            ] {
                ui.collapsing(title, |ui| {
                    ScrollArea::vertical()
                        .id_salt(title)
                        .max_height(260.0)
                        .show(ui, |ui| ui.label(RichText::new(text).small().monospace()));
                });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_names_the_version_of_this_build_and_its_license() {
        assert_eq!(VERSION, env!("CARGO_PKG_VERSION"));
        assert!(headline().starts_with(&format!("ND Matrix 1 Lite {VERSION} (")));
        assert!(LICENSE_TEXT.starts_with(&format!("# {LICENSE}")));
        assert!(ADDITIONAL.contains(LICENSE));
        let readme = include_str!("../../../README.md");
        assert!(
            readme.contains(NOTICE),
            "the notice is the one of the README"
        );
    }

    #[test]
    fn the_window_draws_and_stays_shut_when_closed() {
        let ctx = Context::default();
        for start in [true, false] {
            let mut open = start;
            let _ = ctx.run(Default::default(), |ctx| show(ctx, &mut open));
            assert_eq!(open, start);
        }
    }
}
