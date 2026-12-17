//! Clean-room RIFF/WAVE reader for SFZ instruments: 8/16/24/32-bit integer PCM and 32/64-bit IEEE
//! float, plain or `WAVE_FORMAT_EXTENSIBLE` (as written by DAW renders), each channel kept apart.

/// `WAVE_FORMAT_PCM`, `WAVE_FORMAT_IEEE_FLOAT` and `WAVE_FORMAT_EXTENSIBLE`.
/// VERIFIED: Microsoft `mmreg.h` format tags; the extensible sub-format GUID starts with the plain
/// tag (`KSDATAFORMAT_SUBTYPE_PCM` / `_IEEE_FLOAT`), checked by `extensible_reads_its_sub_format`.
const PCM: u16 = 1;
const FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xFFFE;

/// A decoded WAV file: its rate and one buffer per channel.
#[derive(Debug, Clone, PartialEq)]
pub struct Wav {
    pub sample_rate: f32,
    pub channels: Vec<Vec<f32>>,
}

impl Wav {
    /// The left channel and, for two or more channels, the right one (others are dropped).
    pub fn into_stereo(mut self) -> (f32, Vec<f32>, Option<Vec<f32>>) {
        let right = (self.channels.len() > 1).then(|| self.channels.swap_remove(1));
        let left = self.channels.swap_remove(0);
        (self.sample_rate, left, right)
    }

    /// All channels averaged into one, clamped to `[-1, 1]`.
    pub fn into_mono(self) -> (f32, Vec<f32>) {
        let n = self.channels.len() as f32;
        let frames = self.channels[0].len();
        let mono = (0..frames)
            .map(|i| (self.channels.iter().map(|c| c[i]).sum::<f32>() / n).clamp(-1.0, 1.0))
            .collect();
        (self.sample_rate, mono)
    }
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn sample(format: u16, bits: u16, b: &[u8]) -> Option<f32> {
    Some(match (format, bits) {
        (PCM, 8) => (f32::from(b[0]) - 128.0) / 128.0,
        (PCM, 16) => f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0,
        (PCM, 24) => {
            let raw = i32::from(b[0]) | (i32::from(b[1]) << 8) | (i32::from(b[2] as i8) << 16);
            raw as f32 / 8_388_608.0
        }
        (PCM, 32) => {
            (f64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]])) / 2_147_483_648.0) as f32
        }
        (FLOAT, 32) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        (FLOAT, 64) => f64::from_le_bytes(b[..8].try_into().ok()?) as f32,
        _ => return None,
    })
}

/// Decodes `bytes`; an error names what is wrong or not supported.
pub fn decode(bytes: &[u8]) -> Result<Wav, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("invalid RIFF/WAVE header".to_string());
    }
    let (mut format, mut channels, mut rate, mut bits) = (0u16, 0usize, 0u32, 0u16);
    let mut data: Option<&[u8]> = None;
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let start = pos + 8;
        let chunk = &bytes[start..start.saturating_add(size).min(bytes.len())];
        if id == b"fmt " && chunk.len() >= 16 {
            format = u16_at(chunk, 0);
            channels = usize::from(u16_at(chunk, 2));
            rate = u32::from_le_bytes(chunk[4..8].try_into().unwrap());
            bits = u16_at(chunk, 14);
            if format == EXTENSIBLE && chunk.len() >= 26 {
                format = u16_at(chunk, 24);
            }
        } else if id == b"data" {
            data = Some(chunk);
        }
        pos = start.saturating_add(size + (size & 1));
    }
    let data = data.ok_or_else(|| "WAV missing data chunk".to_string())?;
    if channels == 0 || rate == 0 {
        return Err("WAV missing valid fmt chunk".to_string());
    }
    let width = usize::from(bits / 8);
    if width == 0 || sample(format, bits, &[0; 8]).is_none() {
        return Err(format!("unsupported WAV format tag {format} / {bits}-bit"));
    }
    let frame = width * channels;
    let frames = data.len() / frame;
    let mut out = vec![Vec::with_capacity(frames); channels];
    for f in data.chunks_exact(frame) {
        for (c, buf) in out.iter_mut().enumerate() {
            let s = sample(format, bits, &f[c * width..(c + 1) * width]).unwrap_or(0.0);
            buf.push(s);
        }
    }
    Ok(Wav {
        sample_rate: rate as f32,
        channels: out,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A WAV of `frames` (one entry per channel each), `bits` wide, tag `format`; `extensible`
    /// writes the 40-byte fmt chunk of `WAVE_FORMAT_EXTENSIBLE` with `format` as its sub-format.
    pub(crate) fn wav(format: u16, bits: u16, frames: &[Vec<f64>], extensible: bool) -> Vec<u8> {
        let ch = frames[0].len() as u16;
        let width = usize::from(bits / 8);
        let mut data = Vec::new();
        for f in frames {
            for &v in f {
                match (format, bits) {
                    (PCM, 16) => data.extend_from_slice(&((v * 32_767.0) as i16).to_le_bytes()),
                    (PCM, 24) => {
                        data.extend_from_slice(&((v * 8_388_607.0) as i32).to_le_bytes()[..3])
                    }
                    (PCM, 32) => {
                        data.extend_from_slice(&((v * 2_147_483_647.0) as i32).to_le_bytes())
                    }
                    (FLOAT, 32) => data.extend_from_slice(&(v as f32).to_le_bytes()),
                    (FLOAT, 64) => data.extend_from_slice(&v.to_le_bytes()),
                    _ => data.extend(std::iter::repeat_n(0, width)),
                }
            }
        }
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&(if extensible { EXTENSIBLE } else { format }).to_le_bytes());
        fmt.extend_from_slice(&ch.to_le_bytes());
        fmt.extend_from_slice(&48_000u32.to_le_bytes());
        fmt.extend_from_slice(&(48_000 * u32::from(ch) * u32::from(bits / 8)).to_le_bytes());
        fmt.extend_from_slice(&(ch * bits / 8).to_le_bytes());
        fmt.extend_from_slice(&bits.to_le_bytes());
        if extensible {
            fmt.extend_from_slice(&22u16.to_le_bytes());
            fmt.extend_from_slice(&bits.to_le_bytes());
            fmt.extend_from_slice(&3u32.to_le_bytes());
            fmt.extend_from_slice(&format.to_le_bytes());
            fmt.extend_from_slice(&[0; 14]);
        }
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&((4 + 8 + fmt.len() + 8 + data.len()) as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
        out.extend_from_slice(&fmt);
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    #[test]
    fn stereo_keeps_both_channels_in_every_depth() {
        let frames = vec![vec![0.5, -0.25], vec![-0.5, 0.75]];
        for (format, bits) in [(PCM, 16), (PCM, 24), (PCM, 32), (FLOAT, 32), (FLOAT, 64)] {
            let (rate, l, r) = decode(&wav(format, bits, &frames, false))
                .unwrap()
                .into_stereo();
            let r = r.expect("a right channel");
            assert_eq!(rate, 48_000.0);
            for (got, want) in [(l[0], 0.5), (l[1], -0.5), (r[0], -0.25), (r[1], 0.75)] {
                assert!(
                    (got - want).abs() < 1e-3,
                    "{format}/{bits}: {got} vs {want}"
                );
            }
        }
    }

    #[test]
    fn extensible_reads_its_sub_format() {
        let frames = vec![vec![0.5, 0.25]];
        for (format, bits) in [(PCM, 24), (FLOAT, 32)] {
            let (_, l, r) = decode(&wav(format, bits, &frames, true))
                .unwrap()
                .into_stereo();
            assert!((l[0] - 0.5).abs() < 1e-3 && (r.unwrap()[0] - 0.25).abs() < 1e-3);
        }
    }

    #[test]
    fn mono_has_no_right_and_averages_when_asked() {
        let (_, l, r) = decode(&wav(PCM, 16, &[vec![0.5]], false))
            .unwrap()
            .into_stereo();
        assert!(r.is_none() && (l[0] - 0.5).abs() < 1e-3);
        let (_, m) = decode(&wav(PCM, 16, &[vec![0.5, -0.5]], false))
            .unwrap()
            .into_mono();
        assert!(m[0].abs() < 1e-3);
    }

    #[test]
    fn broken_or_unknown_files_are_refused() {
        assert!(decode(b"not a wav").is_err());
        assert!(decode(&wav(7, 8, &[vec![0.0]], false)).is_err(), "mu-law");
        let mut no_data = wav(PCM, 16, &[vec![0.0]], false);
        no_data.truncate(36);
        assert!(decode(&no_data).is_err());
    }
}
