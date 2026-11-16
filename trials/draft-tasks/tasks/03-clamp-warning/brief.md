Build a volume control.

- `level` shows the volume, a whole number from 0 to 100. It starts at 50.
- Button `up` raises it by 15 and button `down` lowers it by 15, but it never
  goes above 100 or below 0.
- `warning` reads `Maximum volume` when a press of `up` leaves the level at
  100, `Muted` when a press of `down` leaves it at 0, and is empty after any
  other press. It is empty at first.

Add an activity panel that records a press of `up` and `down`,
even when it leaves the value unchanged. Other controls do not record an event.
The value label is `Level N, BAND`, where BAND is `muted` at 0, `maximum` at 100, and `normal` otherwise; it starts as `Level 50, normal`. Show `events` (0 at first), `previous` and `current` (empty at
first), and `journal` (empty at first). After a recorded press, increment
`events`, set `previous` to the label before the press and `current` to the
label after it, and append `N: BEFORE -> AFTER` to `journal`. Join the entries
with ` | `. Keep these records when another control clears another history.
The panel must agree with the list, message, selection or delivery notice
from that same press, including at a limit and on repeated presses.
