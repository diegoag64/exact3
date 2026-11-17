//! The lowering's claims that need no browser: what it refuses by name,
//! what becomes a row, the arc error bound, and the record's byte form.

use std::path::Path;

use exact_vector::lower::lower_plan;
#[path = "../../trials/vectors/src/seed.rs"]
mod seed;
use exact_vector::record::{encode, Dynamic, Geometry, Paint, Seg};
use seed::Seed;

fn plan(dir: &str) -> exact_plan::Plan {
    contract::compile_path(&Path::new(env!("CARGO_MANIFEST_DIR")).join(dir).join("app.contract")).unwrap()
}

#[test]
fn what_is_not_built_is_refused_by_name() {
    let (records, refusals) = lower_plan(&plan("tests/refused"), None);
    assert!(records.is_empty(), "a refused svg yields no record");
    let said: Vec<&str> = refusals.iter().map(|r| r.what.as_str()).collect();
    for name in [
        "<defs>",
        "<use>",
        "<text>",
        "<clipPath>",
        "<mask>",
        "<pattern>",
        "<marker>",
        "<filter>",
        "<symbol>",
        "<svg> is not drawn",
        "a dynamic d",
        "a dynamic r",
        "transform-origin",
        "gradients and patterns",
        "has an error after its first 2 segments",
        "cx Str(\"50%\")",
        "clip-path",
        "vector-effect",
        "paint-order",
        "marker-start",
        "svg-mask",
        "filter Str",
    ] {
        assert!(said.iter().any(|w| w.contains(name)), "{name} is refused by name: {said:#?}");
    }
    assert!(refusals.iter().all(|r| !r.fix.is_empty()), "every refusal carries its fix");
    assert!(!said.iter().any(|w| w.contains("Fill")), "a state-bound fill is a row, not a refusal");
}

#[test]
fn a_fill_bound_to_state_is_a_row() {
    let plan = contract::compile(
        "component App\n  state on = false\n  view\n    svg width=24 height=24 viewBox=\"0 0 24 24\" color=(on ? \"red\" : \"blue\")\n      rect width=4 height=4 fill=(on ? \"red\" : \"blue\") stroke=\"currentColor\"\n",
    )
    .unwrap();
    let (records, refusals) = lower_plan(&plan, None);
    assert_eq!(refusals, vec![]);
    let r = &records[0].record;
    let shape = r.nodes[0].shape.as_ref().unwrap();
    assert_eq!(r.rows.iter().map(|r| r.what).collect::<Vec<_>>(), vec![Dynamic::Color, Dynamic::Fill]);
    assert_eq!(
        (shape.fill, shape.stroke),
        (Paint::Row(1), Paint::Row(0)),
        "currentColor under a bound color reads its row"
    );
}

/// Each arc becomes cubics of at most 90°, whose radial error is at most
/// 2.8e-4 of the radius (the bound of a 90° cubic is 2.73e-4).
#[test]
fn arcs_stay_within_the_stated_error_bound() {
    let mut worst: f64 = 0.0;
    for (large, sweep) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        for r in [1.0f64, 7.0, 120.0] {
            let d = format!("M{} 0 A{r} {r} 0 {large} {sweep} 0 {r}", r);
            let path = exact_kernel::svg::parse_d_whole(&d).unwrap();
            let mut at = (r, 0.0);
            for seg in &path.0 {
                if let exact_kernel::svg::Seg::Cubic(a, b, c, dd, e, f) = *seg {
                    let p = [at, (a as f64, b as f64), (c as f64, dd as f64), (e as f64, f as f64)];
                    for i in 0..=200 {
                        let t = i as f64 / 200.0;
                        let u = 1.0 - t;
                        let x = u * u * u * p[0].0
                            + 3.0 * u * u * t * p[1].0
                            + 3.0 * u * t * t * p[2].0
                            + t * t * t * p[3].0;
                        let y = u * u * u * p[0].1
                            + 3.0 * u * u * t * p[1].1
                            + 3.0 * u * t * t * p[2].1
                            + t * t * t * p[3].1;
                        // Both arcs between (r, 0) and (0, r) lie on a circle about (0, 0) or (r, r).
                        let e1 = ((x * x + y * y).sqrt() - r).abs();
                        let e2 = (((x - r).powi(2) + (y - r).powi(2)).sqrt() - r).abs();
                        worst = worst.max(e1.min(e2) / r);
                    }
                    at = p[3];
                }
            }
        }
    }
    assert!(worst <= 2.8e-4, "radial error {worst}");
    assert!(worst > 1e-4, "the bound is tight, not vacuous: {worst}");
}

#[test]
fn seeds_change_what_they_name() {
    let corpus = plan("../trials/vectors/corpus");
    let (base, _) = lower_plan(&corpus, None);
    for seed in [Seed::SweepInverted, Seed::RelativeAsAbsolute, Seed::MissingClose] {
        let (seeded, _) = lower_plan(&corpus, Some(&|d| seed::rewrite(d, seed)));
        let changed = base.iter().zip(&seeded).filter(|(a, b)| a.record != b.record).count();
        assert!(changed > 0, "{seed:?} changes some record");
    }
}

#[test]
fn compact_forms_are_smaller_than_their_segments() {
    let (records, refusals) = lower_plan(&plan("../trials/vectors/corpus"), None);
    assert_eq!(refusals, vec![]);
    assert!(records.len() >= 60 && records.iter().map(|r| r.record.nodes.len()).sum::<usize>() >= 100);
    for l in &records {
        for n in &l.record.nodes {
            if let Some(Geometry::Ellipse { .. } | Geometry::Rect { .. }) = n.shape.as_ref().map(|s| &s.geometry) {
                let mut as_path = l.record.clone();
                for m in &mut as_path.nodes {
                    if let Some(s) = &mut m.shape {
                        s.geometry = Geometry::Path(s.geometry.segments());
                    }
                }
                assert!(encode(&l.record).len() < encode(&as_path).len());
            }
        }
    }
    let segs = |r: &[Seg]| r.len();
    assert_eq!(segs(&Geometry::Ellipse { cx: 0.0, cy: 0.0, rx: 1.0, ry: 1.0 }.segments()), 6);
}

#[test]
fn baking_keeps_the_fixture_and_refuses_bound_geometry_before_publication() {
    let p = plan("../apps/apple-vectors");
    let bytes = exact_vector::bake(&p).unwrap();
    assert_eq!(u32::from_le_bytes(bytes[..4].try_into().unwrap()), 5);
    let p = contract::compile(
        "component App\n  state d = \"M0 0L4 4\"\n  view\n    svg width=24 height=24\n      path d=d\n",
    )
    .unwrap();
    let refusal = exact_vector::bake(&p).unwrap_err();
    assert!(refusal.contains("dynamic d"), "{refusal}");
    assert!(refusal.contains("literal"), "{refusal}");
}
