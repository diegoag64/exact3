# Shell reference scope

The copied runner through the interim is the shipping engine. This crate
keeps the contracts and test cases that still need to be carried to that
boundary. Its scope is closed, and its removal is a separate change (LLP 1177
§8 item 14).

The blocking product generates 110 schedules with 835 checkpoints: 103 schedules
agree with their oracle and seven await the causes below. It covers resource
membership and arguments, queued heads and continuations, reply order and time,
refresh writers, demanded queue bases, refused commits, retained kernel work,
instance lifetimes and accepted write records. This qualifies those schedules.
It does not establish performance or complete branch coverage; the remaining
branches are explicit in `tests/queue-branches.md`.

`Shell::from_plan` refuses timers and sequences, persistent slots, module
bindings, windowed lists, canvas and keyframes. It also refuses invalid plan
bytes, missing selected links, a zero session, a nonpositive or nonfinite
viewport or font, invalid initial state and an invalid router entry. Instance
state is within the generated product. Source-backed construction uses the
request-or-string callback; it cannot carry a structured source failure.

`tests/awaited.json` is the blocking list: an unlisted failure, a passing listed
entry, or a different diagnostic fails acceptance. It matches every field,
occurrence count and diagnostic value. The strict test
`generated_product_waits_for_all_awaited_causes` is ignored while that list is
nonempty; running it explicitly requires all 110 schedules to agree.

- `refresh/assign-last-writer` (A): assignment cancels the last refresh writer without reconciling the resource.
- `refused-drop/refresh=false/recover=false/closed=false` (C): a refused follow-up hides the dropped head behind the pre-drop observation.
- `refused-drop/refresh=true/recover=false/closed=false` (B, C): cancellation escapes two refused turns and their records; the observation hides the drop and failure.
- `refused-drop/refresh=true/recover=true/closed=false` (B): reconciliation cancellation has no turn record even when the final turn accepts.
- `refused-drop/refresh=true/recover=false/closed=true` (B, C): cancellation escapes refusal and the live failure on a closed resource is hidden by the projection.
- `structured/successor=false` (D): the same source failure becomes an ask refusal, losing the mutation failure.
- `structured/successor=true` (D): the same source failure refuses queue advancement instead of continuing to its successor.

The seven entries cover A once, B three times, C three times and D twice;
two entries cover both B and C. A separate hourly obligation in
`tests/awaited-hourly.json` awaits an optional tree/router link boundary. It is
outside the generated product and remains an ignored linking test.
