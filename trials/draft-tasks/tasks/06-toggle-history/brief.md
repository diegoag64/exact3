Build notification settings with a history of changes.

- Three channels, Email, Push and SMS, all off at first. Buttons
  `toggle-email`, `toggle-push` and `toggle-sms` switch each on or off, and
  `state-email`, `state-push` and `state-sms` show `on` or `off`.
- `summary` shows the channels that are on, in the order Email, Push, SMS,
  joined by `, `; or `None` when all are off.
- Every switch is recorded: `history` shows, for each switch so far, the
  summary as it was right after that switch, joined by ` | `. It is empty at
  first. For example, switching Email on and then Push on shows
  `Email | Email, Push`.
- Button `clear-history` empties the history and changes nothing else.

Add an activity panel that records a press of any toggle button,
even when it leaves the value unchanged. Other controls do not record an event.
The value label is the text shown in `summary`; it starts as `None`. Show `events` (0 at first), `previous` and `current` (empty at
first), and `journal` (empty at first). After a recorded press, increment
`events`, set `previous` to the label before the press and `current` to the
label after it, and append `N: BEFORE -> AFTER` to `journal`. Join the entries
with ` | `. Keep these records when another control clears another history.
The panel must agree with the list, message, selection or delivery notice
from that same press, including at a limit and on repeated presses.
