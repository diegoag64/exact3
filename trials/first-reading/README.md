# First runtime reading

This hostless trial compares the shell constructed from the notes plan with the
interim copied runner through `engine/api`. The interim represents exact2 at
`9d95ed765` through exact3's interface, not exact2's head on a device. That reading
belongs to M2. No app or engine source is changed.

The rule is fixed before measurement (LLP 1177.011): on turns 2, 5, 6 and the
mutation reply in 7, the structure shows if shell instructions grow clearly slower
with N than interim instructions, or shell costs at most half at N = 1,000. It
does not show yet if shell stays within 20% of interim at every N on those turns.
Intermediate results name the turns that moved. Turn 3 is read against zero work.

The retained results were measured on `169809a61708efae33675219f650dd630c059bf9`.
The executable needs both engines. Run these commands from the repository root
at `0338d41869ead72d036025a7b58f351528f6e558`, which contains both engines and the
trial. `measure` writes the new reading to standard output.

```sh
cargo build --release --manifest-path trials/first-reading/Cargo.toml
trials/first-reading/target/release/first-reading smoke
trials/first-reading/target/release/first-reading instrument
trials/first-reading/target/release/first-reading measure
cargo test --release --manifest-path trials/first-reading/Cargo.toml
trials/first-reading/target/release/first-reading seed
```

`seed` uses the same smoke comparison with one published title observation
corrupted; it must exit unsuccessfully. The smoke command checks parity; the shared cost crate retains its own negative
acceptance tests.
At that revision the shared harness lives in `engine/cost` and the trial builds
in its own `target/`. The release profile uses optimization level 3, thin LTO
and one code generation unit. The toolchain comes from the repository pin.

Each repetition starts from a newly constructed engine, outside the measurement.
Replies and generated bodies are prepared outside the counters. A deterministic
hostless font metric is shared by both engines. N is the number of ordinary
rendered notes, not a virtualized/windowed list. The reply changes note 1.

Turns 2 and 3 use the app's existing save to request a fresh list, then Back and
presentation acknowledgement settle the list before the timed reply. Reusing a
consumed capability would measure rejection, not a resource update. Turn 4 starts
at the list and includes the row press, loading revision and detail reply. Turns
5 and 6 start at a settled detail; turn 6 has one character already typed. Turn 7
starts at the edited detail and includes send, mutation reply and refresh reply,
publishing and acknowledging between stages. Each turn is measured independently.

Counters are process `proc_pid_rusage` v4 `ri_instructions`, in a single threaded
process. The total is the sum of separately bracketed engine calls for evaluation
and `take_revision` (layout plus scene). Counter and clock overhead is retained;
`instrument` reports the empty bracket. Revision application, acknowledgement,
input node lookup, turn record inspection, output JSON and engine destruction are
outside those brackets. Native revisions have no serialization step. These are
engine work readings through publication, not a whole host frame or transport.

Results give instruction medians and wall minimum/median (nanoseconds), 200
repetitions per cell, 30 at N = 10,000, after two discarded warm-ups. Engine order
alternates each repetition. Even-sized samples use the upper median. Texts and URLs must agree at every measured turn.
Instruction stability uses two separate 30-repetition batches of turn 5 at N =
1,000 on each engine. An unavailable counter fails with a fix instead of returning
zero. A stability miss is reported and prevents a claim of counter qualification.

Revision bytes use `Revision::size()` (header and typed arrays). Changed nodes are
the union of node records, node-owned side rows and removed node records in each
revision, summed across a multi-revision turn. A text-only delta therefore counts
its node. Bytes, nodes, reads and writes are from the first retained repetition;
phase instruction and wall summaries are medians independently and need not sum
to the total median. The interim does not expose dependency reads: its zero count
means unavailable, not zero work. Layout and scene production share one public
call; this trial cannot separate them without an accessor.
