use super::{
    geometry::{sweep, Convex, Point, Witness, Work},
    Query, QueryHit,
};
use crate::{check_vec3, EntityKey, ShapeSource, StepError};
use exact_game_math::{Pose, Vec3};
use exact_game_spatial::Aabb;

enum Geometry {
    Cast(Convex, Point),
    Near(Point, f64),
}

pub struct Request {
    pub bounds: Aabb,
    geometry: Geometry,
    length: f64,
}

fn invalid(label: &'static str) -> StepError {
    StepError::Invalid(label)
}

fn range(max_distance: f32) -> Result<f64, StepError> {
    if max_distance.is_finite() && max_distance >= 0. {
        Ok(max_distance.into())
    } else {
        Err(invalid("query maximum distance"))
    }
}

fn vertex(v: Vec3, planar: bool) -> Result<Point, StepError> {
    check_vec3(v).map_err(|_| invalid("query coordinates"))?;
    Ok(Point::from(Vec3::new(
        v.x,
        v.y,
        if planar { 0. } else { v.z },
    )))
}

/// Relative reach of a request beyond its exact bound, eight binary32 units.
const SLACK: f64 = 8. * f32::EPSILON as f64;

fn point_shape(point: Point) -> Convex {
    Convex::rounded(vec![point], 0.)
}

fn convert_bound(p: Point, lower: bool) -> Result<Vec3, StepError> {
    let mut v = [0.; 3];
    for (i, x) in p.0.into_iter().enumerate() {
        let rounded = x as f32;
        let exact = f64::from(rounded);
        v[i] = if lower && exact > x {
            rounded.next_down()
        } else if !lower && exact < x {
            rounded.next_up()
        } else {
            rounded
        };
        if !v[i].is_finite() {
            return Err(invalid("query bounds"));
        }
    }
    Ok(Vec3::new(v[0], v[1], v[2]))
}

fn envelope(shape: &Convex, delta: Point, padding: f64, planar: bool) -> Result<Aabb, StepError> {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for &point in &shape.vertices {
        for p in [point, point + delta] {
            for axis in 0..3 {
                min[axis] = min[axis].min(p.0[axis] - padding);
                max[axis] = max[axis].max(p.0[axis] + padding);
            }
        }
    }
    if planar {
        min[2] = 0.;
        max[2] = 0.;
    }
    // A leaf's binary32 bound is a few roundings from exact: the request
    // reaches that much further, so no leaf it meets is passed over.
    for axis in 0..3 {
        let slack = (min[axis].abs().max(max[axis].abs()) + padding) * SLACK;
        if !planar || axis < 2 {
            min[axis] -= slack;
            max[axis] += slack;
        }
    }
    Ok(Aabb {
        min: convert_bound(Point(min), true)?,
        max: convert_bound(Point(max), false)?,
    })
}

impl Request {
    pub fn new(
        query: Query,
        planar: bool,
        mut shape: impl FnMut(ShapeSource, Pose) -> Result<Convex, StepError>,
    ) -> Result<Self, StepError> {
        if let Query::Nearest {
            point,
            max_distance,
        } = query
        {
            let point = vertex(point, planar)?;
            let distance = range(max_distance)?;
            let bounds = envelope(&point_shape(point), Point::ZERO, distance, planar)?;
            return Ok(Self {
                bounds,
                geometry: Geometry::Near(point, distance),
                length: 0.,
            });
        }
        let (core, delta) = match query {
            Query::Ray {
                origin,
                direction,
                max_distance,
            } => {
                let origin = vertex(origin, planar)?;
                let direction = vertex(direction, planar)?;
                let distance = range(max_distance)?;
                if direction == Point::ZERO && distance != 0. {
                    return Err(invalid("ray direction"));
                }
                (point_shape(origin), direction.unit() * distance)
            }
            Query::Sweep {
                shape: source,
                pose,
                delta,
            } => (shape(source, pose)?, vertex(delta, planar)?),
            Query::OverlapPoint(p) => (point_shape(vertex(p, planar)?), Point::ZERO),
            Query::OverlapShape {
                shape: source,
                pose,
            } => (shape(source, pose)?, Point::ZERO),
            Query::OverlapRegion { min, max } => {
                let min = vertex(min, planar)?;
                let max = vertex(max, planar)?;
                if (0..3).any(|axis| min.0[axis] > max.0[axis]) {
                    return Err(invalid("query region"));
                }
                (region(min, max, planar), Point::ZERO)
            }
            Query::Nearest { .. } => unreachable!(),
        };
        let length = delta.length();
        if length > f64::from(f32::MAX) * (1. + 4. * f64::EPSILON) {
            return Err(invalid("query segment length"));
        }
        let bounds = envelope(&core, delta, core.radius, planar)?;
        Ok(Self {
            bounds,
            geometry: Geometry::Cast(core, delta),
            length,
        })
    }

    pub fn against(&self, other: &Convex, work: &mut Work) -> Option<Witness> {
        #[cfg(debug_assertions)]
        {
            work.counts.parts += 1;
        }
        match &self.geometry {
            Geometry::Cast(core, delta) => sweep(core, other, *delta, work),
            Geometry::Near(point, distance) => {
                let near = other.nearest(*point, work);
                (near.travel <= *distance).then_some(near)
            }
        }
    }

    pub fn hit(&self, collider: EntityKey, body: EntityKey, witness: Witness) -> QueryHit {
        let fraction = match self.geometry {
            Geometry::Cast(..) => witness.travel,
            Geometry::Near(..) => 0.,
        };
        let distance = match self.geometry {
            Geometry::Cast(..) => self.length * witness.travel,
            Geometry::Near(..) => witness.travel,
        };
        QueryHit {
            collider,
            body,
            distance: crate::norm_zero(distance as f32),
            fraction: crate::norm_zero(fraction as f32),
            point: witness.point.to_vec(),
            normal: witness.normal.to_vec(),
        }
    }
}

fn region(lo: Point, hi: Point, planar: bool) -> Convex {
    let axes: Vec<_> = (0..3).filter(|&i| lo.0[i] != hi.0[i]).collect();
    let mut corner = |bits: usize| {
        let mut point = lo;
        for (bit, &axis) in axes.iter().enumerate() {
            if bits & (1 << bit) != 0 {
                point.0[axis] = hi.0[axis];
            }
        }
        point
    };
    if axes.len() <= 1 {
        return Convex::rounded((0..1 << axes.len()).map(&mut corner).collect(), 0.);
    }
    if axes.len() == 2 {
        let points = [0, 1, 3, 2].into_iter().map(&mut corner).collect();
        if planar {
            return Convex::planar(points, 0.);
        }
        return Convex::spatial(
            points,
            [vec![0, 1, 2, 3]],
            vec![[0, 1], [1, 2], [2, 3], [3, 0]],
            false,
        );
    }
    let faces = [
        [0, 4, 6, 2],
        [1, 3, 7, 5],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 2, 3, 1],
        [4, 5, 7, 6],
    ];
    let edges = (0usize..8)
        .flat_map(|i| {
            [1, 2, 4]
                .into_iter()
                .filter_map(move |bit| (i & bit == 0).then_some([i, i | bit]))
        })
        .collect();
    Convex::spatial(
        (0..8).map(corner).collect(),
        faces.map(Vec::from),
        edges,
        true,
    )
}

pub fn retain(hits: &mut Vec<QueryHit>, hit: QueryHit, budget: usize) {
    let at = hits.partition_point(|old| {
        old.distance
            .total_cmp(&hit.distance)
            .then(old.collider.cmp(&hit.collider))
            .is_lt()
    });
    if at < budget {
        if hits.len() == budget {
            hits.pop();
        }
        hits.insert(at, hit);
    }
}
