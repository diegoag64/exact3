# Local toolchain

`python3 toolchain/pack.py DIRECTORY` builds a clean commit with the pinned Rust
and prepares three archives under a local origin in the home directory. Nothing
is uploaded. Entries, ownership, timestamps, modes and gzip metadata are fixed;
two packs of the same prepared artifacts must match. Rust builds on different
machines are not promised identical. `pack.json` records raw tar, compressed and
per-file sizes; individual gzip sizes do not sum to the archive's size.

The core contains one Exact executable, `bin/exact`, the generated reference and
unchanged hello and notes examples. `exact --static-web build APP --out DIRECTORY`
runs the existing static builder. `exact --session APP DIRECTORY` starts the
resident as a separate process. The launcher and release verifier select that mode
explicitly on the running executable, including when it has been renamed.
The archive never accepts another Exact executable or a supplied link.

The core manifest pins two optional parts by their own SHA-256 and compressed
size. `javascript` contains Bun, used by the browser session driver. `browser`
contains the session helper, its relative module imports, app schema and wire-format table.
`exact open web` requires both parts. Static building measures Brotli inside
Exact and fetches no parts; hostless hello also needs neither.
A part absent from the core manifest, or not required by the requested use, is
refused before fetching. A wrong hash, size, component or revision is refused
before its code runs. Fetches are printed as stages on stderr. A browser is not
bundled. The platform's `ps` command supplies process lease identity. Set `CHROME` to an installed Chrome or Chromium executable. A missing
browser is refused with that fix before either part is fetched.

`app.json` selects `"toolchain": "sha256:<64 lowercase hex digits>"`.
Run `exact-bootstrap APP http://127.0.0.1:PORT CACHE -- ARGS...` for every command.
The static Linux bootstrap verifies the archive and each manifest file before
atomically installing it. It supplies PATH entries for the core and all pinned
parts, including parts not installed yet, so an existing session can use a part
fetched later. The compiler and Exact runtime sources are absent. The source
contributor command, `cargo run -p exact-cli --bin exact -- ARGS...`, uses its
checkout and ignores the pin.

Cache entries are published by a rename after their payload, manifest and
completion marker have been written. A partial or changed entry is refused.
Each attempt stages in a directory only it holds; when two installs of one pin
race, both succeed, and the one whose rename loses checks and uses the winner's
entry. A stage left by a crash is removed by the next fetching install once it
is an hour old.
Warm reuse reads the small completion marker and compares the file set, sizes,
modes, device/inode identities and nanosecond modification/change timestamps.
It never reads or hashes cached payloads or the archive. This refuses missing
files, partial installs and changes reflected in metadata; it does not
authenticate the local cache against someone able to rewrite its marker or
preserve metadata, or detect storage corruption invisible to metadata.
`--verify` before `--` explicitly rehashes the core and any already-installed
parts, fetching no unused parts. Authentication of the bootstrap and initial pin
belongs to the eventual distributor. The local origin accepts loopback HTTP.

`python3 toolchain/reading.py DIRECTORY HASH` measures fifteen cold and fifteen
warm hostless and browser starts. A second app uses the same pin. It denies checkout reads
with Landlock, removes compilers from PATH and traces descendant executions.
It reports verification, each stage, transferred bytes and p50/range. Its
20 Mbps total adds bytes × 8 / 20,000,000 to the loopback total, conservatively
retaining the loopback transfer cost. The browser helper is resolved from the
browser hash beside the installed core; a missing or unpinned installed helper
never falls back to the checkout. Contributor builds use their checkout helper.

Unchanged hello opens through its development surface. `show web` without a
target reads the screen's text from the platform tree; the app needs no test ids.
The installed reading in `readings/wait2.json` completes fifteen of fifteen cold
and warm browser rows: 3.606 s cold and 2.545 s warm at the median, with 23.778 s
cold at the 20 Mbps equivalent. Verification runs, checkout reads are denied and
no compiler executes. The release publication retains every byte.
`reading.py DIRECTORY HASH notes-control` separately runs the unchanged routed
notes publication at `/missing` and shows `not-found-title`. That control proves
relocation and real browser operation and cannot qualify the browser hello bar.

The hourly pack runs `python3 toolchain/pack.py --hourly`. Set
`EXACT_TOOLCHAIN_PACK_ORIGIN` to a local origin under the home directory; only a
clean HEAD equal to `main` is admitted. `EXACT_TOOLCHAIN_KEEP` defaults to 3
and must be positive. A lock serializes packs. Each successful pack gets a
monotonic sequence, independent of wall-clock or commit dates. Retention keeps
the last N distinct commit records and every core/part archive they reference;
it deletes only unreferenced `.tar.gz` files and expired records. A broken record
or missing referenced archive refuses retention before deletion.

`commits/<commit>.json` records the core hash, part hashes, target, tool versions,
sizes and packing sequence. `pack.json` selects the latest complete record.
A later publishing step would read that record, its hash-named archives and the
bootstrap, verify their identities and qualification, then sign and host them.
The two reading rows use this same origin. The browser hello row reads its screen
without a target; the real notes control still reads its authored test id.
No signing, external origin or publishing step is implemented here.
