# Confirmed recordings and rollback

A frame belongs to an enqueue tick and either arguments, messages, or one player.
Its events retain their order and target ticks. Its ordinal within the enqueue
tick orders it across all kinds and players. A retransmitted frame is identical when its
canonical bytes match. A different frame with the same key is refused.

Every frame contains `InputEvent`s. Admission and validation use `Sim::input`;
recording, rollback and playback have no event-variant match. The text codec maps
names from the declared input shapes to frame categories. A core variant named
`Message` or `Messages` enters the message category without a replay change.
An otherwise named message variant needs that name added to this mapping.
The core admits message events through the same input boundary.

`Rollback::advance` advances one tick. `receive` accepts a past or present frame;
a past frame restores its pre-tick checkpoint and runs forward again. A frame
for a confirmed tick or a released checkpoint is refused, including duplicates.
`confirm` releases the prefix. `sim` borrows shared state; `deliver` is the output
door. Each call reports deltas of the core's page and byte counters.

A driver holds at most its window's tick slots plus one boundary checkpoint.
The default window is eight. `Rollback::recording` records only on confirmation,
using each tick's retained post-tick state. A full recording window refuses an
advance until confirmation; `into_capsule` requires every tick to be confirmed.
A driver without recording may discard an expired speculative checkpoint.

Outside a driver, start a `Recorder` before queueing new frames and call `observe`
after each confirmed tick. Pending input at start stays in the starting save.
The recorder preserves queue order across kinds, including future-target events.
Observation refuses a different history, skipped ticks and speculation.

Input tracing has one owner. `Recorder::start` acquires a core recording guard;
finishing or dropping the recorder clears the live trace and disables logging.
A simulation without that guard retains no admitted input events. Checkpoints
share the exact log they captured. Restoring replaces that log, retaining only
the current recording's unconsumed prefix. Opaque cursors identify occurrences;
a cursor discarded by restore or consumption returns a refusal to restart at
zero. Observation handles this refusal by reading from the log's beginning.
Confirmation releases consumed input from both the driver and its checkpoints.
The development counter reports event references and canonical enqueue/event
bytes; counting shared snapshots separately is a conservative retention count.

A replay checks the caller's running identity, registration schema, input shapes,
chance id and rate. Events are checked through core admission before playback.
Registration inspection runs neither setup nor capability constructors.
A hash mismatch latches its refusal. A callback panic first replaces the poisoned
simulation by opening its last validated checkpoint, then latches its refusal.
Further stepping, delivery and takeover return the same refusal. Seek clears it
only after opening a validated checkpoint; recorded saves are checked against
their boundary hash and emitted digest before installation.

Backward seeks and successful takeovers create new histories. Their checkpoints
retain undelivered messages and cues: a new `Delivery` receives those once,
including output captured before the new boundary. The old delivery is refused.
`take_over` returns a result because halted playback cannot be taken over.

## Binary and text format

Version 4 starts with `EX3CAP04`. Every part is a little-endian u16 tag, a boolean
required flag, a u32 byte length and that many bytes. An unknown required tag is
refused. Unknown optional parts are preserved byte-for-byte in their position.

| Tags | Facts |
| --- | --- |
| 1–11 | Identity, schema, input shapes, rate, seed, chance id, arguments, start boundary, end boundary, hash interval, checkpoint spacing |
| 12 | Optional starting save, required whenever present |
| 13 | Chain version |
| 20 | Enqueue tick introducing a nonempty frame record or interval boundary |
| 21, 22 | Argument or message events, each with its target tick |
| 23–25 | Boundary world hash, emitted digest and cumulative chain |
| 30 | Optional saved checkpoint; its tick comes from the core save reader |
| 256–511 | Player frame, player id equal to tag minus 256 |
| 255 | End digest, required and last |

Every frame starts with its u64 queue ordinal within the enqueue tick, then its
ordered events. Ordinals are unique across kinds; a kind may recur later in the
tick. Recorders coalesce adjacent events of the same kind/player. Replay and
rollback queue frames by ordinal, including events targeting later ticks.

Input shapes include the canonical shape and enum tag/name tables. Event payloads
use the core's explicit variant and field tags. There is no record for an empty
tick between boundaries, and no intermediate chain is serialized. Chain version
1 folds the previous chain, tick, ordered frame tags/payloads and optional
hash/emitted pair. Its initial value is zero. Decode verifies boundary chains by
folding the implied gaps. The end digest covers every preceding byte, including
unknown optional parts. Equality has the collision limits of the core hash.

Checkpoint saves are off by default. `Recorder::checkpoints_every(N)` opts in;
N must be zero or a multiple of the hash interval. Missing optional saves remain
valid. Playback independently keeps validated checkpoints at 64-tick boundaries.

Text starts with `exact3-capsule-4` and has one line per part. A tick part starts
with its enqueue tick; a frame kind is followed by `#ordinal`; an event starts with `@target:player` and its header name.
Strings escape non-token bytes with `%hh`; `%` is the empty string. Scalars are
written as numbers; byte payloads use `0x` hexadecimal. Nested records and fixed
arrays follow their shapes, sequences carry a count and options use `some` or
`none`. The end line carries the binary end digest. Binary/text round trips keep
exact bytes, including unknown optional parts. Earlier versions are refused.

## Search work

Both search functions take the running identity. `Probe` supplies the tick range,
hash interval, chain version, boundary chain, one-tick fold, save, frames and
cumulative playback/fold counters. Incompatible ranges, intervals or versions
are refused before bisection or save probes.

Search compares starting saves, then bisects boundary chains and folds within
one interval, including a partial final interval. It compares saves immediately
after the first differing tick; equal saves return only the differing frames.
For B boundaries and interval I, there are at most 1 + ceil(log2(B)) boundary
comparisons and 2I ticks folded across both runs. No simulation is used to fold.
Each side replays only the distance from its nearest available checkpoint.
Complete saves every 64 ticks bound playback by 128 ticks across both sides;
without saves, the full distance from the starting or retained checkpoint counts.
Opening inspects metadata and validates input linearly in recorded events;
decoding validates chains across all ticks. Neither is claimed logarithmic.

Acceptance uses 1,000 schedules with two or three peers, three players, delays
through seven ticks, partial confirmation and delivery between speculation and
rollback. Every schedule includes an expired, unconfirmed frame and a confirmed
frame refusal. Confirmed hashes and output match the on-time run after refusals.
Separate recorded schedules measure input retention at 1,000 and 16,000 ticks.

A rollback report's `paused_behind` names the requested frontier when a pause
stops resimulation. The driver returns on a step that makes no tick progress,
retains frames through that frontier, and retries when a resume frame arrives.
