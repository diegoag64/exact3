# Step 13's round: Contract against the bounded TSX-like surface

LLP 1172.013 step 13, run once on the six tasks of this directory. The
tables under Results are printed from `results.json` by
`python3 run_step13.py --summarize results.json`; the totals quoted under
Decision are sums over the same trials.

## Decision

Both surfaces passed every graded whole feature: 18 of 18 trials each, 6 of
6 in every repeat, a spread of zero and a difference of zero. The TSX-like
surface does not win on whole features beyond the round's spread, so
**Contract stays the one primary surface.** The bounded TSX-like surface
stays a trial and is not maintained.

The round does not separate the surfaces on grades: both reached the
ceiling. The secondary measures lean slightly to the TSX-like spelling, by
at most two trials of 18 on any rate: compiled on the first attempt 11 of 18
against 9 of 18, mean repair steps 0.50 against 0.78, 27 compile attempts
against 32, and 316 s against 392 s of trial wall in total; Contract's
programs are smaller (21,148 bytes against 26,789 in total). Diagnostics
met are even (16 against 15).

## Protocol

- **Trials.** Six tasks, two surfaces, three independent repeats: 36
  trials, interleaved by repeat so neither surface runs at another hour.
- **The author.** One fixed model at medium effort, the same for every
  trial, called with no tools, no settings, no project instructions and no
  session history, in an empty temporary directory. Each attempt is a fresh
  call. It sees only the starter guide of its surface (`guides/`), the
  task's `spec.md`, for `05-debugging` the program that spec says it is
  given (`seed_broken.<surface>`), and on a repair its previous program and
  the diagnostics `surface_compare check` printed for it. It never sees a
  reference, an acceptance script, the server's answers, the effects or
  another seed.
- **Prompt.** The system prompt and the templates are recorded verbatim
  in `results.json` (`system_prompt`, `prompt_template`,
  `repair_template`, and for `05-debugging`, whose turns carry the given
  program in a `<given>` section, `prompt_template_given` and
  `repair_template_given`); they differ between surfaces only in the
  guide. `{diagnostics}` stands for the refusal as a JSON array, every
  diagnostic whole (id, line, column, message).
- **Attempts.** At most five; the first the compiler accepts ends the
  loop. `repair_steps` is attempts less one.
- **Grade.** `surface_compare grade` (`grade::grade_candidate`) on the
  last candidate: compiled, behaviour (every test of
  `accept.test.contract` with `answers.json` and `effects.json`),
  structure (`structure.rs`), and passed when all three hold.
- **Rule.** Step 13's, verbatim: Contract stays unless the TSX-like
  surface wins on whole features beyond the round's spread, that is,
  unless its mean passes per repeat exceed Contract's by more than the
  largest range of either surface's passes across repeats. The paired
  bootstrap interval over tasks is printed beside it and decides nothing.
  A record without each of the 36 cells exactly once is `incomplete` and
  decides nothing; `results.json`'s `summary` holds the numbers and the
  verdict, computed from its trials.

## Results

| | Contract | TSX-like |
|---|---|---|
| Passed (graded whole feature) | 18/18 | 18/18 |
| Compiled within the cap | 18/18 | 18/18 |
| Behaviour passed | 18/18 | 18/18 |
| Compiled on the first attempt | 9/18 | 11/18 |
| Repair steps, mean / median / max | 0.78 / 0.5 / 2 | 0.50 / 0.0 / 2 |
| Diagnostics met, total | 15 | 16 |
| Wall per trial, median s | 16.6 | 16.2 |
| Program bytes, median | 1,165 | 1,493.5 |

| Repeat | 1 | 2 | 3 | range |
|---|---|---|---|---|
| contract passes of 6 | 6 | 6 | 6 | 0 |
| tsx passes of 6 | 6 | 6 | 6 | 0 |

| Task | Contract passed | TSX-like passed | Contract attempts | TSX-like attempts |
|---|---|---|---|---|
| 01-forms | 3/3 | 3/3 | 3, 3, 3 | 1, 1, 1 |
| 02-async-failure | 3/3 | 3/3 | 1, 1, 1 | 2, 1, 1 |
| 03-navigation | 3/3 | 3/3 | 2, 3, 3 | 3, 3, 2 |
| 04-reuse | 3/3 | 3/3 | 2, 2, 2 | 2, 2, 2 |
| 05-debugging | 3/3 | 3/3 | 1, 1, 1 | 1, 1, 1 |
| 06-native-integration | 3/3 | 3/3 | 1, 1, 1 | 1, 1, 1 |

| Diagnostic id | Contract | TSX-like |
|---|---|---|
| `lower-attr-type` | 0 | 9 |
| `syntax-expected` | 7 | 0 |
| `type-operand` | 4 | 0 |
| `type-branches` | 0 | 3 |
| `type-unknown` | 3 | 0 |
| `tsx-refused` | 0 | 2 |
| `analyze-read-after-assign` | 0 | 1 |
| `syntax-refused-idiom` | 1 | 0 |
| `type-refused-idiom` | 0 | 1 |

| Failed trial | Reason (first) |
|---|---|

Mean passes per repeat: Contract 6.00, TSX-like 6.00; TSX-like minus Contract +0.00 against a spread of 0. Tasks won: Contract 0, TSX-like 0, tied 6. Pass-rate difference (TSX-like minus Contract), paired bootstrap over tasks, 95 %, descriptive only: [+0.000, +0.000].

TSX-like wins beyond the round's spread: no.

The TSX-like surface's recurring walls are `lower-attr-type` (an
attribute value the lowering refuses), three per trial on `04-reuse`,
each trial repaired in one step, and `type-branches`, once in each of the
three `03-navigation` trials. Contract's are `syntax-expected` (seven, on
`01-forms`, `03-navigation` and `04-reuse`), `type-operand` on
`03-navigation` and `type-unknown` on `01-forms`. Navigation costs both
surfaces one or two repairs in every repeat.

For each trial, `results.json` holds each attempt's diagnostic ids and
their count, its model time and output tokens, and the final candidate's
whole source. This round's attempts did not record the diagnostics' prose
or positions, though the author saw them whole; the driver now records
each attempt's diagnostics whole (`attempts[].diagnostics`) for any later
run.

## A task defect found and repaired during the round

In the first run, `04-reuse` failed in all six trials, both surfaces, for
one reason only: the grader requires the accessible labels `About Adults`,
`About Children` and `About Rooms` on the `?` buttons, which `spec.md` did
not state (every author wrote `Help for <label>`). Every other check of
those trials passed. The spec now states the label, a test
(`every_label_the_grader_requires_is_stated_in_the_spec`) refuses a spec
that leaves out a label the grader requires, and the six `04-reuse` trials
were run again under the same protocol. The first run's six are kept in
`results.json` under `superseded`. The defect fell on both surfaces alike;
with it, the round read 15 of 18 against 15 of 18, and the decision is the
same.

## Limits

Entry condition: LLP 1209.009 D2, as amended, runs step 13 after LLP 1191
S0, S4a and S5b (with S5a and S5c). S4b, component-owned resources and
mutations, had not landed and is not part of it: none of the six tasks has
a component own a resource or mutation, and both surfaces reached 18 of 18
without it.

One model, one effort, three repeats. Six tasks at this size do not
discriminate between the surfaces on grades: the round settles that the
TSX-like spelling does not win beyond the spread, not that the two are
equal on larger features.

## Reproduce

```sh
python3 run_step13.py --cli <agent cli> --model <model id> --label "<public label>" --out results.json
python3 run_step13.py --summarize results.json
```
