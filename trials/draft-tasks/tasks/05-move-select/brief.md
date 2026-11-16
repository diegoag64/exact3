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
