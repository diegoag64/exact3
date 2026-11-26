# Collection worker

LLP 1172.026.005 §6 defines the queue and handover. Supply the module worker to
`store/web-host/owner.mjs` as its start callback. Publish
`collection-worker.mjs` next to `collection.wasm` and include
`../web-host/file-layer.mjs`. The page owner has four requests.

| Owner request | Value on success |
|---|---|
| `open` with `name`, `epoch` and optional store options | Store open information |
| `commit` with `strict: true` and four zero bytes | Null, the strict barrier |
| `close` | Null |
| `destroy` with `name` | Null |

The worker refuses every other owner operation before queueing it, with the
operation's name and a direction to use the source port.

On each grant, send `{op: 'grant', key, port}` with a fresh unsigned 64-bit
key and transferred port. The key also identifies the engine's grant.
`sourceGrant(worker)` connects it and returns a caller with `call` and `end`.
Calling `end` sends `{op: 'grant-end', key}` and closes the page endpoint.
Worker termination, a worker error, a worker close, or an uncertain source
commit ends the grant. Pending calls settle as `{unknown: true}`, and the
worker retires the grant's tickets.
Start each grant with an acknowledged `resume`.

| Source request | Value on success |
|---|---|
| `resume` with `source` | Binary `Resume` record |
| `lookup` with `collection` and wire `key` | Wire optional `Row` |
| `coverage` with `collection` and wire `bytes` | Wire `Coverage` immediately beside the cut |
| `begin_page` with `collection` and wire `span` | Binary `Ticket` record |
| `cancel_page` with binary `ticket` | Null |
| `apply` with wire `bytes` | Binary `ApplyReply` record |

Coverage input is the wire tuple `(Key, Cut, bool)`. True selects the side
before the cut. The page calls `begin_page` before asking its server for a
complete span and carries the returned ticket in its `Replace` delta.
Capture, cancel and coverage use the read queue. `Replace` and `Mark` use
the ordinary apply queue and are re-prepared on a retry.

IDs are local to the port. The source can transfer the request buffer.
This slice uses the fixture descriptor in `src/schema.rs`.

The page sends `{op: 'view-grant', key, port}` with a fresh view endpoint
under the source grant's key. It owns one channel and one lease per grant.
The worker ends both channels with the grant. View requests use their own
local IDs and the read queue.

| View request | Value on success |
|---|---|
| `open` with binary `demand` | Binary `Receipt` |
| `move_to` with `lease` and binary `demand` | Binary `Receipt`, or null while credit is spent or the run is current |
| `close` with `lease` | Null |
| `return_credit` with `lease` and `base` | Binary `Receipt` if a run is ready, otherwise null |

Lease and base are unsigned 64-bit integers. A source change may send a
binary receipt on the view channel without a request ID. The worker asks
the engine for a receipt after an accepted apply, capture or cancellation
while a view is open. The engine owns the credit and demand generation.
No worker message is sent to the view for an off-window change.
An oversize demand returns the engine's binary `Refusal` with the measured
size, limit and smaller visible demand.

`viewFrame(sourceGrant)` in `view-frame.mjs` exposes `open(demand)`,
`moveTo(demand)`, `close()`, `current()` and `returnCredit(base)`.
`current()` synchronously borrows the most recent applicable receipt and
run. Its rows carry wire identity, location and body. The frame returns
the revision it actually showed, which can be the prior presented revision
if it skipped a pending receipt after moving its demand. With no outstanding
receipt the helper posts no message. A grant end clears the borrowed run.

A page-side view operation sends at most one request and takes at most one
reply. A source call that changes an open run can post at most one receipt
before the next credit. An off-window change, a current read and a quiet
frame post zero view messages. The receipt consumer copies at most one
256-row reference array and processes each encoded edit once, shifting at
most 256 row references per edit. It copies only new or changed wire rows.

Each read dispatch takes one queue removal and one engine call, regardless of
pending writes. At most eight reads pass a held reply or waiting retry
before the queue gives that work one service step.
A barrier passes waiting writes and held replies. Its first `Busy` with
debt owing gives maintenance one step, then the same packet is tried once.
The second answer is final. Each accepted barrier attempt takes one pool step.
A refused barrier attempt takes none. Accepted maintenance between attempts
takes its own pool step. The barrier's reply is posted without waiting
for debt. Per apply, at most one light sizing
pass and two fresh attempts visit the input's edited keys. Each point attempt
reads one head, at most one token, and at most one primary per distinct point.
A probe reads no further primary groups after the packet exceeds 4,096 bytes.
Each apply commits at most once, with at most one pool step. Maintenance is
charged by the shared debt law. No operation scans retained rows or queues to
decide which request can run next. Open loads reclaim jobs into the engine
once. After serving waiting requests and paid replies, the queue gives
reclaim one bulk slice if no write waits for debt. Its commit uses the
same charge and pool step as an apply. A slice makes no source reply.
An idle settle begins after 250 ms.
A refused maintenance call or pool step refreshes the allowance and schedules
one retry after 5 seconds. A second refusal waits for the next request.

If an internal call throws, the worker posts a held acknowledgement as it
stood and refuses the requests still unexecuted with a standing failure.
It skips closed endpoints and releases the file handles on close without
entering the module again. Close is terminal for its open store. It drains
the requests already queued and delivers held replies, ends the source grant
with any still-outstanding calls unknown, then closes the store.
