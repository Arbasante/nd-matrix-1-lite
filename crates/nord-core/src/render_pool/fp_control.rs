//! The floating point mode of a thread, copied from the audio thread to the render workers.
//!
//! The plugin wrapper turns on "flush denormals to zero" for the audio thread only. A worker in
//! another mode would compute other bits in decaying tails, and slower. On other processors than
//! x86-64 and AArch64 nothing is copied.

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
}
