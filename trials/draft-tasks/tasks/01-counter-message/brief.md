Build a counter.

- `count` shows the count, a number starting at 0.
- Button `plus` adds one; button `minus` takes one away, but the count never
  goes below 0; button `reset` sets it to 0.
- `message` describes the last button pressed. It is empty at first.
  - After `plus`: `Added one, now N`, where N is the count after the press.
  - After `minus`: `Removed one, now N`, where N is the count after the
    press; or, if the count was already 0, `Already at zero`.
  - After `reset`: `Reset from N`, where N is the count before the reset.

Add an activity panel that records a press of the three counter buttons,
even when it leaves the value unchanged. Other controls do not record an event.
The value label is `Count N`, where N is the count; it starts as `Count 0`. Show `events` (0 at first), `previous` and `current` (empty at
first), and `journal` (empty at first). After a recorded press, increment
`events`, set `previous` to the label before the press and `current` to the
label after it, and append `N: BEFORE -> AFTER` to `journal`. Join the entries
with ` | `. Keep these records when another control clears another history.
The panel must agree with the list, message, selection or delivery notice
from that same press, including at a limit and on repeated presses.
