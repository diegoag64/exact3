# Negative shift clamping before adding command offset inverts instants, blocks later ticks, breaks split-render determinism, and reports false Late commands

**Status:** Closed
**Systems:** exact-game-audio (Mixer clock / shift / command scheduling)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Added signed unclamped `Clock::start_signed` so `Mixer::instant` adds `command.offset` before clamping to `[0, u64::MAX]`, with regression tests in `game/audio/tests/host.rs` and `game/player/tests/player.rs`.
**Severity:** P2
**Related:** LLP 1184 (Boundaries)

Verification: verified by running.

At `ae43d6e8`, `Clock::start` (`game/audio/src/mixer.rs:192-196`) clamps `self.sample as i128 + at(tick) - at(self.origin) + self.shift as i128` to `[0, u64::MAX]` before returning a `u64`, and `Mixer::instant` (`game/audio/src/mixer.rs:485-491`) then adds `command.offset as u64` onto that already-clamped tick start. Whenever a negative shift pushes a tick's un-clamped start below `0` (such as on tick 0 of a fresh `Mixer` where `sample == 0`), `start(0)` clamps to `0` while `start(1)` moves down by the shift amount. For any command in tick 0 whose `offset` is at or past `start(1)`, its computed instant exceeds `start(1)`, inverting the order of instants relative to `self.pending` (which `Mixer::push` sorts by `(c.at, c.offset, seq)` at `game/audio/src/mixer/admit.rs:59`). In `Mixer::apply` (`game/audio/src/mixer.rs:499-522`), hitting `instant > at` breaks out of the queue loop, head-of-line blocking commands in tick 1; across a split render boundary (`game/audio/src/mixer.rs:432`), advancing `self.clock.next = 1` flips `command.at.0 < self.clock.next` (`mixer.rs:486, 507`), pulling the unapplied tick-0 command back to `self.cursor` and reporting a false `Late` entry.

### Reachable trigger
1. Direct `Mixer` API: create `Mixer::new(48_000, &audio)` and `Stream::begin(1, Tick(0), 48_000, 60)` (`tick_length = 800`), push a batch containing command A at `(Tick(0), offset: 400)` and command B at `(Tick(1), offset: 0)`, call `mixer.shift(-700)` (accepted by `Mixer::shift` at `mixer.rs:461-471` since `start(1) - cursor = 100 >= 1`), then compare `mixer.render(Tick(0)..Tick(2), 60, &mut single)` against `mixer.render(Tick(0)..Tick(1), 60, &mut r0)` followed by `mixer.render(Tick(1)..Tick(2), 60, &mut r1)`. Even `mixer.shift(-1)` with `(Tick(0), offset: 799)` triggers the split-render false `Late`.
2. Real host entry point via `Player`: open `Player::new(48_000, 60, 2, false)` (live clock, `delay = 2`), push a first batch with `arrived = 4` containing a command at `(Tick(0), offset: 760)`, and call `player.render(1600)`. Because `error = delay - lead = -2`, `Player::produce` (`game/player/src/lib.rs:355-363`) calls `mixer.shift(-48)` before tick 0 is rendered, pushing `(Tick(0), offset: 760)` past `start(1) = 752` into tick 1 as a false `Late` command.

### Actual vs. expected
- **Actual:** With `shift(-700)`, `A=(Tick(0), 400)`, `B=(Tick(1), 0)`:
  - Single `render(0..2)`: both A and B start at sample `400` (`B` silently delayed 300 samples behind `A`), `late = []`.
  - Split `render(0..1)` then `render(1..2)`: tick 0 starts nothing, tick 1 starts both A and B at sample `100` with spurious `late = [Late { sequence: 1, by: 400 }]`, and concatenated sample bits do not match `render(0..2)`.
  - With `shift(-1)` and `A=(Tick(0), 799)`: single `render(0..2)` emits `late = []`, whereas split `render(0..1)` + `render(1..2)` emits `late = [Late { sequence: 1, by: 1 }]`.
  - Via live `Player` startup (`shift(-48)`, `offset = 760`): `Count::Shrunk = 48` and `Count::LateCommands = 1` for a command pushed before tick 0 was rendered.
- **Expected:** Adding `command.offset` before clamping to `[0, u64::MAX]` gives `(-700 + 400).clamp(0) = 0 <= 100` (and `(-1 + 799) = 798 < 799`), preserving monotonic instants across `(tick, offset)` so tick-0 commands apply in tick 0, never block tick 1, never produce spurious `Late` entries, and produce identical sample bits and timelines whether rendered in one range or tick by tick. Established by `game/audio/src/mixer.rs:456-457` ("Its commands' instants move with it, and none is late for it") and `game/audio/src/voice.rs:4-6` ("so a range rendered in one call and tick by tick are the same bits").

### Verification and sibling sweep
Verified by running standalone Rust probes compiled against `exact_game_audio` and `exact_game_audio_player` at `ae43d6e8`:
- `shift(-700)` probe output: `single_onsets=[400, 400] single_late=[] split0_onsets=[] split0_late=[] split1_onsets=[100, 100] split1_late=[Late { sequence: 1, by: 400 }] same_bits=false`.
- `shift(-1)` probe output: `single_onsets=[799] single_late=[] split0_late=[] split1_onsets=[799] split1_late=[Late { sequence: 1, by: 1 }]`.
- Live `Player` probe output: `shrunk=48 late_cmds=1 ticks=3`.

Sibling call sites checked: all other callers of `Clock::start` in `game/audio/src/mixer.rs` (`lines 424, 427, 465, 476, 580, 750, 755`) operate on tick boundaries without adding a post-clamp offset; `game/session/src/clock.rs` tracks wall-clock frame pacing rather than sample offsets.

### Suggested fix and regression test
Extract an unclamped helper `Clock::start_signed(&self, rate: u32, tick: u64) -> i128` returning `self.sample as i128 + at(tick) - at(self.origin) + self.shift as i128`, have `Clock::start` clamp that result to `[0, u64::MAX as i128]`, and in `Mixer::instant` (`game/audio/src/mixer.rs:489-490`) compute `(self.clock.start_signed(self.rate, command.at.0) + command.offset as i128).clamp(0, u64::MAX as i128) as u64`. Add a regression test in `game/audio/tests/host.rs` covering `shift(-700)` with `(Tick(0), 400)` + `(Tick(1), 0)` and `shift(-1)` with `(Tick(0), 799)`, asserting bit equality between single and split renders, non-delayed tick-1 onset, and empty `late`.

### Siblings checked

Checked all other Clock::start call sites in game/audio/src/mixer.rs (424, 427, 465, 476, 580, 750, 755), Player::hold/produce in game/player/src/lib.rs (which directly triggers this path on startup), and game/session/src/clock.rs (unrelated frame-pacing clock).
