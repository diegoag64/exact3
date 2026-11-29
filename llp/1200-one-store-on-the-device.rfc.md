# LLP 1200: One store on the device: an external backend's device keeps its data in the host's byte store

**Type:** RFC
**Status:** Draft, 2026-11-29
**Systems:** `store/api`, `store/memory`, `store/sqlite`, `store/file-host`, `store/web`, `store/collection`, `grants/`, `contract/cli/`, `explore/fault-api/`, `session/verify/api/`, `js/value`, `js/bridge`
**Related:** LLP 1172.026 (data at full speed); LLP 1172.026.004 and its children (the byte store, its native format, the phone readings); LLP 1189 (E2, E3, E9, D5: the JavaScript engine's value seam, heap images and turns); LLP 1192 (stateful data actors; the strict outbox commit); LLP 1196 (properties by construction); LLP 1197 (D3, D4: apps verified over the memory double); LLP 1198 (D1 to D5: external data backends); LLP 1177.010 (W1 to W10); P9, P12, P14, P15

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1200/one-file-set` | An app that selects an external backend through a byte-store grant keeps every durable byte (its own state, the backend's replica and the backend's outbox) in one store directory behind `store/api`; the backend's device opens no file of its own. | — | unmeasured |
| `1200/one-commit-an-action` | A user action that changes app state, writes a predicted row and queues an outbox record reaches the store as one batch: after a kill or a power cut at any operation, all three are present or none is, and the action costs the barriers of one strict commit. | — | unmeasured |
| `1200/open-reads-a-bound` | Opening a store that holds a backend's replica reads a number of bytes that does not grow with the replica, on the web and on native. | — | unmeasured |
| `1200/device-over-the-double` | `exact verify` runs the backend's real device logic in process over `store/memory`; a schedule with a kill or a power cut between any two store operations replays to the same state, and a row the device acknowledged as strict survives every cut. | — | unmeasured |
| `1200/layer-costs-little` | On the slower Android phone, the device over a byte-store grant backed by `store/sqlite` takes at most 1.15 times the device over its own SQL schema, at p50 and p95, in every cell of §8. | — | unmeasured |
| `1200/rows-without-text` | A stored row is the plan's value form for its declared shape; no reader of a row at rest or at the door parses text. | — | unmeasured |
| `1200/pay-for-use` | An app that selects no external backend links and ships no byte of the grant, the adapter or the window service (P9). | — | unmeasured |

## Verification scope

Nothing here is built. §8's gates are stated before any reading; §9's first slice is the reading that can end the direction.

## Summary

LLP 1198 lets an app take its synced data from an external backend: a package brings a device (the client half of a sync system: a replica of the viewer's rows, an outbox, and the logic that predicts and reconciles), and the host grants it a private directory for its own SQL database. That works today, and it leaves two stores on the device with a seam between them: the host's store (app state, drafts, local collections) and the backend's database. A user action that touches both commits twice. A cut between the commits leaves one without the other. On the web the backend's device keeps its whole replica in memory and loads it at open, so the first screen waits longer the more the user owns. `exact verify` drives the backend as a separate process and cannot cut power between the device's writes.

This RFC proposes the shape that removes the seam, and the measurement that decides it.

- **D1. One store.** The host owns the only durable store on the device, `store/api`'s: ordered byte keys, atomic batches, a strict or a relaxed commit. A backend's device receives a *byte-store grant* (a key prefix of that store) and keeps its rows, index entries, outbox and metadata there. It links no storage engine.
- **D2. The device is logic.** With storage granted, a device is deterministic code over a store: it reads ranges, stages writes, and returns. The same code runs over `store/sqlite`, over the native store, over `store/web`, and over `store/memory` in `exact verify`.
- **D3. One commit an action.** The host owns the transaction. The device stages its writes into the host's open batch, the host adds its own, and one commit carries them.
- **D4. Lists are windows.** A list read that is one index range is a window over that key range. A commit's batch names the keys that changed, so the diff of every open window follows from the batch without running the query again.
- **D5. One value form.** A row at rest is the plan's value form for its declared shape. The device, the host and a data module read fields from the same bytes.
- **D6. The JavaScript engine fits without being needed.** Every decision holds with the engines hosts ship today. If LLP 1189's engine lands, a window's page becomes a set of record views with no field copied, and a checkpoint pairs a heap image with a store position. §7 states what this RFC must keep true for that, and what it asks of that engine.

The plan does not depend on the native store Exact writes. D1 to D4 hold with `store/sqlite` under the grant; the native store is one backend of the same interface and ships for this data only where it passes §8's second gate.

## 1. What two stores cost

| Cost | Where it shows |
|---|---|
| Two commits an action | A message sent writes the backend's outbox and row (one database transaction, one barrier) and the app's draft and scroll state (one store commit, one barrier). On the slower Android phone a barrier is about 8 ms when the call does nothing else (LLP 1172.026.004.002.003). |
| A cut between them | After a kill between the two commits the outbox holds a message whose draft is still in the composer, or the reverse. Each store is consistent and the app is not. No check can state the app's own invariant, because no transaction spans it. |
| A replica in memory on the web | The backend's web device holds every row in its heap and is handed every kept change at open. Open time and heap grow with the replica. LLP 1172.026.004 holds the host's own store to an open that does not grow. |
| Two storage engines linked | A native app links the SQL library twice in effect: the host's use and the device's bundled copy. On the web the device ships a memory store and a persistence host beside the host's store. |
| Verification through a pipe | LLP 1198 D5 drives the backend's simulator as a process over a line protocol. It can order messages and drop them. It cannot cut power after the device's third write of a transaction, because the device's storage is not the explorer's. |
| Two schema authorities at rest | LLP 1198 D4 imports the backend's shapes into the plan, so the door has one authority. At rest the device still stores rows as text under its own codec, and every read parses it. |

## 2. D1: the byte-store grant

`grants/` gains a second storage grant beside LLP 1198 D2's reserved database path.

- **What is granted.** A handle to a key prefix of the app's store. Keys the device writes are stored under the prefix; the device sees them without it. The device cannot name a key outside its prefix, and the host's own keys are invisible to it.
- **The interface the device sees.** `get`, `get_many`, `range` (forward and reverse, visiting borrowed entries), `stage` (put or delete into the host's open batch), `space`, and `position` (§7). There is no `commit` in the grant: D3. There is no `maintain`: the host runs maintenance.
- **Its form.** A versioned table of C functions over one opaque handle, so a package may link as LLP 1198 D2's prebuilt dynamic library or be built from source and linked statically. The table carries its version first; a device built for a newer table is refused by name at load. The host names no backend and pins no backend's source, as LLP 1198 D2 requires.
- **A package asks for one or the other.** `exact.json` declares `storage: "bytes"` or the reserved database path. A package may not hold both for the same data. The reserved path stays for a package that brings a database it cannot move.
- **Suspension.** A byte-store grant holds no file. LLP 1198 D2's suspend hook has nothing to close for it; the host's store follows its own rule for a locked or suspended app.
- **What `store/api` lacks today.** A reverse range, and a position (a number that rises by one with each commit and is readable after a commit and at open). Both are added to the interface and to every backend, with `store/conformance` rows, before the grant is built.

*What a device needs that a byte store does not give directly, and how it gets each.*

| Need | Over the grant |
|---|---|
| Savepoints inside a transaction | The device's writes are a staged overlay until the host commits. A savepoint is a mark in the overlay's undo list. Reads consult the overlay first. |
| Replacing every row at once (a snapshot install) | Rows live under a generation number in the key. The new generation is written in relaxed batches; one strict batch then moves the current-generation key. The old generation is deleted in bounded batches by maintenance. No batch holds the whole replica and no prefix delete is needed. |
| Ordered secondary indexes | One entry a key: index number, the encoded index key, the row's id. A scan is a range. |
| The outbox in submission order | Keyed by submission number, big-endian, with a second key from the entry's id to its number. |

## 3. D2: the device is logic over a store

A device that takes a byte-store grant makes four promises. Each is a check in the backend's own suite and a row of §8.

1. **No state outside the store.** After a close and an open at the same position the device answers every call as it would have. Caches may be rebuilt; nothing else is kept.
2. **No input but its calls and its store.** Clock, randomness and network results arrive as arguments (LLP 1189 E9 names them session inputs). Two runs of the same calls over the same store bytes write the same bytes.
3. **Durability by declaration.** The device marks each staged write group strict or relaxed. An outbox record, and anything the user was told is saved, is strict (LLP 1192). Rows applied from the server with their watermark in the same batch are relaxed: a power cut that drops them drops the watermark with them, and the next sync fetches them again.
4. **Bounded reads at open.** Open reads the device's metadata keys and nothing whose size follows the replica.

*Verification.* `exact verify` loads the same device and hands it a grant over `store/memory` (LLP 1197 D3). Every store operation of the device is then an event the explorer can cut at, and a fork of the memory store with a reopened device is a fork of the device. The backend's server side stays behind LLP 1198 D5's `SimBackend`. The line protocol remains for a backend that takes no byte-store grant.

## 4. D3: one commit an action

The host opens a batch when a turn begins to write. The app's own writes and the device's staged writes enter it. At the turn's end the host commits once: strict if any group in it is strict, relaxed otherwise.

- A device call that fails rolls its overlay back to the call's savepoint; the batch keeps the earlier writes of the turn or the host abandons the turn whole, as the plan's action semantics say.
- The network is offered an outbox record only after the commit that holds it returns (LLP 1192).
- A device's background work (applying a page from the server) is its own turn and its own batch, relaxed, bounded in bytes so a reply is never behind it for long (LLP 1172.026.004.002.004 E4, E9).

The law this makes checkable: for a declared action, the app's state, the predicted row and the outbox record are all present or all absent after any cut (`1200/one-commit-an-action`).

## 5. D4: lists are windows over key ranges

`store/collection` already serves a window over one ordered key range with diffs. A backend's list is the same thing when its query is one index range (a prefix, bounds, a direction, a limit), which is the common list.

- **The device declares the range.** For a list read it returns the key range it would scan and a row decoder, in place of the rows. The host's window service holds the window.
- **The batch gives the diff.** At commit, the keys of the batch that fall in an open window's range are its inserts, removals and moves. No query runs.
- **Rows the rules hide.** A device whose rules can hide a row inside a range answers a per-row visibility call for changed keys only.
- **Queries that are not one range.** The device names the tables and ranges the query read; a batch that touches them re-runs the query and the host diffs the answers by id. This is today's behaviour, kept as the general path.

LLP 1198 D1 holds `store/collection` at one order a collection. That stays: the index entries are the backend's keys, written by the device. What the collection service gains is a window over a range it does not own the writes of.

## 6. D5: one value form

LLP 1198 D4 makes the plan the one authority for a backend's shapes at the door. This decision extends it to rest.

- A row is stored as the plan's value form for its declared record type. A field is read at its place; nothing is parsed.
- The device's interpreter, the host's Rust and a data module read that one form. The door converts nothing for a row that passes through unchanged.
- A shape change is the backend's migration, as today. A stored row carries its shape's identity, and a reader that does not know the identity refuses the row by name.
- Index keys keep the backend's own ordered encoding. They are keys, never read as values.

This asks the most of a backend whose device stores text rows today. It is ordered last among the storage slices (§9) and is separable: D1 to D4 hold with rows as opaque bytes.

## 7. D6: where the JavaScript engine meets this

LLP 1189 proposes one engine for data modules with a seam that moves values by declared shape (E2, D5), a heap that snapshots and forks at turn boundaries (E3), and turns with recorded host completions (E9). Its E2 already names "a page of a windowed collection" as a host buffer an `ArrayBuffer` may share, and a cursor over a window that yields a record view a row with no field copied. This RFC is the data side of those two lines.

| LLP 1189 | What this RFC keeps true so it fits | Without that engine |
|---|---|---|
| E2, records in: a record view reads the plan's immutable value in place | D5: a row at rest is the plan's value form. A window's page is an immutable, counted buffer whose rows are delimited by their shapes. The store never mutates a page a reader holds. | `js/value` converts the same bytes into the shipped engine's values. |
| E2, answers out: checked slot by slot against the declared shape | A write through the door is checked once, at the door, and stored in the form it was checked in. The device does not re-encode it. | The same check, in `js/value`. |
| E3, outside the snapshot: a native handle is named and reopened | `position` (§2): a heap image records the store position it was taken at. A restore opens the store and refuses, by name, a store at another position. | Not used. |
| E3, fork | `store/memory` forks at a position; a forked realm is paired with a forked store, and the device is reopened on it (§3, promise 1). The explorer can then fork an app with its data. | The explorer forks the store and replays the module, as today. |
| E9, host calls and completions | A device call made in a turn completes in that turn or is a recorded completion; either way the store position before and after is in the causal record. | The same record, through today's carrier. |
| E5, fuel | A device's own meter and the engine's fuel are both exact counts. A turn's cost is the pair. Neither is derived from time. | The device's meter alone. |

*Asked of LLP 1189, as questions for its owners.*

1. **A local read that completes inside the turn.** A read of the local store answers in microseconds. Posted as a pending host call it costs a promise and a later turn. A class of host call that returns in the same turn, deterministic because the store position is a recorded input, would make a local read as cheap in a data module as it is in Rust.
2. **A window page as plan values without a copy.** E2's record view reads the plan's `Items`. For a row to be viewed in place, the plan's value form at rest and the form a view reads must be one layout, or the view must accept the at-rest layout. This RFC takes whichever layout that engine fixes; it needs the layout stated before §9's value slice starts.
3. **Retention.** A view that escapes into a closure keeps its page alive. The store needs the count of bytes so held to be charged to the realm (E4) and visible to `space`.

*Not proposed.* Running a backend's own rule language on that engine's bytecode would remove a second interpreter from the client. It would also bind a backend's server to the engine, since both ends must count the same. It is named here so that nothing in D1 to D5 forecloses it.

## 8. Gates, stated before any reading

The fixture is a chat-shaped replica of about 100,000 rows in one viewer's partition, with the backend's own indexes. The phone is the slower Android phone; the web cells run in two browser engines. Three arrangements are read as alternating runs: **A**, the device over its own SQL database (today); **B**, the device over a byte-store grant backed by `store/sqlite`; **C**, the same grant backed by the native store.

| Cell | Read |
|---|---|
| First sync | Rows applied a second; bytes written; barriers; bytes at rest |
| Open after a kill | Time to the first window of 50 rows; bytes read; the same at 10,000 and 100,000 rows |
| Send | One declared action (draft cleared, predicted row, outbox record): p50, p95, p99; barriers an action |
| A page from the server | 1 row and 100 rows applied with open windows: time to the diff; barriers |
| Scroll | A window of 50 rows moved by 50, cold and warm |
| Memory | Resident bytes with the replica open and one window |

- **Gate 1 (the layer).** B takes at most 1.15 times A at p50 and p95 in every cell, and B's send makes one barrier where A plus the host's own commit make two. If B fails a cell and the cause is the interface (a call a row, a copy a value), the interface changes once and is read again. If it fails twice, this RFC stops and LLP 1198 D2 stands as written.
- **Gate 2 (the native store).** C matches or beats A in every cell at p50 and p95, and passes the power-cut, second-process and backup requirements of LLP 1172.026.004.002. Where it does, the native store carries this data on that platform. Where it does not, B ships and the native store's work is judged again against the local-only data it would then be left with.
- **Gate 3 (the web).** Open reads a bound that does not grow from 10,000 to 100,000 rows; the heap with one window open stays under a bound stated from the 10,000-row reading; the bytes an app ships do not grow against the device over its memory store.
- **Gate 4 (verification).** The explorer finds a seeded defect (a strict outbox record staged after the network was offered it) by a cut the line protocol cannot express, and shrinks it.

## 9. Order of work

Each slice lands alone, with its check seen to fail first (LLP 1177.010).

| # | Slice | Ends when |
|---|---|---|
| 0 | **The reading.** The backend's device over a minimal ordered-bytes interface, checked by the backend's own device oracle; A, B and C on the phone. No host change. | Gate 1 and gate 2 have their first figures. This slice can end the direction. |
| 1 | `store/api` gains a reverse range and a position, on every backend, with conformance rows. | `store/conformance` passes on the SQL library's store, the native store, the web store and the memory double. |
| 2 | The byte-store grant: `grants/`, the C table, `exact.json`'s `storage: "bytes"`, a fixture package. | A fixture device writes and reads through the grant on native; an app without it is byte-identical. |
| 3 | The device over `store/memory` in `exact verify`. | Gate 4. |
| 4 | One commit an action: the host's batch, staged writes, the durability rule. | `1200/one-commit-an-action` over every cut of the fixture's send. |
| 5 | The web: the device's wasm reads the web store's ranges in the store's worker. | Gate 3. |
| 6 | Windows over a granted range. | A page of 100 rows from the server reaches an open window as a diff with no query run. |
| 7 | One value form at rest. | `1200/rows-without-text`; the fixture's row read makes no text parse. |
| 8 | LLP 1189's engine, if it has passed its own gates: record views over a window's page; a checkpoint that names a store position; a fork with its store. | The fork replays to the same store bytes and heap digest. |

Slices 1 to 3 are useful if the direction stops at slice 4: a position and a reverse range serve the host's own collections, and the grant gives verification over the double.

## 10. What changes in other documents

- **LLP 1198.** D1 stands: Exact builds no sync engine, and `store/collection` stays at one order. Its premise that `store/` serves local-only data is replaced where a backend takes a byte-store grant: the store then holds the replica, and its speed on large data counts. D2 gains the second grant and the static link. D5 stands for the server side and for packages without the grant.
- **LLP 1197.** D3's rule (apps verified over the memory double) extends to a backend's device.
- **LLP 1172.026.004 and children.** The store's customers are the host's own data and a granted device's. The scoreboard for the native store becomes §8's cells beside the local-only cells already recorded.
- **LLP 1192.** Its strict outbox commit is D3's durability rule. Its web bake-off reads the web store under gate 3's fixture as well as its own.

## 11. Not proposed

- A sync engine, conflict resolution or a rule language in Exact (LLP 1198 D1).
- Removing the reserved database path. A package that cannot move keeps it.
- A second process writing the store. The device runs in the app's process, under the host's lock.
- Sharing one store between two apps or two backends' prefixes in one transaction beyond the host's own batch.

## 12. Open questions

1. **Static or dynamic by default on Apple platforms.** A statically linked device launches without a library load and is stripped with the app. A prebuilt library keeps a backend's build out of the app's. The C table allows both; which a release build prefers is undecided.
2. **A backend with rules that hide rows inside a range.** §5 asks a call a changed key. Whether that is cheap enough for a page of 100 rows is read in slice 6.
3. **A very large value** (a document, a file's bytes). The store keeps values of 1,024 bytes and up apart from their keys. Whether a device stores such a value through the grant or through the host's file service is not decided here.
4. **Encryption at rest and files readable while the phone is locked.** The host's store decides both for every key. A backend that needs one class of key readable under lock needs a second prefix with its own file class.
5. **The size of a backend's device on the web.** This RFC removes the device's memory store and adds its byte-store code, about in balance. A device that ships hundreds of kilobytes of interpreter is paid for only by an app that selects it (P9), and is not made smaller here.
