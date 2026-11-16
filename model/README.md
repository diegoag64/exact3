# The executable door contract

Pure, session-owned Rust implementing LLP 1177 §2 and LLP 1172.005 E11–E12.
There is no I/O, clock, thread, randomness, unsafe code or runtime dependency.
App dispatch and laws are parameters. Sparse state slots have the declared
value zero when absent; the supplied apps declare all their slots initially.
Reads are recorded through a ledger. A proposal reads the committed snapshot,
including when one write follows another in the same action.

An owner identity is its allocated id, parent, kind and key. Recreating a live
key reuses its identity; recreating a retired key allocates a new identity.
Retirement is final, including across every later ancestor lifecycle change.
Retiring or deactivating a parent cancels descendant UI capabilities, held
intents and queued calls. Hidden-kept work can complete; hidden-paused work
and queued calls remain held in order until the owner is active again. Durable work is explicitly owned by the session, never by a row.
Capabilities are private values minted at effect release. Transport tickets
only select capabilities already issued; they cannot manufacture one.
The transport exposes constructible CapabilityInfo metadata; it carries no
authority. Only the engine's issued-capability lookup returns a Capability.

The door checks session, UI generation, end/suspension, owner, capability
and protocol, in that order. A refusal at the door consumes nothing: after
suspension or pause the carrier retains the completion and redelivers after
resume. A completion the door admitted whose commit is then refused (the
refuse flag, an app refusal, an effect's owner refused) is spent: its
capability is consumed, a subscription's included, its transport finishes, and
its request's outcome is `refused <cause>`. A second delivery is `Consumed`.
State and the turn's own effects are as before; work an earlier commit held
behind the finished transport is released.
The next-commit refusal flag is consumed by the attempted commit. Posted calls
use an eight-entry FIFO and refuse overload with a drain instruction.
A synchronous member drains earlier runnable posted input in FIFO order before
its own turn. Its record contains every drained turn. If an earlier owner is
paused, the member joins the FIFO behind it; it runs after reactivation.
Posted and synchronous presses have the same settled result with earlier input.
Suspension retains synchronous input until resume. The eight-entry admission
limit applies only to posted input; a synchronous member drains a full runnable
queue. If suspension or a paused head prevents draining, it is retained after
the prefix even when that prefix fills the posted queue. Equivalence retries a
posted press refused by overload after draining, as QueueFull's repair directs.

Ordering constrains issuance: a pending earlier send holds subsequent reads and
sends on its key inside the engine. Held intents have logical request records
but no capability or transport ticket until released. Each accepted intent is
held or released exactly once. Reload cancels held UI intents from the old plan.
Transport status is separate from continuation authority: a stale or cancelled
completion closes its transport and clears ordering barriers without invoking
its handler. It may release previously accepted held intents. Drop does the
same bookkeeping and records an unknown outcome. Terminal outcomes never change.
Delivery and drop use one ticket-verdict function. A superseded attempt is
cancelled; only a consumed attempt reports Consumed. Session and lifecycle
refusals precede protocol status for both commands. Session end clears every
UI ticket's transport bookkeeping, including tickets already cancelled.
Reload records the logical operation ids of cancelled held UI intents.

Durable recovery preserves only app-declared state keys and logical request
records. An idempotent operation reissues with the same operation id and a new
session capability; a nonrecoverable pending operation becomes unknown.
All superseded attempts are cancelled before one recovery attempt is issued per
pending logical operation. Held durable intents survive destruction and retain
their ordering constraints. An acknowledged operation is never reissued. This abstracts process death at
the door; storage crash atomicity and external idempotency are not proved here.
The consuming into_durable/from_durable API destroys the old session value and
restores only declared state slots, durable request records and durable work
identities, with identity counters. The schedule's end/restore commands use that
same durable world while retaining old carrier metadata for stale-delivery tests.
The host supplies disjoint session namespaces; restoration advances a namespace.
Finite integer identities and arithmetic must remain within their type bounds.

## Version 2 text

All formats are UTF-8, canonical decimal integers, LF terminated, with no
implicit timestamps. Unknown versions, tags, truncated fields and trailing
fields are refused. Inputs are external nondeterminism; replay creates an
isolated model and never transmits effects.

* Schedule: header `exact-schedule 2 <scenario:u16> <seed:u64>`, followed by
  one command per line. Scenario numbers are Fixture's declaration order.
  Commands are `call <post|Boot|PlanSwap|Resize|Agent|Press> <owner> <action>`,
  `deliver <ticket> <sequence> <value i64|failed u16>`, `drop <ticket>`,
  `foreign <session> <ticket> <sequence> <value i64|failed u16>`,
  `retire <owner>`, `life <owner> <Life>`,
  `create <parent> <OwnerKind> <key>`, or the single words `drain`, `delay`,
  `suspend`, `resume`, `reload`, `refuse`, `end`, `restore`.
  `restore-from <checkpoint-hex>` starts replay from a declared durable world.
  A foreign input records rejected authority; it can never dispatch work.
* Trace: header `exact-trace 2`, then eight TAB-separated fields per input:
  contiguous index from zero; command; read key/value pairs in key order;
  proposal; verdict tag; released ticket count and ticket list in release order;
  waited turns; cancelled operation count and operation ids. The waited field
  is `-` when empty, otherwise lowercase hex of a
  complete version 2 trace of the drained turns. Nested indexes start at zero;
  their containing input index identifies the causal input. Response.waited
  carries the corresponding owned observations for adapter conformance checks.
  A zero count explicitly encodes an empty release list without trailing tabs.
  The proposal is a write count followed by writes
  `key value file start end`, then an intent count followed by intents
  `owner kind handler ordering key file start end`. Kinds are `one`, `stream`,
  `recover`, `unknown`; orderings are `independent 0`, `read key`, `send key`.
  Source coordinates use a source-table file id and a half-open byte range.
  A record with no reads retains its empty read field.
  Door refusals and control inputs have records but run no app turn.
  Cancellation ids are logical requests whose held UI intents the reload
  cancels, in operation order; zero explicitly encodes no cancellations.
  Restore-from lists adopted checkpoint tickets before newly issued tickets
  in `released`. Adoption makes their causal links local to the new trace;
  it neither mints authority nor transmits the old work again.
* Requests: header `exact-requests 2`, one logical request per line:
  `operation issued-turn file start end ticket-count tickets...
  completion-count completions... outcome`. Each completion has the delivery
  sequence/answer form above. Outcome is `pending`, `unknown`,
  `landed 0 <answer>` or `refused <verdict>`. Recovery appends a ticket to the same request record.
  A held request has zero tickets until issue. issued-turn names the containing
  causal input that released the latest ticket, including a release in that
  input's wait chain. Each new attempt updates it. Restore-from adopts existing
  requests into its own index, including terminal requests, and lists their
  checkpoint tickets as adopted releases. A held request without tickets names
  its accepting input until its first release. Historical tickets remain in
  the request but do not change the latest attempt's issuing-turn link.
* Durable checkpoint: lowercase hex of five LF-separated rows, whose last row
  may be empty. Row 1 is `exact-durable 2 session next-ticket next-operation`;
  row 2 contains kept state key/value pairs in key order; row 3 is hex of
  capability rows; row 4 is hex of the version 2 request text; row 5 is hex of
  held-intent rows. Capability rows are `ticket session generation operation
  status next transport-pending proposal`; status is `pending`, `consumed` or
  `cancelled`, next is zero outside pending, and transport-pending is 0 or 1.
  The proposal contains exactly one effect and no writes. Held rows are
  `operation proposal` with the same one-effect encoding. Capability rows are
  in ticket order, held rows in operation order. A restore-from command installs
  this world before recovery, so its record needs no earlier session history.

Mutation, restoration, synchronous-wait and held-cancellation goldens fix the encodings. The explorer uses the same
owned-value DoorSubject interface for the model and future process adapters.
It enumerates a declared finite test domain, not an abstraction proof of all
Contract programs. Demand evaluation's contract here is the explicit read set
and equality to fresh proposal evaluation; no dependency-graph cache, scheduler,
layout engine or Contract interpreter is implemented.
