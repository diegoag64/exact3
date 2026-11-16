Build a volume control.

- `level` shows the volume, a whole number from 0 to 100. It starts at 50.
- Button `up` raises it by 15 and button `down` lowers it by 15, but it never
  goes above 100 or below 0.
- `warning` reads `Maximum volume` when a press of `up` leaves the level at
  100, `Muted` when a press of `down` leaves it at 0, and is empty after any
  other press. It is empty at first.
