# u128-to-u64 narrowing in Clock::behind and unchecked tick + 1 in Mixer::mix panic on admitted batches at large ticks

**Status:** Closed
**Systems:** exact-game-audio (Mixer clock / render), exact-game-audio-player
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Widened sample and tick arithmetic to `u128`/`i128` in `Clock::behind`, `Mixer::mix`, `Mixer::shift`, `Mixer::rebuild`, and `Player::produce`, with regression tests in `game/audio/tests/edges.rs` and `game/player/tests/player.rs`.
**Severity:** P2
**Related:** LLP 1184 (Numeric narrowing, Unicode slicing and escaping)

Verification: verified by running.

At `ae43d6e8`, both `wire::decode` (`game/audio/src/wire.rs:66-71`) and `Mixer::push` (`game/audio/src/mixer/admit.rs:97-103`) admit arbitrary `Tick(u64)` values because `command::first_sample` and `command::tick_length` (`game/audio/src/command.rs:112-120`) widen ticks to `u128`, and `Clock::start` (`game/audio/src/mixer.rs:192-196`) subtracts in `i128` before clamping. However, two paths in `Mixer` (and a sibling path in `Player`) narrow or increment ticks in `u64` without overflow protection and panic on already-admitted batches:
1. `Clock::behind` (`game/audio/src/mixer.rs:200-203`) narrows `first_sample(t as u128, rate, self.hz) as u64` before subtracting `at(self.next) - at(command.at.0)`. When `command.at` and `self.next` straddle a `2^64` sample multiple (e.g., `origin = 23_058_430_092_136_939` at 48 kHz / 60 Hz, where `first_sample(origin) = 2^64 - 416` and `first_sample(origin + 1) = 2^64 + 384`), `at(self.next)` truncates to `384 < 2^64 - 416`, panicking with subtraction underflow in debug builds; in release builds, late gaps exceeding `2^64` samples (e.g., a late command at `Tick(0)`) silently wrap `Late::by` modulo `2^64`.
2. When a history begins at `Tick(u64::MAX)`, `Mixer::push` admits the `History` batch, `Mixer::shift(10)` (`game/audio/src/mixer.rs:465-466`) succeeds because it uses `m.next.saturating_add(1)` (yielding `start(u64::MAX) = 10 >= 1`), and an empty-range render `render(Tick(u64::MAX)..Tick(u64::MAX), 60, &mut out)` runs `self.segments(&mut at, held, ticks.start.0)` (`mixer.rs:424-425`) -> `self.mix(0, 10, u64::MAX)`, where `self.clock.start(self.rate, tick + 1) - tick_start` (`mixer.rs:755`) overflows `tick + 1` in debug builds and wraps to `tick = 0` (then underflows `0 - 10` for `tick_length`) in release builds.
3. Sibling defect in `Player::produce` (`game/player/src/lib.rs:304-310`): during a live-clock resync (`error > RESYNC`), `let length = (t + 1) * rate / hz - t * rate / hz;` multiplies `t` and `rate` in `u64` instead of `u128`, panicking with multiplication overflow for any admitted history starting at `t >= u64::MAX / rate` (e.g., `t >= 384_307_168_202_282` at 48 kHz) and addition overflow at `t == u64::MAX`.

### Reachable trigger
1. `Clock::behind`: push `Stream::begin(1, Tick(23_058_430_092_136_939), 48_000, 60)` to `Mixer::new(48_000, &audio)`, call `mixer.render(Tick(origin)..Tick(origin + 1), 60, &mut out)`, push a late command at `Tick(origin)`, and call `mixer.render(Tick(origin + 1)..Tick(origin + 2), 60, &mut out)`.
2. `Mixer::mix`: push `Stream::begin(1, Tick(u64::MAX), 48_000, 60)` to `Mixer::new(48_000, &audio)`, call `mixer.shift(10)` (returns `Ok(())`), and call `mixer.render(Tick(u64::MAX)..Tick(u64::MAX), 60, &mut out)`.
3. Sibling `Player::produce`: open `Player::new(48_000, 60, 2, false)`, push a wire-encoded `History` batch at `Tick(400_000_000_000_000)` with `arrived = origin + 2`, and call `player.render(800 * 6)` so the live clock falls behind past `RESYNC = 4`.

### Actual vs. expected
- **Actual:** All three batches are admitted without error, then panic during rendering:
  - Case 1 panics at `audio/src/mixer.rs:202:9` (`attempt to subtract with overflow`).
  - Case 2 panics at `audio/src/mixer.rs:755:55` (`attempt to add with overflow`).
  - Sibling Case 3 panics at `player/src/lib.rs:309:26` (`attempt to multiply with overflow`).
- **Expected:** Nothing admitted by `wire::decode` and `Mixer::push` may panic during `Mixer::render` or `Player::render`. `Clock::behind` should return the saturated `u64` sample gap without truncating, `Mixer::mix` should compute `tick_length` without overflowing `u64` (or `Tick(u64::MAX)` should be refused at admission), and `Player::produce` should compute the resync hold length in `u128`. Established by `game/audio/src/lib.rs:17-18` ("It refuses what it cannot play when it is pushed, and never panics on what it was given") and `game/audio/src/mixer/admit.rs:1-2` ("checked whole before any of it is taken, so nothing it was given can jam it or panic it").

### Verification and sibling sweep
Verified by running standalone Rust probes compiled against `exact_game_audio` and `exact_game_audio_player` at `ae43d6e8`:
- Case 1 output: `panicked at audio/src/mixer.rs:202:9: attempt to subtract with overflow`.
- Case 2 output: `panicked at audio/src/mixer.rs:755:55: attempt to add with overflow`.
- Sibling Case 3 output: `panicked at player/src/lib.rs:309:26: attempt to multiply with overflow`.

Sibling tick arithmetic sites checked in `game/audio` and `game/player`:
- `game/audio/src/command.rs:112-120` (`first_sample`, `tick_length`): uses `u128` (safe).
- `game/audio/src/mixer.rs:192-196` (`Clock::start`): subtracts in `i128` (safe).
- `game/audio/src/mixer.rs:426-427` (`Mixer::run` loop): `tick < ticks.end.0 <= u64::MAX`, so `tick + 1` cannot overflow (safe).
- `game/audio/src/mixer.rs:465, 580` (`Mixer::shift`, `Mixer::rebuild`): use `saturating_add(1)` (no panic, though `shift` at `Tick(u64::MAX)` permits the Case 2 trigger).
- `game/player/src/lib.rs:309` (`Player::produce`): **same defect class** — computes `(t + 1) * rate / hz - t * rate / hz` in `u64` and panics on overflow.

### Suggested fix and regression test
- In `Clock::behind` (`game/audio/src/mixer.rs:200-203`), compute `(first_sample(self.next as u128, rate, self.hz).saturating_sub(first_sample(command.at.0 as u128, rate, self.hz))).saturating_sub(command.offset as u128).min(u64::MAX as u128) as u64` (and use `saturating_add` at `mixer.rs:515`).
- In `Mixer::mix` (`game/audio/src/mixer.rs:755`), compute the next tick's sample via `u128` (`Clock::start` taking `u128` or `command::tick_length(Tick(tick), self.rate, self.clock.hz)` when `tick == u64::MAX` / `tick_start` unclamped), or refuse `Tick(u64::MAX)` in `Mixer::shift` / admission.
- In `Player::produce` (`game/player/src/lib.rs:309`), compute `length` using `u128`: `((t as u128 + 1) * rate as u128 / hz as u128 - t as u128 * rate as u128 / hz as u128) as i64`.
- Add regression tests in `game/audio/tests/edges.rs` and `game/player/tests/player.rs` covering `origin = 23_058_430_092_136_939` with a late command, `origin = u64::MAX` with `shift(10)` and empty render, and `Player` resync at `origin = 400_000_000_000_000`.

### Siblings checked

Checked all tick arithmetic in game/audio/src/{command,mixer}.rs and game/player/src/lib.rs; found and verified a sibling u64 overflow in Player::produce at game/player/src/lib.rs:309 ((t + 1) * rate / hz - t * rate / hz).
