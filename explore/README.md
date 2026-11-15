# The hostless explorer

The explorer targets owned values through `DoorSubject`. It needs no device,
server or app interpreter. A fresh subject factory also works across a process
boundary: exploration reconstructs subjects from schedules rather than cloning
or borrowing an implementation's state.

`cargo run -p exact-explore -- model` enumerates the finite fixture domains at
bound 3 after each fixture's recorded prelude, then runs 80 transitions per
fixture with seed 4660. Every outgoing edge is checked even when its destination
was visited. Fixed FNV-1a hashes select ordered buckets that retain exact state
bytes, so a hash collision cannot suppress a state. This is exhaustive within
the declared alphabet and bound, not a proof of arbitrary app data.

The alphabet includes posted calls and drains, delay, drop, failure 503,
duplicate and reordered deliveries, retirement, hidden/paused/inactive owners,
suspension, reload, commit refusal and end/restore. Answers are -1 and 1;
subscription sequences are 0, 1 and 2. All issued tickets remain available.
Independent reads may reorder; a read cannot pass an earlier send for its key,
and sends for a key cannot overtake one another. Conflicting intents are held
before issuance; the alphabet can deliver only work that escaped to transport.
Stale transport finishes without running its continuation and unblocks held work. Request/store crash protocols are outside this domain.

The random sequence is fixed xorshift64*, selecting by remainder from the
ordered alphabet. Seed zero maps to the fixed nonzero constant in the source.
Failure schedules include the setup, scenario and seed and are shrunk until
no single command can be deleted while preserving the failing law (1-minimal).
`cargo run -p exact-explore -- replay <file>` checks the complete schedule
exactly, including record replay in a fresh isolated subject.

`cargo run -p exact-explore -- mutants` runs the model's test-only fault
compilation. The model unit tests include the same explorer source so faults
need no production flag, Cargo feature or runtime dependency. Output is
captured; this operation emits one JSON verdict with all minimal schedules.
Every mutant must fail within bound 3 after its fixture prelude. The prelude
is checked too and cannot be accepted as a valid initial world.

The deeper hourly command is
`cargo run --release -p exact-explore -- model --bound 5 --seed 4660 --steps 1000`.
No time bound, state budget or random sampling is silently substituted for the
requested exhaustive bound. Gate timings are measured outside the pure model.

Commands print one JSON object. Exit 0 means the requested finite checks passed;
1 means a law failed; 2 means invalid input or an execution error. Verdicts
include the test-domain scope, requested/reached bound, states and transitions.

The gate explores bound 3 separately from each checked fixture root. The durable
fixture adds a root after end/restore/end and one from a serialized checkpoint;
the ordered durable fixture adds a root with an issued send and a held read at
end; the mutation fixture adds a root with a stale send and a new held read.
Failure schedules include their whole root, which shrinking can delete.
Ancestor lifecycle permutations, including changes after retirement, are split
across the counter and timer fixtures; the other fixtures retain argument
lifecycle changes and visit retirement. This is an explicit partition of finite
test domains, not a claim that omitted cross-products are equivalent. Seeded
runs use the same ordered alphabet and retain old attempts after every restore.
Counter adds a full-queue root and noncommuting decimal-append actions. Its
alphabet includes two writes that restore the committed value. Press equivalence
settles suspended and paused states and retries overloaded posted input after
draining; synchronous input may never return QueueFull. No suspended state is
skipped. Transport liveness is an invariant at every explored boundary.

The laws inspect queued calls, held intents and issued work separately. Expected
commit verdicts come from admission, app evaluation and the scheduled refusal,
so a subject that refuses all commits fails. The effect law conserves accepted
intents across held work and the append-only release ledger. Cancellation is
checked only on the affected subtree; paused work elsewhere remains pending.
Record replay decodes inputs from the trace text, runs those inputs on a fresh
subject and compares trace bytes and final observations. It runs on every edge,
including deduplicated destinations, and failures use the same shrinker.
Every request's latest ticket must appear in its named issuing input or wait
chain. Reload must record exactly its cancelled held UI operations.
The record replays checkpoints and nested waited turns byte for byte in version 2.
There are ten fixture apps and 45 test-only mutants; every counterexample is
replayed and checked for single-command deletion minimality.
