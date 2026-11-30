use exact_store_faults::{NativeCut, NativeOp};
use std::path::{Path, PathBuf};

fn pending(writes: usize) -> NativeCut {
    let mut cut = NativeCut::default();
    cut.existing(PathBuf::from("/s/log"), 1, Vec::new());
    for i in 0..writes {
        cut.step(&NativeOp::Write(1, i * 4096, vec![i as u8 + 1]));
    }
    cut
}

#[test]
fn images_say_when_a_search_was_sampled() {
    let few = pending(2);
    let mut images = 0;
    few.images(Path::new("/s"), |_| images += 1);
    assert!(images >= 4);
    assert_eq!(few.sampled(), 0);

    // The search enumerates the orders of at most 32 pending writes.
    let many = pending(33);
    many.images(Path::new("/s"), |_| {});
    assert!(many.sampled() > 0);
}
