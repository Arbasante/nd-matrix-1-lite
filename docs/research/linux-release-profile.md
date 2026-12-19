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

## JACK buffer chosen in the program

`cpal`'s JACK host keeps its client private, so the buffer was the server's: PipeWire runs JACK
clients at 1024 frames (21 ms) unless something asks for less. `audio/output/jack.rs` is a JACK
client of its own that calls `jack_set_buffer_size` with the size chosen in MIDI / AUDIO (64 to
4096 frames; no choice = 256). PipeWire's JACK library turns that into `node.force-quantum` of the
program's node. Checked 2026-12-18: choosing 128 put the graph (program and USB interface) at
quantum 128 in `pw-top`. Tests: `audio::output::jack::tests`,
`worker::tests::jack_without_a_choice_asks_for_the_standard_buffer_and_keeps_a_choice`.

## Where the glitches come from: CPU, not the buffer

Reported by the player at 64 frames: `late 24/184209  worst 51.54/1.33 ms  load 35%`. Mean load is
low, yet one block took 51.5 ms. A 3-minute load test (`aplaymidi` of 5-10 note chords every
70-180 ms, damper pedal held 1.8 s of every 2, output disconnected) needed about 1.5x the cycle at
every buffer:

| JACK buffer | busy / cycle (`pw-top` B/Q, typical) | xruns in 3 min |
|---|---|---|
| 64 | 1.56-1.61 | 109 202 |
| 128 | 1.46-1.70 | 50 600 |
| 256 | 1.45-1.52 | 25 108 |

A larger buffer only spreads the same deficit over fewer cycles. The 51 ms block fits the kernel's
fair server (Linux 6.12+): when real-time threads keep a core for about a second, normal tasks get
50 ms of it, and the audio thread waits that long (ASSUMED from the 50 ms default of
`/sys/kernel/debug/sched/fair_server`; not readable without root here).

Offline, same release profile, `nord_core::bench` (128-frame blocks, 2.67 ms deadline), load as
CPU time / deadline, audio hash identical with 1 and 4 threads:

| Scenario | 1 thread | 4 threads (`RenderPool`) |
|---|---|---|
| typical (Scene I, 10 keys) | 124.6 % | 48.3 % |
| piano-poly (Piano A, 64 voices, pedal) | 147.0 % | 108.6 % |
| piano-rack (8 channels, every voice) | 837.6 % | 209.2 % |
| piano-hifi | 1710.0 % | 146.6 % |
| worst | 431.0 % | 143.2 % |

The pool splits work by layer, so one piano with every voice sounding stays on one thread: about
0.5 us of CPU per voice and sample. That is the bottleneck to work on (profile the voice and its
FX; render voices of one layer in parallel and sum them in a fixed order so the bits stay the same).

## The voices of one piano over the pool (high-fidelity engine)

`engine/piano_rack/mod.rs` `render_voices` runs before the channel pass: every high-fidelity
piano of a playing channel hands out its sounding voices in groups of 8
(`PianoLayer::voice_work`, `piano/hifi/voices.rs`); the pool renders the groups, each voice into a
buffer of its own, and the channel pass adds the buffers in voice order. Same additions in the same
order as before, so the bits do not change: `piano::hifi::voices::tests` renders the groups
backwards and compares with the layer alone; `engine::piano_rack::tests::
the_voices_of_one_pedalled_piano_spread_over_the_pool_with_the_same_bits` compares the pooled rack
with frame-by-frame rendering (50 notes, pedal down, 4 threads).

Measured 2026-12-18 (release profile, 4 threads, one channel with the pedal down and 64 voices,
`bench_piano_poly::piano_rack_engine` with the other seven channels emptied; 2000 timed blocks,
three alternating runs; the player's ND Matrix was open meanwhile at about 1.8 cores, so absolute
numbers carry that noise). Load = block time / deadline; output hash identical before and after
at every size:

| Buffer | Before: mean / p99 / max | After: mean / p99 / max |
|---|---|---|
| 256 (5.33 ms) | 99 % / 116 % / 133-149 % | 45-48 % / 55-60 % / 64-83 % |
| 128 (2.67 ms) | 104 % / 220 % / 449 % | 53 % / 60 % / 109 % |
| 64 (1.33 ms) | 101 % / 125 % / 190 % | 55 % / 69 % / 159 % |

The default engine (Piano A outside the rack, `piano-poly`) is unchanged: its voices still render
frame by frame on one thread.

## Real pianos, shared reading weights and six threads (2026-12-18)

A player's glitches with two layered channels (Live 7, a preset of two pianos, and Jealous
Upright, high fidelity, string resonance on, 128 frames) led to a run with those pianos, loaded
from the factory bank: chords of 4 to 8 notes every 100 to 250 ms, the pedal down 3 s and up
0.15 s, 40 s, up to 192 voices; ND Matrix closed.

- Output bits: the pooled render of 0.2.2 gives the hash of 0.2.1 (`6980b8f4a39ceb8a` for the
  upright alone with 2, 3 and 4 threads). With one thread the frame-by-frame path gives another
  hash, in 0.2.1 as well, so that difference predates the voice split.
- `piano/hifi/read.rs` `Weights`: the strokes of a voice move in step, so the first computes the
  24 reading weights of a frame and the others reuse them when the position has the same bits.
  Same hash.
- A build for x86-64-v3 (AVX2, FMA) gives the same bits and no gain (101-106 % against 100 %),
  so the generic target stays.

| Both channels, 128 frames | mean | p99 | max |
|---|---|---|---|
| 0.2.2, 4 threads | 115-116 % | 181-182 % | 207-214 % |
| shared weights, 4 threads | 100-101 % | 143-144 % | 168-173 % |
| shared weights, 6 threads | 84 % | 133 % | 156 % |
| Jealous Upright alone, 0.2.1 / 0.2.2, 4 threads | 157 % / 64 % | 273 % / 105 % | 354 % / 123 % |

`render_pool/threads.rs` now defaults to half the logical cores (6 here), at least
`min(cores, 4)`, at most 6. This load stays above the deadline: three high-fidelity pianos with
the pedal held all the time need more than six cores of this processor. Play of the player's own
showed a mean meter load of 64 % with 0.2.2.

## Voice limit under load (2026-12-18)

Live report with 0.2.3: Live 7 + Jealous Upright, FX on both, `late 48/32770  worst 14.99/2.67 ms
load 58%`. The system monitor showed no peak: it averages over a second and twelve threads, while a
block has 2.67 ms. The scratchpad harness (the player's two channels from the factory bank, pedal
held 3 s of every 3.15 s, chords of 4 to 9 keys every 100-250 ms, 128 frames, six render threads at
`SCHED_FIFO` 70, blocks paced at the real period):

| Run | most voices | mean | p99 | max | late blocks |
|---|---|---|---|---|---|
| Live 7 alone | 128 | 62 % | 81 % | 198 % | 1 / 15000 |
| Jealous Upright alone | 64 | 50 % | 67 % | 86 % | 0 / 15000 |
| both, no limit | 192 | 76-89 % | 108-121 % | 238-380 % | 1054-2797 / 15000 |
| both, 256 frames, no limit | 192 | 84 % | 117 % | 134 % | 1146 / 7500 |
| both, limit (16 voices/s back) | 178 | 58 % | 77 % | 99 % | 0 / 15000 (cap down to 71) |
| both, limit (as shipped) | 181 | 64 % | 87 % | 103 % | 4 / 15000 (cap 87-, mean 106) |

Paced blocks were not slower than back-to-back ones, and 256 frames did not help: the waits of the
pool and the CPU's idle states are not the cause, the voices are. Without a cap the output hash
stays `f330cd8443dc2a6a`, the hash before the change.

`engine/piano_rack/governor.rs` cuts the rack's voice cap an eighth under the voices that sounded
after a block over 85 % of its time (not again within 50 ms, never under 32, and not when the
voices were an eighth or more under the cap), and gives 4 voices back per 0.1 s of blocks under
65 %, dropping the cap once it is 32 above what plays. `engine/piano_rack/shed.rs` fades the
quietest voices over the cap, at most 8 per block: released notes, then notes only a pedal holds,
then notes under a finger, the softest of the last block first (`piano/voice_shed.rs`). A
high-fidelity voice falls with a 4 ms time constant (37 ms to the engine's silence); a faded voice
gets no key-up sample. The meter shows `voices ≤N` while a cap holds. The standalone callback runs
the governor; the plugin does not yet (a host block arrives in pieces cut at MIDI events, so the
time of one piece is not the load).

## Denormals in the effect tails (2026-12-18, 0.2.4)

Live report: after switching the channels' FX send on and off, `late 314/314  worst 64.22/5.33 ms
load 300%  voices ≤32`, no sound, Reset did not help. Stack samples of the running process
(`eu-stack`, symbols from the identical unstripped build) put the audio thread in `pool.run`
waiting for the layer pass and the work in `FwCabinet::process_block4`, `LayerFxChain`
(`process_frame_stages`, `process_reverb`) and `MasterBus::clamp_and_reconstruct`. MXCSR of the
audio thread and of a worker: `0x1FB7`, no FTZ/DAZ, the denormal flag set. Only the plugin wrapper
turned flushing on. Setting FTZ and DAZ on the running audio thread with `gdb` (the workers copy its
mode at each job): `pw-top` busy time went to 1.2-1.7 ms of the 5.33 ms quantum and the error
count stopped. The callback now calls `render_pool::flush_denormals` in every block. The voice cap
at 32 was the governor reacting to a load that voices did not cause.

## The reference machine was throttled (found 2026-12-18, 22:31)

Three pianos with 0.2.5: `late 17/23491  worst 4.85/2.67 ms  load 56%`. Every core sat at 800 MHz
(a timed `imul` loop: 787-792 MHz) with governor and EPP `performance`, at 46 °C. MSRs of a busy
core: `IA32_THERM_STATUS` `0x8837000C` (PROCHOT active and logged, 55 °C under the limit),
`CORE_PERF_LIMIT_REASONS` `0x00010001` (PROCHOT only, no power limit), `POWER_CTL` bit 0 set.
SpeedShift, Speedstep and TurboMode are enabled in the BIOS. So the board (OptiPlex 7090) holds the
processor down; the turbo table allows 3500 MHz with six cores busy. Cause open: power adapter,
board, or the suspend of that day (11:33 to 12:50).

When it began is unknown. The absolute loads above may come from a throttled processor, and "needs
more than six cores of this processor" and "the voices are the cause" are not established for full
speed. Equal hashes and the denormal finding do not depend on the clock. Measure again at full
speed before tuning the governor.

## Implications

- About 17 % less CPU time per rendered block on the reference machine, identical sound: more
  headroom at small JACK / PipeWire buffers.
- Locked memory cannot be swapped: a very large set of pianos on a machine with little RAM meets the
  OOM killer instead of swap. Acceptable for a live instrument; revisit if users report it.

## Follow-ups

- Measure the live xrun count (MIDI / AUDIO window meter) at a 64-frame JACK buffer before and
  after on the same machine.
- Possibly make JACK the first-run default on Linux when `libjack` (PipeWire) answers.
- Profile the piano voice path (`perf` with `perf_event_paranoid` 2 is enough for user space).
- The same voice split for the default engine (Piano A, Piano B outside the rack).
- The voice governor in the plugin, timed over the whole host block.
- Tune `HIGH`, `LOW` and the step back up against the live meter of more players and machines.
