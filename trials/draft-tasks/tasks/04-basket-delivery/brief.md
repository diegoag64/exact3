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
