use exact_game_2d::Atlas;
use exact_game_core::math::Vec2;
use exact_game_tiles::{Cell, Layer, FLIP_X, FLIP_Y, ONE_WAY, SOLID};

pub const TOWER_WIDTH: i32 = 18;
pub const TOWER_HEIGHT: i32 = 36;
pub const SPAWN_POS: Vec2 = Vec2::new(9.0, 2.0);
pub const SUMMIT_BELL_POS: Vec2 = Vec2::new(9.0, 32.1);

/// Candidate (left, right) perches for each of the three lower belfry tiers.
/// Chance selects which side holds the resonance bell and which holds an updraft vent.
pub const TIER_PERCHES: [[Vec2; 2]; 3] = [
    [Vec2::new(4.0, 10.6), Vec2::new(14.0, 10.6)],
    [Vec2::new(4.0, 16.6), Vec2::new(14.0, 16.6)],
    [Vec2::new(4.0, 28.6), Vec2::new(14.0, 28.6)],
];

// 18 columns x 36 rows (top row = y 35, bottom row = y 0).
// '#' = solid stone, '=' = one-way timber ledge, '[' / ']' = flipped decorative corbels,
// '^' = summit gold cornice, 'v' = flipped ceiling keystone, '.' = air.
const TOWER_MAP: &str = "\
##################\
#v..............v#\
#^..............^#\
#................#\
#................#\
#....========....#\
#................#\
#................#\
#.====......====.#\
#................#\
#................#\
#.....======.....#\
#................#\
#................#\
#.====......====.#\
#................#\
#................#\
#.....======.....#\
#................#\
#................#\
#.====......====.#\
#................#\
#................#\
#......====......#\
#................#\
#................#\
#.====......====.#\
#................#\
#................#\
#......====......#\
#................#\
#................#\
#..====....====..#\
#[..............]#\
#................#\
##################";

pub fn tower_layer() -> Layer {
    let mut rows = String::with_capacity(TOWER_MAP.len() + TOWER_HEIGHT as usize);
    for row in 0..TOWER_HEIGHT as usize {
        if row > 0 {
            rows.push('\n');
        }
        let start = row * TOWER_WIDTH as usize;
        rows.push_str(&TOWER_MAP[start..start + TOWER_WIDTH as usize]);
    }
    let legend = [
        ('.', Cell::EMPTY),
        (
            '#',
            Cell {
                tile: 1,
                flags: SOLID,
            },
        ),
        (
            '=',
            Cell {
                tile: 2,
                flags: ONE_WAY,
            },
        ),
        ('[', Cell { tile: 3, flags: 0 }),
        (
            ']',
            Cell {
                tile: 3,
                flags: FLIP_X,
            },
        ),
        ('^', Cell { tile: 4, flags: 0 }),
        (
            'v',
            Cell {
                tile: 4,
                flags: FLIP_Y,
            },
        ),
    ];
    Layer::from_text([0, 0], &rows, &legend).expect("valid static belfry tower map")
}

/// Procedural 16x16 per-cell atlas (4 columns x 2 rows = 8 cells):
/// cell 0 (tile 1): dressed quarry stone block
/// cell 1 (tile 2): one-way oak timber plank ledge
/// cell 2 (tile 3): carved wall corbel (asymmetric for FLIP_X)
/// cell 3 (tile 4): gilded belfry cornice (asymmetric for FLIP_Y)
/// cell 4 (sprite 4): lantern-keeper cloak sprite
/// cell 5 (sprite 5): brass bell sprite
/// cell 6 (sprite 6): falling cinder ember sprite
/// cell 7 (sprite 7): chime spark star sprite
pub fn game_atlas() -> Atlas {
    let cell = 16u32;
    let cols = 4u32;
    let rows = 2u32;
    let w = cell * cols;
    let h = cell * rows;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let mut put = |cx: u32, cy: u32, x: u32, y: u32, c: [u8; 4]| {
        let px = cx * cell + x;
        let py = cy * cell + y;
        let at = ((py * w + px) * 4) as usize;
        rgba[at..at + 4].copy_from_slice(&c);
    };

    // Cell 0 (tile 1): quarry stone with mortar seams and bevel highlight
    for y in 0u32..16 {
        for x in 0u32..16 {
            let mortar = y == 0 || y == 8 || (y < 8 && x == 0) || (y >= 8 && x == 8);
            let hi = y == 1 || y == 9;
            let shade = ((x.wrapping_mul(7) ^ y.wrapping_mul(13)) & 7) as i16 - 3;
            let base = if mortar {
                [38, 42, 54, 255]
            } else if hi {
                [98, 106, 124, 255]
            } else {
                [
                    (72 + shade) as u8,
                    (78 + shade) as u8,
                    (94 + shade) as u8,
                    255,
                ]
            };
            put(0, 0, x, y, base);
        }
    }

    // Cell 1 (tile 2): one-way timber beam (top plank + brackets; backdrop fill because Tiles has no alpha blend/cutout)
    let bg = [20u8, 22, 32, 255];
    for y in 0u32..16 {
        for x in 0u32..16 {
            let c = if y == 0 {
                [218, 172, 102, 255]
            } else if y < 5 {
                let grain = if (x + y * 3) % 5 == 0 { 16 } else { 0 };
                [172 - grain, 118 - grain, 64, 255]
            } else if y == 5 {
                [92, 58, 32, 255]
            } else if y < 10 && (x == 2 || x == 3 || x == 12 || x == 13) {
                [112, 74, 42, 255]
            } else {
                bg
            };
            put(1, 0, x, y, c);
        }
    }

    // Cell 2 (tile 3): carved stone corbel (left-mounted triangle; backdrop fill)
    for y in 0u32..16 {
        for x in 0u32..16 {
            let c = if x + y < 14 {
                if x == 0 || y == 0 {
                    [116, 122, 142, 255]
                } else {
                    [66, 72, 88, 255]
                }
            } else {
                bg
            };
            put(2, 0, x, y, c);
        }
    }

    // Cell 3 (tile 4): gilded belfry cornice (top-heavy gold band; backdrop fill)
    for y in 0u32..16 {
        for x in 0u32..16 {
            let c = if y < 4 {
                [230, 188, 86, 255]
            } else if y < 8 && (x / 2) % 2 == 0 {
                [172, 134, 58, 255]
            } else {
                bg
            };
            put(3, 0, x, y, c);
        }
    }

    // Cell 4 (sprite 4): lantern-keeper cloak & warm lantern core
    for y in 0..16 {
        for x in 0..16 {
            let dx = x as i32 - 8;
            let dy = y as i32 - 8;
            let in_hood = (-6..=-2).contains(&dy) && dx.abs() <= 3;
            let in_cloak = (-1..=6).contains(&dy) && dx.abs() <= (3 + (dy + 1) / 2);
            let in_eye = dy == -4 && (dx == -1 || dx == 1);
            let in_lantern = (1..=3).contains(&dy) && dx.abs() <= 1;
            let c = if in_eye {
                [255, 240, 170, 255]
            } else if in_lantern {
                [255, 212, 92, 255]
            } else if in_hood {
                [56, 124, 168, 255]
            } else if in_cloak {
                [42, 94, 134, 255]
            } else {
                [0, 0, 0, 0]
            };
            put(0, 1, x, y, c);
        }
    }

    // Cell 5 (sprite 5): brass bell silhouette
    for y in 0..16 {
        for x in 0..16 {
            let dx = (x as i32 - 8).abs();
            let c = if (2..=4).contains(&y) && dx <= 2 {
                [196, 152, 58, 255]
            } else if (5..=11).contains(&y) && dx <= (2 + (y as i32 - 5) / 2) {
                if x < 8 {
                    [246, 208, 102, 255]
                } else {
                    [198, 154, 58, 255]
                }
            } else if y == 12 && dx <= 6 {
                [255, 224, 128, 255]
            } else if y == 13 && dx <= 1 {
                [128, 92, 34, 255]
            } else {
                [0, 0, 0, 0]
            };
            put(1, 1, x, y, c);
        }
    }

    // Cell 6 (sprite 6): falling cinder ember
    for y in 0..16 {
        for x in 0..16 {
            let dx = x as i32 - 8;
            let dy = y as i32 - 8;
            let r2 = dx * dx + dy * dy;
            let c = if r2 <= 9 {
                [255, 232, 132, 255]
            } else if r2 <= 25 {
                [238, 104, 42, 255]
            } else if r2 <= 36 {
                [136, 36, 26, 255]
            } else {
                [0, 0, 0, 0]
            };
            put(2, 1, x, y, c);
        }
    }

    // Cell 7 (sprite 7): chime spark diamond
    for y in 0..16 {
        for x in 0..16 {
            let d = (x as i32 - 8).abs() + (y as i32 - 8).abs();
            let c = if d <= 2 {
                [255, 255, 240, 255]
            } else if d <= 5 {
                [140, 236, 255, 255]
            } else if d <= 7 {
                [76, 174, 230, 180]
            } else {
                [0, 0, 0, 0]
            };
            put(3, 1, x, y, c);
        }
    }

    Atlas::new([w, h], [cols, rows], rgba)
}
