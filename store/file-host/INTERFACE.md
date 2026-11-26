# Native commit admission

On a format 2 partition, `Handle::commit` answers `Refusal::Busy` before writing a held batch. The partition worker retains the request. `Handle::commit_held(request_bytes)` tells it whether another maintenance slice is owed before that request may pass. Request bytes are four plus eight per entry and the lengths of its key and value. Zero asks about the full debt following a log-bound refusal. Once eligible, the store still checks the batch against its replay bounds and available space. Admission uses the browser worker's debt, float and 4,096-byte light-request rule.

Between attempts the worker calls `maintain` once and checks its queue. Due refills go first, and eligible light commits can pass the retained bulk request. A successful commit acknowledges the batch at its requested durability. Each commit runs zero maintenance slices. Each maintenance call runs one engine slice and serves at most one file request.
