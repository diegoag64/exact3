# App census

A read-only trial for LLP 1177.016. No production piece depends on it.
The interface is `app-census [--web-only] [APP_DIRECTORY ...]`; without arguments it runs
every app entry under `apps/`, including the complete web fixture, the Apple
fixtures and the Studio entry. It writes one JSON record per entry under `data/` and
prints the same records as JSON lines. Run from the repository:

```sh
CARGO_TARGET_DIR="$PWD/target" cargo run --locked --manifest-path trials/app-census/Cargo.toml
CARGO_TARGET_DIR="$PWD/target" cargo test --locked --manifest-path trials/app-census/Cargo.toml -- --nocapture
```

With `--web-only`, only compilation, publication and the table audit run. No Apple
build, simulator, engine boot or data bake runs. It writes `data/web-now.json`,
with every current record beside its stored record and the commit that last wrote
that stored file. New entries have no stored reading. Stored Apple numbers are
unchanged and carry that same recorded commit. Run on Linux with:

```sh
CARGO_BUILD_JOBS=48 CARGO_TARGET_DIR="$PWD/target" cargo run --locked --manifest-path trials/app-census/Cargo.toml -- --web-only
```

Without the flag, the existing Apple prebuild runs once, followed by development and release
simulator builds per entry. A successfully built Caltrain development product
is installed and launched on one newly created simulator, captured and deleted.
The existing hourly events unit prepares it with
`cargo test --locked --manifest-path trials/app-census/Cargo.toml --no-run`.
Its declared paths include the web sources and this entire trial; no blocking
command is added. The test dependencies include `toml`, `exact-op` and `brotli`.
Source-imported tests resolve their fixtures as the web crate does through a
test-only environment macro; their document wrapper and fixture builder are
reproduced for the metadata and provenance tests. Production publication always uses `exact-static-web::build`.

Compiler errors use `compile_path_all`. Engine construction uses the actual
required link roster; all selected implementations are copied runner code.
The raw boot and copied Caltrain bake distinguish an absent data carrier from
an absent scene kind. The actual web publication retains its first refusal;
the accompanying audit walks every plan node, binding, handler, resource and
region against the emitter's tables. Existing web modules are compiled directly
from their source paths, rather than copied into this trial. The opcode roster
is read from the emitter's expression implementation. The shared web value audit also checks property printers, reached slot
initializers and timer expressions. Its expression collector continues past a
refused value using the compiled stack discipline, retaining later guards in
the same expression. Findings deduplicate by class and owner, independently of
the validator or source location that supplied the evidence. The collector
also checks handler arguments and state initializers that the first-expression
scanner did not visit. A source inventory proving every emitter refusal has an
audit rule is still absent; this is additional coverage, not a total census.

Apple counts distinguish absent scene kinds, fields the scene does not carry,
input events with no carrier, absent app crates and manifest surfaces. A style
with text effects needs a carried text fact even when it also changes layout.
These are plan-site counts including unmounted arms, not counts of pixels on
Home. The Apple kind audit uses the kernel control classifier and the scene’s UIKit
presentation flag; a declared row alone does not qualify it. Each class stores all its site identities, a count and an example source
location. A declaration whose source map has no range has an explicit `plan:`
location. Source implementation locations identify plan-wide assumptions.

Controls must compile, open to a scene and publish. Their engine and web table
audits must be empty. The known notes text-alignment gap is counted separately
as an Apple finding. The resident source audit reads its optional design and
manifest identity.
Retained seeds mutate hello's node kind, omit a required router link and place
unsupported native-view and canvas nodes through the same audit.
The suite also compares the published fixture controls, compiler diagnostic
counts, deduplication and whole-fixture enumeration. The ceiling is 1,250 lines
across the trial's Rust source, including tests; the ceiling test fails on growth.

The complete reading replaces the narrow style recount and its obsolete three-class
assertion. The ceiling grows from 599 to 1,250 to cover the formatted instrument,
the web-only split, current table admission and expression-guard accounting. The trial exemption is inherited from
the `trials` row in `pieces.toml` (LLP 1177.010 §3).

The node and property recount runs without Apple builds:

```sh
EXACT_NODES_RECOUNT="$PWD/trials/app-census/data/nodes-after.json" cargo test --locked --manifest-path trials/app-census/Cargo.toml web_nodes_and_props_recount -- --nocapture
```

It covers all twenty-seven workload entries, records compiler-blocked entries as unknown,
and retains each refusal class and site. The before record preserves the original
node and property whitelist reading. The test refuses any new class or site-count growth. Added entries use the dated
complete reading as their baseline; existing entries retain the original baseline.
The first-expression diagnostic is stored separately under `web-first-guard`,
with its expression byte range, so its undercount is measurable.
