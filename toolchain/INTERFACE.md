# Local web toolchain

Interface: `exact-toolchain-api` fixes `Pack -> Packed`, `Fetch -> Installed`,
`Manifest { version, commit, target, files: path -> File { sha256, bytes, executable } }`,
and `Refusal { code, reason }`. `exact-toolchain` implements `pack` and `install`.
The archive is named `<sha256>.tar.gz`; its manifest cannot contain its own hash.
`app.json` selects `toolchain: "sha256:<64 lowercase hex digits>"`.
The bootstrap reads the pin, verifies the archive before unpacking or execution,
verifies every file, then executes the bundled `bin/exact`. No source is a bootstrap input.
`exact-bootstrap pack DIRECTORY COMMIT TARGET ORIGIN` packs prepared files;
`exact-bootstrap APP ORIGIN CACHE -- ARGS...` fetches and runs the app's pin.
`python3 toolchain/pack.py ORIGIN` builds and packs the current clean commit.
`python3 toolchain/reading.py ORIGIN HASH` measures the empty-machine path.
The acceptance suite covers packing and fetching.
Source ceiling: 1,400 code lines across the piece, including the interface.
Acceptance: `cargo test -p exact-toolchain`; mutations stay in `tests/archive.rs`.
The packing and fifteen-repeat reading run hourly; refusal checks block.

The package uses the existing `exact-static-web build APP --out DIRECTORY`
executable until the operation table exposes static building through `exact`.
No new operation-table verb is needed for packing or bootstrapping.
`cargo run -p exact-cli --bin exact -- …` remains the contributor path. It runs this tree
and ignores the pin; only the bootstrap resolves app.json to a cached toolchain.
