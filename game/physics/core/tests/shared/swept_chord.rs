//! Segment intersections in binary64 for the rediscovery reference.

/// Fractions of a segment inside an open slab centred on zero. An empty
/// interval has its upper end below its lower end.
pub fn slab(origin: f64, delta: f64, half: f64) -> (f64, f64) {
    if delta == 0. {
        return if origin.abs() < half {
            (0., 1.)
        } else {
            (1., 0.)
        };
    }
    let a = (-half - origin) / delta;
    let b = (half - origin) / delta;
    (a.min(b).max(0.), a.max(b).min(1.))
}

pub fn crosses_box<const D: usize>(origin: [f64; D], delta: [f64; D], half: [f64; D]) -> bool {
    let (mut enter, mut leave) = (0f64, 1f64);
    for i in 0..D {
        let (lo, hi) = slab(origin[i], delta[i], half[i]);
        enter = enter.max(lo);
        leave = leave.min(hi);
    }
    enter < leave
}
