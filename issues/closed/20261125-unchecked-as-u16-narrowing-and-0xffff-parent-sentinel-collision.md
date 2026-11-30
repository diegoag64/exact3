# Unchecked `as u16` narrowing and `0xffff` parent sentinel collision silently corrupt baked vector catalogues instead of refusing at build time

**Status:** Closed
**Systems:** build-time vector lowering and binary record codec
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Added build-time refusals in `vector/src/lower.rs` for node, dynamic row, label byte, and path segment wire limits and replaced unchecked narrowing casts in `vector/src/record.rs` and `vector/src/lib.rs` with checked conversions and `0xffff` parent sentinel guards, with boundary and refusal tests in `vector/tests/lowering.rs`.
**Severity:** P2
**Related:** LLP 1184 (Numeric narrowing, Unicode slicing and escaping)

Verification: verified by running.

At `9166f412`, `vector/src/lower.rs` enforces no upper bounds on node count (`lower.rs:454`), dynamic paint row count (`lower.rs:483`), accessible label byte length (`lower.rs:280`), or path segment count (`lower.rs:628-652`), and `vector/src/record.rs` narrows all four counts with unchecked `as u16` casts (`record.rs:207, 208, 214, 263`) while writing the full payloads. In addition, `lower.rs:454` casts `self.record.nodes.len() as u16` for group parent indices, so a `<g>` at index `65,535` (`0xffff`) produces child `parent = Some(0xffff)`, which `record.rs:218` (`n.parent.unwrap_or(u16::MAX)`) encodes identically to `None`.

### Trigger
Compile a Contract plan (`contract::compile`, where `MAX_STRING` is 64 MiB and `NodesId` is `u32`, and `exact_kernel::svg::{parse_d_whole, parse_points}` impose no segment limit) and call `exact_vector::bake(&plan)` (called by `apple/tool/src/build.rs:355` and `apple/tool/src/build/resident.rs:194`) with any of:
1. A `<path>` or `<polyline>`/`<polygon>` whose parsed segments exceed 65,535 (e.g., `"M0 0"` followed by 65,535 `"l1 0"` commands = 65,536 segments, ~262 KB).
2. An `<svg>` with an `aria-label` longer than 65,535 UTF-8 bytes (e.g., 65,536 bytes).
3. An `<svg>` with more than 65,535 lowered nodes (at `nodes.len() == 65,536`, the header count wraps to `0`; if a `<g>` sits at index `65,535` with a child, the child's `parent` encodes as `0xffff`).
4. An `<svg>` with more than 65,535 dynamic paint rows (`lower.rs:483` wraps `next` to `0`, aliasing `Paint::Row(0)` and wrapping `record.rs:208`).

### Actual vs. Expected
- **Actual:** `exact_vector::bake(&plan)` returns `Ok(bytes)` with zero refusals and silently writes truncated `u16` length prefixes followed by the full payload. On iOS, `VectorRecord.decode` (`apple/vectors/swift/VectorRecord.swift:117-131, 179-180`) reads the wrapped `u16` count, either stopping far before the entry end (causing `VectorCatalogue.init` at `apple/vectors/Host.swift:25-26` to throw `VectorRecordError.truncated` at launch) or misinterpreting trailing payload bytes as subsequent nodes/paints (throwing `VectorRecordError.paint(...)` / `.kind(...)` / `.verb(...)` or corrupting the record), and decodes `parent == 0xffff` as `nil` (detaching children to the root layer).
- **Expected:** Per `vector/src/record.rs:4-5` ("at most 65,535 nodes"), `vector/src/record.rs:184-196` (the `u16` wire format and `0xffff` parent sentinel), `vector/src/lib.rs:7` ("Refusals are collected before any bytes are published"), and `rules/RULES.md` P13 (check before acting, fail loudly at build time), `lower.rs` must refuse any record exceeding wire limits at build time before emitting bytes — just as `vector/src/lower.rs:818` already bounds `dashes` to `<= 255` before `record.rs:253` casts `as u8`.

### Verification & Siblings
Verified by reading and by running a standalone Rust + Swift probe against `exact_vector`, `contract`, and `apple/vectors/swift/VectorRecord.swift` at `9166f412`:
- 65,536-segment `<path>`: `exact_vector::bake` returned `Ok` (`refusals=0`, `entry_len=589857`, encoded `u16` segment count `0`); Swift `VectorRecord.decode` consumed only 33 of 589,857 bytes (`end != at + length`), tripping `Host.swift:26`'s `VectorRecordError.truncated` guard.
- 65,536-byte `aria-label`: `exact_vector::bake` returned `Ok` (`entry_len=65593`, encoded `u16` label length `0`); Swift `VectorRecord.decode` threw `VectorRecordError.paint(65)` (decoding ASCII `'A'` from the label body as a paint tag).
- 65,537-node `Record` with `<g>` at index `65,535` and child at `65,536`: `record::encode` wrote header `nodes = 1` and child `parent = 0xffff` (identical to `None`).

Sibling sites checked:
- `vector/src/lower.rs:818` + `vector/src/record.rs:253`: `dashes` is already guarded in `lower.rs` (`d.len() <= 255`), though `record::encode` itself does not validate it when called directly.
- `vector/src/lib.rs:17, 29`: casts `records.len() as u32` and `record.len() as u32` (32-bit, not practically hit before OOM, though `u32::try_from` is cleaner).
- `apple/vectors/swift/VectorRecord.swift` and `trials/vectors/swift/{Harness,Product}.swift` are the only decoders of this binary format in the repository.

### Suggested Fix & Regression Test
1. In `vector/src/lower.rs`, refuse with a named message and fix whenever:
   - `self.record.nodes.len() >= u16::MAX as usize` before pushing a node (keeping `nodes.len() <= 65,535`, which guarantees every node index is `<= 0xfffe` and never collides with the `0xffff` `None` parent sentinel);
   - `self.record.rows.len() >= u16::MAX as usize` before pushing a new dynamic paint row;
   - `s.len() > u16::MAX as usize` for `PropId::AccessibilityLabel`;
   - `segs.len() > u16::MAX as usize` for `SvgPath`, `SvgPolyline`, and `SvgPolygon`.
2. Replace unchecked `as u16` / `as u8` casts in `vector/src/record.rs:207, 208, 214, 253, 263` with checked conversions (`u16::try_from` / `u8::try_from`, asserting `n.parent != Some(u16::MAX)` or returning `Result<Vec<u8>, String>` from `encode`).
3. Add regression tests in `vector/tests/lowering.rs` confirming `exact_vector::bake` refuses a 65,536-segment path, a 65,536-byte `aria-label`, and oversized node/row counts before emitting bytes, and passes at exact boundary sizes (e.g., 65,535 segments / 65,535-byte label) with a round-trip decode check.

### Siblings checked

Checked vector/src/lower.rs:818 and record.rs:253 (dashes already guarded <= 255 in lower.rs), vector/src/lib.rs:17,29 (u32 catalogue lengths), apple/vectors/swift/VectorRecord.swift and trials/vectors/swift/{Harness,Product}.swift (only decoders of this format).
