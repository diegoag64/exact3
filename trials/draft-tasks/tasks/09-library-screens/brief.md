Build a small library with a screen for each book.

- Three books: `Dune` (id 1), `Emma` (id 2) and `Ulysses` (id 3).
- The home screen shows `heading` with the text `Library`, and a button
  `open-<id>` for each book (`open-1`, `open-2`, `open-3`).
- Opening a book shows its screen in place of the home screen: `title` shows
  the book's title, and a button `back` returns to the home screen.
- A book's screen also has a button `next`, which shows the next book's
  screen (after Ulysses comes Dune) in place of the current one, so that
  `back` still returns to the home screen.
- Once any book's screen has been shown, the home screen also shows `recent`
  with `Last opened: <title>`, the title of the last book shown. Before that,
  `recent` is not shown at all.
