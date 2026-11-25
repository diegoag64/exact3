//! The oracle: every block of the world stepped each pass, each assembled from a
//! copy of the cells before the pass, with no sleep, no chunks and no pages.

use exact_game_cells_trial::{roll, rule, Cell, World};

#[derive(Clone)]
pub struct Grid {
    seed: u64,
    pub pass: u64,
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    cells: Vec<Cell>,
}

impl Grid {
    pub fn of(world: &World) -> Self {
        let g = world.generator();
        let (x0, y0) = (g.bounds.min[0] * 16, g.bounds.min[1] * 16);
        let (w, h) = (
            (g.bounds.max[0] - g.bounds.min[0]) * 16,
            (g.bounds.max[1] - g.bounds.min[1]) * 16,
        );
        let mut cells = Vec::with_capacity((w * h) as usize);
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                cells.push(world.get([x, y]));
            }
        }
        Self {
            seed: g.seed,
            pass: world.pass(),
            x0,
            y0,
            w,
            h,
            cells,
        }
    }

    fn index(&self, c: [i32; 2]) -> Option<usize> {
        let (x, y) = (c[0] - self.x0, c[1] - self.y0);
        ((0..self.w).contains(&x) && (0..self.h).contains(&y)).then_some((y * self.w + x) as usize)
    }

    pub fn get(&self, c: [i32; 2]) -> Cell {
        self.index(c).map_or(Cell::STONE, |i| self.cells[i])
    }

    pub fn set(&mut self, c: [i32; 2], value: Cell) {
        let i = self.index(c).expect("a write inside the world");
        self.cells[i] = value;
    }

    /// Every block whose lower-left cell has the pass's parity and which holds a
    /// cell of the world; cells outside it read as stone and are not written.
    pub fn step(&mut self) {
        let parity = (self.pass & 1) as i32;
        let mut next = self.cells.clone();
        for y in (self.y0 - parity..self.y0 + self.h).step_by(2) {
            for x in (self.x0 - parity..self.x0 + self.w).step_by(2) {
                let at = [[x, y], [x + 1, y], [x, y + 1], [x + 1, y + 1]];
                let out = rule(at.map(|c| self.get(c)), roll(self.seed, [x, y], self.pass));
                for (c, value) in at.into_iter().zip(out) {
                    if let Some(i) = self.index(c) {
                        next[i] = value;
                    }
                }
            }
        }
        self.cells = next;
        self.pass += 1;
    }

    /// The first cell, in row order, where a world differs from this grid.
    pub fn differs(&self, world: &World) -> Option<[i32; 2]> {
        (self.y0..self.y0 + self.h)
            .flat_map(|y| (self.x0..self.x0 + self.w).map(move |x| [x, y]))
            .find(|&c| world.get(c) != self.get(c))
    }

    /// The cells that differ from another grid of the same world.
    pub fn changed(&self, other: &Grid) -> Vec<[i32; 2]> {
        (self.y0..self.y0 + self.h)
            .flat_map(|y| (self.x0..self.x0 + self.w).map(move |x| [x, y]))
            .filter(|&c| other.get(c) != self.get(c))
            .collect()
    }
}
