Build a basket with free delivery.

- Three products with fixed prices: Apples $2, Bread $3, Cheese $5.
- Each has a quantity starting at 0, shown in `qty-apples`, `qty-bread` and
  `qty-cheese`, with buttons `add-apples` and `remove-apples` (and the same
  for `bread` and `cheese`) that change it by one. A quantity never goes
  below 0.
- `total` shows `Total: $N`, the sum of price times quantity.
- `delivery` shows `Free delivery` when the total is $20 or more, and
  otherwise `Add $M for free delivery`, where M is 20 minus the total.
- `notice` announces a change of delivery: when a press takes the total from
  below 20 to 20 or more it shows `You unlocked free delivery!`; when a press
  takes it from 20 or more to below 20 it shows `Free delivery lost`; any
  other press leaves it empty. It is empty at first.

Add an activity panel that records a press of any quantity button,
even when it leaves the value unchanged. Other controls do not record an event.
The value label is `Basket $N`, where N is the total; it starts as `Basket $0`. Show `events` (0 at first), `previous` and `current` (empty at
first), and `journal` (empty at first). After a recorded press, increment
`events`, set `previous` to the label before the press and `current` to the
label after it, and append `N: BEFORE -> AFTER` to `journal`. Join the entries
with ` | `. Keep these records when another control clears another history.
The panel must agree with the list, message, selection or delivery notice
from that same press, including at a limit and on repeated presses.
