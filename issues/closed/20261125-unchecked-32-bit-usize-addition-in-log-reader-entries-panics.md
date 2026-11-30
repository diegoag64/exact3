# Unchecked 32-bit usize addition in log::Reader::entries panics/traps store.wasm on untrusted entry length headers

**Status:** Closed
**Systems:** store/web (log replay) / store/web-host (wasm32)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Replaced unchecked `key + value` addition in `log::Reader::entries` with `checked_add`, returning `Ok(false)` (`Refusal::CannotRecover`) on overflow instead of panicking or trapping on 32-bit targets.
**Severity:** P2
**Related:** LLP 1184 (Trust boundaries)

Verification: verified by running.

At `9166f412`, `Reader::entries` (`store/web/src/log.rs:348-356`) reads an untrusted 2-byte `key` length and 4-byte `value` length from a log record and computes their sum with unchecked `usize` addition:

```rust
let key = u16::from_le_bytes([header[0], header[1]]) as usize;
let value = u32_at(&header, 2).filter(|&length| length != u32::MAX);
let value = value.map(|length| length as usize);
let size = key + value.unwrap_or(0);
left -= ENTRY_HEADER;
if size > left {
    return Ok(false);
}
```

### Reachable trigger
Open a store on a 32-bit target—specifically `wasm32-unknown-unknown`, where `exact-store-web-host` compiles `exact-store-web` into `store.wasm` under `[profile.web]` (`Cargo.toml:119-135`, inheriting `release` with `panic = "abort"`)—whose live or frozen log contains a valid-CRC record chaining from the first log unit with `length = 14` (`<= MAX_BATCH_BYTES`) and a 14-byte payload consisting of `key_len = 10` (`u16`), `val_len = 0xFFFF_FFFE` (`u32::MAX - 1`), and 8 trailing bytes.

### Actual vs. expected
- **Actual:** On 32-bit targets, whenever `key >= 2` and `value < u32::MAX` satisfy `key + value >= 2^32`, debug builds panic immediately at `store/web/src/log.rs:351` with integer addition overflow. In release and `[profile.web]` builds, `size` wraps modulo `2^32` (for `key = 10`, `value = 0xFFFF_FFFE`, `size = 8`), bypassing `if size > left` (`8 > 8` is false), copying 8 bytes into the row buffer, and then unconditionally trapping at `store/web/src/log.rs:384` (`&stored[stored.len() - size..][..key]`) because `(key + value) mod 2^32 = key + value - 2^32 <= key - 2 < key`. In `store.wasm` this aborts the Wasm instance with `RuntimeError: unreachable` (surfaced as `HostFailure` rather than `CannotRecover`).
- **Expected:** Per `LLP 1172.026.004 §2` ("None panics"), `LLP 1172.026.004.000 §5` (invalid entries refuse open before any file changes), and `store/web/src/log.rs:486-493`, invalid entry headers inside a checksum-valid log record must return `Ok(false)` from `Reader::entries` and surface `Refusal::CannotRecover("complete log record has invalid entries or continuation")`.

### Verification and sibling sweep
Verified by running: built `exact-store-web-host` (`wasm32-unknown-unknown`, `--profile web`) and called `wasm.open(session, 1n)` in Bun on a valid manifest and log file containing the 14-byte valid-CRC record (`key = 10`, `value = 0xFFFF_FFFE`, 8 trailing bytes). `store.wasm` immediately trapped with `RuntimeError: Unreachable code should not be executed`.

Sibling sites checked:
- `store/reader/src/lib.rs:486-491` (`entries`): safe, uses `key_end.checked_add(usize::try_from(value).ok()?)?`.
- `store/web/src/format.rs:167-180` (`decode_entry`, called by `store/web/src/run.rs:917`): safe, splits `key` and `value` separately via `split_at_checked`.
- `store/web-host/src/packet.rs:71-88` (`Packet::edit`): safe, uses `split_at_checked` per slice and `checked_sub`.
- `store/web/src/manifest.rs:51-61` (`payload_end`), `store/web/src/run.rs:115-130, 173`, `store/web/src/rows.rs:250, 293`: all bounded or checked. `store/web/src/log.rs:351` is the sole unchecked 32-bit addition on untrusted lengths.

### Suggested fix and regression test
Replace line 351 of `store/web/src/log.rs` with:
```rust
let Some(size) = key.checked_add(value.unwrap_or(0)) else {
    return Ok(false);
};
```
Add a regression test constructing a valid-CRC log record with `key_len = 10`, `val_len = u32::MAX - 1`, and 8 payload bytes, and asserting that `open` returns `Err(Refusal::CannotRecover(_))` (running it in the browser/wasm suite as well as native unit tests).

### Siblings checked

Checked sibling decoders: store/reader/src/lib.rs:486-491 (uses checked_add), store/web/src/format.rs:167-180 and store/web/src/run.rs:917 (uses split_at_checked separately), store/web-host/src/packet.rs:71-88 (uses split_at_checked and checked_sub), store/web/src/manifest.rs:51-61, store/web/src/run.rs:115-130,173, and store/web/src/rows.rs:250,293. None share this overflow.
