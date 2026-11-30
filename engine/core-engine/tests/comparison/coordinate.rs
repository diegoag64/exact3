//! Geometry of a core frame beside the current engine's frame of the same node.
//!
//! The core's geometry is judged against the pinned browser through the solvers of LLP
//! 1186 (`browser.rs`); this comparison is evidence beside that. The solvers compute in
//! sixty-fourths of a point and the current engine in binary32, so LLP 1190 C10 gives
//! each coordinate one of three classes, and no coordinate borrows from another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// The same bits.
    Equal,
    /// The core's coordinate is on the grid and at most one unit from the current
    /// engine's.
    Unit,
    Differs,
}

/// The solvers' unit in points.
pub const UNIT: f64 = 1. / 64.;

/// What ends the detail of a summed difference.
pub const SUMMED: &str = ", a unit a measured text";

/// A coordinate at its nearest unit: where the hit points of a control are taken.
pub fn snapped(v: f64) -> f64 {
    (v / UNIT).round() * UNIT
}

fn on_grid(v: f64) -> bool {
    (v / UNIT).fract() == 0.
}

/// The class of one coordinate.
pub fn coordinate(core: f64, reference: f64) -> Class {
    if core.is_finite() && core.to_bits() == reference.to_bits() {
        Class::Equal
    } else if on_grid(core) && (core - reference).abs() <= UNIT {
        Class::Unit
    } else {
        Class::Differs
    }
}

/// The kinds of difference one checkpoint can show.
#[derive(Debug, Default, PartialEq)]
pub struct Difference {
    /// Within the unit.
    pub geometry: Option<String>,
    /// Past the unit, on the grid and within one unit for each measured text of the
    /// scene: each measured size is brought to the grid once and a frame sums several.
    /// It differs, and is kept apart so that the work list counts its family by name.
    pub summed: Option<String>,
    pub other: Option<String>,
    /// The scene's measured texts.
    pub measured: usize,
}

impl Difference {
    /// The class applies independently to every coordinate, and the first difference
    /// of each kind is kept.
    pub fn coordinate(&mut self, field: impl FnOnce() -> String, core: f64, interim: f64) {
        let class = coordinate(core, interim);
        if class == Class::Equal {
            return;
        }
        let summed = class == Class::Differs
            && on_grid(core)
            && (core - interim).abs() <= UNIT * self.measured as f64;
        let slot = match class {
            Class::Unit => &mut self.geometry,
            _ if summed => &mut self.summed,
            _ => &mut self.other,
        };
        slot.get_or_insert_with(|| {
            let mark = if summed { SUMMED } else { "" };
            format!("{}: core {core:?}, interim {interim:?}{mark}", field())
        });
    }
}

impl Difference {
    pub fn scene(core: &super::scene::Scene, interim: &super::scene::Scene) -> Self {
        let mut d = Self {
            measured: core.measured(),
            ..Self::default()
        };
        let note = |slot: &mut Option<String>, detail: String| {
            slot.get_or_insert(detail);
        };
        if let Some(detail) = core.first_difference(&interim) {
            note(&mut d.other, detail);
        }
        if core.count != interim.count {
            let (a, b) = (core.count, interim.count);
            note(&mut d.other, format!("node count: core {a}, interim {b}"));
        }
        for (key, a) in &core.geometry {
            match (
                a.as_f64(),
                interim.geometry.get(key).and_then(|b| b.as_f64()),
            ) {
                (Some(a), Some(b)) => d.coordinate(|| format!("node {} {}", key.0, key.1), a, b),
                _ => note(
                    &mut d.other,
                    format!("{key:?}: core {a}, interim {:?}", interim.geometry.get(key)),
                ),
            }
        }
        if let Some((key, b)) = interim
            .geometry
            .iter()
            .find(|(key, _)| !core.geometry.contains_key(*key))
        {
            note(&mut d.other, format!("{key:?}: core absent, interim {b}"));
        }
        d
    }
}
