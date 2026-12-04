# Exact Security Philosophy

Exact (`exact3`) compiles declarative UI (Contract) and typed application logic into a shared Rust engine, a retained scene applied by native platform hosts, and minimal compiled DOM output on the web.

This document states the principles behind Exact's security architecture, defines its threat model and trust boundaries, and describes the controls implemented in this repository. For vulnerability disclosure instructions, see [Expo's security policy](https://expo.dev/.well-known/security.txt).

## Principles

1. **Delete attack surface rather than hardening around it.**
   The strongest control is code that is never linked (`rules/RULES.md` P9). Every optional subsystem is its own link unit: native apps ship no embedded browser engine, no JavaScript JIT, and no server-side JS runtime; apps without JavaScript logic, webviews, or over-the-air delivery omit those subsystems completely.

2. **Separate presentation from authority.**
   Views are pure, statically typed declarations lowered to a retained Rust scene on native hosts and static/compiled DOM output on the web. Presentation has no I/O, no arbitrary script execution, and no author-accessible raw HTML sinks. Every boundary between UI, logic, and host carries schema-generated typed records (`rules/RULES.md` P3).

3. **Declare authority once; enforce it below application code.**
   Capabilities are default-deny and explicit (`grants/`). One declaration governs runtime admission in Rust below JavaScript (`fs/`, `secrets/`, `grants/`), static admission of JavaScript modules (`js/admit/`), per-document web security headers (`web/src/chunk_api.rs`), platform entitlements, and the immutable binary envelope (`delivery/`).

4. **Rely on the platform's own boundary, and verify every artifact on one shared trust chain.**
   Native hosts present real OS controls inside OS sandboxes and platform credential vaults (Apple Keychain, Windows Credential Manager, Android Keystore). Both prebuilt toolchain downloads and optional over-the-air app updates verify against one zero-I/O, root-chained trust crate (`trust/`) with offline threshold root rotation and bounded freshness windows—and an update can never exceed the binary's signed grant envelope.

5. **Fail closed in production by construction, and isolate every session.**
   Production is the unforgeable default (`BuildAuthority::PRODUCTION`); development tooling lives in separate optional link units rather than runtime flags. Mutable state is session-owned with zero process-wide statics (`rules/RULES.md` P12), and async completions enter only through runner-minted capabilities (`rules/RULES.md` P14). Where an app drops into native code or runs in a browser realm, the OS sandbox or browser origin policy—not Exact's runtime—is the enforcing boundary.

---

## How Exact thinks about security

Application stacks typically accumulate security debt by stacking general-purpose layers: an embedded browser engine plus a JIT compiler plus a full OS scripting runtime on desktop, or a DOM-wide scripting model plus manually maintained headers on the web, or scattered native manifests and third-party native modules on mobile. Every extra layer widens the vulnerability surface and shifts security onto per-app configuration checklists that drift over time.

Exact's architecture is designed so that **the structural properties required for startup speed, strict modularity, and native fidelity also shrink the security perimeter**:

- **Pay-for-what-you-use link units (`P9`).** A static web page compiles to HTML with zero script. A native app without JavaScript logic links no JS VM. An app without over-the-air delivery links no updater. An app without embedded web content links no webview. Unused features add zero bytes and zero attack surface.
- **Typed, schema-generated boundaries (`P3`, `P14`).** No host interprets untyped strings as UI markup or dispatches unauthenticated asynchronous completions. Every cross-boundary record is generated from one schema, and every asynchronous completion carries an explicit runner-minted capability identifying its session, generation, owner, and class.
- **Session isolation without global mutable state (`P12`).** Filesystem roots, advisory file locks, secret leases, and deterministic test streams are owned by explicit session handles rather than process-wide globals, eliminating cross-session state bleed by construction.
- **One cryptographic trust model across delivery and toolchains ([LLP 1193](llp/1193-unified-delivery-and-toolchain-trust.rfc.md)).** Rather than maintaining ad-hoc signing schemes for developer tools and shipped apps, both verify against one `#![forbid(unsafe_code)]`, TUF-derived root-chained verifier (`trust/`) supporting offline threshold key rotation, monotonic sequence and clock floors, and bounded freshness windows.
- **Security invariants tested by seeded mutations.** Critical trust and delivery guarantees are paired with in-tree mutating defect patches (`delivery/tests/seeds/`) that deliberately inject bypasses—unverified manifests, symlinked blobs, FIFO blocking opens, dropped rollback floors, out-of-envelope grants—and assert that the test suite catches every one.

Just as important is what Exact does **not** claim. Exact's grant and admission layers form a **trusted-app capability boundary and defense-in-depth layer**, not a multi-tenant sandbox for hostile native code. They tightly bound what Contract views, TypeScript modules, and pure-JS dependencies can reach at runtime, and prevent broad classes of accidental vulnerability—view-layer XSS, dynamic code evaluation, redirect-laundered network access, cloud-metadata probes, symlink and path-traversal escapes, lock/vault confusion, privilege-escalating updates, and leaked development hooks. When an author includes custom native Rust, Swift, or Kotlin code, that code runs in-process with the same standing as code in a hand-built native app, and the operating system's sandbox is the enforcing boundary.

---

## Threat model and trust boundaries

| Asset or boundary | What Exact protects against | Real enforcer |
|---|---|---|
| **View layer (Contract & scene)** | XSS, raw HTML injection, untyped UI state, unvalidated data shapes reaching presentation | Contract compiler (`contract/`), retained scene schema (`scene/`, `P3`), compiled DOM emitters (`web/`) |
| **JavaScript / TypeScript logic & pure-JS packages** | Ungranted network/file/secret access, forbidden ambient globals, dynamic code evaluation, runaway loops, JS heap and external `ArrayBuffer` OOM exhaustion | Static admission (`js/admit/`), bounded interpreter-only Hermes (`js/hermes/`), Rust admission below JS (`grants/`, `fs/`, `secrets/`) on native; browser sandbox + strict CSP (`web/src/chunk_api.rs`) on web |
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
- **Bounded bytecode-only native runtime ([`js/hermes/src/lib.rs`](js/hermes/src/lib.rs)).** TypeScript compiles ahead of time via `hermesc` to bytecode and runs on an interpreter-only Hermes VM with no JIT:
  - **Unforgeable memory ceiling:** Native `JSOutOfMemoryError` enforcement covers both JS heap objects and cumulative external `ArrayBuffer` backing stores (`js/hermes-sys/patches/external-memory-cap.patch`) and cannot be spoofed by user `throw`.
  - **Watchdog termination:** A dedicated watchdog thread calls `asyncTriggerTimeout()` on runaway execution and immediately retires the engine (`live_vm_count() == 0`).
  - **Session-scoped determinism:** Test randomness uses a session-owned ChaCha20 stream (`AgentStream` in [`data/src/crypto.rs`](data/src/crypto.rs)) with no process-wide static toggle.

---

## Presentation/logic separation and web security

- **Pure declarative views.** Contract views contain no I/O, no arbitrary JS execution, and no author-accessible raw HTML injection APIs. Static web pages compile directly to HTML documents with zero client-side JavaScript (`apps/hello`).
- **Strict per-document Content Security Policy ([`web/src/chunk_api.rs`](web/src/chunk_api.rs)).** Exact generates each document's `Content-Security-Policy` header from its actual build outputs (verified by [`web/tests/route-loading/strict-policy.test.mjs`](web/tests/route-loading/strict-policy.test.mjs)):
  - Zero `'unsafe-eval'` and zero `blob:` in `script-src`.
  - Exact SHA-256 hashes for emitted inline bootstrap scripts.
  - `'wasm-unsafe-eval'` included **only** for documents that actually load WebAssembly, never globally.

---

## Capability-based grants, confined storage, and platform vaults

- **Default-deny grants ([`grants/src/lib.rs`](grants/src/lib.rs)).** Every network origin, filesystem prefix, secret name, and spawned process must be explicitly declared. Paths are validated by whole components (rejecting `.`, `..`, and unresolvable forms), and `local-network` explicitly refuses cloud instance metadata endpoints (`169.254.169.254`, its IPv4-mapped IPv6 form, and `[fd00:ec2::254]`).
- **Confined, session-owned filesystem ([`fs/src/lib.rs`](fs/src/lib.rs)).** Application file access builds directly on `exact-grants` with namespaced roots, explicit chosen-document leases (`DocumentLease`), and session-owned `FsRoots` and `LockTable` (zero process-wide mutable statics). Native byte stores ([`store/sqlite/src/lib.rs`](store/sqlite/src/lib.rs)) hold explicit cross-process filesystem leases alongside SQLite WAL state.
- **Platform credential vaults ([`secrets/src/lib.rs`](secrets/src/lib.rs)).** A single credential backend trait binds directly to each OS's secure store:
  - **Apple:** Keychain with `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly` (`secrets/src/darwin.rs`).
  - **Windows:** Windows Credential Manager (`CredReadW`/`CredWriteW`/`CredDeleteW`).
  - **Android:** Android Keystore-wrapped backend with backup-exclusion rule verification.
  - **Linux:** Secret Service hook with an explicitly logged `0600` file fallback.
  - **Session broker and honest lock errors:** `SessionSecretBroker` scopes leases per session with a hard cap (`MAX_LEASES_PER_SESSION`), and typed `SecretError::UnavailableBeforeFirstUnlock` ensures a locked vault is never conflated with an absent secret.

---

## Unified TUF-derived trust for delivery and toolchains

Both optional over-the-air app updates and prebuilt toolchain downloads share one cryptographic verification core ([LLP 1193](llp/1193-unified-delivery-and-toolchain-trust.rfc.md), [LLP 1172.014](llp/1172.014-delivery-and-updates-at-full-speed.rfc.md)):

### Shared root-chained verifier ([`trust/src/lib.rs`](trust/src/lib.rs))

- `#![forbid(unsafe_code)]`, zero-I/O verifier derived from [The Update Framework (TUF)](https://theupdateframework.io/) with `Root`, `Targets`, and `Timestamp` roles and Ed25519 verification (`ring`).
- **Offline threshold root rotation:** Supports chained root rotation (up to 16 steps, up to 8 keys per role) so online release keys can be rotated or revoked without shipping a new binary.
- **Anti-freeze freshness policy:** Enforces bounded metadata sizes, a 300-second clock-skew bound, 24-hour signed timestamps on automated origins, and a 30-day default / 90-day hard-capped signed-head window on unmanaged static origins. Expiry refuses new updates while preserving the running version.

### Optional over-the-air app delivery ([`delivery/src/lib.rs`](delivery/src/lib.rs))

- **Opt-in by link unit.** Apps that disable OTA link no delivery store and contact no update endpoint.
- **Immutable `BinaryEnvelope`.** Every release binds to the shipped binary's `target`, `runtime_abi`, `plan_format`, `grants`, `linked_capabilities`, `min_schema_version`, and `embedded_bundle_id`. A downloaded manifest cannot add a grant or capability outside the signed binary's envelope.
- **Persistent floors, confined storage, and crash recovery.** The store persists monotonic root, targets, and clock floors across launches; rejects symlinked or FIFO blobs, uncanonical embedded paths, hash mismatches, and oversized manifests; and rolls back automatically to a verified recovery bundle across crash streaks.
- **Seeded-defect regression suite ([`delivery/tests/seeds/README.md`](delivery/tests/seeds/README.md)).** Over 60 mutating source patches intentionally break individual security checks (omitting trust verification, dropping clock/root/targets floors, opening symlinked blobs or blocking FIFOs, admitting out-of-envelope grants, skipping rollback) and verify that the acceptance suite rejects every mutation.

### Verified toolchain fetches ([`toolchain/src/lib.rs`](toolchain/src/lib.rs), [`toolchain/src/fetch.rs`](toolchain/src/fetch.rs))

- Downloads prebuilt toolchains through an embedded Rust HTTP/TLS client using platform trust roots (no external `curl` subprocesses; literal-loopback HTTP only in debug builds), verifies signatures and SHA-256 digests through `exact-trust`, validates archive paths against traversal, and performs component-by-component `O_DIRECTORY | O_NOFOLLOW` confined file reads.

---

## Fail-closed production builds and confined development servers

- **Unforgeable production default ([`runner/src/delivery.rs`](runner/src/delivery.rs)).** `BuildAuthority::PRODUCTION` is the default across crates. Constructing development authority requires compiling in the optional `dev-authority` link unit; missing, null, or malformed trust metadata fails closed to production.
- **Development hooks as separate link units.** Apple development instrumentation lives in [`apple/development/`](apple/development/) rather than runtime flags or preprocessor branches inside production presentation code (`P9`).
- **Hardened local Studio server ([`studio/server/src/main.rs`](studio/server/src/main.rs)).** Compiles with `#![forbid(unsafe_code)]`, binds loopback only, requires a matching loopback `Host` header, matching loopback `Origin`, and allowed `Sec-Fetch-Site`, requires a per-session random bearer token (`Authorization: Bearer <token>`) on every mutating `POST`, and opens static files component-by-component with `O_DIRECTORY | O_NOFOLLOW | O_NONBLOCK`.

---

## Architectural comparison

| Dimension | Embedded browser desktop shell | DOM-first JS web stack | Bridged cross-platform runtime | Hand-built native platform app | **Exact (`exact3`)** |
|---|---|---|---|---|---|
| **Rendering / JIT surface** | Bundled browser engine + JS JIT + OS scripting runtime | User's browser | Native views + JS bridge/engine | Native platform toolkit | **Retained Rust scene + native platform views (`#![forbid(unsafe_code)]` core)** + optional bounded interpreter-only Hermes (no JIT); zero-script/minimal DOM on web |
| **Ambient JS authority** | Full OS runtime unless sandbox, context isolation, and preload are all hardened | Browser origin sandbox | Exposed via linked native modules | Full OS access (bounded by OS sandbox) | **Default-deny `grants` enforced in Rust** + static admission (`js/admit/`) + OOM/watchdog caps |
| **View injection / XSS** | DOM + raw HTML escapes | DOM + raw HTML escapes | Native views driven by JS | Native views | **Pure static Contract views**, schema-generated boundaries (`P3`), no raw HTML authoring sinks |
| **Permissions & CSP hygiene** | Manual manifests, entitlements, and CSP | Manual CSP and feature headers | Scattered manifests / plugins | Manual manifests and entitlements | **Single `grants` declaration** + auto-generated strict per-document CSP (no `'unsafe-eval'`) |
| **Dev tooling in production** | Must strip devtools / inspect flags | Must strip dev bundles | Must strip dev server / menus | Build-config conditionals | **`BuildAuthority::PRODUCTION` fail-closed default**; dev hooks isolated in separate link units |
| **Updates & supply chain** | Full binary / archive auto-updaters | Redeploy web origin | Unrotated or custom JS bundle updaters | Platform store or external updater | **Opt-in (`trust/` + `delivery/`)**: shared TUF-derived root rotation, bounded freshness, **immutable binary grant envelope**, seeded-defect test suite |
| **Maturity & audits** | Mature, large browser CVE cadence | Mature | Mature | Platform gold standard | **Early milestone (M0–M1), no third-party audit yet** (open-source MIT; small, auditable Rust core) |

---

## Known boundaries, caveats, and current maturity

1. **Native escape hatches are bounded by the OS, not by Exact.** Custom Rust, Swift, or Kotlin code linked into an app executes with process privileges. Exact's grant checker cannot intercept direct OS calls made from native code; treat custom native code with the same review bar and OS sandboxing as a hand-built native app.
2. **Web runtime boundary.** On the web, compiled application code runs inside the browser's JavaScript realm. Exact minimizes client script and emits strict per-document CSP without `'unsafe-eval'`, but the hard containment boundary on the web is the browser sandbox, CSP, and Same-Origin Policy.
3. **JavaScript dependency supply chain.** Pure-JS packages imported into application logic still require normal dependency review and pinned lockfiles (`bun.lock`). Static admission (`js/admit/`) and the bounded, grant-gated native runtime limit blast radius rather than replacing package review.
4. **Active rewrite and milestone status.** `exact3` is in early development (M0–M1; see [README.md](README.md) and [LLP 1207](llp/1207-refocusing-exact3-around-shipped-apps.rfc.md)). Web, iOS, and Android lead public beta, with desktop hosts (macOS, Windows, Linux) following after beta. Some subsystems remain in transition from `exact2` reference copies (`copied/`), and the repository has **not yet undergone an external third-party security audit**.

---

## Reporting vulnerabilities

Do not open a public issue for a security vulnerability. Follow the disclosure instructions at [https://expo.dev/.well-known/security.txt](https://expo.dev/.well-known/security.txt) and note that the report concerns Exact.
