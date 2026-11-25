# LLP 1185: exact3 direction and design review: vertical slices over micro-ratchets, seam corrections, and empirical lessons

**Type:** RFC
**Status:** Draft, 2026-11-24
**Systems:** `scene/`, `engine/`, `web/`, `apple/`, `contract/`, `store/`, `game/`, `gpu/`, `studio/`, `session/`, `toolchain/`, `loop/`
**Related:**
- **The series this document heads:** LLP 1185.000 (core seams, scene, scheduling and M3 pressures), LLP 1185.001 (compiler, web and layout priorities), LLP 1185.002 (data layer, storage, networking and the JavaScript ecosystem), LLP 1185.003 (platforms, desktop, motion, native modules and painted composition), LLP 1185.004 (game engine, GPU unification and core integration), LLP 1185.005 (Exact Studio, delivery trust, verification rigor and ergonomics).
- **The design record:** LLP 0000, LLP 1172 (and `.000` to `.026`), LLP 1177 (and `.000` to `.024`), LLP 1181, LLP 1182.000, LLP 1183 (and `.000` to `.005`).
- **Empirical measurements:** LLP 1156.006, LLP 1156.007, LLP 1179.

## Summary

exact3's central architectural bets are already delivering large measured gains:

- Stripped iOS device `hello` is **4.17 MB** (`apple/ratchets.toml`) against exact2's **12.39 MB** size build, with Swift dropping from **6.62 MB** to **52 KB** (`apple/ledger.toml`).
- On the web, unchanged `apps/notes` ships **7.25 KB Brotli in 2 requests** against exact2's **68.1 KB in 6 requests** (9.4 times smaller, 2.1 times faster slow-profile content paint, 0 long tasks, and real wire abort of retired fetches; LLP 1177.017).
- Reversing bets on data—keeping the copied runner through `engine/interim` after `engine/shell` proved 93 to 4,800 times slower (LLP 1177.011), rejecting 1/64 px boundary units (LLP 1177.005), deferring layout on fragments (LLP 1177.018), retiring Exact-specific layout shorthands (LLP 1177.020.000), and carrying `exact-ink` in place (LLP 1172.023.006)—keeps the design honest.

The main risk at M1 is **micro-ratchet and fixture work pulling engineering time away from real-app vertical slices**, paired with silent seam conflicts from M3+ designs that are not yet wired into M1/M2 interfaces.

This RFC proposes five course corrections across six subsystem sub-LLPs:

1. **Shift from strict byte-identity ratchets to symbol-reachability gates plus page and component ceilings, and cut the megabytes that remain** (D1; LLP 1185.000).
2. **Pause secondary speculative tracks and drive three real vertical slices end to end** before freezing further low-level formats or isolated P2 capabilities (D2).
3. **Close M1/M2 seam holes that M3+ designs put immediate breaking pressure on**, before M2 locks core ABIs (D3; LLP 1185.000, LLP 1185.003).
4. **Pull recent empirical lessons directly into M1/M2:** compiled-once components, real-hardware and multi-browser verification, and diary-driven ergonomics (D4; LLP 1185.001, LLP 1185.005).
5. **Keep `llp/` in this repository as the one canonical home for exact3's design record** so M1/M2 work and M3+ designs cannot silently diverge (D5).

## 1. Diagnosis: where effort and reality have drifted apart

Across M1, disproportionate effort has gone into hardening narrow mechanisms in isolation while real apps remain blocked on core seams:

- **Fixture and micro-ratchet overhead:** `apple/ledger.toml` annotates 4-byte LLVM outlining shifts across five products on routine commits to defend strict byte-for-byte identity, while `hello`'s remaining 4.0+ MB is monolithic copied `exact_kernel` (894 KB), `exact_runner` (852 KB), `taffy` (458 KB), `core`/`alloc`/unnamed data (1.29 MB), `gimli`/`addr2line`/`rustc_demangle` (58 KB), and `serde_json` (37 KB).
- **Bottom-up work without vertical consumers:**
  - `store/web` holds about 7,264 lines across seven hardened slices of Format 1 (58.8 of 64 KB Brotli; LLP 1172.026.004), yet zero code above `store/` calls it, and LLP 1172.026's two-worker design conflicts with LLP 1177.023's stateless single-worker model.
  - `game/` and `gpu/` hold about 73,000 lines across 29 crates with **zero imports in root `Cargo.toml`**, building parallel session, native, and web hosts while scene-text authoring (LLP 1183.004) outpaces asset baking and streamed web audio.
  - Exact Studio (LLP 1172.020) expanded to specify a two-phase speculative DOM patching protocol while dial edit transactions remain unbuildable and full compile takes 6.73 ms p50; toolchain publishing (LLP 1172.025.001) spends hundreds of lines on local directory symlink checks while invoking `curl` from `PATH` with one unrotatable online key and no head expiry.
- **Foundational defects still open on real apps:**
  - `apps/notes` on exact3 web paints inactive routes through detail views, inserts spurious `/` history entries, drops Back focus to `BODY`, and duplicates 24 KB of inline script across three HTML documents (LLP 1177.017).
  - Four web control writers disagree on 14 of 100 text-only sequences between development and release (LLP 1172.011.000).
  - `caltrain` boots to a blank refusal screen on iOS (LLP 1177.016); Forma's first real iOS simulator edit takes 2,115 ms against a 100/200 ms target (LLP 1177.007).
  - `engine/interim` carries **221 failed E18 cost obligations** (up to 733 times baseline at 10,000 rows; `engine/cost/awaited.toml`) and ignores `(generation, owner)` on capability delivery (LLP 1177.008 §3).

## 2. Strategic decisions (D1–D5)

### D1. Relax byte-for-byte unused-feature identity into symbol-reachability gates plus bounded ceilings

Chasing strict byte-for-byte equality across LLVM optimization passes (LLP 1177.002's 8-byte drift, LLP 1177.016's iOS weight failure, `apple/ledger.toml`'s 4-byte outlining churn) taxes routine commits while missing the actual megabytes.

- **Keep:** hostless symbol and root-absence checks in the blocking gate (proving unused subsystems have zero live roots), component-level attribution in `apple/ledger.toml`, and hard executable and bundle ceilings ratcheted downward on real cuts.
- **Drop:** requiring byte-for-byte identity of stripped executables across unrelated refactors when no new symbol or page enters.
- **Spend the reclaimed effort on real megabytes:** type-erased scene side tables (LLP 1185.000 D1) and cutting unused `exact_kernel`, `exact_runner`, `taffy`, backtrace, and JSON code out of `hello`.

### D2. Pause four secondary tracks and drive three vertical slices

Pause engineering on these four speculative or premature tracks until the three vertical slices below report:

1. **Layout Track B and Track C** (LLP 1177.020, LLP 1177.021) — run Track A (safe CSS reset) and fix LLP 1177.018's three real latency runs first (LLP 1185.001 D3).
2. **Exact Studio's two-phase speculative DOM patching** (LLP 1172.020 §2.3–2.4) — use CSS custom properties (`--forma-*`) for live scrubs (LLP 1185.005 D1).
3. **`store/web` Format 1 micro-optimizations** (LLP 1172.026.004) — stop tuning in isolation until a Collection Engine and outbox consumer exercises real secondary-index churn (LLP 1185.002 D2).
4. **Executable-model async device-world proofs in Lean (`V3`)** (LLP 1172.024 step 6) — close `engine/interim`'s 29 strict refusal assertions, web dialog rollback, and hostless explorer coverage first (LLP 1185.005 D3).

Focus execution on **three end-to-end vertical slices**:

| Slice | Scope | Exit bar | Governing sub-LLPs |
|---|---|---|---|
| **1. M2 Real App Slice** | Shop app, host-heavy app, and heavy multi-column table screen on web and iOS | 221 E18 obligations closed; `(session, generation, owner)` enforced in `engine/api`; 4 web control writers unified; Notes paint, history and focus fixed; `regions.rs` splits data-fetching routes; compiled-once components landed; physical iPhone 12 plus Safari, Firefox and real-IME readings recorded | LLP 1185.000, LLP 1185.001, LLP 1185.005 |
| **2. Data Layer Vertical Slice** | One messaging or issue-board screen over Collection Engine, outbox, effective-row reads, Worker-1/Worker-2 seam, and LLP 1177.023 §5.1 actor contract | Reconciles LLP 1172.026 with LLP 1177.023; compares Format 1 against trimmed `SQLITE_OMIT_*` wasm under real secondary-index churn on a physical Android phone | LLP 1185.002 |
| **3. Core ↔ Game/GPU Slice** | One game canvas plus Contract HUD pins plus `@exact/shader` (LLP 1181) wired through root `exact3` on web and iOS | Measures worker `OffscreenCanvas` pin lag (LLP 1183 D11) and worker vs. main input-to-photon latency; unifies `@exact/shader` onto `exact-gpu-device`; freezes `Producer` v2 and `exact-gpu-device` v2 before P2 3D, materials and physics | LLP 1185.004 |

### D3. Protect M1/M2 core seams from M3+ breaking pressures now

Before M2 freezes `scene/tables/scene.json`, `engine/api`, `location/`, and the prebuilt link registry, resolve the five structural pressures coming from M3+ designs (LLP 1185.000 D4, LLP 1185.003):

1. **Durable capability class** in `deliver(capability, completion)` so durable operations survive UI generation retirement (LLP 1172.016 E8 vs. LLP 1172.025 A2a).
2. **Staged publication lanes** supporting both paced list fills and bounded-slice presenter attach (LLP 1172.002 E8, LLP 1172.017 E3 vs. LLP 1172.023.000 R13).
3. **Live animated and dragged transform inputs** into `Snapshot` hit-testing alongside live scroll offsets (LLP 1172.012).
4. **Per-app symbol namespacing** in generated prebuilt registries so two Exact apps can link into one host process (LLP 1172.017 E11, LLP 1177.002).
5. **Embedded navigation protocol boundary** (intent, provenance, acknowledgement, single history owner; LLP 1172.017 E6).

### D4. Make physical-device, multi-browser, and anti-false-positive checks non-negotiable in M1/M2

Moving off desktop Chrome, the iOS Simulator, and synthetic models repeatedly exposed hidden defects: macOS `PageScrollView` disabled `ConcurrentVBL` on every Mac scroller, DevTools CPU throttling missed Web Workers, browsers differed on OPFS flush semantics and hidden-tab focus events, qualification checks accepted empty artifact runs, and iOS test helpers bypassed `hitTest`, letting paint-through bugs pass. M1/M2 verification gates must require hit-test-verified input, non-empty required-unit qualification, symmetric throttling checks, and physical-device plus Safari, Firefox, and real-IME coverage (LLP 1185.005 D3).

### D5. One canonical design record in `llp/`

exact3's design record lives canonically under `llp/` in this repository (LLP 1177 §6). All exact3 end-state RFCs—including M3+ designs (`1172.008`, `1172.012`, `1172.016`, `1172.017`, `1172.018`, `1172.023.006`, `1172.026`), the game engine (`1183` series), and this review (`1185` series)—are maintained here in full so M1/M2 work sees every seam constraint directly. Private reviews, raw multi-seat brainstorms, external benchmarks, and exact2-only LLPs remain outside this repository, with stubs here wherever cited.

## 3. Map of the sub-LLPs

| LLP | Title | Scope |
|---|---|---|
| [1185.000](1185.000-core-seams-scene-scheduling-and-m3-pressures.rfc.md) | Core seams, scene, scheduling and M3 pressures | Type-erased scene side tables; staged lanes over `R13`; multi-core actor pool for `Send` sessions; M3 seam protections; progressive transitions and bounded-wait press; M3 pricing (`1177.008`); TS-vs-Rust smoothness reading (`1179`) |
| [1185.001](1185.001-compiler-web-and-layout-priorities.rfc.md) | Compiler, web and layout priorities | Compiled-once components and closure hoisting pulled to M1/M2; unifying 4 web control writers (`1172.011.000`); Notes web fixes (`1177.017`); widening `regions.rs` (`1177.022`); Layout Track A and `1177.018` runs vs. pausing Track B/C; testing platform-shaper break boundaries (`1172.004 E6`) |
| [1185.002](1185.002-data-layer-storage-and-js-ecosystem.rfc.md) | Data layer, storage, networking and the JS ecosystem | Vertical slice reconciling `1172.026` with `1177.023`; pausing Format 1 tuning and comparing trimmed `SQLITE_OMIT_*`; iOS `ActivePrewarm`, App Group locks, `F_FULLFSYNC` send latency; 2-pool HTTP/2; third-party JS backend SDKs, streaming uploads and mixed builds |
| [1185.003](1185.003-platforms-desktop-motion-modules-and-painted-composition.rfc.md) | Platforms, desktop, motion, modules and painted composition | Dropping C-ABI `CADisplayLink` handover and non-reflow `transition: width` (`1172.012`), composable scroll-to-sheet handoff; compile-time widget-template subset (`1172.016 E3`) and interactive extensions; single-schema native modules, Swift actor reentrancy and ABI keying (`1172.008`); hybrid native-in-painted composition (`1177 D6`, `1172.023.006`); desktop utility windows, direct-distribution updates and partitioned WebViews; Android parity and scroll anchoring |
| [1185.004](1185.004-game-engine-gpu-unification-and-core-integration.rfc.md) | Game engine, GPU unification and core integration | Pulling root `exact3` ↔ `game`/`gpu` integration ahead of P2; fixing worker timestamps and `PENDING` wake channel; unifying `@exact/shader` (`1181`) onto `exact-gpu-device`; `Producer` v2 and `exact-gpu-device` v2 for 3D and mobile GPUs; asset baking (`C12`) and web audio (`C4`) vs. `.scene`; `Present` bulk path beside `1183.005`; `X4` and `X9` trials; capability-tiered web byte ceilings and prebuilt `.rlib` check |
| [1185.005](1185.005-studio-tooling-delivery-security-and-verification.rfc.md) | Studio, delivery trust, verification rigor and ergonomics | Replacing Studio 2PC DOM patching with `--forma-*` CSS custom properties; unifying toolchain (`1172.025.001`) and delivery (`1172.014 E5`) on one root-and-timestamp trust model and embedded HTTP client; resolving `1172.015 E4` vs. `1172.021 E1`; simplifying `1177.024` `tabindex` and `1172.024` `T[N]`/`incomplete`; closing runner/web refusal gaps and false-positive verifiers; baking diary fixes (`1156.006`, `1156.007`) into exact3 by construction |

## 4. Open questions

1. **Ratchet policy (D1):** Should strict byte-for-byte identity for unused features be relaxed into hostless symbol/root-absence checks plus component and page ceilings so lanes do not churn on 4-byte LLVM outlining shifts?
2. **Pausing secondary tracks (D2):** Should Track B/C layout, Studio 2PC DOM patching, Format 1 micro-tweaks, and Lean `V3` proofs be explicitly frozen until the three vertical slices report?
3. **M2 bar breadth:** Should a heavy multi-column table screen and a multi-variant component-library web app join the shop benchmark at M2 so exact3 is scored on the failure modes real apps hit?
4. **Desktop and WebView scope (LLP 1185.003):** Are floating macOS utility windows, direct-distribution desktop updates, and partitioned WebView automation M3 core requirements or first-party packages?
