Build a scoreboard for three players, Ann, Ben and Cy, with one component
for a player's card, used three times.

- Each card shows the player's score in `score-<name>` (`score-Ann`,
  `score-Ben`, `score-Cy`), starting at 0, and has buttons `plus-<name>`,
  which adds one, and `minus-<name>`, which takes one away but never below 0.
- `leader` shows `Leader: <name>` for the player with the highest score, or
  `Tied` when two or more players share the highest score (as they do at the
  start).
