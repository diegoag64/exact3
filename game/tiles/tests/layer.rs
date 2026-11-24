#![forbid(unsafe_code)]
use exact_game_core::{data, math::Vec2};
use exact_game_tiles::*;
const WALL: Cell = Cell {
    tile: 1,
    flags: SOLID,
};
#[test]
fn text_cells_negative_chunks_rectangles_and_saves() {
    let legend = [('.', Cell::EMPTY), ('#', WALL)];
    let mut layer = Layer::from_text([-9, -1], "..##\n#...", &legend).unwrap();
    let rect = Rect {
        min: [-9, -1],
        max: [-5, 1],
    };
    assert_eq!(layer.to_text(rect, &legend).unwrap(), "..##\n#...");
    assert_eq!(layer.rectangle(rect).count(), 8);
    assert!(layer.solid_at([-7, 0]));
    assert!(!layer.solid_at([-9, 0]));
    layer.fill(
        Rect {
            min: [3, -1],
            max: [5, 1],
        },
        WALL,
    );
    let loaded: Layer = data::decode(&data::encode(&layer)).unwrap();
    assert_eq!(loaded.get([4, 0]), WALL);
    assert_eq!(loaded.digest(true), layer.digest(true));
    assert!(Layer::from_text([0, 0], "?", &legend).is_err());
    assert!(Layer::from_text([0, 0], "#\n##", &legend).is_err());
}
#[test]
fn queries_use_the_collision_contact_and_one_way_direction() {
    let mut layer = Layer::default();
    layer.fill(
        Rect {
            min: [0, 0],
            max: [8, 1],
        },
        WALL,
    );
    let h = layer
        .ray(Vec2::new(2.5, 4.0), Vec2::new(0.0, -1.0), 8.0)
        .unwrap();
    assert_eq!(h.cell, [2, 0]);
    assert!((h.touch.distance - 3.0).abs() < 0.00001);
    assert_eq!(h.touch.normal.y, 1.0);
    assert!(layer.overlap(Vec2::new(2.5, 0.5), Vec2::splat(0.2)));
    layer.fill(
        Rect {
            min: [0, 0],
            max: [8, 1],
        },
        Cell {
            flags: ONE_WAY,
            ..WALL
        },
    );
    assert!(layer
        .sweep_box(Vec2::new(2.5, -2.0), Vec2::splat(0.25), Vec2::new(0.0, 6.0))
        .is_none());
    assert!(layer
        .sweep_box(Vec2::new(2.5, 3.0), Vec2::splat(0.25), Vec2::new(0.0, -6.0))
        .is_some());
}
