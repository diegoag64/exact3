# LLP 1222: Production hardening, push state equivalence, and cross-host parity for Exact 3 server-driven UI

**Type:** Research
**Status:** Recorded, 2026-12-07
**Systems:** `engine/core/`, `sdui/wire/`, `sdui/host/`, `sdui/include/`, `sdui/server/`, `sdui/apple/`, `sdui/android/`, `web/src/sdui/`, `apps/sdui-demo/`
**Related:** LLP 0000, LLP 1115, LLP 1172 (P1, P3, P9, P11, P12, P13, P14, P15, P16, P17, P18), LLP 1177.010, LLP 1190, LLP 1207, LLP 1210, LLP 1210.000, LLP 1219, LLP 1219.000, LLP 1219.001, LLP 1219.002, LLP 1220.000

## Summary

[LLP 1210.000](1210.000-reactive-documents-and-streamed-widgets.rfc.md), [LLP 1219.000–1219.002](1219.000-declarative-sdui-templates-style-presets-and-agent-repair.rfc.md), and [LLP 1220.000](1220.000-sdui-binary-projection-push-streaming-and-contract-lowering.rfc.md) established a verified vertical slice across `sdui/`, `web/src/sdui/`, `sdui/apple/`, `sdui/android/`, and `apps/sdui-demo/` (`304494ff7`). The lowest layers—disjoint `FirstParty` (`X3RS`) vs. `Sandboxed` (`X3WD`) wire magics, bounded acyclic decoding in `no_std` safe Rust, packed 6-nibble `SPT1` style presets, session-owned state (`P12`), transactional `SubArenaTable` turns, copy-on-write JSONL patching, and the **0 B** `hello` pay-for-use boundary (`P9`)—hold cleanly.

A full-stack source audit at `304494ff7` reveals that the layers above `sdui/wire` are **preview-grade rather than production-ready**. Two P0 session-lifetime fuses limit interactive native widgets and live first-party screens, and nine P1/P2 defects cause silent chart staleness, lossy push resync after history rollover, unverified native action dispatch, invisible iOS controls, silent 512-node truncation, over-advertised authoring vocabulary, and unchecked Web/Rust evaluator drift.

---

## 1. Release Blockers & Architectural Defects (Verified at `304494ff7`)

### 1.1 P0 — Lifetime `SubArena` byte exhaustion & non-atomic region commits (`P1`, `P12`, `P13`)

- **Monotonic byte charging (`engine/core/src/sub_arena.rs:321–398`):** `charge_bytes` only adds; `set_text` and `set_string_property` charge the full byte length of every write without refunding overwritten bytes, and `remove` refunds only the slot count (`slot_count`), not string bytes. Bytes return only on turn rollback or full arena eviction.
- **Full-tree rewrites per control tick (`sdui/host/src/scene_project.rs:940–978`):** `commit_projected_scene` rewrites primary text, `SemanticTag`, `Id`, `Label`, `Value`, and `Placeholder` on every node on every update. On the 12-node demo mortgage widget (`sdui/server/src/demo.rs:264–274`), each tick charges ~250 B against the 262,144 B `Sandboxed` quota (`sub_arena.rs:32–35`), exhausting the arena permanently after ~1,000 slider events (10–20 seconds of dragging). `WidgetRegion::set_cell` (`runtime.rs:210–227`) also ignores `WidgetCellGraph::set_cell`'s `Ok(false)` no-op short-circuit (`cells.rs:469–472`), burning quota and advancing revisions on unchanged slider steps (`P1`).
- **State mutated before the step that can refuse (`P13`):** Both `WidgetRegion::set_cell` / `press_node` (`runtime.rs:211–224, 275–311`) and `RemoteRegion::apply_decoded_frame` (`remote_runtime.rs:261–273, 296–303, 386–396`) mutate authoritative `graph`, `slot_values`, `last_seq`, `credit`, and `revision` *before* `commit_projected_scene` succeeds, and `press_node` applies cell assignments before checking `user_gesture` (`runtime.rs:275–281`). When projection fails, authoritative state diverges from the committed scene, and native renderers discard the bridge return code (`ExactSduiTreeView.swift:562,584,598,613`; `ExactSduiTreeView.java:498,521,536,549`).

### 1.2 P0 — Native 16-delta `credit` fuse & missing native persistent push (`P14`, `LLP 1220.000` D2)

- **Hard 16-delta lifetime cap:** `RemoteRegion::new` initializes `credit: 16` (`remote_runtime.rs:105`) and decrements `credit -= 1` per fresh `SlotDelta` (`:296`), refusing at `0` (`:290–292`). Neither `grant_credit`, `feed_push_chunk`, `reset_push_stream`, nor `resume_cursor` is exported through `sdui/include/exact_sdui.h` or `sdui/host/src/jni.rs`. On iOS and Android, the 17th server action on the same arena fails permanently.
- **Web-only persistent push:** `LLP 1220.000` marks `1220.000/binary-push-streaming` as holding across native demos, yet both `apps/sdui-demo/ios/SduiDemoViewController.swift:172–186` and `apps/sdui-demo/android/SduiDemoMainActivity.java:190–197` fetch finite responses only and never subscribe to `/api/stream`.

### 1.3 P1 — Stale native charts under `PRJ1` Delta (`P1`, `LLP 1220.000` D1)

- `ProjectedScene::to_prj1_bytes` selects changed nodes via `cur != old` (`scene_project.rs:277–288`). `ProjectedChartSpec` (`scene_project.rs:87–92, 757–773`) records only `(mark, series_idx, format, chart_index)` with no digest or revision of the evaluated series points.
- Dragging a slider that changes amortization series points leaves `ProjectedChartSpec` equal, omitting the chart node from the `PRJ1` delta frame. Both native renderers re-lower chart vectors only inside `updateView` for nodes present in the delta (`ExactSduiTreeView.swift:276–292, 618–626`; `ExactSduiTreeView.java:222–235, 556–561`), so native charts remain frozen at mount state during slider scrubs.

### 1.4 P1 — Lossy `PushHub` rollover, missing epoch fence, `u64::MAX` overflow, and Web reconnect hazards

- **Lossy sparse history rollover (`sdui/server/src/push.rs:13–30, 96–155`):** `PushHub` stores the initial `skeleton_framed` plus a 64-entry ring of sparse `SlotDelta`s. Once delta #65 evicts delta #1, any cold or reconnecting client receives the original skeleton plus deltas #2..#65—permanently losing any slot modified only in delta #1 while reporting an up-to-date `last_seq`.
- **Missing epoch fence:** After a server restart, the content-hashed `skeleton_id` is identical while `seq` restarts from `1`. A reconnecting client with `client_last_seq = 50` passes `client_last_seq + 1 >= first.seq` (no upper bound!) and then silently drops all live deltas `1..=50` as duplicates (`remote_runtime.rs:287–289`; `surface-host.mjs:315`).
- **Checked arithmetic panic under mutex (`push.rs:142`):** `client_last_seq + 1` overflows when a client sends `X-Exact-Last-Seq: 18446744073709551615`, panicking while holding `PushHub.channels` lock (poisoning the mutex for the whole server).
- **Web push client hazards (`web/src/sdui/surface-host.mjs:186,190,312,339–398`):**
  - No read stall timeout on `reader.read()` even though keepalives are specified to reset one.
  - `backoffMs = 250` resets immediately on HTTP 200 before any valid frame is decoded/applied, creating an infinite ~4 Hz reconnect loop when a poison frame sits in the server ring.
  - `surface-host.mjs` mixes JS `Number` (`lastSeq = 0`, `Number(frame.seq)`) with `host-core.mjs`'s `BigInt` `lastSeq` (`0n`, `delta.seq <= st.lastSeq`), losing precision above `2^53` and risking mixed-type comparison bugs.

### 1.5 P1 — Server emits frames every conforming client refuses, after committing state (`P13`, `P15`)

- `ScreenSession::diff` (`sdui/server/src/template.rs:917–936`) mutates `self.last_values` and increments `self.seq` *before* checking `patches.len() <= MAX_SLOT_DELTA_PATCHES` (`64`) or `MAX_STRING_BYTES` (`1,024 B`). Wire encoding (`codec.rs:257,262,681–684`) uses silent truncating casts (`as u16`, `as u8`). A 65-slot update or 1,025-byte string emits an unparseable frame and permanently advances server state so retries return `Ok(None)`.
- `JsonlCompiler::done` (`sdui/server/src/jsonl.rs:373–399`) seals a `Skeleton` frame without running the `decode_x3wd` + `WidgetCellGraph::build()` validation enforced by `"patch"` (`jsonl.rs:682–735`), deferring budget and expression errors until downstream mount.
- `StreamDecoder` (`sdui/wire/src/stream.rs:165–169, 183–192`) accepts additional frames after `Frame::Done`, and `PushStreamDecoder` allocates a `Vec<PushEvent>` containing `PushEvent::Keepalive` entries on keepalive pings (`stream.rs:279–282`).

### 1.6 P1 — Unverified native action dispatch, dropped `WidgetEvent`s, fail-open Web check, and FFI panic boundary

- **Native action authorization bypass:** `RemoteRegion::invoke_server_action` (`remote_runtime.rs:317–339`) validates both `envelope_digest` and `allowed_actions`, but `ProjectedAction::Server` (`scene_project.rs:676–685`) drops the digest and neither `ExactSduiTreeView.swift:553–565` nor `ExactSduiTreeView.java:490–499` calls the host to authorize the click before invoking `onServerAction`.
- **Fail-open Web check:** `verifyServerAction` (`web/src/sdui/host-core.mjs:283–291`) skips digest/allowlist enforcement whenever `opts?.envelopeDigest` or `opts?.allowedActions` is omitted.
- **Dropped `WidgetEvent`s:** `exact_sdui_widget_press_node` (`sdui/host/src/ffi.rs:287–306`) discards `outcome.emitted_event`, making native `X3WD` button event emission unobservable.
- **FFI panic boundary:** No `catch_unwind` guards `extern "C"` or `extern "system"` entry points in `sdui/host/src/ffi.rs` / `jni.rs`, while release profiles set `panic = "abort"` (`Cargo.toml:326`).

### 1.7 P1 — Widget remount leaks `CoreSession` slots, drops live edits, lacks unmount ABI, and has profile-collision fallback

- Every `exact_sdui_mount_x3wd_widget` (`ffi.rs:188–197`) replaces the `widgets` map entry with a brand-new `WidgetRegion` (`mounted_slots = empty`, fresh `WidgetCellGraph`), leaving the previous widget's `CoreSession` slots orphaned until arena eviction (increasing aggregate `sandboxed_slots`) and dropping live user cell edits instead of migrating matching `(name, kind)` cells via `migrate_from`.
- Neither C-ABI nor JNI exposes `unmount` / `evict` (`sdui/include/exact_sdui.h:25–73`), so recycled chat-list rows cannot free offscreen widget arenas.
- If a caller passes a `FirstParty` `arena_id` to a `Sandboxed` mount, `WidgetRegion::enter_fallback` (`runtime.rs:375–386`) calls `host.arenas.evict(&mut host.session, self.arena_id)` without checking that the arena's profile is `SubArenaProfile::Sandboxed`—allowing a sandboxed fallback path to evict a first-party arena.
- Early error returns in `mount_skeleton_frame` (`runtime.rs:116–156`) increment the poison-pill attempt counter without clearing it on harmless structural rejections or providing clean recovery boundaries.

### 1.8 P1 — Native reconciliation bugs on iOS and Android (`LLP 1115`, `LLP 1219.002`)

- **iOS leaf-stripping bug (`sdui/apple/ExactSduiTreeView.swift:118–159, 319–332, 387–392`):** `SwitchRowView` and `KpiCardView` subclass `UIStackView`. `childContainer(for:)` casts any `viewsByNode[node.nodeIdx] as? UIStackView` as a wire container, so `reconcileChildren` sees `kids == []` and removes their internal `UISwitch` and KPI `UILabel` subviews on the very first full render! (Android's `childContainer` checks `v instanceof LinearLayout`, which risks the same bug for any composite control or custom host view backed by `LinearLayout`.)
- **Same-`nodeIdx` kind replacement bug (iOS & Android):** When a node at `nodeIdx` changes kind (e.g., `text` → `button`), `obtainView` removes the old view and builds the replacement, but `reconcileChildren` compares only `[nodeIdx]` lists in `childOrderByParent[parentKey]` (`swift:395`, `java:335`), sees identical IDs, and skips attaching the replacement view—leaving a blank slot.
- **Stale `childOrderByParent` cache (iOS & Android):** Removing a node does not clear `childOrderByParent[oldId]` (`swift:308–317`, `java:271–285`), so a container hidden and later re-mounted can remain visually empty.

### 1.9 P1 — `PRJ1` silent truncation at 512 nodes & specification drift

- `ProjectedScene::to_prj1_bytes` (`scene_project.rs:299–311, 372`) silently truncates `selected.len().min(512)` instead of matching profile ceilings (`512` for `Sandboxed`, `4,096` for `FirstParty`) and failing closed with `WireError::BudgetExceeded` if exceeded. `ExactSduiTreeView.swift:163` and `ExactSduiTreeView.java:147` similarly clamp all profiles to `512` even though `FirstParty` admits `4,096` nodes on Web (`host-core.mjs:218`) and `engine/core` (`sub_arena.rs:32–38`).
- `LLP 1220.000` D1 states a 23-byte `PRJ1` header, while the implementation and tests use 25 bytes (`4+1+1+1+4+8+4+2 = 25`).

### 1.10 P1 — Over-advertised vocabulary, broken `EUR`/`GBP` repair hint, Web renderer defects, and Contract lowering lossiness (`P11`, `P15`)

- **Vocabulary drift (`sdui/server/src/diagnostics.rs:21–48` vs. `sdui/wire/src/format.rs:43–57` & hosts):**
  - `CANONICAL_NODE_KINDS` advertises `select`, `tabs`, `table`, `data-table`, `each` (and `jsonl.rs` accepts them), yet neither `host-core.mjs` nor `scene_project.rs` renders attributes `5`, `9`, `10`, `11` or `AppendNode`/`AppendRow`.
  - `CANONICAL_NUM_FMTS` lists `EUR` and `GBP`, while `NumFmt::from_str` rejects both—causing `suggest_closest("EUR", CANONICAL_NUM_FMTS)` to print `"did you mean 'EUR'?"`.
- **Web renderer defects (`web/src/sdui/host-core.mjs:256, 293–379`; `surface-host.mjs:414–421`):**
  - Sinks `0` and `1` both overwrite `el.textContent`; sink `2` overwrites `textContent` on non-inputs. A KPI with both label and value drops its label, and slider/switch/input labels are written inside `<input>`, invisible to users and screen readers.
  - Unstyled `row` (`styleRule == 0`) never gets `display: flex; flex-direction: row`.
  - Conditional visibility sets `el.hidden = !visible`, which inline `display: flex` from `applySpt1` overrides in standard browser CSS (`[hidden]` is only a UA stylesheet `display: none` rule, beaten by inline style!).
  - Charts call `el.replaceChildren()` and remount on every widget pass instead of updating data in place.
  - `mountWidgetSurface` calls `await r.arrayBuffer()` before enforcing the 128 KiB wire ceiling, allowing an oversized response to allocate unbounded browser memory first.
- **Unchecked Web/Rust differential drift (`web/src/sdui.rs:196–262`; `cell-graph.mjs:60–119`):**
  - The differential parity test runs only JS against hardcoded strings instead of comparing Rust vs. JS outputs on shared binary frames.
  - JS omits expression index validation (`cell`/`calc`/`table`/`col` bounds), clamps series counts instead of overflowing (`to = 1e19`), measures string limits in UTF-16 code units instead of UTF-8 bytes, and skips cell kind checks on `setCell`.
- **Contract lowering silent fallbacks (`sdui/server/src/contract_screen.rs:58–70, 162–175, 213–228, 319–330`):** Flattens conditional arms, discards component call arguments/children, replaces dynamic text literals with a bare slot, and synthesizes literal `"press"` actions with no warning or diagnostic.
- **Substring verification theater (`sdui/server/tests/native_bridge_contract.rs:275–307`):** Checks native safety invariants by asserting source files contain substrings like `"512"` and `"16"` rather than exercising behavioral tests (10,000 slider drags, 100+ deltas, 600-node screen, KPI/switch/chart/kind-swap, rollover equivalence).

---

## 2. Proposed Three-RFC Hardening Structure

To turn Exact 3's SDUI stack from a preview slice into a production-hardened cross-platform substrate—while keeping **0 B** cost on `hello` (`P9`), zero process-wide mutable state (`P12`), and Web `host-core.mjs <= 4,608 B` Br / `c1 + c2 <= 6,656 B` Br—we propose partitioning the work into three cohesive sub-RFCs:

1. **`LLP 1222.000` — Live-Byte Sub-Arenas, Atomic Commits, Full `PRJ1` Fidelity, and Native Lifecycle:**
   - Live-byte accounting in `engine/core/src/sub_arena.rs` (refund overwritten string bytes & removed slot bytes while keeping hard peak-live `max_bytes` cap and transactional rollback).
   - Diff-proportional `commit_projected_scene` (skip unchanged property writes, honor `WidgetCellGraph::set_cell` `Ok(false)` no-op short-circuit).
   - Strict stage-then-commit ordering in `WidgetRegion` and `RemoteRegion` (`P13`), plus pre-assignment `user_gesture` validation in `press_node`.
   - Chart series content hash (`series_hash: u64` or `data_rev`) inside `ProjectedChartSpec` and `PRJ1` so `PRJ1` Delta always updates native charts when series points change.
   - Profile-matched `PRJ1` node ceiling (`512` Sandboxed / `4,096` FirstParty), fail-closed `WireError::BudgetExceeded` on encoder overflow, and corrected 25-byte header specification.
   - Complete native lifecycle & security boundary: `unmount_arena`, live-cell-preserving widget remount (`migrate_from` + slot reuse), profile-checked `evict` (sandboxed fallback cannot evict a `FirstParty` arena), host-verified `invoke_server_action` C-ABI/JNI, `WidgetEvent` retrieval from `press_node`, FFI/JNI `catch_unwind` panic containment, and visible error handling on non-zero bridge returns in `ExactSduiTreeView`.
2. **`LLP 1222.001` — Epoch-Fenced Checkpointed Push, Unified Flow Control, and Native Persistent Push:**
   - Materialized current-slot checkpoint inside `PushHub` (state equivalence after arbitrary rollover past 64 deltas: cold, evicted, and uninterrupted clients converge to identical slot values and cursor).
   - Server `epoch: u64` (`X-Exact-Push-Epoch` header + cursor) fencing post-restart sequence numbers so a restarted server never triggers silent delta drops, plus checked/saturating `client_last_seq` arithmetic (`u64::MAX` safe).
   - Single coherent flow-control / delivery contract across Rust, Web, iOS, and Android: export persistent push (`feed_push_chunk`, `reset_push_stream`, `resume_cursor`) over C-ABI/JNI and resolve the broken 16-delta `RemoteRegion::credit` fuse cleanly.
   - Web `surface-host.mjs`: `BigInt`-clean `lastSeq`, real read stall timeout reset by keepalives, backoff reset only after a valid frame decodes/applies (eliminating the 4 Hz poison-frame loop), and `StreamDecoder` rejecting frames after `Frame::Done`.
   - Real persistent binary `X3RS` push wired live in BOTH iOS and Android `apps/sdui-demo` hosts (verified with second-client live push!).
3. **`LLP 1222.002` — Single-Source Vocabulary, Cross-Host Renderer Parity, and Differential Conformance:**
   - One canonical vocabulary definition driving `sdui/wire`, `sdui/server` (`diagnostics.rs`, `jsonl.rs`, `widget_schema_card()`), and Web/native admission (`P15`): resolve `EUR`/`GBP` cleanly and align advertised node kinds with what all 3 hosts actually render (removing unrendered kinds from the advertised card until implemented).
   - Pre-commit wire-limit enforcement in `ScreenSession::diff` (checked casts, `<= 64` patches, `<= 1,024 B` strings before mutating `last_values`/`seq`) and full self-validation (`decode_x3wd` + `WidgetCellGraph::build()`) in `JsonlCompiler::done` and `dry_run_widget()`.
   - Honest diagnostics/refusals in `contract_screen.rs` for unsupported Contract constructs (no silent flattening or dropped component args).
   - Fix iOS `SwitchRowView`/`KpiCardView` leaf-stripping (explicit wire-container tag check on both iOS & Android), same-`nodeIdx` kind replacement, and stale `childOrderByParent` cache cleanup.
   - Fix Web `host-core.mjs` KPI & control labels, default `row` flex, `[hidden]` vs inline `display: flex`, in-place chart updates without teardown, streaming byte ceiling in `mountWidgetSurface`, strict fail-closed `verifyServerAction`, and JS decoder/evaluator parity (expression bounds, series overflow, UTF-8 byte limits, cell kind checks)—within `host-core.mjs <= 4,608 B` Br & `c1 + c2 <= 6,656 B` Br.
   - True Rust-vs-JS differential harness + cross-host behavioral conformance corpus replacing source-substring checks (10,000 slider drags, 100+ deltas, 600-node FirstParty screen, rollover equivalence, chart delta scrub, KPI/switch/kind-swap, Unicode byte limits, malformed expressions).

---

## 3. Open Design Questions for Panel Brainstorming

1. **Live-byte `SubArenaTable` accounting:** Should `SubArenaTable` track per-slot live string byte counts inside `SubArenaTable` itself (via `BTreeMap<(SlotId, ByteSlotKey), usize>` with rollback delta logs), or query `CoreSession` for the previous string length before replacing it? Which keeps `engine/core` minimal, `O(1)` per mutation, and 100% rollback-exact?
2. **`RemoteRegion::credit` vs. unified push flow control:** Should `RemoteRegion` remove the unimplemented 16-delta `credit` fuse completely (relying on bounded per-connection push queues + `DecodeBudget` + HTTP backpressure, matching Web identically), OR keep pull-credit and export `grant_credit` over C-ABI/JNI with an explicit replenishment contract?
3. **`PushHub` rollover checkpoint representation:** When the 64-delta ring rolls over, should `PushHub` (a) keep a materialized `BTreeMap<u16, ScalarValue>` of current slot values and emit a single synthetic checkpoint `SlotDelta` (chunked `<= 64` patches if >64 slots modified) immediately after `Init`+`Skeleton`, or (b) patch/re-encode the `Skeleton` frame itself with current defaults? How does option (a) interact with `ScreenSession` (`sdui/server/src/template.rs`) and >64 modified slots?
4. **Epoch fencing wire placement:** Should the server `epoch: u64` travel as an HTTP response/request header (`X-Exact-Push-Epoch` alongside `X-Exact-Skeleton-Id` / `X-Exact-Last-Seq`) so zero `X3RS` wire bytes change (`WIRE_VERSION = 1`), OR inside `Frame::Init`? What happens on first connect vs. server restart?
5. **`PRJ1` chart invalidation & node ceiling:** Should `PRJ1` keep `PRJ1_VERSION = 1` with a new flag bit or extend `PRJ1_FLAG_CHART` (11 bytes instead of 7, adding `series_hash: u64` or `data_rev: u32`)? And for `FirstParty` `4,096`-node screens, is raising `PRJ1` `FirstParty` ceiling to `4,096` (keeping `Sandboxed` at `512`) sufficient without adding pagination/streaming to `PRJ1`?
6. **Vocabulary & `EUR`/`GBP` disposition:** Should we add real `EUR` (`€`) and `GBP` (`£`) formatting to `sdui/wire/src/format.rs` + `web/src/sdui/cell-graph.mjs` (tiny ~30 B Br) and prune unrendered node kinds (`select`, `tabs`, `table`, `data-table`, `each`) from `CANONICAL_NODE_KINDS` + `widget_schema_card()` until rendered across all 3 hosts, OR implement any of them now?
7. **Web `host-core.mjs` Brotli budget (`<= 4,608 B` Br):** With expression validation, fail-closed `verifyServerAction`, KPI/control labels, default `row` flex, visibility fix, and chart reuse, what is the cleanest minimal DOM/CSS representation (e.g., `<label>` wrappers vs. `aria-label` + CSS rules vs. helper factoring into `cell-graph.mjs`) that stays comfortably under `4,608 B` Br (`host-core.mjs`) and `6,656 B` Br (`c1 + c2`)?
8. **Scope discipline & cuts:** What should explicitly be **cut or deferred** from `LLP 1222` (e.g., raw `SIR1` application in `FirstParty`, Web `publish.rs` module splitting for remote-only apps, `math`/`diagram` binary attribute wiring in `host-core.mjs` vs. keeping them in optional leaves) so all three sub-RFCs land cleanly, stay under file/piece ceilings, and pass real device verification?

---

## 4. Disposition and Adopted Sub-RFCs

Following architectural design review, the findings and open questions resolve into three concrete sub-RFCs and explicit cuts/deferrals:

| Item | Disposition | Governing Sub-RFC / Rationale |
|---|---|---|
| Per-slot generation-checked live-byte ledger in `SubArenaTable` + `evict_checked` + `unregister` + removal of `raw_checked` | **Adopt** | [LLP 1222.000](1222.000-sdui-live-byte-arenas-atomic-commits-and-native-lifecycle.rfc.md) D1 (O(1) per write, 0 B on non-SDUI `CoreSession`) |
| Stage-then-commit `WidgetRegion`/`RemoteRegion`, `set_cell -> Result<bool, _>` no-op short-circuit, diff-proportional projection, empty-string patch fix, visibility cascade | **Adopt** | [LLP 1222.000](1222.000-sdui-live-byte-arenas-atomic-commits-and-native-lifecycle.rfc.md) D2 (`P1`, `P12`, `P13`) |
| `PRJ1` v1 host-side `series_hash` chart invalidation, profile-matched `512`/`4,096` ceilings (fail-closed), 25-byte header spec, monotonic host revisions | **Adopt** | [LLP 1222.000](1222.000-sdui-live-byte-arenas-atomic-commits-and-native-lifecycle.rfc.md) D3 (zero wire breakage, lossless chart deltas) |
| Native `unmount_arena`, `invoke_server_action`, `widget_take_event`, cell-migrating slot-preserving remount, revision ack, quarantined `-6`, visible error handling | **Adopt** | [LLP 1222.000](1222.000-sdui-live-byte-arenas-atomic-commits-and-native-lifecycle.rfc.md) D4 (`P9`, `P13`, complete native lifecycle) |
| Delete `RemoteRegion::credit`; epoch-fenced `PushHub` with `ScreenSession` materialized checkpoint (`seq-k+1..=seq`), zero-alloc keepalives, native persistent push in iOS/Android demos, Web `BigInt` + stall timer + progress-gated backoff | **Adopt** | [LLP 1222.001](1222.001-sdui-epoch-checkpointed-push-and-native-streaming.rfc.md) D1–D5 (state equivalence across rollover/restart, `WIRE_VERSION = 1`) |
| Single-source vocabulary in `sdui/wire`, pre-commit `ScreenSession::diff`, `JsonlCompiler::done` self-validation, honest `contract_screen.rs` refusals, native wire-container reconciliation, Web renderer/decoder parity + UTF-8 emitter fix + true Rust-vs-JS differential corpus | **Adopt** | [LLP 1222.002](1222.002-sdui-single-source-vocabulary-cross-host-parity-and-conformance.rfc.md) D1–D5 (`P9`, `P11`, `P13`, `P15`, `P16`) |
| `RemoteRegion::credit`; `EUR`/`GBP`; unrendered kinds (`select`, `tabs`, `table`, `data-table`, `each`); `PRJ1` v2/pagination; `catch_unwind` under release `panic = "abort"`; `epoch` in `Frame::Init` | **Cut** | Redundant protocols, locale decisions without consumer, release-inert guards, or unnecessary wire version bumps |
| Raw `SIR1` application in `FirstParty`; remote-only `web/src/sdui/publish.rs` module splitting; binary `math`/`diagram` in `host-core.mjs`; general Contract expression lowering | **Defer** | Keep optional leaves and `P9` ceilings tight until a shipping consumer measures them (`rules/DEFERRED.md`) |
