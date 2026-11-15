# Engine cost

LLP 1172.005 E18 through `engine/api`, measured on arm64 macOS with retired
process instructions. This crate is test tooling and adds no dependency to apps.
The shared notes harness also serves `trials/first-reading`.

Run from the repository root in this worktree's `target/`:

```sh
cargo test --release -p exact-engine-cost -- --test-threads=1 --nocapture
cargo test --release -p exact-engine-cost hourly -- --ignored --exact tests::hourly --test-threads=1 --nocapture
cargo test --release -p exact-engine-cost variation -- --ignored --exact tests::variation --test-threads=1 --nocapture
cargo test --release -p exact-engine-cost decoder_fit -- --ignored --exact tests::decoder_fit --test-threads=1 --nocapture
cargo test --release -p exact-engine-cost seeded_quadratic_acceptance_fails -- --ignored --exact tests::seeded_quadratic_acceptance_fails --test-threads=1
```

The last command must fail. `variation` executes every hourly measurement and
prints the same ratios, without accepting or updating the awaited list. It is
only a measurement command. Never run measured tests concurrently: the counter
is process-wide. The ordinary suite has one measured test.

`proc_pid_rusage` v4 supplies `ri_instructions`; an unavailable counter refuses
with a fix. Two independent 15-sample batches on each engine qualify N=100,
turn 5 within 2%. One hundred empty brackets must cost at most 25,000 instructions
and below 5% of that turn. No counter floor is subtracted.

Each hourly phase cell discards two warm-ups and takes the minimum of k=7
readings, since instruction noise is one-sided. Construction, compilation,
body generation, node lookup, revision application, acknowledgement, record
inspection and destruction stay outside the brackets. Every action and every
publication attempt has a separate bracket. Output preserves the median summary
for the trial and adds the phase minima the laws actually use.

The blocking tier retains five-reading upper medians and 52 whole-turn ceilings
at N=10 and 100, including eight write-then-trap ceilings. New ceilings start at
the measurement plus 5%, rounded up; existing ceilings only fall.

The hourly tier keeps N=10, 100, 1,000 and 10,000. Each action is checked with
its following publication attempts, through the next action. The same publication
attempts also have their own laws. Thus the local law covers event to batch,
and a compound turn is bounded by the sum of its stages. Refused actions write a
state slot and then trap in a mounted derive; both subjects must return
`CommitRefused`, retain their displayed state and publish no revision.

| Kind | Law |
|---|---|
| One character, open row, detail reply, Back, row press, save send, mutation reply | N=10,000 / N=10 at most 1.25 |
| Refused action | The same 1.25 bound; publishes nothing |
| Unchanged reply | Publishes nothing; whole turn at most 100,000 + 64 instructions per body byte at every N |
| Reply changing one row, including save's refresh | Action plus publication minus the fixed decoder allowance obey the 1.25 endpoint bound |
| Cold open and every-row change | Whole turn at most 12 per tenfold, across all three tenfolds |
| Empty publication attempt | N=10,000 / N=10 at most 1.25 |
| Publication of k changed nodes | Instructions/k at N=10,000 / instructions/k at N=10 at most 1.25 |

The flat law's 0.25 permits measurement noise and small logarithmic lookup
costs across three tenfolds. It does not permit repeated doubling between
adjacent sizes. Every stage of a compound turn has its own obligation.

The body allowance is 122 instructions per byte for notes and 123 for rows, fixed in
`awaited.toml`. `decoder_fit` runs the shared source decoder used by both engines,
without an engine, on the four actual changed-row bodies. It fits least squares
with an intercept. Measured slopes are 122.818546 for notes and 123.486974 for
rows; intercepts are 305,683 and 52,998 instructions, with maximum absolute
residuals 501,385 and 35,566. The subtraction rounds the slope down and subtracts
no intercept. A nonpositive remaining action cost refuses the allowance.
The fit includes JSON parsing, shape projection and conformance, and excludes
body construction and result destruction. A replay cannot fit away engine work.
Unchanged replies keep their independent fixed 64-instructions/byte budget.

`awaited.toml` lists each failing (engine, subject, turn, law) and its measured
ratio. Unlisted failures, stale entries and passing listed laws fail acceptance.
A listed ratio may rise by at most 5% from its recorded value. New laws keep
exact bounds; the allowance applies only to replaying an awaited entry. Five
complete runs on a busy machine measured max/min minus one for every ratio:
4.241829% on the shell (rows' refused stage), and 1.536964% on the interim
(Back). A real 10% rise, even divided by 1.042419 to allow the worst observed
downward variation, still rises 5.52%, which exceeds 5%. The blocking suite
recomputes all 420 ratios from retained phase readings through the same replay
evaluator and checks both this bound and refusal of that 10% seed. The k=3
study reached 9.109604% spread and is retained as a refused qualification.

The five k=7 runs took 101.41, 76.82, 76.72, 79.12 and 76.50 seconds, with all
104 cells and 84 laws retained. `variation.jsonl` holds those readings, ratios,
load averages, decoder fits and the refused k=3 witness. `scaling.jsonl` holds
the fifth run's complete cell summaries. Of the 84 laws, 70 remain awaited;
fourteen hold. Listed references only fall, including across engine changes.

The generated subject instantiates one Contract component per reply row; each
row owns a counter. Its press, equal reply, one-row reply, all-row reply and
refused action run on both engines. Both subjects must construct; the subjects
table must be empty. The complete matrix contains 104 cells, including refused
turns on both subjects and both engines.

The retained seeds use `Engine` and the same law evaluator: small linear work
that escapes the old adjacent-size rule; one walk over mounted views; accepted
turns that stay flat while refused turns grow; and a walk over all nodes to
publish one. Each fails only its named action or publication law. The quadratic,
empty-publication, ceiling-plus-one and increased-ratio seeds remain, with flat
controls. A linear unchanged reply with a fixed body is refused by the actual
fixed-plus-byte budget; it is not tested against an adjacent-size growth rule.

Shapes this does not contain:
- Windowed lists, scrolling and row rebinding.
- Nested or reordered lists, insertion and deletion.
- Multiple independently edited rows beyond the all-row control.
- Device text, pixels, input latency, transport and platform presentation.
- Other resources, subscriptions, timers, storage and multiple sessions.
