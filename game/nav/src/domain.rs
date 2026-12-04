use exact_game_core::Data;
use exact_game_tiles::{Cell as TileCell, Layer, Rect as TileRect};

/// Integer grid cell ordered canonically by `(y, x)` for deterministic tie-breaking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Data)]
pub struct NavCell {
    pub x: i32,
    pub y: i32,
}

impl NavCell {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// Packs `(y, x)` into a monotone `u64` key preserving `(y, x)` lexicographic order.
    pub const fn pack(self) -> u64 {
        let uy = (self.y as u32) ^ 0x8000_0000;
        let ux = (self.x as u32) ^ 0x8000_0000;
        ((uy as u64) << 32) | (ux as u64)
    }
}

impl Ord for NavCell {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.y.cmp(&other.y).then(self.x.cmp(&other.x))
    }
}

impl PartialOrd for NavCell {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Half-open integer bounds `[min_x..max_x, min_y..max_y)` matching `exact_game_tiles::Rect`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Bounds {
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
}

impl Bounds {
    pub const fn new(min_x: i32, min_y: i32, max_x: i32, max_y: i32) -> Self {
        Self {
            min_x,
            min_y,
            max_x,
            max_y,
        }
    }

    pub const fn contains(self, c: NavCell) -> bool {
        c.x >= self.min_x && c.x < self.max_x && c.y >= self.min_y && c.y < self.max_y
    }

    pub const fn is_empty(self) -> bool {
        self.min_x >= self.max_x || self.min_y >= self.max_y
    }
}

impl From<TileRect> for Bounds {
    fn from(r: TileRect) -> Self {
        Self {
            min_x: r.min[0],
            min_y: r.min[1],
            max_x: r.max[0],
            max_y: r.max[1],
        }
    }
}

/// Grid neighbor connectivity mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connectivity {
    Four,
    /// Eight-way with strict corner-cutting prevention (both orthogonal edges must be open).
    EightNoCornerCut,
}

/// Bounded pure-integer navigation domain supporting directed costs (`>= 1`),
/// one-way ledges, jumps, and custom admissible heuristics.
pub trait Domain {
    fn bounds(&self) -> Bounds;

    /// Directed step cost (`>= 1`) from `from` to `to`, or `None` if impassable.
    fn step_cost(&self, from: NavCell, to: NavCell) -> Option<u16>;

    /// Appends all reachable outgoing `(neighbor, cost)` edges from `from`.
    fn neighbors(&self, from: NavCell, out: &mut Vec<(NavCell, u16)>);

    /// Appends all incoming `(predecessor, cost)` edges that step into `to`
    /// (required for directed distance fields such as one-way ledges and jumps).
    fn predecessors(&self, to: NavCell, out: &mut Vec<(NavCell, u16)>);

    /// Appends cells that may have previously stepped into `to` before an obstacle change
    /// made `to` impassable. Defaults to currently valid predecessors plus 8-way grid neighbors.
    fn incident_candidates(&self, to: NavCell, out: &mut Vec<NavCell>) {
        out.clear();
        let mut preds = Vec::new();
        self.predecessors(to, &mut preds);
        for (p, _) in preds {
            out.push(p);
        }
        let b = self.bounds();
        for &(dx, dy) in DIRS_4.iter().chain(DIRS_DIAG.iter()) {
            if let (Some(px), Some(py)) = (to.x.checked_add(dx), to.y.checked_add(dy)) {
                let c = NavCell::new(px, py);
                if b.contains(c) && !out.contains(&c) {
                    out.push(c);
                }
            }
        }
    }

    /// Admissible lower-bound cost estimate from `from` to `to` (defaults to `0` = Dijkstra).
    fn heuristic(&self, _from: NavCell, _to: NavCell) -> u32 {
        0
    }
}

/// Exact integer octile heuristic `14 * min(dx, dy) + 10 * |dx - dy|` using
/// overflow-safe `i32::abs_diff` widened to `u64`.
pub fn octile_10_14(a: NavCell, b: NavCell) -> u32 {
    let dx = u64::from(a.x.abs_diff(b.x));
    let dy = u64::from(a.y.abs_diff(b.y));
    let mn = dx.min(dy);
    let diff = dx.abs_diff(dy);
    mn.saturating_mul(14)
        .saturating_add(diff.saturating_mul(10))
        .min(u64::from(u32::MAX)) as u32
}

/// Exact integer Manhattan heuristic `scale * (dx + dy)`.
pub fn manhattan_scaled(a: NavCell, b: NavCell, unit_cost: u16) -> u32 {
    let dx = u64::from(a.x.abs_diff(b.x));
    let dy = u64::from(a.y.abs_diff(b.y));
    dx.saturating_add(dy)
        .saturating_mul(u64::from(unit_cost))
        .min(u64::from(u32::MAX)) as u32
}

const DIRS_4: [(i32, i32); 4] = [(0, -1), (-1, 0), (1, 0), (0, 1)];
const DIRS_DIAG: [(i32, i32); 4] = [(-1, -1), (1, -1), (-1, 1), (1, 1)];

/// Navigation domain backed directly by an `exact_game_tiles::Layer` within half-open `Bounds`.
pub struct TileDomain<'a, F> {
    layer: &'a Layer,
    bounds: Bounds,
    connectivity: Connectivity,
    edge_cost: F,
    ortho_unit: u16,
}

impl<'a> TileDomain<'a, fn(NavCell, TileCell, NavCell, TileCell) -> Option<u16>> {
    /// Standard solid-tile domain: orthogonal cost `10`, diagonal cost `14` (if 8-way),
    /// blocking any cell with `exact_game_tiles::SOLID`.
    pub fn solid_only(layer: &'a Layer, bounds: Bounds, connectivity: Connectivity) -> Self {
        fn cost(from: NavCell, ft: TileCell, to: NavCell, tt: TileCell) -> Option<u16> {
            if (ft.flags & exact_game_tiles::SOLID) != 0
                || (tt.flags & exact_game_tiles::SOLID) != 0
            {
                return None;
            }
            let diag = from.x != to.x && from.y != to.y;
            Some(if diag { 14 } else { 10 })
        }
        Self {
            layer,
            bounds,
            connectivity,
            edge_cost: cost,
            ortho_unit: 10,
        }
    }
}

impl<'a, F> TileDomain<'a, F>
where
    F: Fn(NavCell, TileCell, NavCell, TileCell) -> Option<u16>,
{
    /// Custom edge-cost domain supporting `ONE_WAY` platforms, weighted terrain, and directed steps.
    pub fn with_edge_cost(
        layer: &'a Layer,
        bounds: Bounds,
        connectivity: Connectivity,
        min_ortho_unit: u16,
        edge_cost: F,
    ) -> Self {
        Self {
            layer,
            bounds,
            connectivity,
            edge_cost,
            ortho_unit: min_ortho_unit,
        }
    }

    fn raw_step(&self, from: NavCell, to: NavCell) -> Option<u16> {
        if !self.bounds.contains(from) || !self.bounds.contains(to) {
            return None;
        }
        let ft = self.layer.get([from.x, from.y]);
        let tt = self.layer.get([to.x, to.y]);
        let cost = (self.edge_cost)(from, ft, to, tt)?;
        if cost == 0 {
            return None;
        }
        if from.x != to.x && from.y != to.y {
            if self.connectivity != Connectivity::EightNoCornerCut {
                return None;
            }
            let c1 = NavCell::new(to.x, from.y);
            let c2 = NavCell::new(from.x, to.y);
            if !self.bounds.contains(c1) || !self.bounds.contains(c2) {
                return None;
            }
            let t1 = self.layer.get([c1.x, c1.y]);
            let t2 = self.layer.get([c2.x, c2.y]);
            if (self.edge_cost)(from, ft, c1, t1).is_none()
                || (self.edge_cost)(from, ft, c2, t2).is_none()
            {
                return None;
            }
        }
        Some(cost)
    }
}

impl<'a, F> Domain for TileDomain<'a, F>
where
    F: Fn(NavCell, TileCell, NavCell, TileCell) -> Option<u16>,
{
    fn bounds(&self) -> Bounds {
        self.bounds
    }

    fn step_cost(&self, from: NavCell, to: NavCell) -> Option<u16> {
        let dx = from.x.abs_diff(to.x);
        let dy = from.y.abs_diff(to.y);
        if dx > 1 || dy > 1 || (dx == 0 && dy == 0) {
            return None;
        }
        self.raw_step(from, to)
    }

    fn neighbors(&self, from: NavCell, out: &mut Vec<(NavCell, u16)>) {
        out.clear();
        for &(dx, dy) in &DIRS_4 {
            if let (Some(nx), Some(ny)) = (from.x.checked_add(dx), from.y.checked_add(dy)) {
                let to = NavCell::new(nx, ny);
                if let Some(c) = self.raw_step(from, to) {
                    out.push((to, c));
                }
            }
        }
        if self.connectivity == Connectivity::EightNoCornerCut {
            for &(dx, dy) in &DIRS_DIAG {
                if let (Some(nx), Some(ny)) = (from.x.checked_add(dx), from.y.checked_add(dy)) {
                    let to = NavCell::new(nx, ny);
                    if let Some(c) = self.raw_step(from, to) {
                        out.push((to, c));
                    }
                }
            }
        }
    }

    fn predecessors(&self, to: NavCell, out: &mut Vec<(NavCell, u16)>) {
        out.clear();
        for &(dx, dy) in &DIRS_4 {
            if let (Some(px), Some(py)) = (to.x.checked_add(dx), to.y.checked_add(dy)) {
                let from = NavCell::new(px, py);
                if let Some(c) = self.raw_step(from, to) {
                    out.push((from, c));
                }
            }
        }
        if self.connectivity == Connectivity::EightNoCornerCut {
            for &(dx, dy) in &DIRS_DIAG {
                if let (Some(px), Some(py)) = (to.x.checked_add(dx), to.y.checked_add(dy)) {
                    let from = NavCell::new(px, py);
                    if let Some(c) = self.raw_step(from, to) {
                        out.push((from, c));
                    }
                }
            }
        }
    }

    fn heuristic(&self, from: NavCell, to: NavCell) -> u32 {
        if self.ortho_unit == 0 {
            return 0;
        }
        match self.connectivity {
            Connectivity::Four => manhattan_scaled(from, to, self.ortho_unit),
            Connectivity::EightNoCornerCut if self.ortho_unit == 10 => octile_10_14(from, to),
            Connectivity::EightNoCornerCut => {
                let dx = u64::from(from.x.abs_diff(to.x));
                let dy = u64::from(from.y.abs_diff(to.y));
                dx.max(dy)
                    .saturating_mul(u64::from(self.ortho_unit))
                    .min(u64::from(u32::MAX)) as u32
            }
        }
    }
}
