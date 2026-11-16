# The local web toolchain

`python3 toolchain/pack.py DIRECTORY` builds a clean commit with the pinned Rust
and packs it twice. The directory is the origin; nothing is uploaded. It contains
`<sha256>.tar.gz`, `pack.json` (raw tar, compressed archive and per-file raw and
independently gzip-compressed sizes), and a static Linux bootstrap. Per-file gzip
sizes are informative; they do not sum to the whole archive's gzip size.

The archive contains `bin/exact`, its sibling `bin/exact-session`,
`bin/exact-static-web`, Bun (needed for the web builder's Brotli measurement),
the browser helper and its module imports and schema, hello and notes source
examples, and the generated CLI reference. Compiler and runtime source for
Exact's Rust crates are absent. The browser helper still uses an absolute
build-time lookup; its packaged copy cannot yet relocate that lookup.
A browser and its shared libraries are not in this web build package.

Packing sorts entries and fixes uid, gid, times, modes and gzip metadata. The
manifest lists each payload file's digest, size and executable bit, plus commit,
format version and target. The manifest is itself protected by the archive hash;
it cannot contain its own hash. Changing source file times changes no archive
bytes. Rust outputs are not promised identical across machines: compiler/linker
versions, native system libraries, expanded build paths and build environment
can change them. A hash names bytes, not a commit. A repeated pack compares the
same prepared Rust artifacts; it does not claim two independent Rust builds
are reproducible.

`app.json` selects `"toolchain": "sha256:<64 lowercase hex digits>"`.
Run `exact-bootstrap APP http://127.0.0.1:PORT CACHE -- help`: the trusted
bootstrap reads the pin, fetches the archive, verifies its hash, admits a bounded
regular-file-only archive, checks the full manifest and atomically installs it.
It prepends the bundle's bin directory to PATH and runs its `exact` in APP.
The cache retains the hashed archive: every reuse rechecks its hash, manifest
and installed files, and fetches zero bytes. A malformed pin, digest, truncated
archive, file digest/size/mode mismatch, absolute or parent path, link, duplicate
or undeclared entry is refused by name. Clear a damaged cache entry and retry.
The current origin accepts only loopback HTTP. Authenticating the pin and the
initial bootstrap is the distributor's responsibility; archive hashing provides
integrity relative to that pin.

The bootstrap is built for x86_64 Linux with musl and rust-lld and needs no
interpreter or shared libc. Its measured bytes are in `pack.json`. The bundled
Exact and Bun executables use the system Linux libraries; the reading records
those requirements. Only files verified before execution enter PATH.

`python3 toolchain/reading.py DIRECTORY HASH` serves that directory over loopback,
copies the bootstrap to a fresh temporary environment and runs fifteen cold and
fifteen warm starts. It reports stages, p50/range, HTTP bytes and equivalent
fetch time at 20 Mbps, traces execs and file access, and treats a missing verify
operation as a failed stage. A static build is separately measured with the
packaged `exact-static-web` executable. A compiler cannot be found on the minimal
PATH, and strace checks no compiler was executed by any descendant. The source
checkout is denied using Landlock where available, so an embedded absolute path
cannot silently pass. The warm leg copies a second app with the same pin.

The in-tree contributor path remains `cargo run -p exact-cli --bin exact -- …`: it runs the
current checkout and ignores app.json's pin. The bootstrap alone selects the
prebuilt toolchain. This piece adds no operation-table rows; the existing static
builder remains a separate binary. Admission of build/verify into `exact` belongs
to their operation handlers; this package reports their absence rather than
implementing another verifier.

Publishing would additionally need:

- A signing key and verification policy for bootstrap, toolchain and receipts.
- Hosting for immutable archives and platform artifacts.
- A qualified channel and an update policy for advancing pins.

None is built here.

The bare `cargo run -p exact-cli` currently refuses to choose between `exact`
and `exact-session`; the CLI manifest needs `default-run = "exact"` to restore
that short form. Packaging changes neither binary selection nor the contributor's
build. The explicit `--bin exact` form runs the checkout.
