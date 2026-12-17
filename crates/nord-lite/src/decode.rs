//! Fast `CNSP` stroke decoder: same samples as `nord_core::cbin::decode_npno_stroke`, written
//! straight into the buffer the engine plays from.
//!
//! The reference decoder builds one `i64` vector per page and per stroke and converts and copies it
//! twice. This one sizes the stroke from the page headers, decodes into a reused `i32` page and
//! converts it in place. Format: `docs/research/nsmp4-and-npno-cnsp-codec.md`; every constant here
//! restates the reference decoder and is VERIFIED against it by `matches_the_reference_decoder`
//! and, on real files, by `nd-matrix-1-lite --bench-load` (see `bench.rs`).

use nord_core::cbin::NpnoStroke;
use nord_core::piano::pcm::{PianoPcm, Tap};
use std::sync::Arc;

/// Bytes of one page and channel, its first two being the page header.
const PAGE: usize = 1022;
/// Frames at the head of each later page that repeat the tail of the page before.
const OVERLAP: usize = 64;

/// A sample type the decoder writes.
trait Out: Tap + Default {
    fn from_y(y: i32) -> Self;
}

impl Out for i16 {
    #[inline(always)]
    fn from_y(y: i32) -> Self {
        y as i16
    }
}

impl Out for f32 {
    #[inline(always)]
    fn from_y(y: i32) -> Self {
        y as f32 / 8192.0
    }
}

/// Buffers a decoding thread reuses between strokes.
#[derive(Default)]
pub struct Scratch {
    page: [Vec<i32>; 2],
}

/// Bytes the pages of `s` take in the file.
pub fn stroke_bytes(s: &NpnoStroke) -> usize {
    usize::from(s.npages) * PAGE * usize::from(s.channels)
}

/// Predictor order, residual width and frames of the page with second header byte `b1`.
fn page_info(b1: u8, ch: usize) -> Result<(u8, u32, usize), String> {
    let (order, bits) = (b1 >> 5, u32::from(b1 & 0x0F));
    if order > 4 || bits == 0 {
        return Err(format!("invalid .npno page header byte 0x{b1:02x}"));
    }
    Ok((order, bits, (PAGE * ch - 2) * 8 / ch / bits as usize))
}

/// Residual reader: `bits` wide two's complement values, low bits first in big-endian words.
struct Residuals<'a> {
    words: std::slice::Iter<'a, [u8; 2]>,
    buf: u64,
    have: u32,
    bits: u32,
}

impl Residuals<'_> {
    #[inline(always)]
    fn next(&mut self) -> i32 {
        if self.have < self.bits {
            // At most 15 bits are left, so one word is always enough (`bits <= 15`).
            let w = self
                .words
                .next()
                .map_or(0, |w| (w[0] as u64) << 8 | w[1] as u64);
            self.buf |= w << self.have;
            self.have += 16;
        }
        let shift = 32 - self.bits;
        let v = ((self.buf as u32) << shift) as i32 >> shift;
        self.buf >>= self.bits;
        self.have -= self.bits;
        v
    }
}

/// Next sample of the order `O` fixed predictor over `h` (oldest first) plus the residual.
#[inline(always)]
fn step<const O: u8>(h: &mut [i32; 4], residual: i32) -> i32 {
    let m = i32::wrapping_mul;
    let p = match O {
        0 => 0,
        1 => h[3],
        2 => m(2, h[3]).wrapping_sub(h[2]),
        3 => m(3, h[3].wrapping_sub(h[2])).wrapping_add(h[1]),
        _ => m(4, h[3].wrapping_add(h[1]))
            .wrapping_sub(m(6, h[2]))
            .wrapping_sub(h[0]),
    };
    let y = p.wrapping_add(residual);
    *h = [h[1], h[2], h[3], y];
    y
}

fn page_frames<const O: u8>(r: &mut Residuals, h: &mut [[i32; 4]; 2], page: &mut [Vec<i32>; 2]) {
    let [left, right] = page;
    if right.is_empty() {
        for y in left.iter_mut() {
            *y = step::<O>(&mut h[0], r.next());
        }
    } else {
        for (l, rt) in left.iter_mut().zip(right.iter_mut()) {
            *l = step::<O>(&mut h[0], r.next());
            *rt = step::<O>(&mut h[1], r.next());
        }
    }
}

fn silence<S: Out>(n: usize) -> Arc<[S]> {
    std::iter::repeat_n(S::default(), n).collect()
}

/// Decodes the stroke `s` from its own page bytes `data` ([`stroke_bytes`] long): to 16 bit, or to
/// `f32` in the odd case that a sample does not fit.
pub fn decode_stroke(
    s: &NpnoStroke,
    data: &[u8],
    scratch: &mut Scratch,
) -> Result<(PianoPcm, Option<PianoPcm>), String> {
    if let Some((l, r)) = decode_to::<i16>(s, data, scratch)? {
        return Ok((l.into(), r.map(Into::into)));
    }
    match decode_to::<f32>(s, data, scratch)? {
        Some((l, r)) => Ok((l.into(), r.map(Into::into))),
        None => Err("a sample of the piano is out of range".to_string()),
    }
}

type Channels<S> = (Arc<[S]>, Option<Arc<[S]>>);

/// The stroke as `S`; `None` when a sample does not survive the conversion.
fn decode_to<S: Out>(
    s: &NpnoStroke,
    data: &[u8],
    scratch: &mut Scratch,
) -> Result<Option<Channels<S>>, String> {
    let ch = usize::from(s.channels);
    if !(1..=2).contains(&ch) {
        return Err(format!("unsupported .npno channel count {ch}"));
    }
    if data.len() != stroke_bytes(s) {
        return Err("npno stroke truncated".to_string());
    }
    let mut len = 0;
    for (i, page) in data.chunks_exact(PAGE * ch).enumerate() {
        let n = page_info(page[1], ch)?.2;
        len += if i == 0 { n } else { n - OVERLAP };
    }
    if s.total_frames > 0 {
        len = len.min(s.total_frames);
    }
    let mut exact = true;
    let mut left = silence::<S>(len);
    let mut right = (ch == 2).then(|| silence::<S>(len));
    let mut out = [
        Arc::get_mut(&mut left),
        right.as_mut().and_then(Arc::get_mut),
    ];

    let mut hist = [s.init_left.map(i32::from), s.init_right.map(i32::from)];
    let mut at = 0;
    for (i, page) in data.chunks_exact(PAGE * ch).enumerate() {
        let (order, bits, n) = page_info(page[1], ch)?;
        scratch.page[0].resize(n, 0);
        scratch.page[1].resize(if ch == 2 { n } else { 0 }, 0);
        let mut r = Residuals {
            words: page[2..].as_chunks::<2>().0.iter(),
            buf: 0,
            have: 0,
            bits,
        };
        match order {
            0 => page_frames::<0>(&mut r, &mut hist, &mut scratch.page),
            1 => page_frames::<1>(&mut r, &mut hist, &mut scratch.page),
            2 => page_frames::<2>(&mut r, &mut hist, &mut scratch.page),
            3 => page_frames::<3>(&mut r, &mut hist, &mut scratch.page),
            _ => page_frames::<4>(&mut r, &mut hist, &mut scratch.page),
        }
        let skip = if i == 0 { 0 } else { OVERLAP };
        let take = (n - skip).min(len - at);
        for c in 0..ch {
            let page = &scratch.page[c];
            if let Some(out) = out[c].as_deref_mut() {
                for (o, &y) in out[at..at + take].iter_mut().zip(&page[skip..]) {
                    *o = S::from_y(y);
                    exact &= o.y() == y;
                }
            }
            // The next page starts over from the four samples before the overlap.
            let tail = n - OVERLAP;
            hist[c].copy_from_slice(&page[tail - 4..tail]);
        }
        at += take;
    }
    Ok(exact.then_some((left, right)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{npno, StrokeSpec};
    use nord_core::cbin::{decode_npno_stroke, NpnoInstrument};

    #[test]
    fn matches_the_reference_decoder() {
        let mut specs = Vec::new();
        for order in 0..=4 {
            for (bits, total) in [(13, 0), (14, 1500), (15, 1), (13, 1_000_000)] {
                specs.push(StrokeSpec {
                    order,
                    bits,
                    pages: 3,
                    total_frames: total,
                    ..StrokeSpec::default()
                });
            }
        }
        for channels in [1, 2] {
            let bytes = npno("Test", 0, channels, &specs);
            let inst = NpnoInstrument::parse(&bytes).expect("parse");
            assert_eq!(inst.strokes.len(), specs.len());
            let mut scratch = Scratch::default();
            for (i, s) in inst.strokes.iter().enumerate() {
                let data = &bytes[s.data_offset..s.data_offset + stroke_bytes(s)];
                let (l, r) = decode_stroke(s, data, &mut scratch).expect("fast");
                let (rl, rr) = decode_npno_stroke(s, &bytes).expect("reference");
                assert!(matches!(l, PianoPcm::Int16(_)));
                assert!(l.iter().any(|x| x.abs() > 0.01) || l.len() < 10);
                assert_eq!(l, PianoPcm::from(rl), "left {i}");
                assert_eq!(r, rr.map(PianoPcm::from), "right {i}");
            }
        }
    }

    #[test]
    fn samples_beyond_16_bit_are_kept_as_float() {
        let spec = StrokeSpec {
            order: 1,
            ..StrokeSpec::default()
        };
        let mut bytes = npno("Loud", 0, 1, &[spec]);
        let inst = NpnoInstrument::parse(&bytes).expect("parse");
        let s = &inst.strokes[0];
        let range = s.data_offset..s.data_offset + stroke_bytes(s);
        // Integrated once more than it was written: the tone swings far past 16 bit.
        for page in bytes[range.clone()].as_chunks_mut::<PAGE>().0 {
            page[1] = 2 << 5 | (page[1] & 0x0F);
        }
        let (l, _) = decode_stroke(s, &bytes[range], &mut Scratch::default()).expect("fast");
        assert!(matches!(l, PianoPcm::Float(_)));
        assert!(l.iter().any(|x| x.abs() > 4.0));
        let (want, _) = decode_npno_stroke(s, &bytes).expect("reference");
        assert_eq!(l, PianoPcm::from(want));
    }

    #[test]
    fn bad_headers_and_short_data_are_errors() {
        let mut bytes = npno("Test", 0, 1, &[StrokeSpec::default()]);
        let inst = NpnoInstrument::parse(&bytes).expect("parse");
        let s = &inst.strokes[0];
        let range = s.data_offset..s.data_offset + stroke_bytes(s);
        let mut scratch = Scratch::default();
        assert!(decode_stroke(s, &bytes[range.start..range.end - 1], &mut scratch).is_err());
        bytes[range.start + 1] = 0xA0; // order 5, width 0
        assert!(decode_stroke(s, &bytes[range], &mut scratch).is_err());
    }
}
