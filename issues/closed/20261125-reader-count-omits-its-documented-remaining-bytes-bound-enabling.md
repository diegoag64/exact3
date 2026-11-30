# `Reader::count` omits its documented remaining-bytes bound, enabling 4.29B-iteration hangs and OOMs across shape, diff, replay, and container decoders

**Status:** Closed
**Systems:** game/data, game/core, game/replay, game/store
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Enforced the remaining-bytes bound in `Reader::count`, updated `Seq` to check its compile-time capacity directly, bounded zero-width sequence/array/run walks across `Shape`, `diff`, `events`, `Vec`, and `PagedVec`, and added regression tests.
**Severity:** P1
**Related:** LLP 1184 (Boundaries)

Verification: verified by running.

At `9166f412`, `Reader::count` (`game/data/src/codec.rs:324-327`) documents *"A count of items, each at least one byte, with the same bound as [`Reader::len`]"*, yet implements `self.u32().map(|n| n as usize)` with no remaining-bytes check. Meanwhile, `Shape::decode` (`game/data/src/shape.rs:241`) accepts `Shape::Seq` wrapping zero-width element shapes (`item.least() == 0`, such as `Shape::Record { fields: [] }` or `Shape::Array(Shape::U8, 0)`), `Vec::shape` (`game/data/src/lib.rs:242-248`) assumes `Reader::count` enforces the remaining-bytes bound and only guards `item.least() > 0` with `debug_assert!`, `Vec::decode`/`Vec::skip` (`game/data/src/lib.rs:231-253`) never call `shape()`, and `PagedVec` (`game/store/src/paged.rs:568-578`) has no zero-width guard in either `decode` or `shape`.

### Triggering inputs from public entry points
1. **`exact_game_core::first_difference(a, b)`** (`game/core/src/diff.rs:326`, calling `resource_difference` at `diff.rs:440-455` and `412-437` for `MAP_ID`): two ~115-byte crafted saves sharing an identical schema with `args_shape` (or a resource/component) of `Shape::Seq(Shape::Record { fields: [] })` and a 5-byte section `[0xFF, 0xFF, 0xFF, 0xFF, 0/1]` pass `Parsed::read` and `header(&pa) == header(&pb)`, then spin for `u32::MAX` (`4_294_967_295`) iterations.
2. **`Shape::skip`, `Shape::render`, `Shape::first_difference`** (`game/data/src/shape.rs:348`, `392-399`, `446-458`): passing a decoded `Shape::Seq(Shape::Record { fields: [] })` and 4 bytes `[0xFF; 4]` spins 4.29B times in `skip`/`first_difference` and appends 4 bytes (`", {}"`) per element in `render` (~17 GB allocation, OOM abort).
3. **`Capsule::from_text` and `Capsule::to_text`** (`game/replay/src/events.rs:139-152`): `Capsule::decode` (`game/replay/src/codec.rs:253`) and `Capsule::from_text` (`game/replay/src/text.rs:214, 228-230`) accept arbitrary `input-shapes` without checking zero-width sequences. `Capsule::from_text` parses an unbounded `usize` count and loops `0..n` on a zero-width `Shape::Seq` (4.29B-iteration hang on `4294967295`; panics in `Writer::len` at `codec.rs:111` on `4294967296`). `Capsule::to_text` on a decoded capsule whose crafted `input_shapes` maps `InputKind::Arguments` payload bytes onto `Shape::Seq(zero_width)` calls `r.count()` and loops 4.29B times.
4. **`Vec::<ZST>::decode`, `Vec::<ZST>::skip`, `PagedVec::<ZST>::decode`** (`game/data/src/lib.rs:231-253`, `game/store/src/paged.rs:568-578`): decoding `Vec<()>` or `PagedVec<()>` (or any zero-width `Data` struct) from 4 bytes `[0xFF; 4]` runs 4.29B iterations in both debug and release builds; `PagedVec::push` allocates a 512-row leaf page every 512 elements (~8.39M pages -> OOM abort).

### Actual vs. expected
- **Actual:** `Reader::count` returns `Ok(4_294_967_295)` on 4 bytes; all sites above execute work or allocations proportional to the untrusted `u32` count rather than the input size, hanging or aborting with OOM.
- **Expected:** `Reader::count` enforces its documented remaining-bytes bound (`game/data/src/codec.rs:324`), and sequence walks in `Shape`, `diff`, `events`, `Vec`, and `PagedVec` bound work by input bytes and reject unjustified or zero-width growing sequence counts, matching `Shape::convert` (`Conv::count` at `game/data/src/shape.rs:565-582`) and `game/replay/tests/fix3.rs:76-86`.

### Verification and siblings checked
Verified by compiling and running a standalone probe against the prebuilt `exact_game_data`, `exact_game_store`, `exact_game_core`, and `exact_game_replay` crates:
- `Reader::len(&u32::MAX.to_le_bytes())` returned `Err(Invalid { at: 0, what: "a length within the bytes" })`, while `Reader::count` returned `Ok(4294967295)`.
- Using `n = 100_000` (4 wire bytes, 0 remaining): `Shape::convert` refused immediately with `Err(Invalid { at: 0, what: "a count the bytes that remain can hold" })`, whereas `Shape::skip` returned `Ok(())`, `Shape::render` allocated `400_000` bytes from 4 input bytes, `Shape::first_difference` returned `Ok(None)`, `exact_game_core::first_difference` on two 115-byte crafted saves walked all 100,000 items, `Vec::<()>::decode` returned `len = 100_000`, `Vec::<()>::skip` returned `Ok(())`, `PagedVec::<()>::shape()` succeeded without assertion and `PagedVec::<()>::decode` returned `len = 100_000`, `Capsule::from_text` walked 100,000 items (and panicked on `4294967296`), and `Capsule::to_text` on a decoded capsule with crafted `input_shapes` walked 100,000 items.

Siblings checked:
- `Shape::convert` / `Conv::count` (`game/data/src/shape.rs:565-582`): properly bounded (reference implementation).
- `Shape::Array` in `Shape::decode` (`shape.rs:242-245`), `Shape::skip`/`render`/`first_difference` (`shape.rs:348, 389, 445`), and `events::value` (`events.rs:137-152`): similarly accepts `Shape::Array(zero_width, u32::MAX)` from untrusted shapes and iterates `0..*n` unchecked.
- `diff::rows` (`game/core/src/diff.rs:107-149`): a crafted 12-byte column run `(0, u32::MAX)` with a zero-width shape (including `<()>::shape()` for the allocator `alive` column at `diff.rs:260`) also iterates `u32::MAX` times.
- `Seq<T, N>` (`game/data/src/fixed.rs:143-165`): bounded by `N`, so it does not hang, but supports `Seq<Empty, N>` (`game/scene/tests/hostile.rs:230-240`) and therefore must read `r.u32()` and check `len <= N` directly rather than calling a byte-bounded `Reader::count`.
- `PagedMap::decode` (`game/core/src/paged.rs:282`): bounded for ZST keys because iteration 1 fails `last >= key`.
- Other `Reader::count` callers (`save.rs:171,249`, `page.rs:525`, `hier.rs:990`, `audio/wire.rs:63`, `audio/sound.rs:111,118`, `session/lib.rs:264`, `replay.rs:344`, `events.rs:74`, `shape.rs:166,255`): each iteration reads at least 4 bytes, so they stop at `End` on short input (and `save.rs:172` already adds an explicit `count > r.rest().len() / 9` check).

### Suggested fix and regression test
1. Make `Reader::count` delegate to `self.len()` (enforcing `n <= remaining`), and update `Seq<T, N>::decode`/`skip` (`game/data/src/fixed.rs:143-165`) to read `let len = r.u32()? as usize;` and fail immediately with `DecodeError::TooLong` when `len > N`.
2. Charge or reject zero-width `Shape::Seq` and `Shape::Array` counts against remaining input bytes (and remaining text words in `events::value` with `u32::try_from` instead of panicking in `w.len`), matching `Conv::count` in `Shape::skip`, `Shape::render`, `Shape::first_difference`, `diff::resource_difference`, `diff::rows`, and `events::value`.
3. Enforce `item.least() > 0` in `PagedVec::shape` and check `r.count()` / reject zero-width items in `Vec` and `PagedVec` decoders.
4. Add unit tests passing `u32::MAX.to_le_bytes()` to `Reader::count`, `Shape::{skip, render, first_difference}`, `exact_game_core::first_difference`, `Capsule::{from_text, to_text}`, `Vec::<()>::{decode, skip}`, and `PagedVec::<()>::decode`, asserting immediate `Err` in constant time, alongside existing `Seq<Empty, 4>` round-trip tests.

### Siblings checked

Checked Shape::convert/Conv::count (already bounded), Shape::Array in Shape::{decode,skip,render,first_difference} and events::value (same zero-width u32::MAX defect), diff::rows with zero-width shapes/allocator alive column (same run-length defect), Seq<T,N> (bounded by N; needs direct u32+cap check if Reader::count is bounded), PagedMap::decode (stops after 2 items on ZST key), and remaining Reader::count callers in save.rs, page.rs, hier.rs, audio/wire.rs, audio/sound.rs, session/lib.rs, replay.rs, events.rs:74, and shape.rs:166,255 (all consume >=4 bytes/iteration).
