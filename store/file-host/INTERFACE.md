# Native commit admission

On a format 2 partition, a commit runs no maintenance. It refuses a held batch with `Busy` before writing. The worker retains the batch and checks its queue after each maintenance slice. Due refills go first. `Handle::commit_held(request_bytes, entries)` tells the worker whether a bulk request waits for debt or log room. Pass zero bytes to check pacing debt alone. Request bytes are four plus eight per entry and the lengths of its key and value.

When the debt permits an offer and it needs log room, the worker calls `Handle::maintain_for_commit` for the retained offer. Each call runs one engine slice and serves at most one file request. The live log can freeze at any size. Dropping the retained offer removes the request to flush.

A light edit takes at most 32 entries and 65,536 request bytes. Bulk admission leaves room for one maximum light edit in both logs' replay records, replay entries and charged extent. The reservation is 65,562 record bytes, 32 entries and at most 69,793 bytes of charged extent including framing and strict padding. A bulk record that needs the native replay ceiling is first admitted into empty logs. The default 4 MiB batch ceiling therefore leaves 4,128,742 bytes of encoded entries for a bulk batch. A batch that cannot fit beside the reservation even with empty logs is refused with `BatchOutOfBounds`.

A successful commit acknowledges the batch at its requested durability. Format 1 uses synchronous debt and the existing log bounds.
