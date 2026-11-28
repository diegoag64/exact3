# Native commit admission

On a format 2 partition, a commit writes its group, the group's copy where the group is at most 64 KiB, one barrier for a strict commit and its head, and nothing else. It runs no maintenance and debt refuses nothing. It is refused `Busy`, before its first write, only at the logs' bound or the run files' space bound. Request bytes are four plus eight per entry and the lengths of its key and value.

A request refused at the logs' bound records its need for log room. While it is recorded, each maintenance call freezes the live log below its watermark and then flushes it. The need is cleared when a request of the same kind (bulk or light) is admitted, or when the worker withdraws it with `Handle::withdraw(request_bytes, entries)`.

The worker's service is kept by the handle (LLP 1172.026.004.002.002 §3.3):

- While a log past the record watermark is live or frozen, each admitted commit owes its record bytes' share of one full table's flush. The number of calls is one freeze, one append per 512 KiB of the watermark rounded up, one sync and one root. At the default 2 MiB watermark this is seven calls per 2 MiB of records. The fraction carries across commits and light jumps. For other work, including a log frozen below that watermark by entry count, extent or a refused request, the charge is one call per 256 KiB, rounded up. Both rates double above half the configured record bound or when run files exceed 1.5 times referenced bytes plus 16 MiB.
- The worker sends the reply before serving that commit's charge. Between requests it runs slices and checks for arrivals after each call. `Handle::commit_held(request_bytes, entries)` tells the worker whether a bulk request waits for earlier debt or room. Pass zero bytes to ask for debt alone. A slice that finds nothing owed clears the outstanding calls.
- While a request waits for room, the worker runs slices and serves no bulk commit until it fits.
- `Handle::jump(bulk_waits)` tells the worker whether one more light commit, read or due refill goes before owed work, and counts it. Eight go in a row; then an owed slice, or a waiting bulk request where no slice is owed, comes first.

A light edit takes at most 32 entries and 65,536 request bytes. Bulk admission leaves room for one maximum light edit in both logs' replay records, replay entries and charged extent. The reservation is 65,562 record bytes, 32 entries and at most 69,793 bytes of charged extent including framing and strict padding. A light edit that finds the reservation spent is refused `Busy` and its need waits for one freeze and flush. The default native replay bound is 4 MiB of records. A bulk record that exceeds the bound together with its reservation is first admitted into empty logs. The record and reservation together fit within the 4 MiB batch limit plus 32 bytes of framing. The default 4 MiB batch ceiling therefore leaves 4,128,742 bytes of encoded entries for a bulk batch. A batch that cannot fit beside the reservation even with empty logs is refused with `BatchOutOfBounds`.

A successful commit acknowledges the batch at its requested durability. Format 1 uses synchronous debt and the existing log bounds.
