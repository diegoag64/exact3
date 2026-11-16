# Reads after writes inside one action

This trial counts the existing actions whose meaning would change if a read
after a write in the same action saw the write (LLP 1172.013 §6 Q9), and asks
whether the rewrite that keeps today's meaning is mechanical. Its reading is
LLP 1177.014. It changes no compiler, runner or semantics code.

Run from the repository root, after `bun install --frozen-lockfile` at the root
and in `semantics/` (the corpus's module programs need the declared local
packages):

```sh
cargo build --release --manifest-path trials/draft-reads/Cargo.toml
trials/draft-reads/target/release/draft-reads scan   > trials/draft-reads/scan.txt
trials/draft-reads/target/release/draft-reads sample > trials/draft-reads/sample.txt
trials/draft-reads/target/release/draft-reads run    > trials/draft-reads/runs.txt
cargo test --release --manifest-path trials/draft-reads/Cargo.toml
```

- `scan` enumerates the population, walks every action and prints the census
  by source and class, the `change` tasks that sequence a second turn, any
  program that names `old`, and the comparison with the compiler's own
  `analyze-read-after-assign` warnings. It writes `flagged.jsonl`: one row per
  action with a flagged read or a recognised workaround. `DRAFT_READS_REFUSED=1`
  lists each refused file on standard error.
- `sample` prints every flagged action and 30 unflagged ones, with their
  findings, for reading against the source. The unflagged 30 are the first by
  FNV-1a hash of their key among actions with at least two statements and an
  assignment.
- `run` rewrites each action that could differ to the draft rule and runs the
  original and the rewrite on the same script, under the existing runner.

The population is every `.contract` program under the directories in
`src/population.rs` (`SOURCES`), collected as the difftest collects its
corpus, and every string literal in `contract/**/*.rs` that holds a whole
program. A program counts when the copied compiler accepts it, or refuses it
only at lowering or by its design file, after its actions have type-checked.
The analysis reads the compiler's own tree: `contract_syntax::parse_source`,
the relative and `exact:content` uses merged, then `contract_syntax::expand_all`.
A lifted action is joined with its authored declaration, so an action counts
once however many instances use it.

`tests/fixtures.rs` holds a whole program per class, positive and negative,
classified through the census's own path, and five seeded faults of the walk
(`analysis::Seed`), each refused by at least one fixture. `tests/rewrite.rs`
checks the rewrite's text, that the comparison sees a difference and invents
none, that the probe shows whether an action ran, and that a read through a
call is refused.

The trial is its own workspace and builds into its own `target/`. Its ceiling
is 2,900 lines of Rust; it is 2,818.
