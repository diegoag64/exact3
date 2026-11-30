# Studio HTTP server reads path-traversal targets before rejecting "..", panics on empty/non-ASCII POST paths, and allocates unbounded Content-Length

**Status:** Closed
**Systems:** studio/server (exact-studio-server)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Validated request path components and canonicalized regular-file containment under `--site` before reading files, replaced raw slicing in `Server::operate` with `strip_prefix('/')`, and bounded header lines, header count, and `Content-Length` with explicit `400`/`413` responses.
**Severity:** P2
**Related:** LLP 1184 (Trust boundaries)

Verification: verified by running.

At `9166f412`, the hand-written HTTP server in `studio/server/src/main.rs` has three inbound request-handling defects:

1. **Path traversal is read before being rejected (`studio/server/src/main.rs:264-282`)**: `Server::file` joins the raw request path onto `self.site`, calls `file.is_dir()`, and executes `std::fs::read(&file)` **before** the match guard checks `!relative.split('/').any(|s| s == "..")` at line `276`. Any request with `..` segments opens and reads the target outside `--site` to EOF in memory before returning 404—opening a FIFO hangs the handler thread indefinitely, and reading `/dev/zero` or a large host file exhausts memory and aborts the server process.
2. **Panic on empty or non-ASCII `POST` paths (`studio/server/src/main.rs:177-183, 201-203, 229-233`)**: `Server::read` computes `path` via `words.next().unwrap_or("/").split('?').next().unwrap_or("/")`. Because `str::split` always yields at least one item, `.unwrap_or("/")` on line `182` is dead code and `?x` yields `""`. `Server::route` dispatches every `POST` directly to `Server::operate`, which unconditionally slices `&path[1..]` at lines `230` and `232`. A `POST ?x` request panics with index-out-of-bounds (`length 0`), and a `POST é` request panics with a non-UTF-8 char-boundary error, killing the connection handler thread with no HTTP response. (A `POST select` without a leading `/` also silently slices off the first byte.)
3. **Unbounded `Content-Length` allocation (`studio/server/src/main.rs:184-198`)**: `Server::read` parses `Content-Length` into an unbounded `usize` (line `190`) and immediately allocates `vec![0; length]` (line `196`) before reading any body bytes. A single tiny request with a huge `Content-Length` triggers an allocation abort (`SIGABRT`), terminating the entire server process without running `Board::drop` (`studio/src/lib.rs:342-355`) and leaking running host processes and scratch directories.

### Trigger
Send raw HTTP requests to `exact-studio-server` on loopback (default `127.0.0.1:4740`):
1. `GET /../../../../<path-to-fifo-or-/dev/zero> HTTP/1.1\r\nHost: localhost\r\n\r\n`
2. `POST ?x HTTP/1.1\r\nHost: localhost\r\n\r\n` or `POST é HTTP/1.1\r\nHost: localhost\r\n\r\n`
3. `POST /read HTTP/1.1\r\nHost: localhost\r\nContent-Length: 999999999999999\r\n\r\n`

### Actual vs. Expected
- **Actual:** (1) `std::fs::read` opens and reads traversal targets outside `--site` before discarding them; (2) malformed `POST` request targets panic the handler thread and drop the connection without an HTTP reply; (3) large `Content-Length` aborts the entire server process with OOM (`SIGABRT`).
- **Expected:** Per `studio/server/src/main.rs:8-13` and `rules/RULES.md` P13 ("Check before acting, fail loudly"), malformed or out-of-bounds HTTP requests are rejected with `400`/`404`/`413` before touching the filesystem, slicing strings, or allocating buffers.

### Verification and Siblings
**Verified by running** `studio/server/src/main.rs` compiled directly against the workspace's prebuilt `target/debug/deps` and started on an ephemeral loopback port:
- Sending `GET /../../../../../../../..{fifo} HTTP/1.1` caused the server to open and block on the FIFO outside `--site` (`os.open(fifo, O_WRONLY | O_NONBLOCK)` succeeded only after the request arrived, confirming `std::fs::read` opened the traversal target before returning `404`).
- Sending `POST ?x HTTP/1.1` returned EOF (`b""`) and logged `panicked at studio/server/src/main.rs:230:44: start byte index 1 is out of bounds for string of length 0`.
- Sending `POST é HTTP/1.1` returned EOF (`b""`) and logged `panicked at studio/server/src/main.rs:230:44: start byte index 1 is not a char boundary; it is inside 'é' (bytes 0..2 of string)`.
- Sending `POST /read HTTP/1.1` with `Content-Length: 999999999999999` aborted the server with exit code `-6` (`SIGABRT`) and stderr `memory allocation of 999999999999999 bytes failed`.

**Siblings checked:** Audited all other HTTP servers in the repository: `gpu/web/check.mjs:23` and `gpu/ring/check.mjs:57` check `!file.startsWith(base + '/')` before `readFile`; `session/web/helper.mjs:385-393` serves only entries matched from `routes.json`; `web/tests/browser_fixture.rs:366-450` and `apple/tool/tests/carrier/server.rs:23-68` are test-only fixtures (and `browser_fixture.rs` caps header reads at 16 KiB). None share these defects.

### Suggested Fix and Regression Test
- In `Server::file`, reject any path containing `..`, `\`, or non-`Normal` `Path::components()` (and verify canonicalized containment under `self.site` and regular-file metadata) **before** calling `is_dir()` or `std::fs::read()`.
- In `Server::operate`, use `let Some(rest) = path.strip_prefix('/') else { return (400, "text/plain", b"path must start with /".to_vec()); };` instead of `&path[1..]`.
- In `Server::read`, enforce an explicit maximum body size (e.g., 16 MiB) and header line/count cap before allocating `vec![0; length]`, returning `413` / `400` when exceeded.
- Add integration tests exercising traversal to a FIFO (must return `404` immediately without opening it), `POST ?x` / `POST é` (must return `400`), and oversized `Content-Length` (must reject without aborting the process).

### Siblings checked

gpu/web/check.mjs:23 and gpu/ring/check.mjs:57 (check startsWith(base + '/') before readFile), session/web/helper.mjs:385-393 (route-table lookup only), web/tests/browser_fixture.rs:366-450 and apple/tool/tests/carrier/server.rs:23-68 (test-only fixtures)
