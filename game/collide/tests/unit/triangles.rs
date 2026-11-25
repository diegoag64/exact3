//! A triangle tested against a triangle is refused by code: no test of the
//! crate answers two. Inside the crate, since only a source makes a triangle.

use crate::near::{Core, Facet, Triangles};
use crate::pair::{overlaps, swept, STEPS};
use crate::placed::Placed;
use crate::wide::W;

fn triangle(y: f64) -> Placed {
    let t = [
        W::new(0.0, y, 0.0),
        W::new(1.0, y, 0.0),
        W::new(0.0, y, 1.0),
    ];
    Placed::of(Core::Triangle(t, Facet(&Triangles)), 0.0, 0)
}

fn refused(f: impl FnOnce()) {
    let f = std::panic::AssertUnwindSafe(f);
    let why = std::panic::catch_unwind(f).expect_err("two triangles were answered");
    let text = why
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| why.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default();
    assert!(text.starts_with("E0318"), "{text}");
}

#[test]
fn a_triangle_against_a_triangle_is_refused_by_code() {
    let (a, b) = (triangle(0.0), triangle(0.5));
    refused(|| {
        let _ = overlaps(&a, &b);
    });
    refused(|| {
        let _ = swept(&a, W::new(0.0, 1.0, 0.0), &b, STEPS);
    });
}
