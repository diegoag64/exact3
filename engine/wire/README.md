# Page and carrier wire

LLP 1177.023 §6 step 1. `tables/call.toml` declares the envelope, fields,
failures, reference states, refusal order and adverse expectations. Rust generates
both codecs and matching policies. Generation requires no script runtime.

Version 1 carries one reply per call, for a module with no state. A stream and a
durable operation need a later version with message kinds of their own. A lost
acknowledgement of a durable operation must be recorded `unknown`. Version 1 is
not extended in place: its reader refuses an unknown tag and a second reply.
No worker, durable recovery, stream, watchdog timer or module heap is implemented
here. The interface can receive retirement events without implementing a carrier.

`receive` admits framing, session, carrier generation, correlation, call state,
owner state and UI generation, message kind, and finally value conformance, in
that order. The checker receives the admitted entry and frame. The entry holds an explicit,
page-local result-signature key, so out-of-order replies need no second lookup. It runs only for
an admitted successful reply. A wrong type or a checker exception returns
`CommitRefused` and spends the call. Identity and lifetime refusals spend nothing.
Script reserves a call during value checking and checks authority again before spending; retirement and cancellation win. Rust exclusive borrowing prevents reference reentry.
The carrier holds replies refused for suspension or pause until redelivery.

The page keeps the actual capability. `Entry` contains only matching metadata;
it cannot mint authority. `matching` is a pure decision over that metadata. Apply
`Entry::set_owner` / `setOwner` at the owner's transition: inactivity cancels live
calls, and a gone owner cannot be revived. A retained cancelled entry refuses
replies as `Cancelled`. Once an ended entry has been removed, the issued high-water
mark classifies it as `Consumed`; a larger number is `UnknownCorrelation`.

`Reference` owns session-local issuance and retirement. Its owner transition
removes cancelled calls immediately; reactivation cannot restore their authority.
It returns `Consumed` for their absent, previously issued correlations. Generations and
correlations only increase across carrier restarts. A retirement names a
generation and returns every affected call's correlation, source and typed
failure. Other generations keep their calls. An admitted trap, watchdog expiry (`TurnLimit`),
carrier retirement or version disagreement retires the generation. A version
mismatch names a reload of the page and module shipped together.

A payload is at most 16 MiB. Metadata is at most 4,096 UTF-8 bytes per field.
Declared lengths are checked without allocating blobs, before tags and exact
length, and before dispatch. The plan's payload encoding stays opaque to the
wire. A call's payload holds one argument list. Each typed failure names its fix.
`post` transfers its newly written buffer: successful posting detaches every
sender view, and the receiver owns the buffer.

`PAGE_MODULE` is the production module; `DEVELOPMENT_PAGE_MODULE` adds observed
key-access and payload-copy primitives. Codec, real platform transfer and every
adverse case run against both artifacts. Every compatible adverse-fault pair is
generated from the description and its ordered rules. Declaration correspondence
walks exported types and aliases and records bounds and attributes; exclusions
and their reasons are in the description. Seeds mutate the Rust declarations.

The laws count key access, bucket traversal and reclamation. Matching uses one key;
issue uses three, and ordinary admission uses four Rust keys or six script keys.
Maps compact after a fourfold fall and retain at most four slots per live entry.
Over I issued and ended calls with survivors, Rust work is at most 64I + 64 and
script work at most 128I + 128. Retirement with N retained calls and G generations
costs at most 1 + 80N + 16G visits, including reclamation, and names exactly C ends.
Rust charges twice capacity for traversal and that plus survivors for reclamation;
script charges eight times its high water and counts survivors when compacting.
Codec copies are exactly B payload bytes per read and write. Checks use sizes
8, 64 and 512, a survivor in the same and another generation, and retained-storage,
uncharged-reclamation, scan and second-copy mutations. Production has no counters.

Run `cargo test -p exact-engine-wire` with Bun installed. Native traces are
independent evidence: each row's wire verdict and spending come from executing
its generated case. Missing rows fail when a native probe returns a verdict.
The test prints the complete native gap list, including combined schedules;
native agreement never determines acceptance.
