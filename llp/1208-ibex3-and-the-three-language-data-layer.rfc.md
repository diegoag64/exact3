# LLP 1208: ibex3, the three-language data layer, and the native carrier swap gate

**Type:** RFC
**Status:** Draft, 2026-12-03. Implementer: `ibex3` and `js/` maintainers; shipping app consumer: M2 offline Notes and feed apps (`LLP 1207` D1, `LLP 1198.001` D5).
**Systems:** `js/api/`, `js/value/`, `js/hermes/`, `store/collection-api/`, `store/collection-host/`, `data/actor-api/`, `host/web-js/`, `web/`
**Related:** LLP 1172 (P1, P3, P9, P11, P12, P14, P15, P16), LLP 1172.005 (E8, E14, E17, E19, E20), LLP 1172.017, LLP 1172.026, LLP 1177.010, LLP 1177.023, LLP 1189, LLP 1189.000, LLP 1189.002, LLP 1189.004, LLP 1192, LLP 1196, LLP 1198, LLP 1198.000, LLP 1198.001, LLP 1203, LLP 1203.002, LLP 1206, LLP 1207

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1208/web-first-app-contract` | App-visible TypeScript collection, store, and mixed Rust+TypeScript APIs stay coarse, door-checked, and asynchronous on both native and web, with zero synchronous user-authored cross-language shared memory (D1). | — | unmeasured |
| `1208/canonical-byte-frame-seam` | Native JavaScript carriers exchange canonical shape-keyed byte frames without per-field cross-engine traits, and any engine-private slot fast path matches `LLP 1198.001` D2 ordinary `[[Get]]` semantics on getters, proxies, mutated shapes, and exact integer bounds (D2). | — | unmeasured |
| `1208/web-typed-slab` | On the web, flat Contract-shaped record batches cross Rust WebAssembly ↔ TypeScript via a deterministic 8-byte-aligned packed binary slab (`TypedSlab` v1: `wasmMemory.buffer` within a worker, Transferable `ArrayBuffer` across workers with direct viewport reads to the collection worker, zero `COOP`/`COEP` required), matching Rust (`js/value/src/slab.rs`) and JS (`host/web-js/typed-slab.js`) bit-for-bit across Unicode/Option fields and refusing malformed headers, mismatched schema hashes, non-finite numbers, and out-of-bounds slices (D6). | `cargo test -p exact-js-value --no-fail-fast` | holds |
| `1208/template-stateless-burst` | Stateless calls reset from an in-memory snapshot template (including external `ArrayBuffer` resets and `BoundCallback` preservation) match fresh `.ibc` evaluation on values, exceptions, and host effects across all three pinned SDK bundles without cross-call leakage (D3). | — | unmeasured |
| `1208/ibex3-swap-gate` | `ibex3` replaces Thin Hermes as the default native carrier behind `js/api` only if one pinned commit clears all eight qualification gates (Gate 0 baseline, real 15-fixture SDK matrix, settled ES2024 Test262 ledger, prelude/`Intl`/Darwin reclamation, physical-phone Pairs A–C with a declared margin over Thin Hermes with `LLP 1207` D3 Pair C policy, burst/stateful retention, OTA security/versioning/debugging, P9, and seam semantics) within the post-M2 three-week phone window (D4, D5). | — | unmeasured |
| `1208/pay-for-use` | Apps declaring no TypeScript data module link zero optional JS carrier code and incur zero incremental binary size or startup work over baseline `hello` and declared-source builds (P9, D5). | — | unmeasured |

## Summary

Exact 3's data layer separates responsibilities across three languages (`LLP 1172.026`, `LLP 1192`, `LLP 1198.001`, `LLP 1203`, `LLP 1207`): Contract declares schemas, sources, collections, and closed write rules; Rust owns the store, collection engine, sync client, and host capabilities; and TypeScript provides app logic and npm SDK integration.

With `LLP 1198.001` D1 and D3 already routing unread bulk feeds directly through declared Rust sources (bringing plain feeds to `1.02×` Rust and visible 50-row pages to `1.2 ms`), the remaining carrier tradeoffs on Thin Hermes (`LLP 1198.001` §1, `LLP 1198` §4) are:

1. **Pair C — stateless isolation bursts:** Creating and evaluating a fresh `HermesRuntime` on a real 78–360 KB library bundle costs `2.00–4.29 ms` per call when a single `0.8 MB` spare runtime starves—though `LLP 1207` D3 also permits per-turn reuse, spare pools, or actor routing on Thin Hermes (`0.07 ms` with a ready runtime and deferred teardown).
2. **Pair B — interpreter throughput, RSS, and maintenance:** Thin Hermes `MinSizeRel` links at `+1,408.7 KiB` iOS (`INTL=OFF`) with `5.36–5.81 MiB` fresh-context peak (`9.09–9.70 MiB` warm), runs TypeScript loops `~5–8.5×` slower than Rust, and carries a multi-target C++/CMake patch stack (`js/hermes-sys/`).

A clean-slate Rust JS/TS VM (`ibex3`, in a sibling repository, distinct from the stopped safe-Rust `js/vm` prototype of `LLP 1189`) shows strong synthetic Linux x86-64 numbers (`21/21` wins over the Hermes CLI and QuickJS-NG, `3.0–10.4 MiB` RSS, `< 1.0 ms` per 4,096 rows on `ibex-seam`), **but has not yet been tested against `exact3/js/test262`, real npm SDK bundles (`zod@4.6.7`, `effect@4.0.5`, `convex@1.49.0`, or `js/conformance/matrix.toml`), `js/prelude` + `js/intl`, or linked Thin Hermes on phones.**

This RFC settles how `ibex3` fits into Exact 3's three-language data layer without destabilizing M2 (`LLP 1207` D1, D3) or breaking Web parity:

- **D1. Keep the three-language division and Web-first app contract unchanged.** App-visible collection and store APIs stay coarse, asynchronous, and door-checked across both Web (Worker 1 ↔ Worker 2) and Native (module thread ↔ store thread). `ibex-seam` is an **engine-private optimization**, never a synchronous app-facing store API or a user-authored cross-language memory seam.
- **D2. Keep `js/api` narrow over canonical shape-keyed byte frames; keep Rust value models distinct.** Do not introduce per-field `RowSink`/`RowReadView` traits into `js/api`. Removing `StatelessDispatcher::answer`'s redundant `bytes → exact_plan::Value → wire bytes` round-trip is a carrier-neutral change decided on its own merits under `LLP 1198.001` (not held hostage to `ibex3`). Keep `exact_plan::Value` and `exact_collection_api::Value` separate. Inside `ibex3`, implement real ordinary `[[Get]]`/`[[Set]]` accessor invocation shared by bytecode and `ibex-seam` before enabling `&'a Vm` slot reads for proven plain data-property shapes.
- **D3. Sound in-memory snapshot templates for Pair C bursts; stateful `explore/` deferred.** `VmSnapshotTemplate` must reset a pre-mapped reusable cage, allow fixed static realm-prelude host-binding slots rebound on reset (while forbidding *invoking* host capabilities during init), reset/copy any reachable mutable external `ArrayBuffer` backing stores, preserve or reject `BoundCallback` tables soundly, and support multi-module loading (or native Rust `js/prelude`). Stateful `explore/` VM checkpointing stays deferred outside this RFC.
- **D4. Gate 0 falsifier first, zero premature `exact3` churn, and phone clock decoupled from M2.** M2 ships on Thin Hermes on schedule (`LLP 1207` D1, D3). Work begins **immediately inside `ibex3` with Gate 0** (running `ibex3` as-is against `exact3/js/test262` and real `zod`/`effect`/`convex` bundles) before investing in `ibex-seam` or `VmSnapshotTemplate`. The three-week physical-phone clock starts **only once M2's `LLP 1198.001` D5 Thin Hermes phone baseline lands** (never duplicating M2's phone harness).
- **D5. Settled ES2024 Test262 denominator, fair Thin Hermes baseline, declared win margin, and operational readiness.** Settle the Test262 denominator upfront (ES2024 strict scope: Stage-3 `Temporal` and disabled `eval`/`Function` marked unsupported, with Thin Hermes scored on the exact same selection). Compare Pair C against Thin Hermes **with `LLP 1207` D3's isolation policy** alongside fresh-per-call; never swap on a tie (require a material margin plus stateful iOS `MADV_FREE_REUSABLE` retention, `.ibc` fuzzing, versioned `.ibc`, and source-mapped debugging before retiring `js/hermes-sys`).
- **D6. Web parallel to `ibex-seam`: Contract-derived `TypedSlab` over `wasmMemory.buffer` and Transferable `ArrayBuffer` (two workers, direct viewport reads, zero `COOP`/`COEP`).** Within a worker, pure-compute Rust WebAssembly and TypeScript share `wasmMemory.buffer` synchronously through a deterministic 8-byte-aligned packed binary slab (`TypedSlab` v1, derived from `exact_js_value::Shape`). Across workers, the collection store stays in Worker 2 (`store/collection-host/collection-worker.mjs`) with direct viewport reads (`view-frame.mjs`) over Transferable `ArrayBuffer` slabs—requiring zero `COOP`/`COEP` headers. `SharedArrayBuffer` is not required; it remains an optional engine-private transport if a deployment already runs `crossOriginIsolated`.

---

## 1. Decisions (D1–D6)

### D1. Three-language responsibilities and the Web-first app contract

Owning a Rust JS/TS VM changes how fast the *native engine boundary* can decode and encode values, not the programming model an app sees across platforms:

| Language | Owns in the data layer | Standing under `ibex3` |
|---|---|---|
| **Contract** | Single schema authority (`Plan::types` → Rust types, TS `.d.ts`, and engine-internal shapes), declared HTTP/collection sources (`LLP 1198.001` D1), collection/window declarations, UI bindings, and closed synced write rules (`LLP 1203.002`). | **Unchanged.** `ibex-seam` relies on static Contract shapes to pre-build `ShapeId`s once per realm. Unread bulk feeds still stay out of every JS heap (`0 ms` via declared sources). Synced write rules stay closed Contract `operation`s for build-time static read/write/step bounds. |
| **Rust** | `store/`, `store/collection/`, `sync/`, `loader/`, decoders, host capabilities (`fs/`, `secrets/`, `js/intl/`), games (`game/`), and heavy/shared user compute crates. | **Unchanged.** Exact owns durable storage, crash-cut atomicity, windows, and account-partition fencing once (P11). |
| **TypeScript** | Default app data logic, orchestration, custom sync/fetch adapters, transforms over bounded windows, and npm SDKs. | **Unchanged in surface; faster on native if D5 clears.** Targets Pair B (loop throughput/RSS), Pair C (burst isolation), and eliminating the C++ Hermes patch stack without inventing a native-only dialect. |

**Web-first boundary invariants:**
1. **Asynchronous, batch-oriented store access on every host:** On Native, `store/collection` runs on its own partition store thread while TypeScript runs on the module thread (`LLP 1172.026` §2.2, `LLP 1198` D3). On Web, `store/collection` runs in Worker 2 while TypeScript runs in Worker 1 behind `MessageChannel` (`LLP 1192` D1). Therefore, app-visible TypeScript APIs for collection windows, queries, and transactions are **coarse, asynchronous, and door-checked** on every platform—matching `LLP 1198.001` D3 (opaque handles, projections, bounded window copies) and `LLP 1192` D1 (turn-boundary batches verified against `(correlation, grant_id, account_partition_epoch)`). Native never exposes a synchronous in-heap `RowCursor` or live `&Vm` store transaction that Web cannot match without `SharedArrayBuffer` / cross-origin isolation.
2. **Coarse mixed Rust + TypeScript composition:** App-authored mixed Rust and TypeScript code continues to meet through declared sources, collections, and follower cursors (`LLP 1172.026` §3.2, `data/src/mixed.rs`). Exact does not expose synchronous user-authored Rust ↔ TypeScript shared memory, avoiding re-entrancy, GC-safepoint coupling, and native-vs-Web cliffs.
3. **Off-UI, off-engine thread (`LLP 1172.005` E8):** `ibex3`'s stop-the-world generational GC runs strictly on the session's module/actor thread, never on the UI thread or engine owner thread.

### D2. Canonical shape-keyed byte frames; distinct Rust value models; real `[[Get]]` in `ibex3`

1. **Keep `js/api` narrow — canonical shape-keyed byte frames in and out:**
   - Today `StatelessDispatcher::answer` (`js/api/src/lib.rs:274`) decodes `call.args: Vec<u8>` into `Vec<exact_plan::Value>`, and `js/hermes/src/lib.rs:384` re-encodes that slice into wire bytes—then decodes the reply into `exact_plan::Value` only to call `.to_bytes()`.
   - Eliminating intermediate `exact_plan::Value` trees does **not** require a per-field `RowSink` / `RowReadView<'a>` trait on `js/api` (which would force one Rust→C++ crossing per field on Thin Hermes and leak VM borrow lifetimes).
   - That carrier-neutral byte-frame improvement belongs under `LLP 1198.001` for M2 on its own merits (not gated on `ibex3`); during out-of-tree S1 qualification, both Thin Hermes and `ibex3` are measured through the same canonical byte-frame interface (via a minimal out-of-tree patch if `LLP 1198.001` has not yet landed it). Each carrier translates directly between canonical bytes and its own JS heap: generated positional C++ in Thin Hermes, `ibex-seam` internally in `ibex3`, and transferred `ArrayBuffer` frames on Web.
2. **Keep `exact_plan::Value` and `exact_collection_api::Value` distinct:**
   - `exact_plan::Value` (`Number | Bool | String | Unit | Option | List | Record`, size-locked at 16 bytes) and `exact_collection_api::Value` (`Null | Unsigned(u64) | Signed(i64) | Number(f64) | Boolean(bool) | Text(String) | Bytes(Vec<u8>)`) serve different layers and stay separate.
   - `ibex-seam` does **not** invent `BigInt` fields or a new `Enum` value variant ahead of Contract/`exact_plan` (`BigInt` throws under `JSON.stringify` and lacks a Contract/Web round-trip rule).
   - Collection rows project to Contract-declared shapes at the door (`plan/src/collection.rs`); payload-bearing enums cross as `LLP 1196`'s tagged records (one pre-registered `ShapeId` per variant); raw binary bodies remain host-owned `ArrayBuffer`s obeying `BufferOwnership::DetachedOnReturn` (`LLP 1198` D3); and exact integer fields enforce `LLP 1198.001` D1's refusal rule (`|n| ≤ 2^53 - 1`, never silently rounding `2^53 + 1`).
3. **Real `[[Get]]`/`[[Set]]` prerequisite inside `ibex3` (`LLP 1198.001` D2 parity):**
   - `LLP 1198.001` D2 requires reading a JS object by declared shape via one ordinary property read per declared field, in declared order—which may run getters or `Proxy` traps and throw.
   - Today `ibex3`'s `Object.defineProperty` stores getters under hidden `\0@get:` keys while writing `undefined` into the named slot, `SHAPE_FLAG_HAS_ACCESSOR` is never set or checked, and `get_prop_by_atom` returns `Value` (never invoking getters and unable to propagate getter throws).
   - Therefore, implementing **one ordinary `[[Get]]`/`[[Set]]` operation** (returning `Result<Value, Value>`, setting `SHAPE_FLAG_HAS_ACCESSOR`, invoking getters and `Proxy` traps along the prototype chain) shared by bytecode and `ibex-seam` is a mandatory language prerequisite in `ibex3`. Only after ordinary `[[Get]]` works may `ibex-seam` take its `&'a Vm` direct-slot fast path on proven plain data-property `ObjectCell`s (`!may_have_accessor` on receiver and prototype chain).
   - Zero-copy `intern_borrowed_ascii` (`FLAG_HOST_ARENA`) stays strictly scoped to a synchronous turn where `end_seam_turn` promotes or collects all nursery cells before the Rust input slice is released (`LLP 1198` D3).

### D3. Sound in-memory `VmSnapshotTemplate` for Pair C; stateful `explore/` deferred

1. **Stateless v1 burst isolation (`VmSnapshotTemplate`):**
   - Serialized `IBS0` file restore (`Vm::from_snapshot`) allocates a new mmap cage, rebuilds `AtomTable`/`SymbolTable` hash maps and `ShapeTable`, recompiles every live `RegExp`, and reloads `.ibc` on every call—unsuitable for sub-millisecond mobile bursts.
   - Furthermore, three soundness requirements bind any reusable-cage template reset in `ibex3`:
     1. **Prelude `HostCap` bindings & multi-module loading:** `exact3/js/prelude/src/prelude.js` unconditionally closes over five static host capability callbacks (`__exact_console`, `__exact_random_bytes`, `__exact_random_uuid`, `__exact_sha_digest`, `__exact_url_parse`), and `ibex3`'s `Vm` currently holds only a single `LoadedModule` (`ClosureCell.module_id == 0`). `ibex3` must either support multi-module `Vec<LoadedModule>` dispatch or provide `js/prelude` as native Rust builtins, and `VmSnapshotTemplate` must allow fixed, static realm-prelude host-binding slots (rebound to the active call's `host_cap_handler` on each reset) while forbidding **invoking** any host capability during top-level template init and forbidding user-minted capability handles.
     2. **External mutable allocations (`ArrayBuffer`s) & `BoundCallback`s:** External `ArrayBuffer` backing bytes live *outside* the GC cage; `memcpy`-ing the cage back without resetting/copying external backing buffers would leak one call's writes into the next. Likewise, Rust-side `BoundCallback` entries (`Function.prototype.bind`, `Proxy.revocable`, built-in iterators) live outside the cage. Every reachable mutable external allocation and callback table must have an explicit reset/copy rule (counted in burst timing), or disqualify the module so it falls back cleanly to fresh `.ibc` evaluation.
     3. **Equivalence proof:** Eligibility is checked across all three pinned SDK bundles (`zod`, `effect`, `convex`), reporting eligibility for each, measuring the fresh-evaluation fallback for any ineligible bundle, and verifying differential equivalence (return values, exceptions, and host effects) between template-reset and fresh evaluation.
2. **Stateful `explore/` actors deferred (outside this RFC's swap gate):**
   - `LLP 1192` D1's eleven actor schedules test host/store/door/Web invariants (`Store::commit` unknown fate, epoch fencing, forged grants, credit backpressure, bfcache, late OPFS handles), and `explore/` deduplicates on canonical state bytes (`explore/README.md`).
   - `IBS0` rejects `HostCap`-bearing actor heaps by design, depends on creation order rather than canonical state digests, omits store and door state, and cannot run the two Web-host schedules. `LLP 1192`'s schedules stay on the hostless door explorer + `store/faults` (`LLP 1207` D3); deterministic TS actor exploration (via prefix replay or joint in-memory `(VmState, CapSlotTable, ActorDoor)` checkpoints) is deferred to a post-swap RFC.

### D4. Gate 0 falsifier first; zero premature `exact3` edits; phone clock decoupled from M2

- **M2 stays on Thin Hermes (`LLP 1207` D1, D3):** Nothing in this RFC delays M2's Shop and offline Notes physical-device decision record or adds unlinked crates to `exact3`'s root workspace (`rules/DEFERRED.md`).
- **Day 1–3 Gate 0 falsifier first (inside `ibex3`):** Before writing `VmSnapshotTemplate`, `ibex-seam` extensions, or `js/intl` wiring, plug `ibex3` **as-is** into `exact3/js/test262` and run `zod@4.6.7`, `effect@4.0.5`, and `convex@1.49.0` through `ibex-compile` + `ibex-vm`. Publish the exact baseline Test262 pass rate (alongside Thin Hermes on the exact same selection), the SDK failure taxonomy, and the projected engineering/size/RSS cost of closing the gap. If the baseline cannot plausibly clear the ES2024 Test262 and SDK bars without blowing binary size/RSS budgets, stop immediately.
- **Phone clock decoupled from M2:** M2's linked Thin Hermes phone apps (`LLP 1198.001` D5) and Android host do not exist yet. Desktop Gates 1–3 run now inside `ibex3`; the **three-week physical-phone qualification window (S1)** starts **only when M2's `LLP 1198.001` D5 Thin Hermes phone record lands**, reusing M2's exact apps and harness rather than pulling M2 engineers onto duplicate harness work.

### D5. Eight-point swap gate, settled Test262 denominator, win margin, and stop rule

`ibex3` replaces Thin Hermes behind `js/api` (amending `LLP 1198` D5 and `LLP 1207` D3) **only** if one pinned `ibex3` commit clears all eight gates within the post-M2 three-week phone window:

| # | Gate | Requirement |
|---|---|---|
| 1 | **Real-SDK matrix** | Gate 0 starts with unmodified bundled `zod@4.6.7`, `effect@4.0.5`, and `convex@1.49.0` (`LLP 1198.000` §5); final swap clears the full pinned 15-fixture `js/conformance/matrix.toml` (including `convex/browser` subscriptions with recorded socket/timer traffic) in `ibex3`'s hardened profile (`lockdown_intrinsics`, `eval` disabled), matching Node/Hermes answers and `LLP 1189` §7/§9 per-workload throughput/memory floors. |
| 2 | **Settled ES2024 Test262 ledger** | Pin `exact3/js/test262` (`4db99ac`) to ES2024 strict-module scope with an explicitly published denominator: Stage-3 `Temporal` (6,656 files, outside ES2024) and explicitly disabled `eval`/`Function` under the hardened profile marked unsupported (never narrowed to SDK features). Score **both** `ibex3` and Thin Hermes on that exact selection. At swap: `ibex3 ≥ Thin Hermes` with every remaining failure classified and zero failures in features used by the 15-fixture SDK matrix, plus `≥ 98%` overall on the settled ES2024 denominator (or an explicit ratchet before public beta if Thin Hermes itself scores below 98%), with `IBEX_GC_STRESS=1` and Clang ASan/UBSan green. |
| 3 | **Host runtime, `Intl`, & iOS reclamation** | Deterministic Unix-epoch host clock (fixing `Date.now()` and `new Date()`), seeded `AgentStream` crypto, `ArrayBuffer` detach (`BufferOwnership::DetachedOnReturn`), multi-module or native `js/prelude`, `js/intl` (`icu4x` `BufferProvider`), and Darwin `MADV_FREE_REUSABLE` reclamation (replacing `MADV_DONTNEED`, which does not reduce iOS `ri_phys_footprint`/Jetsam charge). |
| 4 | **Physical-phone Pairs A–C with declared win margin (`LLP 1198.001` D5)** | Side-by-side release builds of **Rust**, **linked Thin Hermes** (`MinSizeRel`, `+1,408.7 KiB` baseline—both fresh-per-call AND with `LLP 1207` D3's Pair C isolation policy), and **`ibex3`** on iPhone 12/SE and a mid-range Android phone. **Never swap on a tie:** `ibex3` must deliver a material user-visible win that pays for permanent VM ownership (lower linked binary delta including `js/prelude`+`js/intl`, ≥ 30% lower peak `ri_phys_footprint` / RSS on real SDK workloads, and faster Pair B execution without regressing Pair A or Pair C against optimized Thin Hermes). |
| 5 | **Pair C burst, containment, & stateful retention** | All three pinned SDK bundles tested on 20-call bursts (reporting template eligibility and fresh-eval fallback, with ceilings set from M2's first Thin Hermes phone reading); all `LLP 1198` Step 3 containment tests pass (memory cap incl. `ArrayBuffer`s, runaway fuel/watchdog, 0 retained dead VMs); and a multi-minute stateful actor retention run on iPhone 12 + Android verifies `ri_phys_footprint` and p99 major-GC pause under the two-semi-space old gen before `js/hermes-sys` may be retired. |
| 6 | **OTA security & developer operations** | Fuzz-tested `.ibc` verifier and `dispatch.c` over malformed/adversarial OTA bytecode (zero UB/crashes); explicit versioned `.ibc` compatibility contract (ending "breaks freely"); source-mapped JS/TS stack traces and basic debugger/profiler parity for app developers. |
| 7 | **Pay-for-what-you-use (P9)** | Zero linked optional JS carrier code and zero incremental binary size or startup work over baseline `hello` and declared-source builds (preserving shared `exact_js_value::declared::project` used by Rust fetch paths). |
| 8 | **Seam semantic parity** | Seeded tests prove real `[[Get]]`/`[[Set]]` and `ibex-seam` match `LLP 1198.001` D2 on getters, `Proxy` traps, mutated shapes, exact-integer refusal (`2^53 + 1`), and detached host buffers. |

**Stop rule (`LLP 1207` §1):**
1. **Gate 0 stop:** If `ibex3`'s baseline ES2024 Test262 and real-SDK failure taxonomy show that closing compliance requires a rewrite that erases its size/RSS advantage or exceeds the desktop budget, stop before opening S0b/S1.
2. **Phone stop:** Once M2's `LLP 1198.001` D5 record starts the 3-week S1 clock, if `ibex3` misses any of Gates 1–8 on physical phones at week 3, qualification stops: Thin Hermes ships through public beta unchanged, and `ibex3` stays out-of-tree until reopened by an explicit owner decision.

### D6. Web parallel to `ibex-seam`: `TypedSlab` v1 + 2-Worker Transferable `ArrayBuffer` (zero `COOP`/`COEP`)

Large mixed Rust + TypeScript web applications (such as a multi-channel chat client with 64,000 messages across 2,000 channels) face two distinct crossings on the web:

1. **Same-worker Rust WebAssembly ↔ TypeScript** (pure compute: markdown/mention scans, diffing, search filtering, compression, crypto): both already share `wasmMemory.buffer` synchronously with zero cross-origin isolation headers.
2. **Cross-worker App TypeScript (Worker 1) ↔ Store / Collection Rust WebAssembly (Worker 2) ↔ UI (Main thread):** must keep 60/120 fps scroll viewport fills unblocked while Worker 1 processes incoming multi-hundred-message network bursts.

Three web architectures were prototyped and measured in Chrome (64,000 8-field Unicode `Message` records across 2,000 channels; 1,000-message concurrent gateway bursts; `crossOriginIsolated = false` verified for A and B, `5 µs` timer for apples-to-apples comparison):

| Measurement (Chrome) | 1-Worker (`wasmMemory`) | 2-Worker Transferable *(via App Worker)* | **2-Worker Transferable *(direct to Store Worker)*** | 2-Worker `SharedArrayBuffer` (`Atomics`) |
|---|---:|---:|---:|---:|
| Requires `COOP`/`COEP`? | No | No | **No** | Yes |
| Heavy burst (~13.3 ms) scroll p99 (50 rows) | 13.765 ms | 13.655 ms | **0.115 ms** (120× lower) | 0.240 ms (`waitAsync`) |
| Worker 1 ↔ Store RPC (50 rows, decoded JS) | 0.009 ms mean | — | **0.024 ms mean** (0.020 med) | 0.014 ms (`wait`) / 0.017 ms (`waitAsync`) |
| Worker 1 ↔ Store RPC (2,000 rows, ~340 KB) | 0.227 ms mean | — | **0.299 ms mean** (0.265 med) | 0.258 ms (`wait`) / 0.283 ms (`waitAsync`) |

Same-worker Rust WebAssembly ↔ TypeScript marshaling over `wasmMemory.buffer` (8-field `Message` records with ASCII + Unicode/emoji):

| Batch & Direction | `TypedSlab` (`SlabView`) | `TypedSlab` (JS objects) | Per-field FFI | JSON over `wasmMemory` | `TypedSlab` vs JSON |
|---|---:|---:|---:|---:|---:|
| 50 rows Rust → JS | **0.004 ms** | **0.004 ms** | 0.010 ms | 0.021 ms | **5.3× faster** |
| 50 rows JS → Rust | — | **0.010 ms** | 0.017 ms | 0.029 ms | **2.9× faster** |
| 4,096 rows Rust → JS | **0.480 ms** | **0.445 ms** | 0.940 ms | 2.060 ms | **4.6× faster** |
| 4,096 rows JS → Rust | — | **0.920 ms** | 1.440 ms | 2.655 ms | **2.9× faster** |

**Design consequences settled by measurement:**

1. **Two-worker Transferable `ArrayBuffer` with direct viewport reads is the web default (zero `COOP`/`COEP`).** This directly validates `store/collection-host/collection-worker.mjs` + `view-frame.mjs`: viewport reads travel on their own `MessagePort` straight to Worker 2 without queuing behind Worker 1's JavaScript bursts, achieving `0.115 ms` p99 under burst load (`120×` better than 1-worker or via-app routing) with `crossOriginIsolated = false`.
2. **`SharedArrayBuffer` is not required.** Over real 50-row and 2,000-row payloads, `SAB` + `Atomics` saves only `7–10 µs` per 50-row RPC while imposing `COOP: same-origin` + `COEP` (which breaks third-party embeds per `LLP 1172.017`, OAuth popups, and Safari's lack of `credentialless`), preventing Worker 2 from servicing direct `postMessage` reads while blocked in `Atomics.wait`, and triggering extra copies around WHATWG's `TextEncoder`/`TextDecoder` `SAB` restriction. Because `TypedSlab` v1 is a plain byte buffer, `SAB` stays an optional engine-private transport only when an origin is already isolated.
3. **`TypedSlab` v1 binary layout (`js/value/src/slab.rs` & `host/web-js/typed-slab.js`):**
   - Applies to any flat Contract `Shape::Record` whose fields are `Number`, `Bool`, `String`, `Unit`, or `Option<Number | Bool | String>` (nested `List`/`Record` fields fall back to canonical value bytes).
   - **32-byte header (little-endian, 8-byte aligned):** `magic` (`0x54534C31` = `"TSL1"`), `flags` (`bit 0 = STR_OFFS_UTF16`: string `(offset, len)` pairs are UTF-16 code-unit indices into the decoded UTF-8 pool; `0 = STR_OFFS_UTF8`: UTF-8 byte indices), `row_count`, `row_stride` (multiple of 8), `field_count`, `string_pool_offset`, `total_bytes`, and `schema_hash` (FNV-1a 32-bit digest of declared field names and column kinds).
   - **Row layout (compiled deterministically from `Shape` on both Rust and JS, P11):** all `Number` / `Option<Number>` columns first (`f64`, 8-byte aligned for direct `Float64Array` access), then `String` / `Option<String>` columns (`(u32 off, u32 len)`, 4-byte aligned for direct `Uint32Array` access), then `Bool` / `Option<Bool>` bytes (`u8`), then an optional-field presence bitset (`ceil(opt_count / 8)` bytes), padded to an 8-byte multiple.
   - **String pool:** contiguous UTF-8 bytes. On Rust → Web (`STR_OFFS_UTF16`), Rust tracks UTF-16 code-unit offsets (fast-pathed when `s.is_ascii()`) so JS decodes the entire slab with **one** `TextDecoder.decode(pool)` call and reads strings via `pool.slice(off, off + len)` (lazily in `TypedSlabView` or eagerly in `decodeSlabObjects`). On Web → Rust (`STR_OFFS_UTF8`), JS writes pure-ASCII strings directly via `charCodeAt` and falls back to `TextEncoder.encodeInto` on the first non-ASCII code unit.
   - **Strict validation:** both decoders refuse bad magic, schema-hash mismatch, misaligned stride, out-of-bounds offsets/lengths, non-finite numbers (`NaN`/`±Infinity`), invalid booleans (`> 1`), and invalid UTF-8. Unused `exact-js-value::slab` code strips at link time (`P9`).

---

## 2. Execution Order (`LLP 1177.010`)

| Slice | Location | Scope | Exit Gate |
|---|---|---|---|
| **S0a (Gate 0 falsifier, Days 1–3)** | `ibex3` repo only (0 `exact3` edits) | Plug `ibex3` as-is into `exact3/js/test262` (settled ES2024 denominator, scoring Thin Hermes on the exact same selection) and run unmodified bundled `zod@4.6.7`, `effect@4.0.5`, and `convex@1.49.0` through `ibex-compile` + `ibex-vm`. Record baseline pass rates, failure taxonomy, size, and RSS. | Published Gate 0 report with classified gap list and go/no-go decision before opening S0b. |
| **S0b (Desktop prerequisites, only if S0a is go)** | `ibex3` repo only (0 `exact3` edits) | Close real blockers surfaced by S0a and review: (1) ordinary `[[Get]]`/`[[Set]]` accessor invocation (`SHAPE_FLAG_HAS_ACCESSOR`, `Result<Value, Value>`) shared by bytecode and `ibex-seam` + safe-int refusal (`\|n\| ≤ 2^53 - 1`), (2) general rest-parameter lowering & missing ES2024 built-ins needed by SDKs/Test262, (3) deterministic Unix-epoch host clock (`Date.now()` / `new Date()`), `ArrayBuffer` detach, and Darwin `MADV_FREE_REUSABLE`, (4) multi-module `Vec<LoadedModule>` (or native `js/prelude`), and (5) sound `VmSnapshotTemplate` (prelude slot rebinding, external `ArrayBuffer` reset, `BoundCallback` preservation, fresh-vs-restored equivalence tests). | Gates 1–3 and 8 green on desktop; `IBEX_GC_STRESS=1` + Clang UBSan green. |
| **S1 (3-week phone qualification, starts after M2's `1198.001` D5 record)** | Out-of-tree harness (reusing M2 apps) | Implement `exact3`'s canonical byte-frame `JsEngine` seam over `ibex3` + `js/prelude` + `js/intl` (out-of-tree patch if `1198.001` hasn't landed byte frames yet); run Pairs A–C + stateful retention on iPhone 12/SE and mid-range Android beside Rust and linked Thin Hermes (both fresh-per-call and `1207` D3 Pair C policy); run `.ibc` verifier/`dispatch.c` fuzzing. | All 8 gates of D5 pass within 3 weeks, or stop rule triggers cleanly with zero `exact3` churn. |
| **S2 (In-tree swap, ONLY if S1 passes D5)** | `exact3`: `js/`, `apple/` | Add `BytecodeFormat::Ibex3`, cut default native carrier from Thin Hermes to `ibex3` (amending `LLP 1198` D5 and `LLP 1207` D3), and retire `js/hermes-sys` once stateful actor phone metrics hold. | Physical-phone M2/M3 apps pass on `ibex3` with declared win margin and `0` incremental carrier bytes on `hello`. |

---

## 3. What changes in other documents

- **`LLP 1198.001`:** D1 (declared sources bypass JS heap), D2 (ordinary field-read semantics), and D3 (handles, projections, window copies, whole-collection ops in Rust) stand unchanged. Eliminating `StatelessDispatcher::answer`'s redundant `bytes → Value → bytes` round-trip is handled directly under `LLP 1198.001` for M2 rather than waiting on `ibex3`.
- **`LLP 1198`:** D3 (stateless isolation, containment, detached buffers) and D4 (`icu4x` `BufferProvider` `Intl`) stand unchanged. D5 adds `ibex3` as a gated replacement candidate subject to D5's 8-point bar and post-M2 3-week stop rule.
- **`LLP 1207`:** D1, D3 (quarantine of stopped `js/vm`), and D8 (`rules/DEFERRED.md`) stand completely unchanged during S0–S1. Only a passing S1 decision record reopens `LLP 1207` D3 to swap the shipping carrier.
- **`LLP 1172.026`, `LLP 1192`, `LLP 1203`, `LLP 1203.002`:** Unchanged.

---

## 4. Not proposed

- Modifying `exact3/js/api` or adding unlinked VM crates to `exact3`'s root workspace before S1 clears D5.
- Per-field `RowSink` / `RowReadView` traits on `js/api`, or widening `ibex-seam` with `BigInt` / non-Contract types ahead of `exact_plan`.
- Synchronous app-facing collection cursors, live `&Vm` store transactions, or synchronous user-authored Rust ↔ TypeScript shared memory.
- Requiring `SharedArrayBuffer` or `COOP`/`COEP` cross-origin isolation headers for standard web apps.
- Running `ibex3` on the Web target, on the UI thread, or on the engine owner thread.
- Replacing `LLP 1192`'s door-based explorer schedules with `IBS0` heap snapshots, or adopting an unbuilt `ibex-aot` tier in this RFC.
- Reviving stopped `js/vm` (`LLP 1189`) or replacing `LLP 1203.002`'s closed Contract `operation` rules.
