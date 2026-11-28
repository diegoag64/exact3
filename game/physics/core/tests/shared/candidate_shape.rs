//! Names and references used by the spatial shape acceptance instruments.
use exact_game_physics_core::{ShapeRef, ShapeSource};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Candidate {
    Prism,
    PointHull,
}

impl Candidate {
    pub(crate) const ALL: [Self; 2] = [Self::Prism, Self::PointHull];

    pub(crate) fn source(self) -> ShapeSource {
        ShapeSource::Sealed(match self {
            Self::Prism => ShapeRef {
                table_kind: 1,
                ordinal: 1,
            },
            // Point-built hulls enter the existing convex table.
            Self::PointHull => ShapeRef {
                table_kind: 1,
                ordinal: 2,
            },
        })
    }
}
