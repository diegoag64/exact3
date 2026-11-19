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
fetched later; a part directory that is present and incomplete is left off. The compiler and Exact runtime sources are absent. The source
contributor command, `cargo run -p exact-cli --bin exact -- ARGS...`, uses its
checkout and ignores the pin.

Cache entries are published by a rename after their payload, manifest and
completion marker have been written. A partial or changed entry is refused.
Each attempt stages in a directory only it holds; when two installs of one pin
race, both succeed, and the one whose rename loses checks and uses the winner's
entry. A stage left by a crash is removed by the next fetching install once it
is an hour old.
Warm reuse reads the small completion marker and compares the file set, sizes,
executable bits and modification times in whole seconds: what a copy of the
cache with its attributes kept still has, so a copied, moved or restored cache
launches. That path never reads or hashes cached payloads or the archive. When
the comparison disagrees (a copy that reset its times), every file is compared
once with the archive kept beside the entry: an entry as pinned gets a marker of
its own files and launches, and anything else is refused by the first file's
name and what differed. A missing or extra file and a partial install are
refused without hashing. The fast path does not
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
The publisher verifies the queue qualification, the record and each archive
before it moves the directory origin's signed head (LLP 1172.025.001).

```text
exact-toolchain-publish PACK QUALIFICATIONS ORIGIN COMMIT HEAD_SHA256_OR_ABSENT PRIVATE_KEY_DER
exact-toolchain-publish --withdraw QUALIFICATIONS ORIGIN COMMIT HEAD_SHA256 PRIVATE_KEY_DER
exact-toolchain-publish --repair-head ORIGIN PRIVATE_KEY_DER [PACK]
exact update --check
exact update
```

Create the directory origin before publishing. Pass the SHA-256 of its current
`head.json`, or `absent` for the first publication. Keep the PKCS#8 signing
key in a directory of its own, outside the checkout: the publisher writes
the ledger and a copy of each signed commit record beside it. Back them
up together. The origin, pack, qualification and signer directories must be
separate, none inside another; so must the origin, the cache and the app,
except a cache under its app. Build the bootstrap, CLI and publisher with
`EXACT_TOOLCHAIN_PUBLIC_KEY_HEX` set to the 32-byte Ed25519 public key in hex.
A debug build without a compiled pin can use `EXACT_TOOLCHAIN_DEV_PUBLIC_KEY_HEX`
for a development origin. Set `EXACT_TOOLCHAIN_ORIGIN` to the directory for
`exact update`. The bootstrap takes that directory as its existing `ORIGIN`
argument and accepts `-- update [--check]` even for a pack predating the verb.
The CLI uses `EXACT_TOOLCHAIN_CACHE` if set, or `.exact/toolchain` under the app.

An exact repeat reports current. A signed move to an older pack at a higher
sequence is applied as a withdrawal. To republish a retained release, use
`--withdraw` with its original qualification; it restores a missing or
changed commit record from the signer's copy. Use `--repair-head` to
restore the last ledger entry after an interrupted publication. Both verify
each archive first and name one that is missing or changed; pass the pack
again to restore it. An origin object this run saw holding something else
is printed as `Replaced <name>: the origin held other bytes`, or `held
something else` for a link, a special file or a file it did not read.
Repair replaces other bytes in a regular file at `head.json`. A link, a
special file, a directory or a file not read whole there is refused as
`toolchain.io` until an operator removes it. When the origin serves a
head this key signed past the ledger's last row, or one at a sequence
the ledger holds with another message than that row, publication,
withdrawal and repair refuse `toolchain.ledger-behind`: restore the
ledger that signed it, or retire the key. A pin that is complete in the cache launches
without its origin. The hourly unit `toolchain-seeds` runs
`python3 toolchain/tests/seeds.py SCRATCH`, which applies
each patch in `tests/seeds/` to a copy of the source, builds it and
requires the attack test it names to fail. An
app staying on its existing pin can
still run the verified cache, and the bootstrap names the cached pin.

## Hosted origin

- **Static-host adapter (about 120 source lines).** Read the existing head
  and its entity tag. Use the tag in the conditional head put and require
  absence on the first put. Require absence when writing immutable objects
  and compare the bytes if they already exist.
- **Hourly signing (about 40 source lines).** The hourly job reads the
  integrated commit's required scope results. When they pass, it signs
  with the production key held in the deployment secret store. Only that
  job has the credential to move the head.
- **Public address (one origin setting).** Publish
  `/toolchain/x86_64-unknown-linux-gnu/head.json` on the chosen static
  host. Distribute the origin and the public key with the bootstrap.
- **Deployment decisions (three approvals).** Select the public hostname,
  the production signing key and its custodian, and the qualification
  scopes required before the hourly job can publish.
