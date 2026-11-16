# Hand reading of the guided and unguided round

One entry per silent failure, and per other failure on tasks 01–06, including repairs.

| Author | Guide | Arm | Task | Seed | Attempt | Cause | What the author did |
|---|---|---|---|---|---|---|---|
| author-1 | full | D | [03](round-programs/author-1-full-D-03-1-1.contract) | 1 | 1 | other | Declares a local fn section to choose the volume band; that section is not supported. |
| author-1 | full | D | [03](round-programs/author-1-full-D-03-1-2.contract) | 1 | 2 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-1 | full | D | [03](round-programs/author-1-full-D-03-2-1.contract) | 2 | 1 | other | Declares a local fn section to choose the volume band; that section is not supported. |
| author-1 | full | D | [03](round-programs/author-1-full-D-03-2-2.contract) | 2 | 2 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-1 | full | D | [03](round-programs/author-1-full-D-03-3-1.contract) | 3 | 1 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-1 | full | E | [03](round-programs/author-1-full-E-03-1-1.contract) | 1 | 1 | other | Declares a local fn section to choose the volume band; that section is not supported. |
| author-1 | full | E | [03](round-programs/author-1-full-E-03-1-2.contract) | 1 | 2 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-1 | full | E | [03](round-programs/author-1-full-E-03-2-1.contract) | 2 | 1 | other | Declares a local fn section to choose the volume band; that section is not supported. |
| author-1 | full | E | [05](round-programs/author-1-full-E-05-2-1.contract) | 2 | 1 | other | Declares a local fn section for the playlist label; that section is not supported. |
| author-1 | full | E | [06](round-programs/author-1-full-E-06-3-1.contract) | 3 | 1 | other | Declares a local fn section for the selected-channel summary; that section is not supported. |
| author-1 | full | S | [01](round-programs/author-1-full-S-01-3-1.contract) | 3 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-1 | full | S | [03](round-programs/author-1-full-S-03-1-1.contract) | 1 | 1 | other | Declares a local fn section for the level label; that section is not supported. |
| author-1 | full | S | [03](round-programs/author-1-full-S-03-2-1.contract) | 2 | 1 | other | Declares a local fn section to choose the volume band; that section is not supported. |
| author-1 | full | S | [03](round-programs/author-1-full-S-03-2-2.contract) | 2 | 2 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-1 | full | S | [03](round-programs/author-1-full-S-03-3-1.contract) | 3 | 1 | other | Declares a local fn section for the level label; that section is not supported. |
| author-1 | full | S | [06](round-programs/author-1-full-S-06-2-1.contract) | 2 | 1 | other | Declares a local fn section for the selected-channel summary; that section is not supported. |
| author-1 | norule | D | [03](round-programs/author-1-norule-D-03-1-1.contract) | 1 | 1 | other | Declares a local fn section to choose the volume band; that section is not supported. |
| author-1 | norule | D | [03](round-programs/author-1-norule-D-03-2-1.contract) | 2 | 1 | other | Declares a local fn section for the level label; that section is not supported. |
| author-1 | norule | D | [03](round-programs/author-1-norule-D-03-3-1.contract) | 3 | 1 | other | Declares a local fn section for the level label; that section is not supported. |
| author-1 | norule | D | [03](round-programs/author-1-norule-D-03-3-2.contract) | 3 | 2 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-1 | norule | D | [04](round-programs/author-1-norule-D-04-3-1.contract) | 3 | 1 | other | Shows Basket $0 at current before any press, where the activity panel must initially be empty. |
| author-1 | norule | D | [05](round-programs/author-1-norule-D-05-2-1.contract) | 2 | 1 | other | Declares a local fn section for the playlist label; that section is not supported. |
| author-1 | norule | D | [06](round-programs/author-1-norule-D-06-3-1.contract) | 3 | 1 | read-after-write | Increments events and then uses events + 1 for the journal, so D records event 2 at the first press; the same program passes under snapshot reads. |
| author-1 | norule | E | [03](round-programs/author-1-norule-E-03-1-1.contract) | 1 | 1 | other | Declares a local fn section to choose the volume band; that section is not supported. |
| author-1 | norule | S | [03](round-programs/author-1-norule-S-03-1-1.contract) | 1 | 1 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-1 | norule | S | [03](round-programs/author-1-norule-S-03-3-1.contract) | 3 | 1 | other | Declares a local fn section to choose the volume band; that section is not supported. |
| author-1 | norule | S | [05](round-programs/author-1-norule-S-05-1-1.contract) | 1 | 1 | other | Declares a local fn section for the playlist label; that section is not supported. |
| author-1 | norule | S | [05](round-programs/author-1-norule-S-05-2-1.contract) | 2 | 1 | other | Declares a local fn section for the playlist label; that section is not supported. |
| author-2 | full | E | [01](round-programs/author-2-full-E-01-1-1.contract) | 1 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-2 | full | E | [01](round-programs/author-2-full-E-01-2-1.contract) | 2 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-2 | full | E | [03](round-programs/author-2-full-E-03-1-1.contract) | 1 | 1 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-2 | full | E | [03](round-programs/author-2-full-E-03-2-1.contract) | 2 | 1 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-2 | full | E | [03](round-programs/author-2-full-E-03-3-1.contract) | 3 | 1 | other | Declares a local fn section for the level label; that section is not supported. |
| author-2 | full | E | [03](round-programs/author-2-full-E-03-3-2.contract) | 3 | 2 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-2 | full | E | [06](round-programs/author-2-full-E-06-2-1.contract) | 2 | 1 | other | Declares a local fn section for the selected-channel label; that section is not supported. |
| author-2 | full | S | [01](round-programs/author-2-full-S-01-3-1.contract) | 3 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action; warned action reads are not reached. |
| author-2 | full | S | [03](round-programs/author-2-full-S-03-1-1.contract) | 1 | 1 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-2 | full | S | [03](round-programs/author-2-full-S-03-2-1.contract) | 2 | 1 | other | Declares a local fn section for the level label; that section is not supported. |
| author-2 | full | S | [03](round-programs/author-2-full-S-03-2-2.contract) | 2 | 2 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-2 | full | S | [03](round-programs/author-2-full-S-03-3-1.contract) | 3 | 1 | other | Declares a local fn section for the level label; that section is not supported. |
| author-2 | full | S | [03](round-programs/author-2-full-S-03-3-2.contract) | 3 | 2 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-2 | full | S | [06](round-programs/author-2-full-S-06-1-1.contract) | 1 | 1 | other | Declares a local fn section for the selected-channel label; that section is not supported. |
| author-2 | norule | D | [03](round-programs/author-2-norule-D-03-1-1.contract) | 1 | 1 | other | Declares a local fn section for the level label; that section is not supported. |
| author-2 | norule | D | [03](round-programs/author-2-norule-D-03-1-2.contract) | 1 | 2 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-2 | norule | D | [03](round-programs/author-2-norule-D-03-2-1.contract) | 2 | 1 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-2 | norule | E | [01](round-programs/author-2-norule-E-01-2-2.contract) | 2 | 2 | other | After repairing a refused build, shows Count 0 at count instead of the required bare 0 before any action. |
| author-2 | norule | E | [01](round-programs/author-2-norule-E-01-3-2.contract) | 3 | 2 | other | After repairing a refused build, shows Count 0 at count instead of the required bare 0 before any action. |
| author-2 | norule | E | [03](round-programs/author-2-norule-E-03-1-2.contract) | 1 | 2 | other | Declares a local fn section for the level label during repair; that section is not supported. |
| author-2 | norule | E | [03](round-programs/author-2-norule-E-03-2-2.contract) | 2 | 2 | other | After repairing a refused build, shows the descriptive level label at level instead of the required bare number 50 before any action. |
| author-2 | norule | E | [05](round-programs/author-2-norule-E-05-3-1.contract) | 3 | 1 | read-after-write | After moving and selecting a song, record reads selectedLabel through the old snapshot; no warning is emitted, so E builds and current remains Nothing selected. |
| author-2 | norule | S | [01](round-programs/author-2-norule-S-01-1-1.contract) | 1 | 1 | read-after-write | Increments count and then reads count for the message, so snapshot reads show Added one, now 0; the journal helper also expects updated derives. |
| author-2 | norule | S | [01](round-programs/author-2-norule-S-01-2-1.contract) | 2 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action; later action reads are not reached. |
| author-2 | norule | S | [01](round-programs/author-2-norule-S-01-3-1.contract) | 3 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action; warned action reads are not reached. |
| author-2 | norule | S | [02](round-programs/author-2-norule-S-02-1-1.contract) | 1 | 1 | read-after-write | Appends the item and then reads items.length for the notice, so snapshot reads announce zero items after the first add. |
| author-2 | norule | S | [02](round-programs/author-2-norule-S-02-2-1.contract) | 2 | 1 | read-after-write | Appends the item and then reads items.length for the notice, so snapshot reads announce zero items after the first add. |
| author-2 | norule | S | [02](round-programs/author-2-norule-S-02-3-1.contract) | 3 | 1 | read-after-write | Appends the item and then binds count from items.length, so snapshot reads announce zero items after the first add. |
| author-2 | norule | S | [03](round-programs/author-2-norule-S-03-2-1.contract) | 2 | 1 | other | Declares a local fn section for the level label; that section is not supported. |
| author-2 | norule | S | [03](round-programs/author-2-norule-S-03-2-2.contract) | 2 | 2 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-2 | norule | S | [03](round-programs/author-2-norule-S-03-3-1.contract) | 3 | 1 | other | Declares a local fn section for the level label; that section is not supported. |
| author-2 | norule | S | [03](round-programs/author-2-norule-S-03-3-2.contract) | 3 | 2 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-2 | norule | S | [04](round-programs/author-2-norule-S-04-1-1.contract) | 1 | 1 | read-after-write | Changes a quantity and then tests total as though the derive sees the new quantity, so the free-delivery crossing is not announced. |
| author-2 | norule | S | [04](round-programs/author-2-norule-S-04-2-1.contract) | 2 | 1 | read-after-write | Changes a quantity and then tests total as though the derive sees the new quantity, so the free-delivery crossing is not announced. |
| author-2 | norule | S | [04](round-programs/author-2-norule-S-04-3-1.contract) | 3 | 1 | read-after-write | Writes a quantity and then computes afterTotal from snapshot quantities, so the free-delivery crossing is not announced. |
| author-2 | norule | S | [05](round-programs/author-2-norule-S-05-1-1.contract) | 1 | 1 | read-after-write | Moves and selects a song, then the record helper reads selectionLabel from the old snapshot, leaving current as Nothing selected. |
| author-2 | norule | S | [05](round-programs/author-2-norule-S-05-2-1.contract) | 2 | 1 | read-after-write | Moves and selects a song, then the record helper reads selectedLabel from the old snapshot, leaving current as Nothing selected. |
| author-2 | norule | S | [05](round-programs/author-2-norule-S-05-3-1.contract) | 3 | 1 | read-after-write | Moves and selects a song, then the record helper reads label from the old snapshot, leaving current as Nothing selected. |
| author-2 | norule | S | [06](round-programs/author-2-norule-S-06-1-1.contract) | 1 | 1 | read-after-write | Toggles a channel and then reads the summary derive for history, so the first history entry remains None. |
| author-2 | norule | S | [06](round-programs/author-2-norule-S-06-2-1.contract) | 2 | 1 | read-after-write | Toggles a channel and then reads the summary derive for history, so the first history entry remains None. |
| author-2 | norule | S | [06](round-programs/author-2-norule-S-06-3-1.contract) | 3 | 1 | read-after-write | Toggles a channel and then reads the summaryLabel derive for history, so the first history entry remains None. |
| author-3 | full | D | [03](round-programs/author-3-full-D-03-2-1.contract) | 2 | 1 | other | Declares a local fn section to choose the volume band; that section is not supported. |
| author-3 | full | E | [03](round-programs/author-3-full-E-03-1-1.contract) | 1 | 1 | other | Declares a local fn section to choose the volume band; that section is not supported. |
| author-3 | full | E | [03](round-programs/author-3-full-E-03-2-1.contract) | 2 | 1 | other | Starts the submitted text with planning prose about the workspace, which does not parse as a Contract program. |
| author-3 | full | E | [05](round-programs/author-3-full-E-05-3-1.contract) | 3 | 1 | other | Declares a local fn section for the playlist indexing helper; that section is not supported. |
| author-3 | full | S | [01](round-programs/author-3-full-S-01-1-1.contract) | 1 | 1 | other | Declares a local fn section for the journal helper; that section is not supported. |
| author-3 | norule | D | [05](round-programs/author-3-norule-D-05-1-1.contract) | 1 | 1 | other | Starts the submitted text with planning prose, which does not parse as a Contract program. |
| author-3 | norule | E | [02](round-programs/author-3-norule-E-02-2-1.contract) | 2 | 1 | other | Starts the submitted text with planning prose, which does not parse as a Contract program. |
| author-3 | norule | E | [06](round-programs/author-3-norule-E-06-3-1.contract) | 3 | 1 | read-after-write | After a toggle, note reads the summary derive through the old snapshot and records None; no warning is emitted, so E builds without refusal. |
| author-3 | norule | S | [01](round-programs/author-3-norule-S-01-3-1.contract) | 3 | 1 | read-after-write | Increments count and then reads count for the message, so snapshot reads show Added one, now 0. |
| author-3 | norule | S | [02](round-programs/author-3-norule-S-02-1-1.contract) | 1 | 1 | read-after-write | Appends the item and then binds count from items.length, so snapshot reads announce zero items after the first add. |
| author-3 | norule | S | [03](round-programs/author-3-norule-S-03-3-1.contract) | 3 | 1 | other | Declares a local fn section for the level label; that section is not supported. |
| author-3 | norule | S | [03](round-programs/author-3-norule-S-03-3-2.contract) | 3 | 2 | read-after-write | Clamps level and then tests level against 100 using the old snapshot, so the Maximum volume warning is absent on reaching the limit. |
| author-3 | norule | S | [04](round-programs/author-3-norule-S-04-1-1.contract) | 1 | 1 | read-after-write | Writes a quantity and recomputes the after total in the note call arguments from snapshot quantities, so crossing free delivery is not announced. |
| author-4 | full | D | [01](round-programs/author-4-full-D-01-1-1.contract) | 1 | 1 | other | Prefixes calls to the record action with other, which is not a statement form. |
| author-4 | full | D | [01](round-programs/author-4-full-D-01-2-1.contract) | 2 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-4 | full | D | [03](round-programs/author-4-full-D-03-3-1.contract) | 3 | 1 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-4 | full | D | [05](round-programs/author-4-full-D-05-1-1.contract) | 1 | 1 | other | Shows Events: 0 at events, where the script requires the bare number 0 before any action. |
| author-4 | full | E | [01](round-programs/author-4-full-E-01-1-1.contract) | 1 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-4 | full | E | [01](round-programs/author-4-full-E-01-2-1.contract) | 2 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-4 | full | E | [01](round-programs/author-4-full-E-01-3-1.contract) | 3 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-4 | full | E | [03](round-programs/author-4-full-E-03-1-1.contract) | 1 | 1 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-4 | full | E | [03](round-programs/author-4-full-E-03-3-1.contract) | 3 | 1 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-4 | full | S | [01](round-programs/author-4-full-S-01-1-1.contract) | 1 | 1 | other | Shows Count 0 at count, where the acceptance script requires the bare number 0. |
| author-4 | full | S | [01](round-programs/author-4-full-S-01-2-1.contract) | 2 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-4 | full | S | [01](round-programs/author-4-full-S-01-3-1.contract) | 3 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-4 | full | S | [03](round-programs/author-4-full-S-03-1-1.contract) | 1 | 1 | other | Declares a local fn section to choose the volume band; that section is not supported. |
| author-4 | full | S | [03](round-programs/author-4-full-S-03-2-1.contract) | 2 | 1 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-4 | full | S | [05](round-programs/author-4-full-S-05-3-1.contract) | 3 | 1 | other | Prefixes activity fields with labels, so events shows Events: 0 instead of the required bare 0 before any action. |
| author-4 | norule | D | [01](round-programs/author-4-norule-D-01-1-1.contract) | 1 | 1 | other | Wraps logPress action calls in other(...), attempting to use an action call as a returned value. |
| author-4 | norule | D | [01](round-programs/author-4-norule-D-01-1-2.contract) | 1 | 2 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-4 | norule | D | [01](round-programs/author-4-norule-D-01-2-1.contract) | 2 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-4 | norule | D | [02](round-programs/author-4-norule-D-02-1-1.contract) | 1 | 1 | other | Wraps record action calls in other(...), attempting to use an action call as a returned value. |
| author-4 | norule | D | [03](round-programs/author-4-norule-D-03-2-1.contract) | 2 | 1 | other | Shows the descriptive level label at level, where the script requires the bare number 50 before any action. |
| author-4 | norule | D | [03](round-programs/author-4-norule-D-03-2-2.contract) | 2 | 2 | other | Leaves the descriptive level label at level after repair, so the initial bare-number check still fails. |
| author-4 | norule | D | [05](round-programs/author-4-norule-D-05-3-1.contract) | 3 | 1 | other | Prefixes activity fields with labels, so events shows Events: 0 instead of the required bare 0 before any action. |
| author-4 | norule | E | [01](round-programs/author-4-norule-E-01-1-1.contract) | 1 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-4 | norule | E | [01](round-programs/author-4-norule-E-01-2-1.contract) | 2 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-4 | norule | E | [03](round-programs/author-4-norule-E-03-2-1.contract) | 2 | 1 | other | Uses testId value for the displayed level, leaving the required level element absent before any action. |
| author-4 | norule | E | [05](round-programs/author-4-norule-E-05-3-1.contract) | 3 | 1 | other | Prefixes record action calls with other, which is not a statement form. |
| author-4 | norule | E | [06](round-programs/author-4-norule-E-06-1-1.contract) | 1 | 1 | other | Declares a local fn section for the selected-channel summary; that section is not supported. |
| author-4 | norule | S | [01](round-programs/author-4-norule-S-01-1-1.contract) | 1 | 1 | other | Prefixes the activity fields with labels, so events shows Events: 0 instead of the required bare 0 before any action. |
| author-4 | norule | S | [01](round-programs/author-4-norule-S-01-2-1.contract) | 2 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-4 | norule | S | [01](round-programs/author-4-norule-S-01-3-1.contract) | 3 | 1 | other | Shows Count 0 at count, where the script requires the bare number 0 before any action. |
| author-4 | norule | S | [02](round-programs/author-4-norule-S-02-2-1.contract) | 2 | 1 | read-after-write | Appends the item and then reads items.length for the notice, so snapshot reads announce zero items after the first add. |
| author-4 | norule | S | [05](round-programs/author-4-norule-S-05-1-1.contract) | 1 | 1 | other | Prefixes the activity fields with labels, so events shows Events: 0 instead of the required bare 0 before any action. |
| author-4 | norule | S | [05](round-programs/author-4-norule-S-05-1-2.contract) | 1 | 2 | other | Repairs the events text but leaves a Previous: prefix where previous must initially be empty. |
| author-4 | norule | S | [06](round-programs/author-4-norule-S-06-1-1.contract) | 1 | 1 | other | Wraps record action calls in other(...), attempting to use an action call as a returned value. |
| author-4 | norule | S | [06](round-programs/author-4-norule-S-06-3-1.contract) | 3 | 1 | read-after-write | Toggles a channel and then logPress recomputes the summary from snapshot state, so the first history entry remains None. |
