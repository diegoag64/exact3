//! Compare the analysis visits with the admitted plan's body tables.

use exact_plan::{Plan, RegionKind};
use std::collections::HashSet;

macro_rules! body_kinds {
    ($($kind:ident => $name:literal: $count:expr),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        pub(super) enum Kind { $($kind),+ }

        const NAMES: &[&str] = &[$($name),+];

        fn expected(plan: &Plan) -> BodyCounts {
            BodyCounts([$($count(plan)),+])
        }
    };
}

body_kinds! {
    Action => "actions": |p: &Plan| p.actions.len(),
    Derive => "derives": |p: &Plan| p.derives.len(),
    Binding => "render bindings": |p: &Plan| p.bindings.len(),
    Region => "render regions": |p: &Plan| p.regions.len(),
    Key => "render keys": |p: &Plan| p.regions.iter().filter(|r| r.kind == RegionKind::Each).count(),
    Handler => "handlers": |p: &Plan| p.handlers.len(),
    Argument => "arguments": |p: &Plan| p.args.len(),
    Timer => "timer expressions": |p: &Plan| 2 * p.timers.len(),
    Sequence => "sequence expressions": |p: &Plan| 8 * p.sequences.len(),
    SurfaceArgument => "surface arguments": |p: &Plan| p.surface_args.len(),
    State => "state initializers": |p: &Plan| p.slots.len(),
    Resource => "resources": |p: &Plan| p.resources.len(),
}

#[derive(Clone, Copy, Debug, Default)]
struct BodyCounts([usize; NAMES.len()]);

/// Body counts from the plan tables and from the analysis visits.
#[derive(Clone, Copy, Debug, Default)]
pub struct Coverage {
    expected: BodyCounts,
    visited: BodyCounts,
}

impl Coverage {
    /// Counts for each kind as (name, visited, expected).
    pub fn rows(&self) -> impl Iterator<Item = (&'static str, usize, usize)> {
        NAMES
            .iter()
            .copied()
            .zip(self.visited.0)
            .zip(self.expected.0)
            .map(|((name, visited), expected)| (name, visited, expected))
    }
}

#[derive(Default)]
pub(super) struct Visited {
    bodies: HashSet<(Kind, u64)>,
    counts: BodyCounts,
}

impl Visited {
    pub(super) fn record(&mut self, kind: Kind, id: u64) {
        if self.bodies.insert((kind, id)) {
            self.counts.0[kind as usize] += 1;
        }
    }

    pub(super) fn finish(self, plan: &Plan) -> Coverage {
        Coverage {
            expected: expected(plan),
            visited: self.counts,
        }
    }
}
