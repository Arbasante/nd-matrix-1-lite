//! The floating point mode of a thread, copied from the audio thread to the render workers.
//!
//! The plugin wrapper turns on "flush denormals to zero" for the audio thread only; the standalone
//! callback does it with [`flush_denormals`]. A worker in another mode would compute other bits in
//! decaying tails, and slower. On other processors than x86-64 and AArch64 nothing is copied.
//!
//! Without flushing, effect tails fed silence (a channel whose FX send was switched off) decay into
//! denormals and stay there: each one costs the processor up to a hundred times a normal number.
//! Live, 0.2.4 standalone: `load 300%`, every block late, MXCSR `0x1FB7` (no FTZ/DAZ, the denormal
//! flag set); setting FTZ and DAZ on the running audio thread brought the block back from over
//! 16 ms to 1.6 ms of its 5.33 ms (`docs/research/linux-release-profile.md`).

/// Control bits of the processor's floating point register.
pub(super) type Mode = u64;

/// MXCSR without its six sticky exception flags (bits 0..5), which are results, not settings.
///
/// VERIFIED: bit layout from the Intel SDM vol. 1, 10.2.3; checked by
/// `tests::a_mode_travels_to_another_thread` (bit 15 flushes a denormal product).
#[cfg(target_arch = "x86_64")]
const CONTROL: u32 = 0xFFC0;

/// Mode of the calling thread.
#[cfg(target_arch = "x86_64")]
pub(super) fn get() -> Mode {
    let mut csr = 0u32;
    // SAFETY: stores the register to a local `u32`.
    unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &mut csr, options(nostack)) };
    u64::from(csr & CONTROL)
}

/// Sets the mode of the calling thread to one [`get`] returned.
#[cfg(target_arch = "x86_64")]
pub(super) fn set(mode: Mode) {
    if mode == get() {
        return;
    }
    let csr = mode as u32 & CONTROL;
    // SAFETY: loads a value read from the same register; reserved bits are masked out.
    unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &csr, options(nostack, readonly)) };
}

/// Mode of the calling thread.
#[cfg(target_arch = "aarch64")]
pub(super) fn get() -> Mode {
    let fpcr: u64;
    // SAFETY: reads the control register.
    unsafe { std::arch::asm!("mrs {}, fpcr", out(reg) fpcr, options(nomem, nostack)) };
    fpcr
}

/// Sets the mode of the calling thread to one [`get`] returned.
#[cfg(target_arch = "aarch64")]
pub(super) fn set(mode: Mode) {
    if mode != get() {
        // SAFETY: writes a value read from the same register.
        unsafe { std::arch::asm!("msr fpcr, {}", in(reg) mode, options(nomem, nostack)) };
    }
}

/// Bits that flush denormal results and inputs to zero. VERIFIED: x86-64 FTZ (bit 15) and DAZ
/// (bit 6), Intel SDM vol. 1, 10.2.3; AArch64 FPCR.FZ (bit 24), Arm ARM C5.2.8; checked by
/// `tests::flushing_turns_a_denormal_product_into_zero`.
#[cfg(target_arch = "x86_64")]
const FLUSH_BITS: Mode = 1 << 15 | 1 << 6;
#[cfg(target_arch = "aarch64")]
const FLUSH_BITS: Mode = 1 << 24;
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const FLUSH_BITS: Mode = 0;

/// Turns on "flush denormals to zero" for the calling thread; the render workers follow it at
/// their next job. Two register accesses when it is on already: cheap enough for every block.
pub fn flush_denormals() {
    set(get() | FLUSH_BITS);
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
pub(super) fn get() -> Mode {
    0
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
pub(super) fn set(_mode: Mode) {}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flush-to-zero bit of the control register.
    #[cfg(target_arch = "x86_64")]
    const FLUSH: Mode = 1 << 15;
    #[cfg(target_arch = "aarch64")]
    const FLUSH: Mode = 1 << 24;

    /// A denormal product. Not inlined, so it stays between the mode changes around the call (a
    /// layer render is an indirect call for the same reason).
    #[inline(never)]
    fn denormal() -> f32 {
        use std::hint::black_box;
        black_box(black_box(1.0e-30f32) * black_box(1.0e-10f32))
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    #[test]
    fn a_mode_travels_to_another_thread() {
        let normal = get();
        assert!(denormal() > 0.0, "the default mode keeps denormals");
        let flushed = std::thread::spawn(move || {
            set(normal | FLUSH);
            assert_eq!(get(), normal | FLUSH);
            let out = denormal();
            set(normal);
            (out, denormal())
        })
        .join()
        .unwrap();
        assert_eq!(flushed.0, 0.0);
        assert!(flushed.1 > 0.0, "the mode is restored");
        assert_eq!(get(), normal, "this thread is untouched");
    }

    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    #[test]
    fn flushing_turns_a_denormal_product_into_zero() {
        let (out, mode) = std::thread::spawn(|| {
            assert!(denormal() > 0.0);
            flush_denormals();
            flush_denormals();
            (denormal(), get())
        })
        .join()
        .unwrap();
        assert_eq!(out, 0.0);
        assert_eq!(mode & FLUSH_BITS, FLUSH_BITS);
    }
}
