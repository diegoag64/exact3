# Script instructions

Budget: 100 tokens. Governing design: LLP 1172.025 B1.

Wrappers build and invoke the loop library in this worktree's target directory.
The library owns execution, budgets, receipts and tests. Report build, test and
overhead costs. Hourly names failed prerequisite commands and unavailable exits;
interruption finalizes its record with unstarted commands. Requirements run as
written with `sh -c` in the tree. Blocking checks need no optional tools.
Stdout is one JSON verdict; diagnostics use stderr. Reap only recorded groups;
never push.
