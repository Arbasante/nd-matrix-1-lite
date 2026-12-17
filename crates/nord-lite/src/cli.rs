//! Command line of `nd-matrix-1-lite`.

use crate::tabs::Tab;
use std::path::PathBuf;

#[derive(Debug, Default, PartialEq)]
pub struct Cli {
    /// `.ns4b`, folder or `.npno` to open (also as a bare argument).
    pub source: Option<PathBuf>,
    /// `--piano TEXT`, once per channel: text a piano title must contain to be loaded at start.
    pub pianos: Vec<String>,
    /// `--patch FILE NAME`, any number of times: an organ or synth preset, sample or program to
    /// load at start, by its file name (`Gospel.ns4o`).
    pub patches: Vec<String>,
    /// `--tab effects|piano|organ|synth`: the tab that is open at start.
    pub tab: Option<Tab>,
    /// `--screenshot FILE`: save one picture of the window and quit.
    pub screenshot: Option<PathBuf>,
    /// `--list`: start with the piano list of channel 1 open.
    pub list: bool,
    /// `--setup`: start with the MIDI and audio window open.
    pub setup: bool,
    /// `--audio-check TEXT`: list the audio outputs, run the one whose name contains TEXT (empty:
    /// none) silently in every mode, and quit.
    pub audio_check: Option<String>,
    /// `--bench-load FILE`: print load times of a `.npno` and quit.
    pub bench_load: Option<PathBuf>,
}

impl Cli {
    /// Parses the arguments after the program name. Unknown flags are left to the shared engine
    /// options; a flag without its value is an error.
    pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Self, String> {
        let mut out = Self::default();
        let mut it = args.into_iter();
        while let Some(arg) = it.next() {
            let mut value = || it.next().ok_or(format!("{arg} needs a value"));
            match arg.as_str() {
                "--source" => out.source = Some(value()?.into()),
                "--piano" => out.pianos.push(value()?),
                "--patch" => out.patches.push(value()?),
                "--tab" => {
                    let name = value()?;
                    let tab = match name.as_str() {
                        "effects" => Tab::Effects,
                        "piano" => Tab::Piano,
                        "organ" => Tab::Organ,
                        "synth" => Tab::Synth,
                        _ => return Err(format!("unknown tab {name}")),
                    };
                    out.tab = Some(tab);
                }
                "--screenshot" => out.screenshot = Some(value()?.into()),
                "--bench-load" => out.bench_load = Some(value()?.into()),
                "--audio-check" => out.audio_check = Some(value()?),
                "--list" => out.list = true,
                "--setup" => out.setup = true,
                a if !a.starts_with('-') && out.source.is_none() => {
                    let path = PathBuf::from(a);
                    if path.exists() {
                        out.source = Some(path);
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, String> {
        Cli::parse(args.iter().map(ToString::to_string))
    }

    #[test]
    fn flags_and_values() {
        let c = parse(&[
            "--source", "x", "--piano", "Grand", "--piano", "EP", "--list",
        ])
        .expect("cli");
        assert_eq!(c.source, Some("x".into()));
        assert_eq!(c.pianos, ["Grand", "EP"]);
        assert!(parse(&["--setup"]).expect("cli").setup);
        assert!(c.list && !c.setup && c.screenshot.is_none() && c.bench_load.is_none());
        assert!(parse(&["--screenshot"]).is_err());
        let c = parse(&["--patch", "A.ns4o", "--tab", "organ"]).expect("cli");
        assert_eq!(
            (c.patches, c.tab),
            (vec!["A.ns4o".into()], Some(Tab::Organ))
        );
        assert!(parse(&["--tab", "drums"]).is_err());
    }

    #[test]
    fn a_bare_argument_is_a_source_only_when_it_exists() {
        let here = env!("CARGO_MANIFEST_DIR");
        assert_eq!(parse(&[here]).expect("cli").source, Some(here.into()));
        let other = parse(&["--engine", "hle-no-such-file"]).expect("cli");
        assert_eq!(other, Cli::default());
    }
}
