Run `cargo test -p exact-delivery --test seeds -- --ignored --nocapture`.
The harness runs each named acceptance case against the unchanged source and
against its patch. Each mutation must compile and fail the named assertion.
The harness applies mutations to temporary copies of the delivery and trust
sources.

The patches cover trust and bootstrap, publication and collection, migration
recovery, and launch ownership and resumption. The launch work check seeds a
directory scan, a manifest read, a receipt walk, a second boot record read, a
trust read after a clock floor raise, and reads from oversized receipts and
checkpoints.

Each source patch applies and reverses at its recorded lines. The acceptance
targets include store-level race schedules and the Linux launch work check.
