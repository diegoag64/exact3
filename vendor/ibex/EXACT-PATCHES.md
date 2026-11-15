# Vendored Ibex split crates — Exact integration ledger

## Android 10 and Intl

Android selects Intl from the validated bundle receipt. The pinned v6
bundle enables it. A receipt enabling Hermes Intl must authenticate the
base, English and full ICU data tiers, as on Linux. `hermes-lean-sys` exports
that availability to both the Ibex installer and Exact's Rust/C++ script lists.
Only the selected data archive links; Exact selects English. The link directives
keep the receipt’s VM, ICU, then platform-runtime order. Ibex supplies
NumberFormat and DateTimeFormat; Hermes's ICU backend supplies Collator.
Stub builds emit empty Intl bytecode beside the other binding placeholders.

The pinned Android bundle targets API 29. A local development bundle can be
selected through `HERMES_LEAN_SYS_DIR_aarch64_linux_android`.

The installer’s `--check-dir <directory> <rust-triple>` validates a local cross
bundle with the build resolver and cached host compiler, without installing or
downloading it. `scripts/hermes-android.mjs` checks each extracted candidate
before publishing it or changing `current`. Cross-bundle admission verifies every
receipt-listed archive, header, compiler and ICU filter against its digest,
independently of the selected Intl data tier. Android’s JSI, Boost and base ICU archives
must be present in the manifest.

## Android certificate verification

HTTP and WebSocket TLS share `transport/tls.rs`. Android uses
`rustls-platform-verifier`, initialized with the application's JVM context before
network work starts. The local Kotlin companion in `crates/ibex2/android` uses
`AndroidCAStore` for the phone's system and user-installed roots unless the base
APK's manifest declares a network security configuration; it makes that trust
manager again after `KeyChain.ACTION_TRUST_STORE_CHANGED`, because a manager
over an explicit keystore copies its anchors once. With that declaration,
it initializes the default trust manager with a null keystore to honor the app's
anchors and exclusions. Both paths pass the hostname to
`X509TrustManagerExtensions`. The Rust crate is pinned to the companion's JNI
interface. The Canvas reader compiles these
classes and keeps them through R8. Other Android consumers must compile these
classes instead of the published Android AAR and call
`transport::initialize_android` before TLS; an uninitialized consumer receives
an error.

## Distrusted emSign keys

Off Android, the portable transports trust what `webpki-roots` compiles in when
the system has no roots, and verify with `rustls-webpki`. Both locks, like Exact's root
lock, hold `webpki-roots` 1.0.12, without the emSign roots Mozilla removed
(RUSTSEC-2026-0381), and `rustls-webpki` 0.103.17, which refuses a path holding
the distrusted emSign intermediate keys (RUSTSEC-2026-0382). Exact's
`transport/trust_tests.rs`, with its certificates in
`transport/testdata/distrusted/`, checks both against either kind of store;
replay it on a refresh unless upstream carries the same check.

## Portable event-stream timeouts

`transport/rustls_http.rs` removes implicit read deadlines after a successful
`text/event-stream` response identifies an event stream without an explicit
request timeout. Connection and header limits and explicit timeouts still apply.
Cancellation interrupts blocked reads; ordinary requests keep their limits.
The last `Content-Type` controls classification when it is repeated.
`transport/rustls_timeout_tests.rs` probes both default deadlines and expired
deadlines, explicit-timeout policy and agent reuse. `transport/stream_tests.rs`
exercises later events, explicit timeout expiry, cancellation and release
against loopback peers.

## Repeated portable HTTP response fields

`transport/rustls_http.rs` combines repeated `Cache-Control` and `Vary` fields
in wire order, preserving every restriction and selector. Other fields keep
their last value, including `Content-Type` for stream classification,
`Location` for redirects and `Set-Cookie`. Exact's
`host/executor/src/stream_tests.rs` checks event delivery before connection close
(off Apple, where URLSession joins repeated fields).
`host/executor/src/shared_cache_tests.rs` exercises repeated
wire fields through the shared cache; `host/render/tests/it/http_cache.rs`
checks that separate request renders still fetch private responses.

## Windows WebSocket readiness

`crates/ibex2/src/transport/websocket.rs` subscribes to writable readiness only
while output is pending. Windows rearms readiness after a blocked read; keeping
writable interest on an empty output queue makes an outstanding receive spin.
The idle-receive regression in `websocket_tests.rs` checks that the pump stays
parked and still wakes on cancellation.

## Mac widget Keychain (LLP 1126.001 WP16)

`crates/ibex2/src/secrets/darwin_keychain.mm` selects the restricted
`ExactKeychainAccessGroup` in the data-protection Keychain for a provisioned
Apple widget cohort. Ordinary Mac apps keep the login Keychain. The containing
app migrates its service's login items on its first provisioned launch;
copy failure keeps the old item, and an existing shared item wins. Migration
runs once per process, from `prepare` only. An unreadable item is skipped;
errors are logged without withholding the app's I/O. Retained items can be
retried on the next launch. The move is one-way. Extensions never migrate.
The Objective-C fixture in
`host/apple/tests/fixtures/keychain-migration.mm` exercises retries and failures
with substituted Security calls; signed Keychain access still needs profiles.

## Snapshot and update recipe

- Ibex source snapshot:
  `a0183568e8229b8243629cdb26cd4a88ac4e2abd`.
- Source trees: `crates/{ibex2,ibex2-sqlite,hermes-lean-sys,hermes-lean-sys-installer}`.
- Data inputs: `scripts/icu74-filter-{root-en,en-intl}.json` and
  `third_party/wpt/urltestdata.json`.
- Hermes bundle is `hermes-vanilla-d412d3bd8512-v6`, source
  `d412d3bd…` / Hermes `260318099.0.4`. Repository engine-output directories
  remain absent; builds validate the paired compiler and VM in the bundle cache.
- The two standalone `Cargo.lock` files under `ibex2` and
  `hermes-lean-sys-installer` are consumer integration files. The installer
  shares pinned dependency versions with Exact's root lock.

For another refresh, export the four named crate trees and all three data inputs
from the selected commit into a temporary directory. Recover the current local
delta against the pin above before replacing them; classify each difference
against both snapshots. Replay the integration seams, regenerate the standalone
locks, verify installer/root overlap, and run both upstream and Exact consumers.
Do not copy local engine outputs or silently replace the bundle pin.

```sh
cargo generate-lockfile --manifest-path vendor/ibex/crates/hermes-lean-sys-installer/Cargo.toml --offline
cargo metadata --manifest-path vendor/ibex/crates/hermes-lean-sys-installer/Cargo.toml --locked --offline --format-version 1 --no-deps
```

After regeneration, align every installer's dependency also present in Exact's
root lock with that root version using `cargo update -p NAME --precise VERSION`.
The lock overlap check is:

```sh
bun -e 'const fs=require("node:fs"),read=p=>Bun.TOML.parse(fs.readFileSync(p,"utf8")).package,root=new Map; for(const p of read("Cargo.lock")){const v=root.get(p.name)||[];v.push(p.version);root.set(p.name,v)} const bad=read("vendor/ibex/crates/hermes-lean-sys-installer/Cargo.lock").filter(p=>root.has(p.name)&&!root.get(p.name).includes(p.version));if(bad.length)throw new Error(`installer/root lock mismatch: ${bad.map(p=>`${p.name}@${p.version}`).join(", ")}`)'
```

## Reusable patch adoption

Numbers preserve the former ledger so a patch never disappears without its
replacement and consumer evidence. Rows 3–7 and 9–13 retire the corresponding
October 13 source patches. The four named rows added on October 18 retire the
last reusable source patches. Platform-specific limits are named rather than
inferred from source replacement. The remaining consumer deltas are the seams
listed below.

| Former Exact patch | Upstream replacement | Exact consumer evidence |
|---|---|---|
| 3. Rustls on macOS | Explicit `portable-http` feature; native Apple default retained | Render tests pass with the feature; native HTTP deadline/drain tests pass in default and async modes |
| 4. Shared `exact-grants`, including `doc:/` | Ibex owns an independent grant grammar; no Exact dependency | Shared fixture passes both Rust grammars and the web matcher (111 browser assertions) |
| 5. Chosen documents | Typed provider and owned `DocumentLease`, with retained directory/file capability and scope guard | Native storage (22 tests), Apple document/session tests and real lean JS tests pass, including replacement and result caps |
| 6. Denied redirect origin | `HostError::DeniedRedirect`, shared hop admission | Runner redirect/refusal cases and actual slow-redirect total-deadline test pass |
| 7. Per-fetch timeout | Request timeout plus asynchronous exchange lifecycle | Actual redirect chain and silent/trickling server cancellation pass in default and async modes |
| 9. Image compression | Admitted `ImageJob`, bounded `ImageService`, owner-scoped work handles and atomic commit arbitration | Native codec, winning/losing cancellation with actual output consumption, and real lean JS (108 tests) pass |
| 10. Capped app reads/open handle | Public `AppDirectories::open_file` and `read_bounded` on Unix/Windows | Opened-handle upload, native single-copy and portable double-copy admission/accounting cases pass |
| 11. Host work in flight | Context count plus owned registry/worker/completion accounting | Owned-handle retirement and cancellation witnesses pass; JS continuation semantics below |
| 12. Bounded native filesystem results | Explicit `ResultLimits`; bounded reads/enumeration and batched recursive removal | Exact 16 MiB native/app/document cap tests pass, preserving the typed result-limit error |
| 13. Async fetch | Fallible preparation, infallible accepted activation, terminal retirement, bounded portable workers | Admission refusal, physical retirement, all six base-start failure positions and bounded-worker lifetime tests pass |
| Windows chosen-document EISDIR | Same retained-handle native document executor | Source patch retired against upstream native Windows tests; native Windows Exact storage, document and ordinary TypeScript host requalification is recorded below |
| Socket queued-message count | `MessageSender::buffered_messages`, implemented by the portable sender and the Darwin sender under its lock; the Darwin source test observes a paused native send complete | Exact's native executor checks a batch whole before the transport's 256-message limit; `executor_socket_tests::a_batch_is_refused_whole_past_the_buffer_or_after_a_close` is the direct consumer |
| Scheme-wide network grants | Ibex `GrantSet` owns `http:`/`https:` fetch grants and `ws:`/`wss:` socket grants, with independent family admission tests | `exact-grants` compares Ibex and Exact against `grants/tests/fixtures/grants.json`; the web matcher consumes that same corpus |
| Presence policy on `secret.keep` | Ibex `GrantSet` reads `secret.keep <name> <policy> [optional] [platform words]` (exact2 LLP 1133.010 D4) and refuses `exact.presence.` names; the grant stays the name's | `exact-grants` compares Ibex and Exact against `grants/tests/fixtures/grants.json`'s presence cases |
| Allocation-reduced descriptor reads | Ibex captures `hasOwnProperty` and reuses property identifiers while still walking captured own-property descriptors | The linked-lean `exact-js` bootstrap tests refuse Proxy-hidden abort hooks and prove every descriptor-reachable payload is frozen |
| Collection after the hardening guard | Ibex collects only after a trusted bootstrap guard ran, before evaluating `harden.js` | The same linked-lean bootstrap tests exercise the guarded and unguarded paths with production bindings |

Upstream `f28b08d`'s portable-fetch tests run the unsupported SOCKS cases in
child processes, prove refusal before DNS or a direct connection, prove
`NO_PROXY` bypass, and prove a pooled transport retains one supported proxy
snapshot. Exact's render and non-Apple executors consume that portable path.

Patch 9's app interface stays Exact's and is replayed on a refresh:
`bindings/storage.d.ts` declares `compressImage(from, to, {maxDimension,
maxBytes, type})` resolving to `{path, type, size, width, height}`, as Exact's docs
give it, and Exact's prelude (`js/src/prelude.js`) adapts that to upstream's
positional binding (`compressImage(from, to, maxDimension, maxBytes)`, replying
`width\theight\tsize`). Exact adds a fifth positional argument, the media type
(exact2 LLP 1069.002 A1.11, 2026-10-20): `boundary_abi.rs` reads it into
`fs_image::ImageRequest::format` (`ImageFormat::Jpeg` when absent, `Png`; any
other value is an invalid argument), and the codec is Exact's. Replay both on a
refresh. The October 13 refresh replaced the declaration with
the positional form; `contract/cli/tests/it/typescript.rs` now pins it. Upstream
now preserves Exact's app error branches: a source over the read cap is
`compressImage: too-large:`, and a trial deadline before publication is
`compressImage: timeout:`. This retires the local substring-based image error
patch; exact internal markers and typed deadline errors are matched upstream.
The source pin also deallocates an upload's bytes before invoking its last-release
callback, so the executor cannot refund memory while the allocation is retained.

Patch 9a (exact2 LLP 1133.019 D14, D15, D17, 2026-10-24) is Exact's alone and is
replayed on a refresh. `bindings/install.cc` names a second fs method,
`transformImage`, on op 121. Its native arguments are `(from, to, optionsJson)`;
`compressImage` may add a sixth, its edit's JSON. `boundary_abi.rs` admits both
shapes and passes the JSON unread in `fs_image::ImageRequest::options`, with
`transform` set for the three-argument form. `ImageRequest` is `Clone`, not
`Copy`, and has a `Default`. A transform's `max_dimension` and `max_bytes` are
the service's own (`ImageJob::prepare`), and its failures are named
`transformImage:` (`failed_as`, `WorkControl::check`). The codec's
`CompressedImage` gains `report` (a JSON object, passed through) and `extension`.
A transform whose `to` leaf has no `.` is written at `to.<extension>`, after
`fs.write` is admitted for that path, in the parent already pinned
(`AtomicTarget::extended`). `ImageFile` gains `path` and `report`, and a
transform replies `width\theight\tsize\tpath\treport`. `bindings/storage.d.ts`
declares `transformImage`, `TransformImageOptions`, `TransformedImage`,
`ImageCrop`, and `rotate`, `flip` and `crop` on `CompressImageOptions`.
`fs_image.rs`'s `a_transform_passes_its_options_and_extends_an_extensionless_target`
and `contract/cli/tests/it/typescript.rs` pin it.
The standalone manifests, dependency graph and locks are unchanged by this refresh.

## Remaining consumer integration seams

`ibex2`, `ibex2-sqlite`, `hermes-lean-sys` and `hermes-lean-sys-installer`
declare empty workspaces. This stops Cargo from discovering an enclosing checkout
when formatting excluded path dependencies or running the printed installer command
in a nested worktree. Preserve these boundaries when refreshing the vendored crates.
The installer's own workspace takes none of the root's profiles, so its manifest
optimizes dependencies in the dev profile as the root's does: unoptimized, sha2
takes about nine seconds to verify each bundle under `--check`, which setup and
`sdkReport` run per target.
`scripts/app-workspace.test.mjs` checks the installer's workspace with locked,
offline Cargo metadata in ordinary and nested checkout layouts.

`ibex2/build.rs` emits empty binding bytecode and hardening metadata with
`EXACT_JS_ENGINE=stub` or for watchOS. `hermes-lean-sys/build.rs` selects the
same engine-free composition, with no native link. The watch bake refuses
entries reaching TypeScript until LLP 1126.001 §5 Q3 passes; host-side bakers
still validate and link the receipted lean VM. These remain Exact-only;
paired `HERMESC_PATH` export is now generic upstream support.

`secrets/darwin_keychain.mm` selects the bundle's
`ExactKeychainAccessGroup` only when `ExactAppIdentifier` equals the Keychain
service. Exact's app and WidgetKit extension can therefore read the app's
granted secrets through their shared group without changing another Ibex
consumer's service. `host/apple/bundle.mjs` publishes the two values, and
`host/apple/widget-keychain.test.mjs` is the opt-in simulator integration
witness. This is Exact application policy and remains local.

On Unix, `AppDirectories::snapshot` pins only roots that already exist and
leaves the others absent for that invocation. A read-only widget refresh can
therefore run first-launch application logic without creating the app's data,
cache or temporary directories. `exact-js` selects it only for a snapshot;
`missing_snapshot_roots_do_not_prevent_activation_or_create_app_directories`
is the direct consumer test. This is LLP 1126 D8 application policy and
remains local.

Unix app roots open with `O_DIRECTORY | O_NOFOLLOW`, including snapshot
roots. A root substituted by a symlink before its first open is refused;
opened roots stay pinned. `tests/app_storage.rs` covers both acquisition modes
and pinning after replacement.

The standalone locks above remain local. Application policy stays in Exact:
request scheduling and byte budgets, whole-exchange deadlines, source grants,
document session identity, JSON result vocabulary, native image codec, and
storage continuation ownership. Optional HTTP metric-file logging moved from
the vendor tree into `host/executor/src/metrics.rs`; its asynchronous
callback records remain consumer-owned, and blocking/native comparisons use
upstream's explicit diagnostic. Portable workers reserve an additional upload
copy in the lane's byte budget; native Apple upload buffers are charged once.
Each portable worker owns its process slot until its actual thread exits.
Partially started pools cannot retry against still-owned slots; failed base
startup releases every unstarted portable reservation.

Borrowed timer task support does not install ambient timers in Exact. Its
production group selection remains `PURE | CRYPTO | ABORT` (plus the existing
platform Intl selection), and Exact's trusted prelude retains its refusal policy.

## Local patch 14, Exact's app interface: document watches and expected writes

`bindings/storage.d.ts` declares `fs.watch(path, {recursive})` and the
`options` argument of `writeFile`, `atomicWriteFile` and `appendFile`
(`{expect: {modifiedMs, size}}`), as exact2 LLP 1069.010.000 D1 and D2a give
them. Declarations only: no Ibex source runs either. Exact's prelude
(`js/src/prelude.js`) records a watch as an LLP 1016.002 topic and does an
expected write as a `stat`, a comparison and the write, queued together; the
web glue and Exact's Rust storage do the same. Replay the declarations on a
refresh.

## Local patch 15, Exact's kept documents: a selected file named as chosen

`stdlib/documents.rs` adds `DocumentLease::selected_file_named(directory,
leaf, name, guard)`: a selected file the guest path names `name` while its
leaf in the retained parent is `leaf`. `selected_file` is that with the two
equal. Exact keeps a chosen file across launches under the name it was
chosen by (exact2 LLP 1069.010.000 D4), and a Mac bookmark follows the file
when it is renamed, so the two differ after a rename. The provider still
decides what the name admits; Ibex still opens only `leaf`, refuses every
path beneath it, and refuses `rm` on it. After admission, `readdir` on the
selected file reports `ENOTDIR` and `mkdir` reports `EEXIST` without touching
the leaf, even if it is absent or replaced by a directory.
`bindings/storage.d.ts` declares
`fs.recentDocuments()` and `fs.forgetDocument(path)`, which Exact's prelude
answers from the host's kept list; no Ibex source runs either. Replay both on
a refresh.

## Local patch 16, bindings' bytecode read where it is linked

`bindings.rs` links each binding's `.hbc` and `HARDEN_BYTECODE` at a 16-byte
boundary (`aligned_bytecode!`), and `bindings/install.cc`'s `CompiledBytes`
lends such a span to Hermes instead of copying it, since Hermes keeps a
module's buffer for the runtime's life and the statics live as long; a span
not so aligned is still copied. `include/ibex2_jsi.h` says so at
`CompiledScript`.
Replay on a refresh.

## Local patch 17, a host-task worker gives its stack back when idle

`pool.rs`: on Apple platforms a worker that finishes a job with none queued
releases its stack pages below its frame (`MADV_FREE_REUSABLE`). The two
workers kept through a quiet spell otherwise keep every page a job reached
dirty for the process's life.
Replay on a refresh.

## Local patch 18, `copyFile` from a chosen document into an app file

`stdlib/documents.rs` adds `copy_document`, which `fs::run_with_documents`
runs for `copyFile` from a `doc:` path to an `app:` path (exact2 LLP 1069.010
D1); every other two-path document operation is still
refused. It admits `fs.read` on the document, then
`AppDirectories::copy_in` admits `fs.write` on the destination, and only then
is the provider asked. The source opens as `readFile` opens it
(`app_fs::document_file`, Unix and Windows) and the host copies its bytes, so
no result envelope bounds them. Replay on a refresh.

## Local patch 26, `realpath` of a chosen document on a desktop

`stdlib/documents.rs` answers `realpath` of a `doc:` path on macOS, Linux and
Windows (exact2 LLP 1069.010 D1): the item is opened as
`stat` opens it, then the retained directory's current location
(`fcntl(F_GETPATH)`, `/proc/self/fd/<n>`, `GetFinalPathNameByHandleW` without
its `\\?\` prefix) is checked to hold that directory still (device and inode,
or volume and file index) and joined with the names beneath it. A removed
directory is `ENOENT`. Elsewhere the refusal is `NotSupportedError`, before
the provider is asked. Replay on a refresh.

## Local patch 19, an app file staged in pieces and published whole

`stdlib/app_fs_unix.rs` and `app_fs_windows.rs` add `AppDirectories::stage(grants,
path)` and `Staged` (`write_all`, `publish`), for `fetch(url, {exactBodyTo})` (exact2
LLP 1108 D6 R2): the host writes a reply's body into an app file as it
arrives. `stage` admits `fs.write` on the path, refuses a missing parent or a target that
is not a regular file, and creates `.exact-<hex>.partial` beside the target through the
pinned parent. `publish` syncs it and renames it over the target; a `Staged` dropped
unpublished removes it. The stub for other platforms refuses. Replay on a refresh.

## Local patch 20, the `local-network` grant source

`grant.rs` adds `fetch.local-network` and `websocket.local-network` (exact2 LLP
1133.036 D5), written `net.fetch local-network` and
`net.websocket local-network`, with the word `development` for loopback too. It
admits a host the URL writes as an RFC 1918, link-local or unique-local
address (an IPv4-mapped IPv6 address by its IPv4), a link-local IPv6 address,
or a `.local` name; never a name that merely resolves to one, and never the
cloud metadata service, 169.254.169.254 (its IPv4-mapped spelling included)
or `fd00:ec2::254`. exact2's `grants` crate holds the same rule, and its
`tests/parity.rs` holds the two to `grants/tests/fixtures/grants.json`.
Replay on a refresh.

## Local patch 21, a host's check at every fetch hop and WebSocket open

`boundary.rs` adds `HopGate` and `HostError::NotAllowed { reason }` (shown
`NotAllowedError: <reason>`); `host.rs` gives `Fetch` and `WebSocket` an
optional gate (`with_gate`); `stdlib/fetch.rs` (`fetch_stream_gated`,
`admit_hop`), `fetch_async.rs` (`start_gated`) and `websocket.rs`
(`open_gated`) ask it after the grants admit each hop, a redirect's included,
and before anything is sent (exact2 LLP 1133.036 D6): exact2's Apple executor
refuses a tool's, a wake's or a package event's reach to the local network
while the person has not decided. Without a gate nothing changes. Replay on a
refresh.

## Local patch 23, an upload's bytes sent

`stdlib/fetch.rs` gives `Request` an optional `sent` hook (`Sent`), told
`(loaded, total)` as the body goes out and `(total, total)` by the time the
headers have arrived (exact2 LLP 1016.000 D10, XMLHttpRequest's upload
progress), and an optional start hook beside it. `fetch_stream_gated` tells
the start hook once, when `admit_hop` has passed the first hop's grant check
and local-network gate, so a request they refuse never started (the
embedder's `exact:sending`). The hook answers whether the upload may go out:
an embedder that has let it go answers `false`, which stops it as an abort
does, and the loop checks the signal again after it. So an embedder that
aborts an upload, then reads which uploads started, is never wrong about one.
A request upstream's portable transport sends again, on a new connection,
when a kept connection closes unanswered, rewinds the counted reader, so its
bytes sent are told again from zero, as Chrome resets an upload stream to
resend (`rustls_http.rs`'s `send`; tested in
`an_unanswered_request_on_a_kept_connection_is_sent_again_on_a_new_one`).
`transport/darwin_http.mm` records URLSession's `didSendBodyData` on the
exchange, and `ibex2_darwin_http_headers` takes the bytes the caller last saw,
returning 2 when they change before the headers, so `transport/darwin.rs`
tells the hook on the opening thread and waits again.
`transport/rustls_http.rs` sends such a body through a reader that tells the
hook each read ureq takes, with an explicit `content-length`. Without a hook
nothing changes. `fetch_stream_gated`, every request's hop loop, moves the
body into each hop's request and back instead of cloning it, so a request
holds one copy of its body while it goes out, the platform's aside.

Tests: `darwin_stream_tests.rs`
`an_uploads_bytes_sent_are_told_before_its_headers`, `stream_tests.rs`
`the_portable_transport_tells_an_uploads_bytes_sent` and `stdlib/fetch.rs`
`an_upload_let_go_as_it_starts_never_reaches_transport`,
which run with this crate's manifest and in no lane. exact2's workspace tests
the hooks through its executor: the start, and none for a request the grants
refuse, in `exact-apple`'s `an_upload_the_grants_refuse_never_starts`;
URLSession in `exact-apple`'s async-lane
`an_upload_through_urlsession_tells_its_progress_and_waits_out_a_slow_reply`;
and the portable transport in `exact-js`'s
`an_upload_maps_its_bytes_sent_as_they_go_then_its_reply`. Replay on a refresh.

## Local patch 24, Exact's desktop processes: the transport and file operations

For exact2 LLP 1133.007. `process/` starts a child in a process group of
its own with default signals and only its three pipes (`posix_spawn` on
macOS, `fork` and `execve` with `PR_SET_PDEATHSIG` on Linux), `argv[0]` as
the caller names it, the parent's pipe ends raising no `SIGPIPE` on Apple
platforms, and answers what the host's supervision needs: waiting,
readiness of a pipe, signalling a group and listing its members, a
process's start time and session, the boot's identity, the password
database's home directory and login shell, and a wait at the process's
exit (`wait_at_exit`). It moves the child's descriptors above 2 before
putting them in place, and `fork` runs with every signal blocked until the
child's handlers are defaults. A `PATH` lookup skips relative entries.
On macOS a group's member list uses libproc's PID count to size its buffer
and retries a full buffer, so growth cannot silently truncate the list.
`stdlib/fs.rs` resolves `home:/` and `bundle:/` (the namespaces `grant.rs`
reads) against roots the host sets (`set_roots`), the bundle read only,
each path admitted as spelt and run from its root's retained descriptor
with every component opened `O_NOFOLLOW` (`app_fs_unix.rs` `run_below`,
which `app:/` paths share), so no link below a root is followed; a native
absolute path is run the same way, admitted as spelt by the deepest grant
line that admits it, that line reached from `/` at each operation, its
links followed only until a directory an `fs.write` line (native or
`home:`) or an app directory names, compared by device and inode
(`reach`), and every name below that opened `O_NOFOLLOW`; a link on the
way that the running user owns, or that sits in a directory the user
owns or can write, is refused, naming it (`made_by_this_user`), so only
links such as macOS's `/var` and `/tmp` are followed; a line whose last
name the walk finds is a regular file (`fstatat` on the walk's descriptor,
`AT_SYMLINK_NOFOLLOW`, after `ENOTDIR`) is refused as `denied`, saying a
native line names a directory and to replace the line with itself less
that name, printed as `PathPrefix` prints a target (the file's directory
when that name is a link to it; `NamesAFile`); `access` checks its leaf with `AT_SYMLINK_NOFOLLOW`;
`open_read` opens a path to read it the same way, for a child's stdin; and `stat`
reads `mode` and `isSymbolicLink`; `fs_more.rs` adds `lstat`, `readlink`,
`access`, `chmod`, `symlink`, `digest` and `flock`/`unlock`, host opcodes
122 to 129 in `host_opcodes.rs` and `boundary_abi.rs`, the methods in
`bindings/install.cc` and `storage.d.ts`; a lock moves to the
`RuntimeState` that asked, whose `unlock` alone releases it and whose
shutdown releases them all. The process lines are exact2's own and never
reach `grant.rs`. Bionic's `faccessat` refuses every flag, so on Android
`crate::AT_EACCESS` is none and `access` checks its leaf without
`AT_SYMLINK_NOFOLLOW`, after the `fstatat` that found it no link. On iOS and
tvOS the host roots `bundle:` at a folder holding only the app's declared
resource trees and leaves `home:` unset (`fs_namespaces_tests.rs` checks
that a root of that shape confines its paths). Replay on a refresh.

## Local patch 25, a database file held by one SQLite library at a time

For exact2 LLP 1154 D3: an embedder may link a second SQLite library beside
this one (a native module's), and two in one process are safe only while no
file is open in both, since closing any descriptor of a file drops every
POSIX lock the process holds on it (sqlite.org/howtocorrupt.html §2.2.1).
`ibex2-sqlite`'s `held.rs` keeps the process's registry: `SqliteProvider::open`
counts each connection's file before SQLite opens it and refuses one that
`reserve(path)` has reserved; `reserve` refuses a file a connection has open,
and its `Reservation` ends the reservation when dropped and says whether the
file `existed()`; a connection's count ends at a successful close or when it
drops. A file is one entry by its name under its canonical directory and by
its device and inode, so a case alias or a hard link is the same file: an
absent file is created empty (`O_EXCL`) under the registry's lock when its
entry is made, by either side, and an entry keeps the identity it learned
then for its life, matching by name only where an identity is unknown: the
holder's descriptor keeps the inode from reuse, and a name unlinked and made
again names another file. `stdlib/app_fs_unix.rs`
`AppDirectories::sqlite_path` checks that the database is a regular file with
`fstatat(AT_SYMLINK_NOFOLLOW)` beneath the pinned parent instead of opening
and closing it, so resolving a path, a refused one's included, never touches
another library's locks. exact2 tests both through `exact-js`
(`tests/it/native_storage.rs`). Replay on a refresh.

## Local patch 27, a refused statement names what was refused and why

`ibex2-sqlite`'s authorizer refuses what it did (`ATTACH`, `DETACH`,
virtual tables, `SAVEPOINT`, `BEGIN`/`COMMIT`/`ROLLBACK` outside the
provider's own transaction, `load_extension`, and every `PRAGMA` outside
`PRAGMAS`), and records what it refused and the rule on the preparing
thread; the error answers that in place of SQLite's bare "not authorized".
A failure in `transaction` names the statement by its place in the batch
and its SQL (the first 200 characters). Since that SQL is the app's, a
failure SQLite reports as busy or locked begins `SQLite EBUSY: ` and any
other `SQLite: `, and exact2's prelude reads the code from that prefix
alone. exact2's web worker (`host/web/storage-worker.js`) answers the same
words and sets the code from SQLite's result. Replay on a refresh.

## Local patch 28, a `net.websocket` line is `ws` or `wss`

`grant.rs` refuses a plain `net.websocket` line whose origin has another
scheme (`net.websocket https://example.com`), as its subdomain and
scheme-wide forms already were: no socket has that origin, so the line
admitted nothing. exact2's `grants` crate refuses the same lines, and the
shared corpus (`grants/tests/fixtures/grants.json`) holds them. Replay on a
refresh.

## Local patch 29, a batch that checks foreign keys at commit

`stdlib::sqlite::Connection::transaction` takes a `ForeignKeys` mode, and
`Database::transaction_with` passes it; the JS binding's
`transaction(batch, { foreignKeys: "check" })` sends it as the operation's
second argument (`sqlite_abi`); `undefined` or `null` options are none,
and any other key or value is a `TypeError` (exact2's prelude gives a
binding's `TypeError` or `RangeError` the code `failed`). In `Check`, `ibex2-sqlite` turns enforcement
off (`SQLITE_DBCONFIG_ENABLE_FKEY`) before `BEGIN`, runs the batch with the
batch's own `PRAGMA foreign_keys` lines authorized as no-ops
(`Authorization::Ignore`), runs `PRAGMA main.foreign_key_check` and
`PRAGMA temp.foreign_key_check` before `COMMIT` (unqualified, the pragma
reads only `main`), stepping through the rows and keeping the three to
name, ordered by table (by code point), rowid and referenced table,
and rolls back on any, and turns enforcement
back on in a drop guard on every path; a connection that cannot have it
back is closed. The connection's lock is held throughout. exact2's web
worker does the same, and exact2's bake moves `typescriptRuntime` to 10 for
a module whose grants admit `sqlite.open`, as an older prelude drops the
option and the options may be data.
Replay on a refresh.

## Local patch 29, assignments over inherited intrinsic properties

`crates/ibex2/src/bindings/harden.js` replaces configurable, writable prototype
properties with accessors before freezing. Assigning on an inheriting object
creates its own property; the intrinsic stays fixed. SQLite verifies its captured
identities before this trusted transformation, then pins the resulting accessors.
The adapter's value conversions, integrity checks and bootstrap primitives live in
separate internal headers to keep each source under 1,500 lines.
Exact's `js/tests/it/pure.rs` covers shadowing and the frozen descriptors;
its storage tests exercise the SQLite integrity check after hardening.

## Local patch 30, SQLite provider registration by the app shell

`stdlib::sqlite` holds an optional process provider. `ibex2_sqlite::link`
installs it before any storage session is created. Exact's generated native
entry calls it only when its composition names `sqlite`; the TypeScript and
Rust storage executors read the same slot. File reservations still share the
provider's registry. SQL grants and the manifest's link-ahead select it;
development and unknown compositions keep it.

An absent provider in `sqlite_abi` (JavaScript) or `host::Sqlite` (Rust)
refuses an admitted open with `Unlinked("sqlite")`, matching Exact's portable
storage executor and bake. Replay these refusals on a refresh.

## Local patch 31, a fetch reports each hop's response head

`stdlib::fetch::Request` carries an optional `received` callback. The blocking
fetch (`stdlib/fetch.rs`), the asynchronous one (`stdlib/fetch_async.rs`) and
the portable transport (`transport/rustls_http.rs`) call it with a hop's
method, URL, status and headers when that hop's response head arrives, before
a redirect is followed or a body is read. Exact's executor uses it to drop
cached replies a write may have changed (RFC 9111 §4.4; LLP 1162 D4): a write
that a redirect follows, or whose body then fails, has still been answered.
Unset, nothing changes.

The Darwin transport's wait for a head (`ibex2_darwin_http_headers`,
`transport/darwin_http.mm`) hands back a head that arrived together with a
failure: one refused for its declared length, or one whose exchange failed
before the wait returned. `DarwinTransport::open` tells it and returns the
failure as before. URLSession tells a head only once some of its body, or
the connection's end, has come.

The asynchronous fetch's blocking adapter (`run_blocking`) passes a head the
transport told with a failure to `Sink::observed`, which `HopSink` reports as
it reports `head`. Both call the embedder outside the task's lock, since what
it calls may abort the fetch.

Replay all of it on a refresh.

## Local patch 32, gated WebSocket subprotocols

The host binding passes protocol names through its existing network gate
(LLP 1016.000). It checks the selected name against the offer, including the
browser rule that an offer requires a selection. Protocol names are case-sensitive,
including duplicate detection in the JavaScript constructor. Gated opens, receive-only
opens and event watches share the selection check; a refused watch reports error
then close 1006, without open. `stdlib/websocket.rs` tests those entry points.
`host/executor/src/protocol_tests.rs` exercises
URLSession and the portable transport against a local handshake server.

## Local patch 33, an asynchronous fetch's reply body destination

`stdlib::fetch::Request::response_body` optionally names a `BodyDestination`
and an error-body allowance. `FetchTask` sends only the final 2xx body's
chunks there and calls `finish` for its response metadata, outside its lock.
The transport's serial sink context calls both: on the bounded blocking
adapter, its worker thread may write a file; a native delegate queue must
arrange a different execution context before using a disk destination.
Other statuses collect at most the error allowance, and redirects skip their
bodies. Abort retains the destination through the physical end; its last
release cleans up any unpublished file. Unset, nothing changes.

`Staged::publish_if` syncs before asking its caller to admit the rename.
Exact uses that boundary to arbitrate abort and deadline against publication
(LLP 1162 D1). The existing `publish` admits unconditionally.

Replay both on a refresh.

## Local patch 34, asynchronous transport retirement

`AsyncTransport::retire` releases a lane's idle resources while accepted
exchanges retain their physical owners (LLP 1162 D8). `BlockingAdapter`
forwards retirement to its `WorkerService`. Exact's service closes its
bounded pool; reserved and running jobs keep their workers until they return.
The bounded pool also supports retirement while its service handle is retained.
`DarwinLane` serializes preparation against retirement and invalidates its
session with `invalidateAndCancel`, even when callers retain the lane.
Retirement refuses further preparation and task completions still arrive.

Replay these lifecycle methods and the retained-pool and lane tests on a refresh.

## Local patch 35, a redirect's next hop names its destination

The asynchronous fetch tells its embedder that a redirect's next hop is
ready (`next_hop`). The call now carries the hop's URL, so the embedder
admits the hop against its destination's origin before it starts it, as it
admits a first hop (LLP 1162 D8). An embedder that ignores the URL behaves
as before.

Replay the parameter and its test on a refresh.

## Local patch 36, a fetch binding under a narrower grant set

`Fetch::with_grants` is the binding's transport and gate under another
`GrantSet`. Exact's native executor runs a request that carries a source's
narrower scope (`exact_data::Mixed` sets one on each of its sources'
requests) on the worker's or lane's own transport with the scope's grants,
so it reuses the connections that transport keeps rather than opening its
own. Replay on a refresh.

## Local patch 37, a speculative fetch

`stdlib::fetch::Request` carries `speculative`. `stdlib::fetch_async::HopRequest`
keeps it on every redirect hop, and `run_blocking` passes it to the blocking
transport. Both Darwin transports (`transport/darwin.rs`,
`transport/darwin_async.rs` and `darwin_task.mm`) send such a request with
`allowsConstrainedNetworkAccess` false, so URLSession refuses it under Low
Data Mode; the portable transport ignores the field.
Exact sets it on a preload, a request made before the app asks for it
(LLP 1162.000 D4, LLP 1162 D7). Unset, nothing changes. Replay it on a refresh.

## Local patch 38, rusqlite 0.41

`ibex2-sqlite` requires rusqlite 0.41.1, whose `libsqlite3-sys` 0.39.1
bundles SQLite 3.54.1: earlier SQLite reads uninitialized page-cache memory
through a WAL whose page size differs from its database's
(RUSTSEC-2026-0459). rusqlite 0.41 returns `column_names()` as an iterator,
takes `&mut` to install the authorizer, and reports a failed prepare as
`SqlInputError`, whose text appends the whole SQL and an offset;
`sql_error` reads SQLite's message from it, so a refusal and a batch's
shortened statement read as before. Replay on a refresh.

## Local patch 39, live URLSearchParams iteration parsed once per change

`bindings/url.js` iterates as WebIDL's pair iterators do: each `next()`
reads the pair at its index in the list as the list is then, and
`forEach` likewise. The parsed pairs are kept until the query changes (a
view's URL replaces its components on every change; a list of its own
drops them on a write), so iterating an unchanged query of N pairs parses
it once rather than N times. Exact's `js/src/pure.js` wrapper, which made
iteration live by taking a snapshot per step, is gone.
`js/tests/it/pure.rs` checks mutation during iteration against Chrome and
the scaling. Replay on a refresh unless upstream iterates live.

## Local patch 40, a header list's sorted order kept between indexed reads

`Headers` keeps its entries' indexes in name order once an indexed read
asks (`Headers::sorted_entry`), and drops them when a header is added or
deleted; a changed value keeps its place. `bindings/headers_ops.rs` reads
an iteration step's name or value through it, where it copied and sorted
the whole list for each, so iterating N headers sorted them 2N times.
`PartialEq` compares the entries alone. `stdlib/fetch.rs` tests the reads
across changes; `js/tests/it/pure.rs` checks the scaling and, against
Chrome, mutation during iteration. Replay on a refresh.

## Local patch 41, query data keeps a `?` that begins a name

`stdlib/url.rs`'s `SearchParams::parse` no longer removes a leading `?`.
Its input is query data: `bindings/url.js` removes the one delimiter the
URL Standard's constructor removes, and a URL's query excludes its own, so
a second removal made `??a=1` the name `a` rather than `?a`. `url.rs`
tests the parse; `js/tests/it/pure.rs` compares construction, a URL's
view, lookup and mutation with Chrome. Replay on a refresh.

## Local patch 42, an app folder read or copied as a file is `EISDIR`

`stdlib/app_fs_unix.rs` refuses `readFile` of an `app:/` folder, and
`copyFile` from one, with `EISDIR` (os error 21), as a write to one already
is and as the web's store refuses all three, so the app's `code` is the same
on Unix hosts as on the web. Windows still answers `failed` for these
(`windows_directory.rs` refuses with no filesystem code), and the test
asserts the folder codes only under `cfg(unix)`. `copy` checks its source before it opens the target, so a
folder's copy no longer leaves an empty file behind. `js/tests/it/storage.rs`
checks both codes and that no file is made. Replay on a refresh unless
upstream refuses folders so.

## Local patch 43, bundled SQLite on Apple

`ibex2-sqlite` bundles SQLite 3.54.1 on Apple too: the minimum supported OS
libraries are older than rusqlite's 3.45.3 floor. Exact's Apple Cargo
driver sets `SQLITE_ENABLE_LOCKING_STYLE=0` and renames `fstatfs` to
`exact_sqlite_fstatfs` for iOS, tvOS and watchOS. `src/apple.c`, compiled by
`build.rs` under the same SDK declaration, returns a zero-filled `statfs` and
success. This removes the FAT/exFAT inode workaround and filesystem-specific
locking, including proxy locks, for app-container storage. macOS app builds
retain SQLite's defaults. The replacement is available to Mac build tools too,
since `LIBSQLITE3_FLAGS` also reaches an iOS build's host dependencies.

Recheck every filesystem probe when updating the amalgamation. Replay the
bundled dependency, C replacement and build driver together on a refresh.

## Terminal heap exhaustion

The borrowed adapter propagates native engine exceptions through installation,
checkpoints and task delivery. These changes adopt the consumer contract from
upstream `6ce0bf09495cee43fdc9fb2ee00ca5520796d2ef`: Hermes heap OOM requires
immediate adapter and runtime destruction, without JavaScript, job draining or
collection. Exact's shim recognizes that exception only when the bundle receipt
enables exception-on-OOM and RTTI. The pinned v6 release enables both.
Exact's heap tests exercise retirement and replacement with the published bundle,
including timers, stream mappers, worker placement and in-flight storage.

## Socket close confirmation

`MessageSender::wait_close` distinguishes submission from completion. URLSession
confirms receipt of the peer's closing frame through its delegate; the portable
pump confirms that the close frame reached TCP. The native executor waits across
this boundary before a suspending host returns, with a bounded deadline. Ordinary
resource releases wait on a worker. Replay on a refresh.
