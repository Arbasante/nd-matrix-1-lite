# Linux: release profile and memory locking

Checked: 2026-12-17.
Sources: `crates/nord-core/tests/golden_render.rs` (5 segments, SHA-256 per segment), Fedora 44,
kernel 7.2.15 (`PREEMPT_DYNAMIC`, `HZ=1000`), PipeWire 1.6.11, Intel Core i5-10500T (6 cores, 12
threads, AVX2), rustc 1.99.1.
Question: Does whole-program optimization (and building for the host CPU) make the engine faster
on Linux without changing a single output sample? Does the standalone keep its memory in RAM?

## Render time and output bits

Command: `NS4_GOLDEN_PRINT=1 cargo test --release -p nord-core --test golden_render`, three runs
after a warm-up build, time as reported by the test harness ("finished in").

| Build | Runs (s) | Mean (s) | vs. before | `GOLDEN whole` |
|---|---|---|---|---|
| Before (default release: thin local LTO, 16 codegen units) | 3.08, 2.94, 2.91 | 2.98 | 1.00x | `497471535b517709…e160410` |
| `lto = "fat"`, `codegen-units = 1` | 2.47, 2.47, 2.47 | 2.47 | 1.21x | `497471535b517709…e160410` |
| as above + `RUSTFLAGS="-C target-cpu=native"` | 2.38, 2.42, 2.39 | 2.40 | 1.24x | `497471535b517709…e160410` |

All three builds give the same five segment hashes (byte-identical audio):

```
GOLDEN engine 480000 0.888116 0.201167 a0921d47792131ba57f1e56099a56f9238003b4de74020a73bc1a0dce76ea2ae
GOLDEN synth  768000 0.377474 0.134956 2b93691b4285f4a9b6b8ee4cac6b4eac2d9776ca186c420c07681ba6aaa8b512
GOLDEN organ   96000 0.773433 0.196090 0fe10c40c9498bf768da7c6f2198c104207fabae05567138d3fd3fed2ceafd28
GOLDEN piano   96000 0.390195 0.140492 2d90fde9b2f49df0f28a5ff2660c388e48ca86b1d175b4893e6a127b0325cdb2
GOLDEN fx     800000 0.996211 0.226648 0a422eee045aa46e8ffcc5006d192ef816ecab929291a67d870f183dc5f96a28
```

The Linux hashes differ from the Windows-recorded exact goldens (platform `libm`, as the test's
docs say); the fingerprints (peak, RMS) pass on all three builds.

Why bits do not move: Rust does not enable fast-math, so LLVM may not reassociate or contract
(`a*b+c` into FMA) float operations; inlining and vectorization across crates keep IEEE results.

Cost: a cold `cargo test --release -p nord-core` build went from 1 m 57 s to 4 m 25 s.

## Decision taken

- `[profile.release] lto = "fat"`, `codegen-units = 1` in the workspace `Cargo.toml` (all
  platforms, program and plugins).
- `target-cpu=native` is **not** set in the repository: the binary would crash on CPUs without the
  host's instructions (released packages must run anywhere x86-64). For a build that only runs on
  the computer that made it:
  `RUSTFLAGS="-C target-cpu=native" cargo build --release -p nord-lite`.

## Memory locking

`nord_gui::audio::memory::lock_memory` (called once at start by `nd-matrix-1-lite`, never by the
plugin): `mlockall(MCL_CURRENT | MCL_FUTURE | MCL_ONFAULT)` when `RLIMIT_MEMLOCK` is unlimited,
which `packaging/linux/95-nd-matrix-1-lite.conf` grants to the group `audio`. Pages are locked once
touched, so piano samples are never swapped out and read back during a block. With a finite limit
nothing is done, because `MCL_FUTURE` would make allocations beyond the limit fail. The result is
printed at start (`[Audio] memory: ...`).

## MIDI input thread

`midir` receives notes on its own ALSA sequencer thread at normal priority; under desktop load a
note could wait a scheduler slice. `io.rs` now calls `priority::boost_once` in the input callback
(Linux only): the thread joins `SCHED_FIFO` at the first message, one system call, never again.
Test: `audio::priority::tests::a_thread_is_raised_only_on_the_first_call`.

## Live check (2026-12-18, release build, JACK through PipeWire 1.6.11)

`target/release/nd-matrix-1-lite`, idle panel, no notes played, `jack.conf.d` rule
`node.latency = "64/48000"`:

| What | Seen |
|---|---|
| Start log | `[Audio] memory: locked in RAM`, `[Audio] Jack: JACK, 48000 Hz, 32 bit float, buffer 64` |
| `/proc/<pid>/status` | `VmLck` 2.68 GB of mappings locked on fault, `VmRSS` 864 MB |
| Threads (`ps -L -o cls,rtprio`) | `ns4-render-1..3` FIFO 70, JACK `data-loop.0` FIFO 55 |
| `pw-top` | quantum 64 @ 48 kHz, busy 0.21–0.26 of the 1.33 ms cycle, ERR 1 at start, +0 over 30 s |

Not covered: a load test with notes held (needs a MIDI keyboard), and a run on another machine.

## Implications

- About 17 % less CPU time per rendered block on the reference machine, identical sound: more
  headroom at small JACK / PipeWire buffers.
- Locked memory cannot be swapped: a very large set of pianos on a machine with little RAM meets the
  OOM killer instead of swap. Acceptable for a live instrument; revisit if users report it.

## Follow-ups

- Measure the live xrun count (MIDI / AUDIO window meter) at a 64-frame JACK buffer before and
  after on the same machine.
- Possibly make JACK the first-run default on Linux when `libjack` (PipeWire) answers.
