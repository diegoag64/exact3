# Native part planning, cutting and tables

The writer gives the cutter each row's marginal encoded byte charge in the part
being written, and gives each moved part's encoded length. The cutter applies
the 54,272-byte floor and 262,144-byte cap to summed charges. When a pair exceeds
the cap, the cutter releases half its summed charge as the split. The writer
starts the second part at the first row whose preceding cumulative charge
reaches the split, counting in the same units as the cutter.

The writer does not feed repacked lengths back to the cutter. A pair repacked
as one part may encode up to 128 bytes below its summed charge. The writer's
encoder check must verify this budget across block and index boundaries,
including parts with different key lengths.

The writer records each part's longest, leading and trailing stretches of
deletes. A part or page is all deletes when its row and delete counts are equal.
Table pages combine each entry in key order. The root's longest stretch is the
one the level rules read.
