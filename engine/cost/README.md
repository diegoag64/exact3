# Engine cost

LLP 1172.005 E18 through `engine/api`, on arm64 macOS with retired process
instructions. This crate is test tooling; apps do not depend on it. The notes
harness also serves `trials/first-reading`.

Run from the repository root, using this worktree's `target/`. The measuring
tests are ignored in a debug build:

```sh
cargo test --release -p exact-engine-cost -- --test-threads=1
cargo test --release -p exact-engine-cost hourly -- --ignored --exact tests::hourly --test-threads=1 --nocapture
cargo test --release -p exact-engine-cost variation -- --ignored --exact tests::variation --test-threads=1 --nocapture
cargo test --release -p exact-engine-cost decoder_fit -- --ignored --exact tests::decoder_fit --test-threads=1 --nocapture
cargo test --release -p exact-engine-cost seeded_quadratic_acceptance_fails -- --ignored --exact tests::seeded_quadratic_acceptance_fails --test-threads=1
```

The last command above must fail.

To attribute the first-row press and its publication, run the optimized phase
check on the same fixture.

```sh
cargo test --release -p exact-engine-cost interim_row_publication_phases -- --ignored --exact rows::interim_row_publication_phases --test-threads=1 --nocapture
```

It asserts the 1.25× bound on the raw press at 10 and 10,000 rows and reports
layout, receipt publication, application and acknowledgement separately. The
legacy baseline `press` row includes the following publication attempts.
The full scene walk is a separate reading. The receipt publisher's result
agrees with the same engine's normal publication.

`variation` measures without accepting the awaited
list. Never run measured commands concurrently: the counter covers this process.
An unavailable `proc_pid_rusage` v4 instruction counter refuses with its fix.

The counter includes kernel instructions run on the process's behalf. The platform
allocator hands freed pages back to the kernel, and the next write to such a page
traps to the kernel with no counted fault or system call, so that work lands in
whichever bracket first touches the page, by heap layout. The measured tests
therefore allocate from `resident.rs`: power-of-two classes whose freed blocks stay
in the process. A bracket counts the engine and that allocator's constant work.
`seeded_doubled_empty_publication_fails_its_flat_law` keeps a real doubling of
engine work in a flat phase failing through the replay's own measurement.

The blocking suite retains the 52 original action/publication ceilings at N=10
and 100. Acknowledgement has separate constant laws. These original limits only fall. It also exercises the widened shapes at N=10,
compares full scenes and server-visible requests, checks the instrument, and runs the negative fixtures.
Calibration requires two independent 15-sample batches to agree within 2%; 100
empty brackets must cost at most 25,000 instructions and less than 5% of a turn.

Hourly uses N=10, 100, 1,000 and 10,000. The retained matrix discards two warm-ups
and takes the minimum of seven readings per phase. The widened matrix takes minima of
three readings per phase; queued refusals discard two warm-ups and use seven
readings because their small constant cost is sensitive to allocation reuse.
The complete replay stays below 300 seconds. Construction,
compilation, body generation, scene application, comparison and destruction stay
outside the engine brackets. Input, synchronous lookup, publication attempts and
acknowledgement have separate brackets. All stages pull and acknowledge every
revision until an empty take, with a 64-publication refusal instead of silently
ignoring an unfinished fill. Blocked publication attempts are measured before
acknowledgement, with a second edit already committed.

| Kind | Law |
|---|---|
| Host-wrapped press or character, Back, detail, mutation, covered input, cancelled or consumed completion, row refusal, refused queued send | At most 1.25 against N=10, at every larger size |
| Acknowledgement, lookup, blocked or empty publication | The same constant law, including control turns |
| One-row or equal-value list reply | Action after the fixed per-byte decoder subtraction obeys the same flat law |
| Published change | Instructions per changed node obey the flat law |
| Cold open, every-row reply, swap, append, delete | At most 12 per measured tenfold; publication and acknowledgement also have independent laws |

The interim row publication probe presses the first, middle and last entries at
10 and 10,000 rows. The press bracket includes the runner's lexical frame
lookup. Each position has a 1.25× bound across sizes and publishes the expected
counter text. The same bound applies to the largest and smallest press at each
size.

The key-sequence controls enter the reference's rebuild, which sorts keyed
identities and is linearithmic. They do not claim constant reconciliation.
Position-keyed tail edits visit no index entries and make no index comparisons
when the kept roots are stable. A kept root replacement rebuilds the index in
linearithmic time in the number of emitted roots and slot identities. Constant
dispatch work for windowed lists is awaited. It currently scans up to the
number of mounted wrappers.
The 0.25 flat allowance admits small lookup costs and noise, without admitting a
linear walk across three tenfolds. No intermediate size is omitted.

Both subjects generate first and last targets. The row fixture binds its index,
keeps counters across replies (1, 1, 2), distinguishes duplicate occurrences with
different states, and writes a row cell before trapping. A following accepted
press exposes any retained write. Equal replies reverse object-field order,
retain decoded values and record the actual body byte count. Notes exercise
`Shown` and `Observed` character input, a retained covered-row event, Back with a
request pending, delivery after cancellation and consumption, save bodies, and
two edits while a publication is outstanding. Every applied scene and URL is
compared with the copied runner, including intermediate frames, at every size.
Revision bytes and changed-node counts also match the reference, preventing a
whole scene from posing as a small change. Requests compare target, method,
complete URL, headers, body and forced status;
cancellations and unexpected terminal work are checked too.

The fixed decoder allowances remain 122 instructions/byte for notes and 123 for
rows, with no fitted intercept subtracted. `decoder_fit` measures the shared
source decoder on the actual compact bodies. It fits the per-byte slope with a fixed-call intercept and asserts that the slope
is positive and within the recorded allowance plus 5%. The intercept is never
subtracted from engine work. Residuals are bounded below by one instruction,
so work below the byte allowance passes; invalid measurements and allowances
refuse. A seeded surplus still fails its residual law.
Both an arithmetic quadratic fit and a measured quadratic decoder are refused
through this acceptance check. Equal-value bodies change field order rather
than adding whitespace: whitespace has a different decoding cost per byte and
cannot use the compact-body allowance.

`awaited.toml` retains the original obligations and adds intermediate cells,
unchanged residuals and acknowledgement. `widened.toml` records the additional
shapes. A listed law must fail its exact bound; an unlisted failure, stale entry or
passing listed law fails the replay. Each measured phase at each size is also
compared with its recorded work in `readings.jsonl`; the replay prints a phase
more than 5% over as an `EVIDENCE` line and does not fail on it, because two
replays of one tree differ by more than that. The initial
profile retains the largest phase reading from qualification runs in
`reference_phases`; the ordinary phase fields retain the latest actual readings. The blocking
suite refuses any increase in a reference already on main. This refuses growth
without rejecting shrinkage when the small-app denominator falls faster. Both commands share decoder warm-up and
measurement code; full awaited tables are parsed after all engine calls, so list
changes cannot perturb measurement allocation. `variation.jsonl` retains the original five-run
noise qualification; its ratios are recomputed with its original evaluator. It
establishes the 5% replay allowance still refuses a 10% increase after observed
noise. The widened law evaluator does not reinterpret that archived study.

Retained seeds put their work through `deliver`, the measured acceptance phase,
and isolate local work from publication work. They refuse small linear growth,
mounted walks, refusal-only growth, publication walks, middle-size humps,
acknowledgement growth, hidden row writes, an unchanged typed field, corrupted
intermediate scenes, geometry, URLs, each request field, and cancellations.

Awaiting other paths:

- The shell refuses virtualized lists at construction. The interim constructs the
  fixture and publishes its rows with their generated `listitem` role. The
  blocking suite requires the shell's refusal and the interim's publication. In-window and outside-window
  edits need a flat residual after decoding; a one-row scroll needs flat action,
  acknowledgement and per-changed-node publication at the fixed window size.
  Those cost cells await a representable scene, then shell collection support.
- The shell's clock advance is exercised between mutation and refresh replies,
  with a mounted clock derive. The engine interface and interim expose no clock
  advance; the corresponding interim cells await that interface.
- The shell's explicit queue scheduler is included in the refused-head bracket.
  The interim drains the refused head during delivery. Both leave the successor
  pending.

Device text, pixels, transport, input latency and platform presentation are not
measured here.
