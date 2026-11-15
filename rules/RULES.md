# Rules

These rules bind every change: P9 to P19 of [LLP 1172](../llp/1172-exact-at-full-speed.rfc.md), each with its check. Checks, named by rule id, run in the gate or hourly; until one exists, a reviewer applies its rule.

## P9. Pay for what you use

A feature an app does not use costs it no bytes, launch time or runtime work. Dispatch, decoders, handlers and preloads are generated from what the plan reaches. An always-on feature is a recorded exception, with both reasons: optional costs too much; nearly every app uses it.

*Checked by:* the size ledger's ratchets on hello's size, launch time and web bytes (LLP 1172.006 E9); an unused package's cost, gated at zero (LLP 1172.006 E12).

## P10. Every navigable state is a URL

The router's value is the URL; a host keeps no navigation state. A URL opens the same state on every host and after a relaunch. A published URL keeps working, by a redirect row if its route moves.

*Checked by:* the routes table's tests on each host and after a relaunch; a removed route without a redirect fails the build (LLP 1172.007 E10).

## P11. One semantics, one implementation

A rule needed in several places is implemented once, generated from one source, or checked against it on every commit.

*Checked by:* the difftest against the Lean semantics; Chrome layout parity; review refuses a second implementation with no generator or checker.

## P12. One owner per state

No host keeps or recomputes what the engine, the scene or the platform holds. A host's mirror holds only what the platform asks synchronously, tagged by revision.

*Checked by:* a ratcheted census of host tables keyed by node; the mirror's fields against the scene's schema (LLP 1177.000 §5).

## P13. Check before acting, fail loudly

Nothing is committed before the step that can refuse it, and limits are checked first. No default body, flag default or exit status hides a failure. A refusal carries its fix: an edit or a command.

*Checked by:* a fixture and fix per diagnostic id (LLP 1172.025 A5); tests of each verb's exit status; no default bodies in protocol traits.

## P14. Asynchronous work carries its identity

Every completion enters through one `deliver(capability, completion)`. Only the runner mints a capability, with its session, generation, owner and class. A request's lifetime belongs to what asked for it.

*Checked by:* the type system; conformance cases from the completion inventory; the hostless explorer (LLP 1172.000 E19).

## P15. Rules derived from one table

Lists of fields, inputs, ops and admission rows are generated from their declaring table. Edit the table, never generated code.

*Checked by:* the gate regenerates each table's output and fails on a difference.

## P16. Verified where people are

Behaviour is verified outside the process, with real input, on presented frames, against a network that delays, reorders, fails and drops, on the oldest supported device.

*Checked by:* seeded explorer schedules, each failure kept as a test; accessibility read from outside the process (LLP 1172.015 E4); phone runs at each milestone.

## P17. General forms, one way to say each thing

A Contract form, vocabulary entry or CLI verb enters only through its table: the admission table or the operation table.

*Checked by:* the CLI generated from the operation table (LLP 1172.025 A4); Contract's census and budgets (LLP 1172.013).

## P18. Decide at build

What the build can know (reachability, preloads, binding classes) is computed there, not at run time. What can be built once is prebuilt: no author's machine compiles Exact.

*Checked by:* the build's generated tables; the empty-machine bar (LLP 1172.025 A1).

## P19. Every fact carries where it came from

Every scene node, style value, write and refusal carries the source range that made it; a resolved value, the token that won. Only development builds link the provenance table.

*Checked by:* provenance coverage over the app corpus; a release that links it fails the size ratchet.

## Privacy

Everything here is written as if public: it names no people, compares with no other framework and links to nothing private.

*Checked by:* the merge queue's privacy check over each candidate's tree and commit messages, reporting file, line and category (LLP 1177 §6).
