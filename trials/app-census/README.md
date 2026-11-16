# App census

A read-only trial for LLP 1177.016. No production piece depends on it.
The interface is `app-census [APP_DIRECTORY ...]`; without arguments it runs
hello, notes, Caltrain, the complete web fixture (fourteen app entries), Forma
starter and duo-lab. It writes one JSON record per entry under `data/` and
prints the same records as JSON lines. Run from the repository:

```sh
CARGO_TARGET_DIR="$PWD/target" cargo run --locked --manifest-path trials/app-census/Cargo.toml
CARGO_TARGET_DIR="$PWD/target" cargo test --locked --manifest-path trials/app-census/Cargo.toml -- --nocapture
```

The existing Apple prebuild runs once, followed by development and release
simulator builds per entry. A successfully built Caltrain development product
is installed and launched on one newly created simulator, captured and deleted.
This is a manual or hourly instrument, with no blocking unit added.

Compiler errors use `compile_path_all`. Engine construction uses the actual
required link roster; all selected implementations are copied runner code.
The raw boot and copied Caltrain bake distinguish an absent data carrier from
an absent scene kind. The actual web publication retains its first refusal;
the accompanying audit walks every plan node, binding, handler, resource and
region against the emitter's tables. Existing web modules are compiled directly
from their source paths, rather than copied into this trial. The opcode roster
is read from the emitter's expression implementation. Dynamic value guards
still have only their first diagnostic per expression; the research records
that limit and does not claim exhaustive execution of every state.

Apple counts distinguish absent scene kinds, fields the scene does not carry,
input events with no carrier, absent app crates and manifest surfaces. A style
with text effects needs a carried text fact even when it also changes layout.
These are plan-site counts including unmounted arms, not counts of pixels on
Home. Each class stores all its site identities, a count and an example source
location. A declaration whose source map has no range has an explicit `plan:`
location. Source implementation locations identify plan-wide assumptions.

Controls must compile, open to a scene and publish. Their engine and web table
audits must be empty. The known notes text-alignment gap is counted separately
as an Apple finding. The resident source audit reads its optional design and
manifest identity.
Retained seeds mutate hello's node kind, omit a required router link and place
unsupported native-view and canvas nodes through the same audit.
The suite also compares the published fixture controls, compiler diagnostic
counts, deduplication and whole-fixture enumeration. The ceiling is 599 lines
across the trial's Rust source, including tests; the ceiling test fails on growth.

No existing code is replaced or deleted. The trial exemption is inherited from
the `trials` row in `pieces.toml` (LLP 1177.010 §3).

The node and property recount runs without Apple builds:

```sh
EXACT_NODES_RECOUNT="$PWD/trials/app-census/data/nodes-after.json" cargo test --locked --manifest-path trials/app-census/Cargo.toml web_nodes_and_props_recount -- --nocapture
```

It covers all nineteen workload entries, records compiler-blocked entries as unknown,
and retains each refusal class and site. The before record preserves the original
node and property whitelist reading. The test refuses any new class or site-count growth.
