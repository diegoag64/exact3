//! Geometry of a core receipt against the host that published the same frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    Equal,
    Unit,
    Differs,
}

pub fn coordinate(core: f64, reference: f64) -> Class {
    if core.is_finite() && core.to_bits() == reference.to_bits() {
        Class::Equal
    } else if (core * 64.).fract() == 0. && (core - reference).abs() <= 1. / 64. {
        Class::Unit
    } else {
        Class::Differs
    }
}

/// The two kinds of difference one checkpoint can show.
#[derive(Debug, Default, PartialEq)]
pub struct Difference {
    pub geometry: Option<String>,
    pub other: Option<String>,
}

impl Difference {
    /// Identical host receipts can be off grid. For a differing receipt only core's
    /// coordinate must be on grid. The bound applies independently to every coordinate.
    pub fn coordinate(&mut self, field: impl FnOnce() -> String, core: f64, interim: f64) {
        let slot = match coordinate(core, interim) {
            Class::Equal => return,
            Class::Unit => &mut self.geometry,
            Class::Differs => &mut self.other,
        };
        slot.get_or_insert_with(|| format!("{}: core {core:?}, interim {interim:?}", field()));
    }
}

impl Difference {
    pub fn scene(core: &super::scene::Scene, interim: &super::scene::Scene) -> Self {
        let mut d = Self::default();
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
