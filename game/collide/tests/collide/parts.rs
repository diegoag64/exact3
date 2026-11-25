//! A part of a source: a cell names its whole coordinates and back, its parts
//! order as the cells do, by `x` then `y`, across zero and past 32,767 from
//! the origin; an index is itself.

use exact_game_collide::Part;

/// Cells at the ends of the range, either side of the origin and either side
/// of 32,767 from it, in the order of `x` then `y`.
const CELLS: [[i32; 2]; 15] = [
    [i32::MIN, i32::MIN],
    [i32::MIN, i32::MAX],
    [-4_000_000, 4_000_000],
    [-32769, 5],
    [-32768, -32768],
    [-32768, 32767],
    [-1, 0],
    [-1, 5],
    [0, -32769],
    [0, -1],
    [0, 0],
    [0, 1],
    [0, 32768],
    [32767, 32767],
    [32768, i32::MIN],
];

#[test]
fn a_cell_is_named_whole_and_its_parts_order_as_the_cells() {
    for cell in CELLS
        .into_iter()
        .chain([[i32::MAX, i32::MAX], [4_000_000, -4_000_000]])
    {
        assert_eq!(Part::cell(cell).as_cell(), cell);
    }
    let parts = CELLS.map(Part::cell);
    assert!(parts.windows(2).all(|w| w[0] < w[1]), "{parts:?}");
    for i in [0, 1, u32::MAX] {
        assert_eq!(Part::index(i).as_index(), i);
    }
}
