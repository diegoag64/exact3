# Script instructions

Budget: 100 tokens. Governing design: LLP 1172.025 B1.

`gate`, `queue` and `hourly` build the loop library and invoke one operation.
The library owns execution, build and test budgets, durable receipts and tests.
Queue JSON and qualification records report build seconds, test seconds and
units run or reused. Keep stdout to one JSON verdict; build diagnostics go to
stderr. Use this worktree's target directory. Reap only recorded process groups;
never push.
