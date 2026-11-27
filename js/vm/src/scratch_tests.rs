//! Native storage that stays live across script is charged while it lives.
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
fn seeded_a_comparator_sees_the_sort_scratch_charged() {
    let mut r = realm();
    let base = r.charged();
    let mut words: Vec<V> = (0..64).rev().map(V::int).collect();
    let mut calls = 0;
    r.merge_sort(&mut words, |r, a, b| {
        calls += 1;
        // The second buffer of 64 words is live while the comparator runs.
        assert!(
            r.charged() >= base + 64 * 8,
            "{} < {}",
            r.charged(),
            base + 512
        );
        Ok(a.as_number() <= b.as_number())
    })
    .unwrap();
    assert!(calls > 0);
    assert_eq!(words[0], V::int(0));
    assert_eq!(r.scratch, 0);
}

#[test]
fn seeded_uri_input_is_charged_while_the_output_grows() {
    // decodeURIComponent of 3k units answers k units. Without the input's
    // charge it fits in 24,584 bytes of room; with its 24,576 bytes of units
    // live throughout, it needs 49,608.
    let k = 4096;
    let run = |slack: usize| {
        let mut r = realm();
        let input = r.text(&b"%41".repeat(k)).unwrap();
        r.root(input).unwrap();
        r.state.limits.heap_bytes = r.charged() + slack;
        let answer = r.uri_transform(input, false, true);
        assert_eq!(r.scratch, 0);
        answer.map(|v| r.state.heap.bytes(v).unwrap().len())
    };
    assert!(run(8 * k).is_err(), "the input's units were not charged");
    assert_eq!(run(16 * k), Ok(k));
}
