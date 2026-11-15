# Loop instructions

Budget: 180 tokens. Governing design: LLP 1172.025 B1 to B5 and
LLP 1172.010 E11. Read only the property being changed.

The library owns gate behavior; scripts only build and invoke it. A unit is a
command run as written, in place. Plain Cargo tests first build with
`--no-run`; README.md defines this one derived command. Tiers and inputs
are declared in unit tables, never decided at run time. A receipt keys the unit's
declared inputs, command and tools, and is written immediately after a clean pass
on an unchanged tree. Tests
use temporary repositories and offline Cargo, and keep receipts in a temporary
cache. Kill only the process groups the gate started.
