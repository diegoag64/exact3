# Collection worker

LLP 1172.026.005 §6 defines the queue and handover. Supply the module worker to
`store/web-host/owner.mjs` as its start callback. Publish
`collection-worker.mjs` next to `collection.wasm` and include
`../web-host/file-layer.mjs`. The existing owner handles opens, barriers,
closes and destroys. The byte-store get and commit messages let its existing
cases drive the shared file boundary.

On each grant, send `{op: 'grant', port}` with a fresh transferred port.
`sourceGrant(worker)` connects it and returns a caller with `call` and `end`.
Call `end` when losing the grant or retiring the worker. A worker error or
the worker's close message also ends it. Pending calls settle as
`{unknown: true}`. Start each grant with an acknowledged `resume`.

| Source request | Value on success |
|---|---|
| `resume` with `source` | Binary `Resume` record |
| `lookup` with `collection` and wire `key` | Wire optional `Row` |
| `apply` with wire `bytes` | Binary `ApplyReply` record |

IDs are local to the port. The source can transfer the request buffer.
This slice uses the fixture descriptor in `src/source.rs`.

Each read dispatch takes one queue removal and one store call, regardless of
pending writes. Resume seeks two keys and lookup one. A barrier takes one
strict store commit and one pool step. Per apply, at most one light sizing
pass and two fresh attempts visit the input's edited keys. Each point attempt
reads one head, at most one token, and at most one primary per distinct point.
A probe reads no further primary groups after the packet exceeds 4,096 bytes.
Each apply commits at most once, with at most one pool step. Maintenance is
charged by the shared debt law. No operation scans retained rows or queues to
decide which request can run next. Closing drops the outstanding requests
with the grant.
