use super::match_coordinate_type;
use spirv::Op;

fn op(op: Op, args: &[u32]) -> Vec<u32> {
    let mut words = vec![((args.len() as u32 + 1) << 16) | op as u32];
    words.extend(args);
    words
}

/// %1 i32, %2 u32, %3 vec2<u32>, %4 i32 1, %5 i32 2, then the composites, with `unsigned`
/// optionally an existing u32 1 at %10. The header's bound is 11.
fn module(unsigned_one: bool, composites: &[[u32; 2]]) -> Vec<u32> {
    let mut words = vec![0x0723_0203, 0x0001_0300, 0, 11, 0];
    words.extend(op(Op::TypeInt, &[1, 32, 1]));
    words.extend(op(Op::TypeInt, &[2, 32, 0]));
    words.extend(op(Op::TypeVector, &[3, 2, 2]));
    words.extend(op(Op::Constant, &[1, 4, 1]));
    words.extend(op(Op::Constant, &[1, 5, 2]));
    if unsigned_one {
        words.extend(op(Op::Constant, &[2, 10, 1]));
    }
    for (i, [x, y]) in composites.iter().enumerate() {
        words.extend(op(Op::ConstantComposite, &[3, 6 + i as u32, *x, *y]));
    }
    words
}

#[test]
fn a_composite_of_signed_ones_becomes_unsigned_ones_and_nothing_else_changes() {
    // All signed ones, all signed twos, and mixed.
    let mut words = module(false, &[[4, 4], [5, 5], [4, 5]]);
    match_coordinate_type(&mut words);
    let mut expected = module(false, &[[11, 11], [5, 5], [4, 5]]);
    expected[3] = 12;
    let at = expected
        .iter()
        .position(|&w| w == (5 << 16 | Op::ConstantComposite as u32))
        .unwrap();
    // The unsigned constant 1, at the first unused id, before its first use.
    expected.splice(at..at, op(Op::Constant, &[2, 11, 1]));
    assert_eq!(words, expected);
}

#[test]
fn an_existing_unsigned_one_is_used_and_no_constant_is_added() {
    let mut words = module(true, &[[4, 4], [5, 4]]);
    match_coordinate_type(&mut words);
    assert_eq!(words, module(true, &[[10, 10], [5, 4]]));
}
