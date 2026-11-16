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
