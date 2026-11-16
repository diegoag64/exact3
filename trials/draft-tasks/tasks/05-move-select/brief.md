Build a playlist you can reorder.

- Four songs, in this order at first: `Intro`, `Bloom`, `Tides`, `Coda`.
- `order` shows the songs in order, joined by ` / `.
- Each song has two buttons, named by the song: `select-<name>` selects it,
  and `up-<name>` moves it one place earlier and selects it. Moving the first
  song up only selects it.
- `selected` shows `Selected: <name> (<position> of 4)` for the selected
  song, positions counting from 1, or `Nothing selected` before any song is
  selected.
- `status` describes the last press. It is empty at first.
  - After `up-<name>` that moved the song: `Moved <name> to position <p>`,
    with the song's position after the move.
  - After `up-<name>` on the first song: `<name> is already first`.
  - After `select-<name>`: empty.

Add an activity panel that records a press of any select or move button,
even when it leaves the value unchanged. Other controls do not record an event.
The value label is the text shown in `selected`; it starts as `Nothing selected`. Show `events` (0 at first), `previous` and `current` (empty at
first), and `journal` (empty at first). After a recorded press, increment
`events`, set `previous` to the label before the press and `current` to the
label after it, and append `N: BEFORE -> AFTER` to `journal`. Join the entries
with ` | `. Keep these records when another control clears another history.
The panel must agree with the list, message, selection or delivery notice
from that same press, including at a limit and on repeated presses.
