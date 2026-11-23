# The copied runner behind the explorer's door

`exact-explore-runner` compiles ten Contract counterparts and drives the copied
runner through `exact_model::DoorSubject`. The model supplies a carrier ledger
and proposal witness. App state, request tickets, timer deadlines and execution
refusals are read from the runner. No request leaves the process. All mutable
state belongs to one subject; two subjects share no state or transport.

```sh
cargo test -p exact-explore-runner
cargo run -p exact-explore-runner -- run
cargo run -p exact-explore-runner -- replay case.schedule --host discard
cargo run -p exact-explore-runner -- replay case.schedule --host keep
cargo run -p exact-explore-runner -- known
```

Search and replay default to `--host discard`; `--host keep` models a host
that retains old transport bindings across runner replacement. Each command
prints one JSON verdict. A law failure exits 1; a successful check
exits 0. Invalid input and a replay containing an unavailable transition exit 2.
An unavailable replay reports `verdict: "cannot-take"`, the exact `transition`
and what the runner `lacks`. It is not a law failure. Numeric inputs, sequences
and accumulated scalar state are bounded by 2^52 before replay.

`known` succeeds only when every catalogued failure reproduces under its named
host and its nearest control passes. An interface hazard must additionally pass
its unchanged failing schedule under the discarding host. The source of the
names, classes, hosts, app paths, laws, evidence, schedules and controls is `known.toml`. Every schedule is checked for single-deletion
minimality, with unsupported deletion candidates excluded. Seeds do not alter
a recorded schedule's meaning.

## Driving the subject

| Input or observation | Runner or carrier operation |
|---|---|
| Plan | Compile Contract once per factory; boot a fresh runner per subject |
| Slots 0, 1, 2 | Read numeric `p0`, `p1`, `p2` with `Runner::slot` |
| Revision | Count observable changes to those slots |
| Posted call | Carrier FIFO; draining invokes the compiled action |
| Action 0 | Press the mounted `Sender` button |
| Other actions | `Runner::act` |
| Requests | Read `take_requests`; bind actual numeric tickets to issued work |
| One-shot reply | `fulfill`, followed by `land_then` |
| Ordered carrier without sequence numbers | Unnumbered `fulfill` for ordered transport. A numbered carrier uses the checked subscription door. |
| Numbered mapper message | Deliver through the capability issued by `bind_subscription`, then land the accepted continuation |
| Request drop | Assign the matching mutation slot `none`; verify `holds` is false |
| Timer drop | Set its task's `armed` gate false; verify its deadline disappears |
| Timer issuance | Observe a new `(deadline, serial)` from the task's runner state |
| Timer delivery | Verify that instance still exists, configure payload, then `advance` |
| Counter or timer owner lifetime | Change the mounted sender's gate only when its bound owner changes |
| Request reload | `carry` and `boot_carrying`; discard or retain bindings by host policy |
| End / restore | Replace the runner; apply host policy to bindings; restore only declared store state |
| Refused action | A demanded division-by-zero after staged writes and requests |
| Refused reply | The delivered reply traps a demanded derive; observe the new journal refusal |
| Refused timer | Observe the error returned by `advance` and whether that firing remains |

The sender binds to the first admitted argument owner. Retiring an unrelated
owner does not unmount it. The fixture has one sender; it cannot bind concurrent
independent senders to different owners.

Synchronous admission checks the whole FIFO and final action against occupancy
starting at the runner's pending instances. A cloned witness identifies which
turns execute and commit; each admitted turn occupies its native slot for the
next check. Any collision refuses the entire input before execution. A refused
turn occupies nothing. The timer fixture clears its armed gate on owner
inactivation. The subscription's primary source streams; its secondary source
is a one-shot and updates the same sequence accumulator as the model. When
its owner retires or goes inactive, the fixture cancels the subscription and
removes the sender. A separate one-shot owned by the session can still land.

The runner counts committed mapper messages from zero per ticket. Both a gap
and an earlier sequence return the model's `OutOfOrder` verdict (LLP 1172.000
E16 and LLP 1172.005 E11). The gap verdict returns the original message so the carrier can redeliver it
after its predecessor.
The runner journals a duplicate and drops that delivery, leaving the stream
open. A refused mapper commit returns its cause and spends the binding,
which then reports a consumed delivery (LLP 1172.005 E12). A fresh subscription starts at zero and its capability
cannot be used on another construction, even when their numeric tickets match.

Both primary and secondary replies participate in the refusal derive. A flag
in the carrier alone is never evidence of refusal. A one-shot reply can return
success from `fulfill` after cleanup of its refused commit; new runner journal
entries expose that refusal. A completion whose commit is refused is spent
(LLP 1172.005 E12): the witness consumes it, and a runner that still `holds`
it is shown as leaving it deliverable, which `RefusedCheckpoint` refuses.
Timer consumption checks the deadline and task serial, so a no-op
cannot duplicate timer issuance and a replacement at the same deadline cannot
revive an older instance.

RequestOut is admission to an inert host queue. The carrier holds work behind
the witness's ordering barriers without transmitting it. A missing release or
unpaired runner request fails `replay_checked`; diagnostics cannot merely
accumulate unnoticed. Refused releases fail `RefusedCheckpoint`, other release
mismatches fail `AcceptedEffects`. Missing durable recovery issuance is reported
as the named recovery gap, matched to its exact schedule.

## Transitions this subject cannot take

`try_step` returns `CannotTake` before changing the runner, witness, carrier or
trace. Calling the shared trait directly with an unavailable input fails loudly
with the same transition and reason; its response type cannot express this
result. The CLI and search use the checked entry points.

| Transition | Missing input or representation |
|---|---|
| `suspend`, `resume` | No runner session-suspension input |
| `life … HiddenPaused` | No runner input that pauses the owner's requesting work |
| Other request sender retirement or inactivity | Contract rejects child resources, mutations and tasks; these fixtures have no root action to cancel their requests when the sender leaves |
| Concurrent sender identities | One mounted sender cannot represent several independent requesting owners |
| A second independent task or mutation while its native instance is pending | Native re-arm/send supersedes the old instance; the model fixture asks for independent work |
| Reload with an armed timer | Boot re-arms the carried root task; no UI-generation cancellation input expresses the fixture's transition |
| Reload with a pending durable operation | No native durable capability class preserves that operation across reload |
| `restore-from` | No API imports the model's durable-operation checkpoint |
| `call Press …` in shared law checks | The shared equivalence probe unconditionally invokes unsupported `resume` |

A root mutation reached through a child's callback still belongs to the root.
Unmounting that child does not make the root's reply late. There is therefore
no unmounted-reply finding. Tests compile child resource, mutation and task
probes and check their root-only diagnostic. Cancellation uses the runner's
real cancellation path and passes; cancelled-reply and cancelled-timer are not
findings. Suspension and owner pause require M1's shell, rather than a change
to the copied runner's admission checks.

## Search and findings

The gate-sized search requests bound 2, seed 4660 and 80 seeded steps per app.
`search_checked` uses the shared finite alphabet and `exact_explore::replay`
laws. It enumerates supported edges and reports unavailable transitions
separately, then uses checked replay when shrinking. The shared search functions
cannot filter unavailable inputs because the trait has no admission hook.
The same fixture roots are considered; unsupported roots are named too.
Counter uses its future-state key; other fixtures retain reconstructing
histories because the runner exposes no complete snapshot key.

A failing root is recorded separately in `root_findings` and excluded from the
walk; other roots continue. Search stops at its first edge failure per fixture
and search mode. Every zero-transition exhaustive result has an `empty_reason`.
The Durable recovery root therefore reports its gap and still explores bound 2.
A documented failure remains a failing verdict. The conformance test matches the app,
complete command schedule and law against the catalogue, ignoring only seed.
It permits two exact schedules for the named `durable-operation-recovery` gap.
An unrelated failure with an already catalogued law fails the test.

The original skipped and repeated stream schedules and their controls are
regressions under both host policies. The catalogue has four interface hazards
under the keeping host: two reload ticket aliases, a restored request alias,
and a restored timer-instance alias. Each has a passing nearest control that
delivers current work, and each passes under the discarding host. The
unnumbered one-shot path accepts a bare ticket, and timer delivery matches
deadline and serial, which can repeat after a fresh boot. Qualification
records the observed counts for each host and the longer discarding-host run.

The copied web host behaves as the discarding host: successful replacement
increments its incarnation (`host/web/wasm/boot.js:225`), and fulfillment rejects
a request from an older incarnation before invoking the ABI
(`host/web/glue.js:606-620`). Reload constructs a new host from carried state
(`host/web/src/abi.rs:333-359`); timers are disposed on replacement
(`host/web/wasm/boot.js:231`, `host/web/timer-glue.js:51-58`). Retaining an inert
entry behind that guard is equivalent to discarding its binding for delivery.
The direct `boot_carrying` callers outside this adapter are tests, with no
asynchronous transport forwarded into their replacement runners; they do not
establish a second live host policy. No copied live keeping host was found.

The longer search runs with:

```sh
cargo run -p exact-explore-runner -- run --bound 3 --seed 4660 --steps 1000
```

## Limits of the observations

Owners, queue records, proposals, held intents and request records are
witness-derived. App scalar state, ticket retention, parsing, timer instances
and refusals are runner observations. `RecordReplay` checks the adapter's trace;
it cannot establish a nonexistent native turn-record stream. `FreshEvaluation`
checks fixture proposals and real scalar results, not the private VM read
ledger. `NoopRevision` counts scalar changes, not kernel receipt epochs.
Ordering and transport liveness chiefly test the carrier. Native scheduling,
complete hidden-state rollback, slicing, platform presentation, pre-issuance
effects in arbitrary data modules and storage crash atomicity are unmeasured.
A reply and its immediate `then` are observed together despite being separate
runner commits. Timer payloads are configured because native timers have none.

Declared scalar persistence is real. The copied API has no durable-operation
manifest, logical-operation import or recovery issuance. End/restore measures
that gap without persisting a fake runner image. M1 needs the unavailable
inputs and a typed refusal/diagnostic seam in the shared subject interface.
These tools link only into development checks; apps pay no compiler, explorer
or adapter cost when they do not use them (P9).
