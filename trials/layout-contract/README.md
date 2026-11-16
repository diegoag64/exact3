# The layout contract trial

LLP 1177.018. The constraint-to-fragment interface of LLP 1172.004 E5 as Rust types
(`src/contract.rs`), the copied kernel wrapped behind it as its first solver, whole and
without resumption (`src/wrap.rs`), its equality check on first layouts and on layouts after
a change (`src/change.rs`), and three readings of the copied solver: the questions it asks
each node in one pass, what a fragment cache keyed by constraint space would add to its own
caches, and the longest run of instructions between points where a job could yield.

The check runs hourly as a unit of `loop/tables/units.toml` (`cargo test --release` here,
after `./prepare`). After a change it compares three results: the kernel's publication, the
fragments of a fresh solve of the changed tree, and the fragments of a solve offered the
previous ones for reuse. The wrapper hands a fragment back when its node, space and inputs
digest are unchanged and its box has not moved (its offsets are differences of the kernel's
absolute `f32` frames, `wrap.rs`, `origins`).

No production piece depends on this workspace, and it changes nothing outside this
directory. It builds against a copy of `vendor/taffy` in `target/` with one observation
point added (`taffy-hook.patch`: a thread-local function called as each cached-layout
question is asked and answered; unset, it is one load). The wrapper reads the space each box
was laid out under there, and the readings count questions there. `./prepare` makes the copy, and
remakes it when `vendor/taffy` or the patch changes.

```sh
cd trials/layout-contract
./prepare
cargo build --release
target/release/layout-contract check         # 1,545 first layouts and 10,798 after a change
target/release/layout-contract seed          # first layouts with one child offset moved: must fail
target/release/layout-contract seed-inputs   # reuse blind to a box's text and intrinsic size: must fail
target/release/layout-contract seed-offsets  # a child handed back keeps its old offset: must fail
target/release/layout-contract seed-moved    # reuse of a box that moved: must fail
target/release/layout-contract questions     # Q3: questions per node in one pass
target/release/layout-contract reuse         # Q3: after a change; a fragment cache; instructions
target/release/layout-contract runs          # Q4: the longest run between yield points
target/release/layout-contract roundtrip     # whether parent + offset composes back in f32
cargo test --release                         # the whole check, and each seed on a small tree
```

`readings.txt` holds the outputs the LLP reports, with their date. Instructions are macOS
`proc_pid_rusage` v4 `ri_instructions` for this single-threaded process; every reading
includes one counter read, which `reuse` and `runs` report beside it. Text is measured by the
kernel's deterministic monospace measurer, not a platform shaper.
