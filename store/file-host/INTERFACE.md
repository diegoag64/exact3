# Native commit admission

On a native partition, a commit writes its group and the group's copy where the group is at most 64 KiB. The first record in an unframed segment also writes the segment frame and its adjacent copy. A strict commit makes one barrier and writes its head. The commit runs no maintenance and debt refuses nothing. It is refused `Busy`, before its first write, at the logs' replay or physical extent bound or the run files' space bound. Request bytes are four plus eight per entry and the lengths of its key and value.

A request refused at the logs' bound records its need for log room. While it is recorded, each maintenance call freezes the live log below its watermark and then flushes it. The need is cleared when a request of the same kind (bulk or light) is admitted, or when the worker withdraws it with `Handle::withdraw(request_bytes, entries)`.

The worker's service is kept by the handle (LLP 1172.026.004.002.002 §3.3):

- While a frozen or live log is past the record watermark, each admitted commit owes its record bytes' share of that table's flush, taking the frozen one first. The charge counts one freeze, one append per 512 KiB of the filled table's records rounded up, one sync and one root. A replacement during freeze fits in that call. A direct move for extent or at idle is worker work. The fraction carries across table sizes, commits and light jumps. For other work, including a log frozen below that watermark by entry count, extent or a refused request, the charge is one call per 256 KiB, rounded up. Both rates double above half the configured record bound or when run files exceed 1.5 times referenced bytes plus 16 MiB.
- The worker sends the reply before serving that commit's charge. Between requests it runs slices and checks for arrivals after each call. `Handle::commit_held(request_bytes, entries)` tells the worker whether a bulk request waits for earlier debt or room. Zero bytes hold a queued request for debt or for an optional log fill within the six-call wait bound. While the queued request waits, its worker slices skip idle work. A slice that finds nothing owed clears the outstanding calls.
- While a request waits for room, the worker runs slices and serves no bulk commit until it fits.
- `Handle::jump(bulk_waits)` tells the worker whether one more light commit, read or due refill goes before owed work, and counts it. Eight go in a row. An owed slice, a fill turn, or a waiting bulk request where neither is owed comes next. A fill turn ends the streak.

A light edit takes at most 32 entries and 65,536 request bytes. Bulk admission leaves room for one maximum light edit in both logs' replay records, replay entries and charged extent. The reservation is 65,562 record bytes, 32 entries and at most 69,793 bytes of charged extent including framing and strict padding. A light edit that finds the reservation spent is refused `Busy` and its need waits for one freeze and flush. The default native replay bound is 4 MiB of records. A bulk record that exceeds the bound together with its reservation is first admitted into empty logs. The record and reservation together fit within the 4 MiB batch limit plus 32 bytes of framing. The default 4 MiB batch ceiling therefore leaves 4,128,742 bytes of encoded entries for a bulk batch. A batch that cannot fit beside the reservation even with empty logs is refused with `BatchOutOfBounds`.

A successful commit acknowledges the batch at its requested durability. Format 1 uses synchronous debt and the existing log bounds.

## Development crash exploration

With `powercut-native`, call `NativeDirectory::record_file_operations` before
creating or opening a handle. `take_file_operations` drains the directory and
its handles' attempted operations in order. Start from a known file image and
feed the trace through a successful call boundary or stop before a selected
attempt. The trace does not establish that a failed operation took effect.
