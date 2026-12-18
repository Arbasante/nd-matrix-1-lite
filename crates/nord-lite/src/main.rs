//! `nd-matrix-1-lite`: piano and layer effects front end of the ND Matrix 1 engine.

use eframe::egui;
use nord_core::render_opts::FirmwareOptions;
use nord_lite::app::{LiteApp, TITLE};
use nord_lite::bar::{window_size, MIN_W, START_W};
use nord_lite::cli::Cli;
use nord_lite::{audio_check, bench};

fn fail<T>(message: String) -> T {
    eprintln!("nd-matrix-1-lite: {message}");
    std::process::exit(2);
}

fn main() -> eframe::Result<()> {
    let argv: Vec<String> = std::env::args().collect();
    let cli = Cli::parse(argv.iter().skip(1).cloned()).unwrap_or_else(fail);
    if let Some(path) = &cli.bench_load {
        match bench::run(path) {
            Ok(report) => println!("{report}"),
            Err(e) => fail(e),
        }
        return Ok(());
    }
    if let Some(device) = &cli.audio_check {
        let device = Some(device.as_str()).filter(|d| !d.is_empty());
        audio_check::run(device).unwrap_or_else(fail);
        return Ok(());
    }
    // Before anything large is loaded, so piano samples are never swapped out (Linux).
    eprintln!(
        "[Audio] {}",
        nord_gui::audio::memory::lock_memory().summary()
    );
    // Same start as the full application: the saved OS update file, engine and precision choice.
    nord_core::user_config::apply_saved_default();
    let firmware = FirmwareOptions::from_args(&argv).unwrap_or_else(fail);
    let engine = nord_core::engine_select::startup("nd-matrix-1-lite", &argv);
    let _ = nord_core::precision::apply_startup("nd-matrix-1-lite", &argv, engine);

    let mut viewport = egui::ViewportBuilder::default()
        .with_decorations(false)
        .with_transparent(true)
        .with_inner_size(window_size(START_W))
        .with_min_inner_size(window_size(MIN_W))
        .with_title(TITLE);
    if cli.screenshot.is_some() {
        viewport = viewport
            .with_position([-32000.0, -32000.0])
            .with_active(false)
            .with_taskbar(false);
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(60));
            fail::<()>("screenshot timed out after 60 s".to_string());
        });
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: cli.screenshot.is_none(),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(LiteApp::new(cc, cli, firmware)))),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_start_window_shows_the_whole_panel_on_a_small_screen() {
        use nord_lite::{bar, layout};
        let [w, h] = bar::window_size(bar::START_W);
        assert!(w <= 1366.0 && h <= 728.0, "{w} x {h}");
        let panel = (h - bar::HEIGHT) * layout::LITE_W / layout::lite_h();
        assert!((panel - w).abs() < 0.5);
    }
}
