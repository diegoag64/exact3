# LLP 1200: One store on the device: an external backend's device keeps its data in the host's byte store

**Type:** RFC
**Status:** Draft, 2026-11-29. LLP 1203 D1, decided the same day, changes what this document is for: a backend whose client is a driver over the collection port gets the joined action from that port, and the grants here remain for a backend that keeps a device of its own (§10).
**Systems:** `store/api`, `store/memory`, `store/sqlite`, `store/file-host`, `store/web`, `store/collection`, `grants/`, `contract/cli/`, `explore/fault-api/`, `session/verify/api/`, `js/value`, `js/bridge`
**Related:** LLP 1172.026 (data at full speed); LLP 1172.026.004 and its children (the byte store, its native format, the phone readings); LLP 1189 (E2, E3, E5, E9, D5: the JavaScript engine's value seam, heap images and turns); LLP 1192 (stateful data actors; the strict outbox commit); LLP 1196 (properties by construction); LLP 1197 (D3, D4: apps verified over the memory double); LLP 1203 (D1 to D5: external data backends); LLP 1177.010 (W1 to W10); P9, P12, P14, P15

## Properties

| Id | Statement | Check | Status |
|---|---|---|---|
| `1200/one-commit-a-joined-action` | A declared action that changes app state and admits a write to an external backend's device reaches durable storage as one transaction: after a kill or a power cut at any operation, the app's state, the predicted row and the outbox record are all present or all absent, and the action makes the barriers of one strict commit. | — | unmeasured |
| `1200/device-commits-stand` | A commit the device makes outside a joined action is durable at the class the device named before the device's call returns; the host never defers it, merges it or rolls it back. | — | unmeasured |
| `1200/open-reads-a-bound` | Opening a store that holds a backend's replica behind a byte-store grant reads a number of bytes that does not grow with the replica or with its number of acquisition groups, on the web and on native. | — | unmeasured |
| `1200/double-loses-relaxed` | `store/memory` under the explorer can lose, at a power cut, any suffix of relaxed commits made since the last strict one, and nothing else. | — | unmeasured |
| `1200/device-over-the-double` | `exact verify` runs a granted device's real logic in process over `store/memory`; a schedule with a kill or a power cut between any two store operations replays to the same state, and no write the device committed strict is lost. | — | unmeasured |
| `1200/layer-costs-little` | On the slower Android phone, the device over a byte-store grant backed by `store/sqlite` takes at most 1.15 times the device's own SQL schema sharing the host's database (§8, A″ and B), in every time cell. | — | unmeasured |
| `1200/pay-for-use` | An app that selects no external backend links and ships no byte of either grant, the adapter or the footprint service (P9). | — | unmeasured |

## Verification scope

Nothing here is built. One reading was taken before this revision and is summarised in §1.1. `store/memory` on `main` ignores a commit's durability class, so no check over it can yet tell a kill from a power cut; `1200/double-loses-relaxed` comes before any property that depends on it.

## Summary

LLP 1203 D2 lets an app take its synced data from an external backend: a package brings a device (the client half of a sync system: a replica of the viewer's rows, an outbox, and the logic that predicts and reconciles), and the host grants it a private directory for its own SQL database. That works today, and it leaves two stores on the device with a seam between them. A user action that touches both commits twice, and a cut between the commits leaves one without the other. On the web the device keeps its whole replica in memory and loads it at open. `exact verify` drives the backend as a separate process and cannot cut power between the device's writes.

This RFC proposes how the seam closes, in steps that each pay alone, and the readings that decide each.

- **D1. A joined action is one transaction.** When a declared action admits a write to the device, the app's state and the device's admit commit together. Every other commit stays the device's own.
- **D2. Two grants give that.** A *shared-database grant*: the device's SQL tables live in the host's database on the host's connection. It needs no change to the device's storage and is measured first. A *byte-store grant*: the device keeps its data under a key prefix of `store/api`, which is what the web, the native store and verification over the memory double need.
- **D3. The device is logic over a store, with its inputs recorded.** Granted storage, a device's clock, randomness and network results are inputs the host records, so the explorer can replay and fork it.
- **D4. A list carries its footprint.** The device tells the host what an answer depends on; the host re-runs the query when a commit touches it and diffs the answers. A range of keys is a hint for invalidation and never the diff.
- **D5. Rows are read by shape without text.** The backend keeps its own at-rest form and gives the host a reader by declared shape.
- **D6. The JavaScript engine of LLP 1189 fits without being needed.** §7 states what holds for it and what is asked of it.

What a first draft of this RFC got wrong, and two blind reviews and a reading corrected: the host cannot own every commit, because a device commits before external effects; a snapshot install is a replica-sized transaction until the device's protocol is changed; a list is not a function of the keys in its range; and a gate that compares the layer with the device's shipped storage also measures a durability change and a schema change.

## 1. What two stores cost

| Cost | Where it shows |
|---|---|
| Two commits an action | A message sent writes the backend's outbox and row (one database transaction, one barrier) and the app's draft and scroll state (one store commit, one barrier). On the slower Android phone a barrier is about 8 ms when the call does nothing else (LLP 1172.026.004.002.003). |
| A cut between them | After a kill between the two commits the outbox holds a message whose draft is still in the composer, or the reverse. Each store is consistent and the app is not. |
| A replica in memory on the web | The backend's web device holds every row in its heap and is handed every kept change at open. |
| Two storage engines linked | A native app carries the device's bundled SQL library beside the host's. |
| Verification through a pipe | LLP 1203 D5 drives the backend's simulator as a process. It can order and drop messages. It cannot cut power after the device's third write of a transaction. |

### 1.1 A reading of one backend's device

A device of the kind LLP 1203 D2 admits was run over its own SQL schema on a chat-shaped replica of 100,000 rows, counting statements, entries visited and bytes written a call, and the reads and writes an ordered-key layout would make for the same call.

| Device call | Keys read, ordered layout / SQL seeks and entries | Largest write set (bytes) |
|---|---:|---:|
| A list of 50 | 321 / 320 | 0 |
| Admit a predicted write | 231 / 226 | 1,403 |
| Settle it | 243 / 236 | 2,115 |
| Apply a page of 1 row, of 100 rows | 51 / 50, 249 / 248 | 4,899, 41,282 |
| Open | 237 / 202,475 | 26,449 |
| Publish a first snapshot | 302,262 / 201,259 | 44,855,290 |
| First page of a replacement snapshot (one row) | 200,243 / 300,243 | 30,819,990 |

Ordinary calls map one for one and write at most 41 KB. The device's own open walks its index entries today. A snapshot is two transactions the size of the replica, which no bounded batch holds: the device's snapshot protocol must become bounded before a byte-store grant can carry it (§3).

## 2. D1 and D2: the joined action and the two grants

### 2.1 What joins

Only an **admit** joins: the device's predicted rows, its record of the confirmed rows beneath them, the outbox record and the counters that number it. The host opens a transaction for the action, the device's admit runs inside it under a savepoint, the host adds its own writes, and one strict commit carries them.

- Two admits in one action see each other's writes: the transaction has one read-through view.
- The network is offered the outbox record, and the app is told the action succeeded, only after the host knows the commit's outcome. `store/api` allows a host failure to leave a batch committed or absent; after one, the host reopens and reads which before anything is offered.
- An admit that fails rolls back to its savepoint. The action's semantics decide whether the app's writes stand.

### 2.2 What does not join

Everything else is the device's commit, made when and where the device makes it today, at the durability class the device names (`1200/device-commits-stand`):

- a fence the device persists before it starts a request, so that an older response cannot be applied over a newer send;
- a refusal the device commits and then reports as an error. The host does not treat a device's error as a rollback;
- a terminal outcome learned from the server, which is the device's only evidence of it;
- pages applied from the server, a snapshot's steps, and the device's open.

The host's part for these is to provide the commit and to keep the app's own turn from interleaving a half-finished one.

### 2.3 The shared-database grant

Where the app's store is `store/sqlite`, the grant is the host's open database connection, with a table-name prefix reserved for the device. The device keeps its schema and statements. A joined action is one SQL transaction. The process holds one copy of the SQL library, the host's; a package built for this grant links none of its own.

This is the smallest change that gives `1200/one-commit-a-joined-action`. It gives nothing on the web, nothing to the native store, and no verification over the memory double. It replaces LLP 1203 D2's reserved database path for a package that asks for it; the reserved path stays for one that does not.

### 2.4 The byte-store grant

- **What is granted.** A key prefix of the app's store. The device cannot name a key outside it.
- **The interface.** `get`, `get_many`, `range` (forward and reverse), `stage`, `commit(class)`, `limits`, `space`. Inside a joined action `commit` is a savepoint release; outside one it is a commit of the store. Maintenance is the host's.
- **Its form.** A versioned table of C functions over one opaque handle, so a package may be a prebuilt dynamic library (LLP 1203 D2) or be built from source and linked statically; a launch reading decides which a release build prefers on Apple platforms. A device built for a newer table is refused by name at load.
- **Limits are the contract.** `store/api` bounds a key at 1,024 bytes and a batch at 4 MiB. A device's ordered index key can be longer than that before the prefix is added, and a device's upload can be larger than a batch. Before the grant is built, one of two things is decided by a reading of real key lengths: the key bound rises for granted prefixes, or the device stores a long key as an order-preserving head with its tail in the value. Large bytes never ride one batch: they are written as chunks under their own keys and referenced.
- **What `store/api` gains.** A reverse range, and a pinned read view that a transaction's reads use while it is open. Both on every backend, with `store/conformance` rows.

## 3. A snapshot must be bounded first

A device that replaces its replica in one transaction cannot use a byte-store grant. The backend's device needs a snapshot protocol with these properties, and this RFC depends on it without specifying it:

1. each attempt writes under an identity never used before, so an abandoned attempt's rows cannot be published by another;
2. preparation runs in bounded steps, each its own relaxed commit, resumable from a recorded cursor, invisible to ordinary reads;
3. publication is one strict commit that moves the current identity together with every other fact a reader sees change (the watermark and coverage among them);
4. work that re-derives predicted rows runs after publication, from the durable outbox, and can run again after a cut;
5. the old identity is reclaimed in bounded steps.

A strict commit makes every earlier relaxed commit durable (LLP 1172.026.004), which is what lets step 3 cover step 2's writes.

## 4. D3: the device is logic, and its inputs are recorded

A device behind either grant promises:

1. **Durability by class.** Each of its commits names strict or relaxed. A write whose loss the device can repair by fetching again is relaxed. Evidence it cannot fetch again (an admitted write, a fence, a terminal outcome) is strict before the device acts on it or reports it.
2. **Inputs through the door.** The clock, random bytes (identifiers included) and network results are arguments the host supplies and records (LLP 1189 E9's session inputs). A device that draws randomness from the operating system cannot be replayed.
3. **A fork is not a reopen.** A device holds session state a reopen discards. The explorer forks the device's session state together with the store's visible and durable histories; reopening is the crash test, and the two are different checks.
4. **A bounded open**, behind the byte-store grant: keys are bounded when written, so open validates nothing by a walk, and counts it needs are kept as counters.

*Verification.* With the byte-store grant, `exact verify` loads the device and hands it a prefix of `store/memory` (LLP 1197 D3). `store/memory` first gains the power-loss model of `1200/double-loses-relaxed`. Every store operation of the device is then an event the explorer can cut at. The backend's server stays behind LLP 1203 D5's `SimBackend`.

## 5. D4: a list carries its footprint

`store/collection` serves a window over one ordered key range it owns the writes of, and diffs it from each batch. A backend's list cannot be served that way, even when its query is one index scan:

- an edit to a row's body leaves its index key unchanged;
- a rule may read another table, so a membership row can hide every row in the range;
- a predicted row and its confirmed replacement share a key;
- a limit counts visible rows, so losing the last one needs its unchanged successor;
- an expiry changes the answer when the clock passes it and no commit happens.

So the device returns, with each answer, its footprint: the key ranges read, the single keys read (the answer's own rows among them), and the next time the answer can change. The host's window service holds the answer. A commit that touches the footprint or writes a row the answer holds, or that time arriving, re-runs the query, and the host diffs the two answers by row identity. A commit that touches nothing in any footprint re-runs nothing.

A narrower rule (an edit inside a range applied without a re-run) may be admitted for a query plan when a differential check over randomized commits shows the patched answer, its coverage and its cursor equal a re-run's.

## 6. D5: rows read by shape without text

LLP 1203 D4 makes the plan the one authority for a backend's shapes at the door. A backend's row at rest may be sparse, may carry fields older or newer than the declared shape and fields of the device's own, so it is not the plan's value form, where every declared key is required. The backend keeps its own versioned at-rest form and supplies a reader: given a declared shape and a row's bytes, it yields the fields in the shape's order, checked, without parsing text. The door uses that reader in place of a text codec. What a data module then sees is §7's subject.

## 7. D6: where the JavaScript engine meets this

LLP 1189 proposes one engine for data modules with a seam that moves values by declared shape (E2, D5), a heap that snapshots and forks at turn boundaries (E3), and turns with recorded host completions (E9). Nothing in this RFC waits for it.

| LLP 1189 | What holds here | Open |
|---|---|---|
| E2, a record view reads a plan value in place | §6's reader yields plan values by shape. A list answer is assembled from rows that may lie apart in the store, so its page is a buffer the host builds once and never mutates, not the store's own page. | Whether a view can read the backend's at-rest bytes directly depends on a layout that engine fixes. It is an optimisation over the reader and no slice depends on it. |
| E3, an image encodes shared plan values by content | An image is whole without the store. A fork for the explorer pairs it with a fork of `store/memory` and of the device's session state (§4). | Whether an image should also name the store state it was taken beside, so a mismatched pair is refused. |
| E9, host calls and completions | A read of the local device answers in microseconds. LLP 1189's interface admits a host call that returns inside the turn; replay then needs the answer recorded, or the read made against a pinned view named in the causal record. | Which of the two, and how a device's own meter is charged beside E5's fuel, since the device's work is not a fixed price a byte. |
| E4, the charge | An answer a view keeps alive is charged to the realm. | — |

*Not proposed.* Running a backend's own rule language on that engine's bytecode would remove a second interpreter from the client. It would bind a backend's server to the engine, since both ends must count alike.

## 8. Readings, stated before they are taken

The fixture is §1.1's replica with a text-search index, keys near the device's own bound, an aged store with maintenance owed, and a schema change. The phone is the slower Android phone; web cells run in two browser engines. Fifteen alternating pairs a cell. A time cell passes when the median of the pair ratios is at or under its bound and at least twelve pairs are. A count cell (barriers, bytes written, bytes at rest) passes when it is equal or lower. Memory and shipped-byte limits are written as numbers before the first run.

| Arrangement | What it is |
|---|---|
| A | The device over its own database, as LLP 1203 D2 grants today; the app's state in the host's store |
| A′ | A, with the device's re-fetchable writes committed relaxed |
| A″ | A′ under the shared-database grant: one database, a joined action in one transaction |
| B | The device over the byte-store grant, backed by `store/sqlite` |
| C | The same, backed by the native store |

Cells: first sync; a replacement snapshot; open after a kill to a first list of 50, at two replica sizes and two counts of acquisition groups; a whole joined action; a page of 1 and of 100 rows from the server with a list open; a list moved by 50; a send during a sustained sync; a small edit to a large row; peak memory during a replacement.

- **The joined action pays** if A″'s action makes one barrier and is faster than A′'s at p50 and p95.
- **The layer is affordable** if B is within 1.15 times A″ in every time cell. The interface may change once for a cause in the interface. A second failure ends the byte-store grant for native hosts on the SQL library; A″ is then the integration there, and the grant is judged for the web and the native store alone.
- **The native store** is judged against B, the same key layout over the SQL library, so a miss is the store's and not the layer's; C against A″ is reported beside it. It carries this data on a platform where C matches or beats B in every cell and the store's power-cut, second-process and backup requirements (LLP 1172.026.004.002) are built. Until those are built C's figures inform and decide nothing.
- **The web** passes if open reads a bound that does not grow across the sizes and group counts, peak worker and wasm memory stay under the limit written beforehand, and the app ships no more bytes than with the device over its memory store.
- **Verification** passes if the explorer finds two seeded defects by cuts a process protocol cannot express (an outbox record offered to the network before its commit; a terminal outcome committed relaxed and acted on) and shrinks each.

## 9. Order of work

Each slice lands alone, with its check seen to fail first (LLP 1177.010).

| # | Slice | Ends when |
|---|---|---|
| 0 | The reading of §1.1. | Done. |
| 1 | A, A′ and A″ read on a bench and on the phone. No host change: the bench shares one database by hand. | The joined action's figures. |
| 2 | `store/memory` loses relaxed suffixes at a cut. | `1200/double-loses-relaxed`, with a seed that keeps a dropped write. |
| 3 | The shared-database grant in `grants/` and `store/sqlite`; the joined action in the host's turn. | `1200/one-commit-a-joined-action` over every cut of a fixture's send. |
| 4 | `store/api` gains a reverse range and a pinned read view. The key-length reading and its decision. | Conformance on every backend. |
| 5 | The byte-store grant and its C table, once the backend's snapshot protocol is bounded (§3). B on the phone. | `1200/layer-costs-little`. |
| 6 | The device over `store/memory` in `exact verify`. | The verification reading. |
| 7 | The web: the device's wasm over the web store's ranges in the store's worker. | The web reading. |
| 8 | The footprint service for lists. | A list re-runs only when a commit touches its footprint. |
| 9 | The reader by shape at the door. | A row crosses the door with no text parsed. |
| 10 | LLP 1189's engine, if it has passed its own gates. | §7's open rows answered. |

Slices 1 to 3 need no byte store and no change to a backend's storage.

## 10. What changes in other documents

- **LLP 1203.** Its D1 gives a backend's client a port that commits rows, the client's own records and the app's local rows in one batch (LLP 1172.026.005 §3 and §4). For a client written against that port, the joined action of D1 here needs no grant. D2 here applies to a backend that keeps a device of its own (LLP 1203 D2, the side door of its §2), which gains the two grants beside the reserved path. LLP 1203 D5 stands for the server side.
- **LLP 1197.** D3's rule extends to a granted device; its double gains the power-loss model.
- **LLP 1172.026.004 and children.** Under a byte-store grant the store holds a replica, and its speed on large data counts; the native store's scoreboard gains §8's cells.
- **LLP 1192.** Its strict outbox commit is the joined action's.

## 11. Not proposed

- A sync protocol in the runner, or conflict resolution or a rule language in Exact (LLP 1203 D1).
- The host committing on a device's behalf outside a joined action.
- Removing the reserved database path.
- A second process writing the store.

## 12. Open questions

1. **Long keys** (§2.4): raise the bound for granted prefixes, or split the key.
2. **One copy of the SQL library** (§2.3) on a platform whose system copy is not public: the host's copy must be the one a package links.
3. **Encryption at rest and files readable while the phone is locked.** The host's store decides both for every key; a device that needs one class of key readable under lock needs a second prefix with its own file class.
4. **The size of a backend's device on the web.** Not made smaller here; paid only by an app that selects it (P9).
