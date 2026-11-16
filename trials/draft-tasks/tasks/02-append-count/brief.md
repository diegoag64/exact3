Build a shopping list.

- A text field `entry` and a button `add`. Pressing `add` adds the field's
  text, with spaces trimmed from both ends, to the end of the list, and
  clears the field. If the trimmed text is empty, nothing is added.
- `list` shows the items in order, joined by `, ` (empty when there are none).
- `notice` reports the last press. It is empty at first.
  - After an add: `Added Milk (3 items)`, with the item added and the number
    of items in the list after adding; for one item, `Added Milk (1 item)`.
  - After `add` with nothing to add: `Type an item first`.
  - Button `clear` empties the list; then `notice` shows `Cleared N items`,
    with how many items were removed (`Cleared 1 item` for one).

Add an activity panel that records a press of `add` and `clear`,
even when it leaves the value unchanged. Other controls do not record an event.
The value label is the list joined by `, `, empty for an empty list; it starts as ``. Show `events` (0 at first), `previous` and `current` (empty at
first), and `journal` (empty at first). After a recorded press, increment
`events`, set `previous` to the label before the press and `current` to the
label after it, and append `N: BEFORE -> AFTER` to `journal`. Join the entries
with ` | `. Keep these records when another control clears another history.
The panel must agree with the list, message, selection or delivery notice
from that same press, including at a limit and on repeated presses.
