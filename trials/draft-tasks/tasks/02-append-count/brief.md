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
