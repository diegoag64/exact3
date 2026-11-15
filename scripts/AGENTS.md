# Script instructions

Budget: 100 tokens. Governing design: LLP 1172.025 B1.

`gate`, `queue` and `hourly` build the loop library and invoke one operation.
The library shares command execution and reaps its recorded groups on signals
and errors. Put behavior and tests there. Keep stdout to one JSON verdict; build
diagnostics belong on stderr. Use the worktree's target directory, and never
push a revision.
