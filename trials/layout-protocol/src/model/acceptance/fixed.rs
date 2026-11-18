#[cfg(debug_assertions)]
use super::*;

#[cfg(debug_assertions)]
#[test]
fn edge_wrappers_and_fixed_leaves_count_work_at_two_sizes() {
    // Unary wrappers and leaves have fixed arity. Repeat cold inputs to
    // compare 8 and 64 independent instances of the same operation.
    for (kind, id, node, measured) in [
        ("padding", "padding-inside", "r", 2),
        ("border", "border-inside", "r", 2),
        ("margin", "margin-wrapper", "a", 2),
        ("spacer", "spacer-zero", "r", 1),
        ("image", "baseline-image-only", "image", 1),
        ("control", "baseline-control", "control", 1),
    ] {
        let case = fixture(id);
        let tree = environment::decode_case(&case);
        let node = lookup(&tree, node).unwrap();
        for n in [8, 64] {
            for mode in [Mode::Development, Mode::Release] {
                let mut text = fixture_measurer();
                let mut pass = Pass::new(node, &mut text, mode);
                let start = Instant::now();
                let mut total = [0; 4];
                for _ in 0..n {
                    pass.measure(offer(&case)).unwrap();
                    check_work(node, pass.work(), None, 9).unwrap();
                    for (sum, count) in total.iter_mut().zip(totals(pass.work())) {
                        *sum += count;
                    }
                }
                assert_eq!(total, [0, 0, 0, n * measured]);
                println!(
                    "fixed {kind} {mode:?} n={n} {:?} {total:?}",
                    start.elapsed()
                );
            }
        }
    }
}
