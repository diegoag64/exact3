# Browser byte store boundary

The dedicated worker loads `store.wasm` next to `worker.mjs`. It owns one store at a time and processes messages in order. The caller supplies the epoch and transfers request byte buffers when it can give up ownership.

| Request fields beside `id` and `op` | Reply value |
|---|---|
| `open: name, epoch: bigint, options?` | `{storage, allowance, persisted, durable}` |
| `get: bytes` | value bytes or null |
| `get_many: bytes` | value bytes or null in query order |
| `range: bytes, reverse, stopAfter?` | array of key/value byte pairs |
| `commit: bytes, strict` | null |
| `maintain` | boolean, more work owed |
| `space` | `{disk, reclaimable, allowance}` |
| `needed`, `finished` | array of file numbers |
| `backpressure_count` | bigint |
| `close` | null |
| `destroy: name` | null |

Options, when supplied, are `sliceBytes` (u32), `rewriteFloor`, `rewriteRatio` and `backpressureBytes` (u64 bigint). The default maintenance slice is 32 KiB. Size replies are bigint, with null for unknown allowance. Replies are `{id, ok: true, value}` or `{id, ok: false, refusal}`. Refusals use the Rust variant name in `kind` and carry its fields. A failed open also carries `duringRepair`. A success can carry `preparation`, a refusal from opening or removing files after acceptance. Later writes or maintenance retry owed preparations. An accepted destroy leaves its tombstone for the next open or destroy to finish reclamation.

The caller posts a single `maintain` request after open or a write and keeps posting one at a time while the reply says more work is owed. It posts any waiting store request before posting the next maintenance request, so the worker serves it first. If maintenance stops, reads still use the current run and logs. At the extent bound, later writes can spend time on the allowed slices and return `Busy` until the caller makes progress.

The host removes each finished file in one call. The time of that call grows with the file's size and is outside the maintenance slice bound.

The Wasm exports are `memory`, `session_new`, `session_drop`, `input`, `details`, `options`, `bootstrap`, `open`, `get`, `get_many`, `range`, `commit`, `maintain`, `space`, `needed`, `finished`, `backpressure_count`, `close` and `destroy`. Operations take a live session and return a refusal tag or zero. The other accessors return a session, an input pointer, a pointer to three u64 result fields, or a u64 descriptor with pointer in the low 32 bits and element count in the high 32 bits. The worker copies ordinary export results before calling another export. The worker owns allocation, handle lifetime and transfer.

The `host` imports are `len(file)`, `read(file, offset, ptr, bytes)`, `write(file, offset, ptr, bytes)`, `truncate(file, length)`, `flush(file)`, `inventory(ptr, capacity)`, `allowance()` and `visit(keyPtr, keyBytes, valuePtr, valueBytes)`. Offsets and lengths returned by `len` are i64. File calls use zero or a nonnegative length on success and negative refusal codes. Inventory returns a count and fills the supplied u32 view when it fits. Allowance returns a nonnegative byte count or -1. A zero return from `visit` stops the scan. Import views are borrowed for the duration of the import. In a point result, a value pointer of zero represents a missing key.

Batched get results hold the address and count of descriptors in the first two result fields. A descriptor holds a pointer and a length, each a little-endian u32. Length u32 max means missing. Length zero means present and empty. Both use pointer zero. After `get_many`, the worker calls `details` to locate the descriptors, copies the values and releases the views with `input(session, 0)`. No other module call may intervene before release.

Request bytes use little-endian u32 lengths. Get accepts a raw key. Batched get starts with a u32 count and carries the sized keys. A range carries two bounds and then a u32 limit. Each bound is one byte (0 unbounded, 1 inclusive, 2 exclusive), followed by a sized key for a bounded end. A batch starts with a u32 count, then for each edit a key length, a value length (u32 max for delete), the key and the value if present.

File 0 is the lease. The worker takes it before acquiring the other handles and releases it last. The manifest publishes an epoch or tombstone before the worker serves the resulting file requests. The worker's allowance is its current numbered bytes plus estimated remaining origin quota. The storage estimate is advisory. `persisted` reports the bucket's eviction policy. `durable` is false while the platform gives no durable-name guarantee. A memory store belongs to the worker that allocated it.

A steady strict commit below backpressure and quota refresh makes two size calls, two reads, one write and one flush. The worker copies its packed request once, with one copy of each row's bytes. The Rust packet reader borrows query keys and copies a put's data into the owned batch. The store writes one framed log buffer and copies the accepted edits into the memtable. The write import passes a view over the encoded log directly to the browser. When backpressure runs work, the store's maintenance bounds also apply to every slice it runs. The worker only serves file requests when an operation can change them or a previous preparation is outstanding.

A point answer copies its value once out of Wasm when found. Batched get copies each hit from the returned views and makes one file read import per distinct run block reached. Range copies each delivered key and value once and stops at the visitor's return. The byte buffers then transfer to the recipient. Space and file requests contain only counts or file numbers. Opening and destroying enumerate the numbered files once under the lease. The Rust store retains the recovery and maintenance work bounds in LLP 1172.026.004 §5.
