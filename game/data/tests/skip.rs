#![cfg(debug_assertions)]
use exact_game_data::{CodecFault, Data, Reader, Seq, Shape, Writer};

fn bounded(n: u32, fault: CodecFault) -> bool {
    let mut shape = Writer::new();
    Seq::<(), 4>::shape().encode(&mut shape);
    let shape = Shape::decode(&mut Reader::new(shape.as_bytes())).unwrap();
    let bytes = n.to_le_bytes();
    let mut r = Reader::new(&bytes);
    r.set_fault(fault);
    shape.skip(&mut r).unwrap();
    // At most two shape visits, independent of a zero-width sequence's count.
    r.steps() <= 2 && Seq::<(), 4>::decode(&mut Reader::new(&bytes)).is_err()
}
#[test]
fn malformed_zero_width_counts_are_refused_in_constant_work() {
    for n in [128, 1024, u32::MAX] {
        assert!(bounded(n, CodecFault::None));
    }
}
#[test]
fn positive_width_counts_are_bounded_before_visiting_elements() {
    for n in [128u32, 1024] {
        let bytes = [n.to_le_bytes().as_slice(), &[0; 8]].concat();
        let mut r = Reader::new(&bytes);
        assert!(Seq::<u8, 4>::shape().skip(&mut r).is_err());
        assert_eq!(r.steps(), 1);
    }
}
#[test]
fn seeded_zero_width_walk_is_refused() {
    for n in [128, 1024] {
        assert!(!bounded(n, CodecFault::CountUnbounded));
    }
}
