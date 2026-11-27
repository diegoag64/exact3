//! A snapshot or fork pays at admission for what it holds: no write in a
//! later turn copies a block it shares, and its clone of every table is
//! within the holder's reservation.
use super::*;

fn realm() -> Realm {
    use exact_js_vm_api::bytecode::{BytecodeArtifact, Function, Op};
    let mut f = Function::new("noop", 1);
    f.emit(Op::Return, &[0]);
    let p = BytecodeArtifact::new(vec![f]);
    let mut r = Realm::new(Default::default(), Default::default());
    r.load(Realm::verify_bytecode(&p.encode()).unwrap())
        .unwrap();
    r
}

#[test]
fn seeded_a_held_snapshot_shares_no_block_a_live_write_would_copy() {
    let mut r = realm();
    let buffer = r.allocate_buffer(1 << 16).unwrap();
    r.kept.push(buffer);
    let live = r.state.heap.bytes(buffer).unwrap().as_ptr();
    let snapshot = r.snapshot().unwrap();
    assert_ne!(
        snapshot.block(buffer),
        live,
        "the snapshot holds its own copy"
    );
    // The first live write after admission writes in place and costs no
    // copy fuel.
    assert_eq!(r.state.heap.copy_cost(buffer), Ok(0));
    r.writable_buffer(buffer).unwrap()[0] = 1;
    assert_eq!(r.state.heap.bytes(buffer).unwrap().as_ptr(), live);
    // A fork owns its blocks too, apart from the snapshot's.
    let mut fork = Realm::fork(&snapshot).unwrap();
    let forked = fork.state.heap.bytes(buffer).unwrap().as_ptr();
    assert_ne!(forked, snapshot.block(buffer));
    fork.writable_buffer(buffer).unwrap()[0] = 2;
    assert_eq!(fork.state.heap.bytes(buffer).unwrap().as_ptr(), forked);
}

#[test]
fn seeded_admission_charges_the_tables_a_snapshot_clones() {
    let admitted = |buffers: usize| {
        let mut r = realm();
        for _ in 0..buffers {
            r.share_buffer(std::sync::Arc::from([])).unwrap();
        }
        let snapshot = r.snapshot().unwrap();
        snapshot.holder_bytes()
    };
    let (none, many) = (admitted(0), admitted(4096));
    // Each empty host buffer adds a handle entry and a host root.
    assert!(
        many >= none + 4096 * 72,
        "admitted {none} then {many} bytes"
    );
}
