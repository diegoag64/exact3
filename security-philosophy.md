# Exact Security Philosophy

Exact (`exact3`) compiles declarative UI (Contract) and typed application logic into a shared Rust engine, a retained scene applied by native platform hosts, and minimal compiled DOM output on the web.

This document states the principles behind Exact's security architecture, defines its threat model and trust boundaries, and describes both the controls implemented in this repository and our formal-verification and capability-security roadmap. For vulnerability disclosure instructions, see [Expo's security policy](https://expo.dev/.well-known/security.txt).

## Principles

1. **Shrink the attack surface.**
   The strongest control is code that is never linked ([`rules/RULES.md`](rules/RULES.md) P9). Every optional subsystem is its own link unit: native apps ship a `#![forbid(unsafe_code)]` Rust core over real platform views—no embedded browser engine, no JavaScript JIT, no server-side JS runtime, no JS VM or delivery store when unused, and fail-closed production defaults (`BuildAuthority::PRODUCTION`) with development hooks isolated in separate link units.

2. **Enforce capability security everywhere.**
   Authority is carried, never ambient. Views are pure, typed declarations with no I/O and no author-accessible raw HTML sinks, crossing schema-generated boundaries (`P3`). Every external capability is default-deny in `grants/`, enforced below JavaScript (`fs/`, `secrets/`, `grants/`), checked statically at build time (`js/admit/`), compiled into strict per-document web CSP (`web/src/chunk_api.rs`), scoped per session with zero process-wide mutable state (`P12`), gated on runner-minted async capabilities (`P14`), and bounded by an immutable `BinaryEnvelope` in signed updates (`delivery/`). With **`ibex3`** ([LLP 1208](llp/1208-ibex3-and-the-three-language-data-layer.rfc.md), [LLP 1209.001](llp/1209.001-js-sdk-compatibility-and-confinement.rfc.md)), we are embedding object-capability confinement directly into Exact's Rust JavaScript engine itself.

3. **Prove everything we can.**
   Where a property can be stated mathematically, we prove it in Lean 4 rather than relying solely on tests. Contract has a machine-checked Lean 4 formal semantics proving type soundness, action transaction laws, compiler lowering, and component expansion ([`semantics/README.md`](semantics/README.md)), and the shipped Rust expression VM ([`runner/src/machine.rs`](runner/src/machine.rs)) is extracted to Lean 4 via Charon and Aeneas and proved to refine the model with zero `sorry` ([`semantics/vm-extract/README.md`](semantics/vm-extract/README.md)). We use **Aristotle** to scale and maintain formal Lean 4 proofs across our semantics, extracted Rust components, and security invariants.

4. **Use AI and automation aggressively on everything we can't prove.**
   Everything outside formal proofs is subjected to continuous automated verification: differential testing against the Lean 4 oracle, an executable contract model and hostless schedule explorer (`model/`, `explore/`), 60+ mutating seeded-defect security patches (`delivery/tests/seeds/`) that deliberately inject bypasses and verify they fail loudly, multi-family AI design and security reviews, and automated gate and hourly regression checks.

---

## How Exact thinks about security

Application stacks typically accumulate security debt by stacking general-purpose layers: an embedded browser engine plus a JIT compiler plus a full OS scripting runtime on desktop, or a DOM-wide scripting model plus manually maintained headers on the web, or scattered native manifests and third-party native modules on mobile. Every extra layer widens the vulnerability surface and shifts security onto per-app configuration checklists that drift over time.

Exact approaches security on two complementary axes: **architecture** (shrink the surface and enforce capability security) and **assurance** (prove the core mathematically and attack everything else continuously with AI and automation).

On the architectural axis, **the structural properties required for startup speed, strict modularity, and native fidelity also shrink the security perimeter**:

- **Pay-for-what-you-use link units (`P9`).** A static web page compiles to HTML with zero script. A native app without JavaScript logic links no JS VM. An app without over-the-air delivery links no updater. Unused features add zero bytes and zero attack surface.
- **Typed, schema-generated boundaries (`P3`, `P14`) and session isolation (`P12`).** Every cross-boundary record is generated from one schema, every asynchronous completion enters through a runner-minted capability identifying its session, generation, owner, and class, and mutable state (filesystem roots, file locks, secret leases, test streams) is session-owned with zero process-wide globals.
- **One cryptographic trust model across delivery and toolchains ([LLP 1193](llp/1193-unified-delivery-and-toolchain-trust.rfc.md)).** Developer toolchain downloads and optional over-the-air app updates verify against one `#![forbid(unsafe_code)]`, TUF-derived root-chained verifier (`trust/`) with offline threshold key rotation, monotonic sequence and clock floors, and bounded freshness windows.

On the assurance axis, **we push as much as possible into machine-checked Lean 4 proofs and put relentless automation on everything else.** Formal verification traditionally stalls because hand-maintaining proofs slows down engineering. Combining a small, clean Contract semantics and Charon/Aeneas Rust-to-Lean extraction with **Aristotle** for automated Lean 4 proof generation and maintenance lets formal proofs evolve alongside the runtime. For the native OS seams, storage engines, network transports, and update protocols outside formal proofs, we pair Lean differential testing with hostless schedule exploration, seeded-defect mutation testing, AI-assisted design and security reviews, and continuous gating.

Just as important is what Exact does **not** claim. Exact's grant, admission, and `ibex3` confinement layers form a **trusted-app capability boundary and defense-in-depth layer**, not a multi-tenant sandbox for hostile native code. They tightly bound what Contract views, TypeScript modules, and pure-JS dependencies can reach at runtime, and prevent broad classes of accidental vulnerability—view-layer XSS, dynamic code evaluation, cloud-metadata probes, symlink and path-traversal escapes, lock/vault confusion, privilege-escalating updates, and leaked development hooks. When an author includes custom native Rust, Swift, or Kotlin code, that code runs in-process with the same standing as code in a hand-built native app, and the operating system's sandbox is the enforcing boundary.

---

## Threat model and trust boundaries

| Asset or boundary | What Exact protects against | Real enforcer |
|---|---|---|
| **View layer (Contract & scene)** | XSS, raw HTML injection, untyped UI state, unvalidated data shapes reaching presentation | Contract compiler (`contract/`), Lean 4 type soundness & VM proofs (`semantics/`), retained scene schema (`scene/`, `P3`), compiled DOM emitters (`web/`) |
| **JavaScript / TypeScript logic & pure-JS packages** | Ungranted network/file/secret access, forbidden ambient globals, prototype poisoning, dynamic code evaluation, runaway loops, JS heap and external `ArrayBuffer` OOM exhaustion | Static admission (`js/admit/`), bounded bytecode-only JS VM (`js/hermes/`, transitioning to `ibex3` with `lockdown_intrinsics` & `HostCap`), Rust admission below JS (`grants/`, `fs/`, `secrets/`) on native; browser sandbox + strict CSP (`web/src/chunk_api.rs`) on web |
| **App process on native OS** | Compromised app code reaching user files, hardware, or other apps outside declared scope | OS sandbox and platform permissions, aligned with declared `grants` |
| **Credentials and session secrets** | Cross-session secret bleed, conflating locked keystores with missing credentials, unbacked plaintext storage on mobile/desktop | Platform vaults (`secrets/`): Apple Keychain (`AfterFirstUnlockThisDeviceOnly`), Windows Credential Manager, Android Keystore + backup-exclusion verification, bounded `SessionSecretBroker` |
| **Over-the-air updates & toolchain downloads** | Tampered payloads, downgrade/rollback, freeze/expiry attacks, compromised online signing keys, symlink/FIFO store escapes, privilege escalation beyond shipped binary | Shared TUF-derived root-chained verifier (`trust/`), signed `BinaryEnvelope` + monotonic floors + crash rollback (`delivery/`), embedded Rust TLS client + confined reads (`toolchain/`) |
| **Development tooling & local servers** | Accidental inclusion of dev/agent hooks in release binaries, DNS rebinding, cross-origin CSRF, path traversal against local dev servers | `BuildAuthority::PRODUCTION` (`runner/src/delivery.rs`), separate dev link units (`apple/development/`), loopback `Host`/`Origin`/`Sec-Fetch-Site` + random bearer token + `O_DIRECTORY \| O_NOFOLLOW` opens (`studio/server/`) |
| **Custom native code** | *Out of scope for Exact's grant checker* — treated as first-party native code | OS sandbox, code signing, and code review |

---

## Execution surface and memory safety

### Memory-safe Rust core and native hosts

- **Compiler-enforced memory safety.** Core crates compile with `#![forbid(unsafe_code)]`, including the trust verifier ([`trust/src/lib.rs`](trust/src/lib.rs)), delivery store ([`delivery/src/lib.rs`](delivery/src/lib.rs)), engine core crates (`engine/core/`, `engine/core-engine/`, `engine/core-layout/`, `engine/core-eval/`, `engine/core-fetch/`, `engine/core-http/`, `engine/core-route/`, `engine/wire/`), Contract compiler (`contract/*`), JS static admission ([`js/admit/src/lib.rs`](js/admit/src/lib.rs)), native byte store ([`store/sqlite/src/lib.rs`](store/sqlite/src/lib.rs)), canvas/painter crates (`canvas/`, `canvas-painter/`), development Studio server ([`studio/server/src/main.rs`](studio/server/src/main.rs)), and reference kernel/plan/motion crates (`kernel/`, `plan/`, `motion/`, non-test `runner/`). `unsafe` code is confined to thin FFI and OS syscall boundaries.
- **No embedded browser or JIT on native hosts.** Native hosts apply the retained scene to real platform views and controls (UIKit/AppKit on Apple, hybrid HWUI and native controls on Android) rather than embedding a browser engine or JIT-compiled scripting runtime.

### Optional, statically admitted, resource-bounded JavaScript

- **Zero JS when unused.** Apps without JavaScript or TypeScript logic link no JS runtime.
- **Static module admission ([`js/admit/src/lib.rs`](js/admit/src/lib.rs)).** Before execution, a `#![forbid(unsafe_code)]` admission pass classifies modules by origin (`AppAuthored` vs. `NodeModules`) and checks ambient global and capability access against granted capabilities, paired with execution-realm restrictions.
- **Bounded bytecode-only native runtime ([`js/hermes/src/lib.rs`](js/hermes/src/lib.rs)).** TypeScript compiles ahead of time to bytecode and runs without a JIT, with unforgeable native `JSOutOfMemoryError` enforcement covering both JS heap objects and cumulative external `ArrayBuffer` backing stores ([`js/hermes-sys/patches/external-memory-cap.patch`](js/hermes-sys/patches/external-memory-cap.patch)), a watchdog thread (`asyncTriggerTimeout()`) that retires runaway engines immediately (`live_vm_count() == 0`), and a session-owned deterministic ChaCha20 test stream ([`data/src/crypto.rs`](data/src/crypto.rs)).

---

## Presentation/logic separation and web security

- **Pure declarative views.** Contract views contain no I/O, no arbitrary JS execution, and no author-accessible raw HTML injection APIs. Static web pages compile directly to HTML documents with zero client-side JavaScript ([`apps/hello`](apps/hello)).
- **Strict per-document Content Security Policy ([`web/src/chunk_api.rs`](web/src/chunk_api.rs)).** Exact generates each document's `Content-Security-Policy` header from its actual build outputs (verified by [`web/tests/route-loading/strict-policy.test.mjs`](web/tests/route-loading/strict-policy.test.mjs)):
  - Zero `'unsafe-eval'` and zero `blob:` in `script-src`.
  - Exact SHA-256 hashes for emitted inline bootstrap scripts.
  - `'wasm-unsafe-eval'` included **only** for documents that actually load WebAssembly, never globally.

---

## Capability security — today and in `ibex3`

### Grants, confined storage, and platform vaults (today)

- **Default-deny grants ([`grants/src/lib.rs`](grants/src/lib.rs)).** Authority is carried, not inferred. Every network origin, filesystem prefix, secret name, and spawned process must be explicitly declared. Paths are validated by whole components (rejecting `.`, `..`, and unresolvable forms), and `local-network` explicitly refuses cloud instance metadata endpoints (`169.254.169.254`, its IPv4-mapped IPv6 form, and `[fd00:ec2::254]`).
- **Confined, session-owned filesystem ([`fs/src/lib.rs`](fs/src/lib.rs)).** Application file access builds directly on `exact-grants` with namespaced roots, explicit chosen-document leases (`DocumentLease`), and session-owned `FsRoots` and `LockTable` (zero process-wide mutable statics). Native byte stores ([`store/sqlite/src/lib.rs`](store/sqlite/src/lib.rs)) hold explicit cross-process filesystem leases alongside SQLite WAL state.
- **Platform credential vaults ([`secrets/src/lib.rs`](secrets/src/lib.rs)).** A single credential backend trait binds directly to each OS's secure store: Apple Keychain with `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly` ([`secrets/src/darwin.rs`](secrets/src/darwin.rs)), Windows Credential Manager (`CredReadW`/`CredWriteW`/`CredDeleteW`), Android Keystore with backup-exclusion rule verification, and Linux Secret Service with an explicitly logged `0600` file fallback. `SessionSecretBroker` caps leases per session (`MAX_LEASES_PER_SESSION`), and typed `SecretError::UnavailableBeforeFirstUnlock` prevents conflating a locked vault with an absent secret.

### Embedding capability security inside `ibex3` ([LLP 1208](llp/1208-ibex3-and-the-three-language-data-layer.rfc.md), [LLP 1209.001](llp/1209.001-js-sdk-compatibility-and-confinement.rfc.md))

Exact 3 is moving directly to **`ibex3`** as its native Rust JavaScript/TypeScript carrier—eliminating the C++ Hermes patch stack and making object-capability confinement native inside the JS VM:

- **Hardened intrinsics (`lockdown_intrinsics`):** Primordials are locked down in the VM's hardened profile so untrusted or compromised pure-JS packages cannot mutate prototypes or tamper with capability wrappers.
- **No runtime compilation or dynamic evaluation:** `eval` and `Function` stay disabled in the engine, and `ibex-compile` never links into production mobile binaries.
- **Unforgeable `HostCap` capability doors:** Global objects are built strictly from a closed allow-list with zero raw OS network or filesystem bindings. Every host capability enters solely through Exact's grant-checked capability doors (`P14`), forbidding user-minted capability handles and forbidding host-capability invocation during module or template initialization.
- **Detached buffer ownership & pooled realm isolation:** `BufferOwnership::DetachedOnReturn` prevents aliased backing-store leaks across turns, and fast pooled `RealmTemplate` resets (~33 µs) isolate execution cleanly—supporting fine-grained per-module confinement for third-party JS dependencies.

---

## Formal verification (Lean 4, Charon/Aeneas, and Aristotle)

### Machine-checked Lean 4 proofs in-tree

The repository carries a complete formal semantics of Contract in Lean 4 ([`semantics/README.md`](semantics/README.md)):

- **Operational, big-step, and Hoare-logic semantics:** Formal definitions of Contract expressions, statements, rendering, settlement, and routing, with proved action transaction laws ([`semantics/Contract/Axiomatic.lean`](semantics/Contract/Axiomatic.lean): refused actions mutate nothing, reads observe pre-state, last write wins).
- **Type soundness and safety:** Machine-checked proofs that well-typed Contract programs remain well-typed and safe from boot through every reachable step ([`semantics/Contract/BootSound.lean`](semantics/Contract/BootSound.lean), [`semantics/Contract/StepSound.lean`](semantics/Contract/StepSound.lean)).
- **Arithmetic, lowering, and expansion correctness:** Exact IEEE-754 binary64 rounding proofs ([`semantics/Contract/Binary64Facts.lean`](semantics/Contract/Binary64Facts.lean)), compiler lowering correctness (`semantics/Contract/Lower*.lean`), and component expansion equivalence (`semantics/Contract/Expand*.lean`).
- **Shipped Rust VM extraction ([`semantics/vm-extract/README.md`](semantics/vm-extract/README.md)):** The actual shipped Rust expression VM ([`runner/src/machine.rs`](runner/src/machine.rs)) is extracted from Rust MIR to pure Lean 4 via **Charon** and **Aeneas** and proved step-by-step and run-by-run to refine [`semantics/Contract/Vm.lean`](semantics/Contract/Vm.lean)—with **zero `sorry`**. [`semantics/vm-extract/check.sh`](semantics/vm-extract/check.sh) verifies that every theorem rests solely on Lean's standard axioms (`propext`, `Classical.choice`, `Quot.sound`).

### Scaling verification with Aristotle

We use **Aristotle** (an automated Lean 4 theorem prover) alongside our Lean 4 semantics and Charon/Aeneas extraction pipeline to accelerate proof generation and maintenance—keeping formal proofs synchronized with active development and extending machine-checked proofs toward additional security-critical Rust components (such as grant admission, binary/envelope decoders, and trust verification).

---

## AI and automation for everything we can't prove

Everything outside formal proofs is covered by continuous, deterministic, adversarial automation:

- **Differential testing against the Lean 4 oracle:** `contract-difftest` runs scripted and randomized Contract programs through both the shipped Rust runner and the Lean 4 semantics and checks canonical step traces line-for-line.
- **Executable contract model & hostless schedule explorer ([`model/`](model/README.md), [`explore/`](explore/README.md)):** Explores adversarial interleavings, stale revisions, cancellations, crashes, and delayed/reordered/dropped network events deterministically—recording every failing schedule as a permanent regression test (`P16`).
- **Mutating seeded-defect security suite ([`delivery/tests/seeds/README.md`](delivery/tests/seeds/README.md)):** Over 60 source-mutation patches deliberately introduce concrete vulnerabilities—omitting trust verification, dropping root/targets/clock floors, opening symlinked blobs or blocking FIFOs, admitting out-of-envelope grants, skipping crash rollback—and assert that the acceptance suite catches every single mutation.
- **Multi-family AI reviews & automated gating:** Design and security RFCs undergo structured multi-family AI reviews to surface boundary gaps and fail-open edge cases before implementation. Every change passes the 30-second blocking gate (`scripts/gate`) and merge-queue checks, backed by hourly regression attribution (`scripts/hourly`).

---

## Unified TUF-derived trust for delivery and toolchains

Both optional over-the-air app updates and prebuilt toolchain downloads share one cryptographic verification core ([LLP 1193](llp/1193-unified-delivery-and-toolchain-trust.rfc.md), [LLP 1172.014](llp/1172.014-delivery-and-updates-at-full-speed.rfc.md)):

- **Shared root-chained verifier ([`trust/src/lib.rs`](trust/src/lib.rs)):** `#![forbid(unsafe_code)]`, zero-I/O verifier derived from [The Update Framework (TUF)](https://theupdateframework.io/) with `Root`, `Targets`, and `Timestamp` roles and Ed25519 verification (`ring`). Supports offline threshold root rotation (up to 16 steps, up to 8 keys per role), bounded metadata sizes, a 300-second clock-skew bound, 24-hour signed timestamps on automated origins, and a 30-day default / 90-day hard-capped signed-head window on unmanaged static origins (preserving the running version on expiry refusal).
- **Optional over-the-air app delivery ([`delivery/src/lib.rs`](delivery/src/lib.rs)):** Apps that disable OTA link no delivery store and contact no update endpoint. When enabled, every release binds to an immutable `BinaryEnvelope` (`target`, `runtime_abi`, `plan_format`, `grants`, `linked_capabilities`, `min_schema_version`, `embedded_bundle_id`), persists monotonic root, targets, and clock floors across launches, rejects symlinked or FIFO blobs and uncanonical paths, and rolls back automatically to a verified recovery bundle across crash streaks.
- **Verified toolchain fetches ([`toolchain/src/lib.rs`](toolchain/src/lib.rs), [`toolchain/src/fetch.rs`](toolchain/src/fetch.rs)):** Downloads prebuilt toolchains through an embedded Rust HTTP/TLS client using platform trust roots (no external `curl` subprocesses; literal-loopback HTTP only in debug builds), verifies signatures and SHA-256 digests through `exact-trust`, validates archive paths against traversal, and performs component-by-component `O_DIRECTORY | O_NOFOLLOW` confined file reads.

---

## Fail-closed production builds and confined development servers

- **Unforgeable production default ([`runner/src/delivery.rs`](runner/src/delivery.rs)).** `BuildAuthority::PRODUCTION` is the default across crates. Constructing development authority requires compiling in the optional `dev-authority` link unit; missing, null, or malformed trust metadata fails closed to production.
- **Development hooks as separate link units.** Apple development instrumentation lives in [`apple/development/`](apple/development/) rather than runtime flags or preprocessor branches inside production presentation code (`P9`).
- **Hardened local Studio server ([`studio/server/src/main.rs`](studio/server/src/main.rs)).** Compiles with `#![forbid(unsafe_code)]`, binds loopback only, requires a matching loopback `Host` header, matching loopback `Origin`, and allowed `Sec-Fetch-Site`, requires a per-session random bearer token (`Authorization: Bearer <token>`) on every mutating `POST`, and opens static files component-by-component with `O_DIRECTORY | O_NOFOLLOW | O_NONBLOCK`.

---

## Architectural comparison

| Dimension | Embedded browser desktop shell | DOM-first JS web stack | Bridged cross-platform runtime | Hand-built native platform app | **Exact (`exact3`)** |
|---|---|---|---|---|---|
| **Rendering / JIT surface** | Bundled browser engine + JS JIT + OS scripting runtime | User's browser | Native views + JS bridge/engine | Native platform toolkit | **Retained Rust scene + native platform views (`#![forbid(unsafe_code)]` core)** + optional JIT-less bytecode JS (`ibex3`); zero-script/minimal DOM on web |
| **Capability / ambient authority** | Full OS runtime unless sandbox, context isolation, and preload are all hardened | Browser origin sandbox | Exposed via linked native modules | Full OS access (bounded by OS sandbox) | **Default-deny `grants` enforced in Rust** + static admission (`js/admit/`) + in-VM object capabilities (`ibex3`) |
| **View injection / XSS** | DOM + raw HTML escapes | DOM + raw HTML escapes | Native views driven by JS | Native views | **Pure static Contract views**, schema-generated boundaries (`P3`), no raw HTML authoring sinks |
| **Permissions & CSP hygiene** | Manual manifests, entitlements, and CSP | Manual CSP and feature headers | Scattered manifests / plugins | Manual manifests and entitlements | **Single `grants` declaration** + auto-generated strict per-document CSP (no `'unsafe-eval'`) |
| **Formal verification & adversarial testing** | Fuzzing / bug bounty | Unit / integration tests | Unit / integration tests | Compiler type safety + tests | **Lean 4 semantics + Charon/Aeneas Rust VM extraction (zero `sorry`) + Aristotle** + Lean difftesting + hostless explorer + 60+ seeded-defect mutations |
| **Dev tooling in production** | Must strip devtools / inspect flags | Must strip dev bundles | Must strip dev server / menus | Build-config conditionals | **`BuildAuthority::PRODUCTION` fail-closed default**; dev hooks isolated in separate link units |
| **Updates & supply chain** | Full binary / archive auto-updaters | Redeploy web origin | Unrotated or custom JS bundle updaters | Platform store or external updater | **Opt-in (`trust/` + `delivery/`)**: shared TUF-derived root rotation, bounded freshness, **immutable binary grant envelope** |
| **Maturity & audits** | Mature, large browser CVE cadence | Mature | Mature | Platform gold standard | **Early milestone (M0–M1), no third-party audit yet** (open-source MIT; small, auditable Rust core) |

---

## Known boundaries, caveats, and current maturity

1. **Native escape hatches are bounded by the OS, not by Exact.** Custom Rust, Swift, or Kotlin code linked into an app executes with process privileges. Exact's grant checker cannot intercept direct OS calls made from native code; treat custom native code with the same review bar and OS sandboxing as a hand-built native app.
2. **Web runtime boundary.** On the web, compiled application code runs inside the browser's JavaScript realm. Exact minimizes client script and emits strict per-document CSP without `'unsafe-eval'`, but the hard containment boundary on the web is the browser sandbox, CSP, and Same-Origin Policy.
3. **JavaScript dependency supply chain.** Pure-JS packages imported into application logic still require normal dependency review and pinned lockfiles (`bun.lock`). Static admission (`js/admit/`), `ibex3`'s hardened intrinsics and `HostCap` doors, and Rust-enforced grants limit blast radius rather than replacing package review.
4. **Formal proof boundaries.** The Charon/Aeneas VM extraction proves soundness of the expression VM (`runner/src/machine.rs`) against `Contract/Vm.lean`—it does not prove absence of panics or cover native OS host wrappers, network stacks, or external libraries. Those layers rely on Rust memory safety, differential testing, hostless schedule exploration, seeded-defect tests, and OS sandboxing.
5. **Active rewrite and milestone status.** `exact3` is in early development (M0–M1; see [README.md](README.md) and [LLP 1207](llp/1207-refocusing-exact3-around-shipped-apps.rfc.md)). Web, iOS, and Android lead public beta, with desktop hosts (macOS, Windows, Linux) following after beta. `ibex3` integration is in active bring-up ([LLP 1208](llp/1208-ibex3-and-the-three-language-data-layer.rfc.md)), some subsystems remain in transition from `exact2` reference copies ([`copied/`](copied)), and the repository has **not yet undergone an external third-party security audit**.

---

## Reporting vulnerabilities

Do not open a public issue for a security vulnerability. Follow the disclosure instructions at [https://expo.dev/.well-known/security.txt](https://expo.dev/.well-known/security.txt) and note that the report concerns Exact.
