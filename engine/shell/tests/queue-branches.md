# Queue branches exercised by named schedules

`branch_table_is_executed` reads every row. A reached row is a runner probe
recorded by that row's schedule through `trace_queue_branches`, not an inferred outcome.
The negative fixture moves a reached row to a schedule that does not execute it.
Trace storage is the runner's existing optional per-call trace. Ordinary semantic
commit traces exclude branch witnesses; the trace-isolation fixture checks this.

The inventory below retains every original coordination obligation. An inventory
row marked `unreached` has no direct execution witness for all its alternatives;
it is unqualified, even when an aggregate schedule executes part of it.
`unreached` rows make no coverage claim. Probes establish their named arm only;
they do not establish every predicate inside a function or every feature it calls.
The earlier aggregate line-coverage reading is not a branch witness.

| Branch | Schedule | Meaning |
|---|---|---|
| `next/pop` | `heads/own-release` | Executed branch probe. |
| `arm/head` | `heads/own-release` | Executed branch probe. |
| `ask/later` | `heads/own-release` | Executed branch probe. |
| `ask/error` | `failed-ask/timed/successor=true/open=true` | Executed branch probe. |
| `ask/structured-failure` | `structured/successor=false` | Executed branch probe. |
| `next/drop-ask-error` | `failed-ask/timed/successor=true/open=true` | Executed branch probe. |
| `next/recommit` | `failed-ask/timed/successor=false/open=false` | Executed branch probe. |
| `next/stall` | `stall/non-slot/derive=false` | Executed branch probe. |
| `arm/stall-changed` | `stall/non-slot/derive=false` | Executed branch probe. |
| `advance/head` | `heads/own-release` | Executed branch probe. |
| `advance/then` | `heads/own-release` | Executed branch probe. |
| `advance/head-before-then` | `heads/two-then` | Executed branch probe. |
| `advance/tie-then` | `heads/tie` | Executed branch probe. |
| `unreached/0` | unreached | run_next: waiting front has origin / missing front uses defaults |
| `unreached/1` | unreached | run_next: next_inner Ok / Err |
| `unreached/2` | unreached | run_next: result Ok skips refusal handling / Err enters it |
| `unreached/3` | unreached | run_next: refusal newly poisons runner |
| `unreached/4` | unreached | run_next: ask refusal drops restored head |
| `unreached/5` | unreached | run_next: other refusal retains head and records stall |
| `unreached/6` | unreached | run_next: last waiter clears pending |
| `unreached/7` | unreached | run_next: successor keeps pending |
| `unreached/8` | unreached | run_next: ended write was shown / no shown write |
| `unreached/9` | unreached | run_next: pending flipped or shown write causes recommit / neither |
| `unreached/10` | unreached | run_next: follow-up recommit accepts / refuses |
| `unreached/11` | unreached | run_next: returns ended result / original result |
| `unreached/12` | unreached | arm_next: empty mutation loop / nonempty loop |
| `unreached/13` | unreached | arm_next: refused commit cannot clear stall / standing commit can |
| `unreached/14` | unreached | arm_next: no stall / stall whose basis unchanged / basis changed |
| `unreached/15` | unreached | arm_next: data globally ready |
| `unreached/16` | unreached | arm_next: data not globally ready, absent front |
| `unreached/17` | unreached | arm_next: data not ready, runner-owned source |
| `unreached/18` | unreached | arm_next: data not ready, individually ready source |
| `unreached/19` | unreached | arm_next: data not ready, source also not ready |
| `unreached/20` | unreached | arm_next: waiting and idle and ready arms head / no waiting skips |
| `unreached/21` | unreached | arm_next: waiting but request in flight skips |
| `unreached/22` | unreached | arm_next: waiting but continuation armed skips |
| `unreached/23` | unreached | arm_next: waiting but next already armed skips |
| `unreached/24` | unreached | arm_next: waiting but stalled skips |
| `unreached/25` | unreached | idle: request, then, next, stall blockers / all absent |
| `unreached/26` | unreached | asks_now: idle and nobody waiting / earlier waiter / busy |
| `unreached/27` | unreached | wait_turn: below queue bound / queue full |
| `unreached/28` | unreached | due_next: no due head / one head / multiple by arrival / equal-time by index |
| `unreached/29` | unreached | QueueBasis::changed_from: slots unchanged / changed |
| `unreached/30` | unreached | QueueBasis::changed_from: derive-only change with equal slots |
| `unreached/31` | unreached | QueueBasis::changed_from: resource-only change with equal slots and derives |
| `unreached/32` | unreached | next_inner: poisoned guard |
| `unreached/33` | unreached | next_inner: no waiting head, update only |
| `unreached/34` | unreached | next_inner: pop head |
| `unreached/35` | unreached | next_inner: Asked::Now, assign slot and mark landed |
| `unreached/36` | unreached | next_inner: Asked::Later, stage request |
| `unreached/37` | unreached | next_inner: Asked::Failed, no request |
| `unreached/38` | unreached | next_inner: ask Err |
| `unreached/39` | unreached | next_inner: later request sets pending / no later request |
| `unreached/40` | unreached | next_inner: synchronous landing refreshes declared resources |
| `unreached/41` | unreached | next_inner: router/settle/gate chain accepts / refuses |
| `unreached/42` | unreached | next_inner: refused chain discards a Later request |
| `unreached/43` | unreached | next_inner: refused chain with no Later request |
| `unreached/44` | unreached | next_inner: enqueue Later / no enqueue after synchronous answer |
| `unreached/45` | unreached | next_inner: update accepts / update itself refuses after settlement and gate accept |
| `unreached/46` | unreached | accept_write: target is mutation / target is not mutation |
| `unreached/47` | unreached | accept_write: no refreshes returns None / refreshes records write |
| `unreached/48` | unreached | accept_write: Target::Sent send number on a refreshed parallel write |
| `unreached/49` | unreached | accept_write: ordinary mutation send number zero |
| `unreached/50` | unreached | accept_write: refreshed newest mutation ends older writes |
| `unreached/51` | unreached | accept_write: refreshed queue leaves older writes |
| `unreached/52` | unreached | end_waiting: no write / write reaches end_write |
| `unreached/53` | unreached | end_write: absent pending record / matching record removed |
| `unreached/54` | unreached | reconcile_after: no declared refresh / refreshed resource still has another pending write / no other write |
| `unreached/55` | unreached | owe: resource already owed / first owing |
| `unreached/56` | unreached | arm_then: no landed mutation / landed mutation |
| `unreached/57` | unreached | arm_then: stood and then declared arms / no then declared / refused continuation does not arm |
| `unreached/58` | unreached | conclude: accepted result / recoverably refused result / newly poisoned result |
| `unreached/59` | unreached | conclude: refused store retained independent changes |
| `unreached/60` | unreached | conclude: restore published settlement / no published settlement |
| `unreached/61` | unreached | conclude: drain refused unsent records / none |
| `unreached/62` | unreached | conclude: module reply reader Some / None |
| `unreached/63` | unreached | conclude: refused-unsent target has a mutation / does not |
| `unreached/64` | unreached | conclude: published restore drains requests / has no request tail |
| `unreached/65` | unreached | conclude: restore queue checkpoint before dropping/stalling head |
| `unreached/66` | unreached | commit_again: poisoned guard / normal settlement |
| `unreached/67` | unreached | commit_again: settle/gate/update accepts / refuses |
| `unreached/68` | unreached | commit_again: refused with reconciling reads gives up and recurses / ordinary result returned |
| `unreached/69` | unreached | advance_within: no held input / run held input |
| `unreached/70` | unreached | advance_within: held input error, request stop, apply yield, change due, recursive tail |
| `unreached/71` | unreached | advance_due: poisoned guard |
| `unreached/72` | unreached | advance_due: no unseen wake / wake stops timers |
| `unreached/73` | unreached | advance_due: no wake deadline / expires a deadline and recurses |
| `unreached/74` | unreached | advance_due: error returns before wake stepping / successful wake step |
| `unreached/75` | unreached | advance_due: request stop or apply yield |
| `unreached/76` | unreached | advance_due: wake expiry error / expiry receipt before change action |
| `unreached/77` | unreached | advance_steps: nonfinite cutoff |
| `unreached/78` | unreached | advance_steps: seek cutoff goes backwards |
| `unreached/79` | unreached | advance_steps: cutoff exceeds MAX_CLOCK_MS |
| `unreached/80` | unreached | advance_steps: finite cutoff in range |
| `unreached/81` | unreached | advance_steps: live clock / seek clock |
| `unreached/82` | unreached | advance_steps: presenting frame exclusion / virtual frames eligible |
| `unreached/83` | unreached | advance_steps: untraced configuration moved / unchanged |
| `unreached/84` | unreached | advance_steps: timer selector includes elapsed timers / only change timers |
| `unreached/85` | unreached | advance_steps: ordinary, change, frame, or wait-kind timer candidates and ties |
| `unreached/86` | unreached | advance_steps: transport wake candidate / absent |
| `unreached/87` | unreached | advance_steps: data-answer timer candidate / absent |
| `unreached/88` | unreached | advance_steps: transport end before timer / absent |
| `unreached/89` | unreached | advance_steps: reask candidate / absent |
| `unreached/90` | unreached | advance_steps: hold deadline orders reask / absent |
| `unreached/91` | unreached | advance_steps: timers chooses earliest reask / land chooses available reask |
| `unreached/92` | unreached | advance_steps: then candidate absent / due |
| `unreached/93` | unreached | advance_steps: then candidates by time / index tie |
| `unreached/94` | unreached | advance_steps: transport or MIDI answer candidate |
| `unreached/95` | unreached | advance_steps: queue head earlier than then / then earlier than head / tie favors then |
| `unreached/96` | unreached | advance_steps: queue heads by time / index tie |
| `unreached/97` | unreached | advance_steps: no queue head eligible |
| `unreached/98` | unreached | advance_steps: process work candidate, first or later unspent |
| `unreached/99` | unreached | advance_steps: process work stops until-request / continues |
| `unreached/100` | unreached | advance_steps: answer limit, transport/MIDI choice, Ok/Err, until-request stop/continue |
| `unreached/101` | unreached | advance_steps: queue limit reached / below limit |
| `unreached/102` | unreached | advance_steps: queue commit Ok / Err stops advance |
| `unreached/103` | unreached | advance_steps: queue until-request stop / continue |
| `unreached/104` | unreached | advance_steps: then limit reached / below limit |
| `unreached/105` | unreached | advance_steps: then commit Ok / Err stops advance |
| `unreached/106` | unreached | advance_steps: then until-request stop / continue |
| `unreached/107` | unreached | advance_steps: reorder timeout present, Ok/Err |
| `unreached/108` | unreached | advance_steps: reask limit reached/below, Ok/Err, until-request stop/continue |
| `unreached/109` | unreached | advance_steps: transport end with/without ended action, live/seek, limit, Ok/Err, until-request |
| `unreached/110` | unreached | advance_steps: data-answer timer, live/seek, release stop/continue |
| `unreached/111` | unreached | advance_steps: no timer and wake exists / neither exists breaks loop |
| `unreached/112` | unreached | advance_steps: authored timer present |
| `unreached/113` | unreached | advance_steps: change timer yields preceding receipts |
| `unreached/114` | unreached | advance_steps: authored timer fire limit |
| `unreached/115` | unreached | advance_steps: fire timer live/seek, Ok/Err |
| `unreached/116` | unreached | advance_steps: change timer yields its receipt |
| `unreached/117` | unreached | advance_steps: timer until-request stop/continue |
| `unreached/118` | unreached | advance_steps: final live clock max / seek clock sets landed |
| `unreached/119` | unreached | advance_steps: live-time deadline present, tick None/Some/Err |
| `unreached/120` | unreached | advance_steps: no request stop reaches presence / request stop skips it |
| `unreached/121` | unreached | advance_steps: presence tick returns no receipt / receipt / Err |
| `unreached/122` | unreached | advance_steps: presence arms request and stops |
| `unreached/123` | unreached | advance_steps: poll eligible / skipped by request stop |
| `unreached/124` | unreached | advance_steps: poll returns empty / receipts / Err |
| `unreached/125` | unreached | advance_steps: nonempty receipts logged / empty receipts |
| `unreached/126` | unreached | advance_steps: text-axis tick None / Some / Err |
| `unreached/127` | unreached | scheduled: live instant inherited / seek instant absent |
| `unreached/128` | unreached | land_then: calls advance with until_request=false, timers=false |
| `unreached/129` | unreached | land_then_first: no due work, earlier timer, eligible then/queue |
| `unreached/130` | unreached | finite typed arguments / bad send arguments |
| `unreached/131` | unreached | activity source / native module source |
| `unreached/132` | unreached | declared fetch / external source binding |
| `unreached/133` | unreached | structured DataError::Failed / other data error |
| `unreached/134` | unreached | Now conforming / Now shape failure |
| `unreached/135` | unreached | synchronous socket staging success/failure |
| `unreached/136` | unreached | Later with staged sockets / ordinary Later |
