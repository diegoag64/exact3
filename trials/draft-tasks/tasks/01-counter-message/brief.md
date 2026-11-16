Build a counter.

- `count` shows the count, a number starting at 0.
- Button `plus` adds one; button `minus` takes one away, but the count never
  goes below 0; button `reset` sets it to 0.
- `message` describes the last button pressed. It is empty at first.
  - After `plus`: `Added one, now N`, where N is the count after the press.
  - After `minus`: `Removed one, now N`, where N is the count after the
    press; or, if the count was already 0, `Already at zero`.
  - After `reset`: `Reset from N`, where N is the count before the reset.
