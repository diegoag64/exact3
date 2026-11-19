# Local toolchain interface

`exact-toolchain-api` fixes `Pack -> Packed`, `Fetch -> Installed`,
`Manifest { version, commit, target, files, component, parts }`,
`Part { sha256, archive_bytes }`, `Component { Core, Javascript, Browser }`,
`Use { Hostless, WebBuild, Browser }` and `Refusal { code, reason, remedy }`
(`remedy` is what clears it, where the refusal knows; `Refusal::new` makes one with none).
`pack_component` packs prepared regular files; `install_parts` admits the entire
requested set against its use and core pins before fetching any of it.
The archive is `<sha256>.tar.gz`; its manifest cannot contain its own hash.
`app.json` pins the core, whose manifest pins each optional part.

`exact-bootstrap pack DIRECTORY COMMIT TARGET ORIGIN COMPONENT PARTS_JSON`
packs prepared files. `exact-bootstrap APP ORIGIN CACHE [--verify] -- ARGS...`
selects the app's pin and supplies the installed environment. Warm admission
compares a last-written completion marker with file metadata, without reading
payloads or the archive; an entry whose metadata disagrees is compared byte for
byte with its retained archive before it launches. `--verify` hashes
the core and installed parts. Contributor commands ignore the pin.
`exact --static-web build APP --out DIRECTORY` preserves the existing builder's
arguments and output; `exact --session APP DIRECTORY` starts the separate
resident. Session launches and release child walks select that explicit mode.

`ReleaseHead` and `ReleaseReceipt` define the signed stream and the app's
sequence floor (LLP 1172.025.001). `exact-toolchain-publish` advances a
directory head conditionally. `update(app, origin, check)` runs the same
admission for the bootstrap and CLI with the compiled public key.
An origin is a directory or a configured HTTPS URL. The publisher verifies
the full hourly record bound to the pack, and requires a durable backup of
the last signed row before it signs again.

Source ceilings are recorded in `pieces.toml` and LLP 1172.025.001.
Acceptance: `cargo test -p exact-toolchain`; retained mutations are in
`tests/archive.rs`, and for the publisher and updater in `tests/seeds/`,
one patch per closing check, run by `tests/seeds.py`. Packing and fifteen-run readings are hourly; manifest,
part and cache checks block. `pack.py` builds only a clean commit under a local
origin in the home directory. The blocking directory publication check runs
from `loop/tables/units/toolchain-publish.toml`.
