use exact_engine_api::{Engine, Metrics, Platform, Viewport};
use exact_engine_interim::Interim;
use exact_kernel::{
    svg::{
        scene::{self, Kind},
        Seg,
    },
    NodeType,
};
use serde_json::{json, Value};
struct Text;
impl Platform for Text {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics { width: 40., height: size, baseline: size }
    }
}
pub fn oracle(source: &str) -> Vec<Value> {
    let plan = contract::compile(source).unwrap();
    assert!(!plan.regions.is_empty(), "the reference executes conditional regions");
    assert!(exact_vector::bake(&plan).is_err(), "the reference must execute its conditions");
    let mut engine = Interim::from_plan(
        &plan.encode(),
        1,
        Box::new(Text),
        Viewport { width: 390., height: 844., font: 17. },
        exact_engine_interim::Links::ALL,
    )
    .unwrap();
    engine.open("/").unwrap();
    engine
        .image_layout(|kernel, _, _| {
            kernel
                .preorder_where(&kernel.roots(), |ty, _| ty == NodeType::Svg)
                .into_iter()
                .map(|id| {
                    let node = kernel.node(id).unwrap();
                    let drawing = scene::resolve(kernel, &node, (0., 0., 24., 24.), &|_, _| None, false);
                    assert!(drawing.refused.is_none() && drawing.over.is_none());
                    let mut paths = vec![];
                    drawing.walk(&mut |item| {
                        if let Kind::Shape(shape) = &item.kind {
                            paths.push(
                                shape
                                    .path
                                    .0
                                    .iter()
                                    .map(|s| match *s {
                                        Seg::Move(x, y) => json!([0, x, y]),
                                        Seg::Line(x, y) => json!([1, x, y]),
                                        Seg::Cubic(a, b, c, d, e, f) => {
                                            json!([2, a, b, c, d, e, f])
                                        }
                                        Seg::Close => json!([3]),
                                    })
                                    .collect::<Vec<_>>(),
                            );
                        }
                    });
                    assert!(!paths.is_empty());
                    json!(paths)
                })
                .collect()
        })
        .unwrap()
}

#[allow(dead_code)] // The folding differential reads paths only.
pub fn paint_sites(source: &str) -> Vec<Vec<(u32, u8, String)>> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/vector-bake-combinations");
    let file = dir.join("app.contract");
    std::fs::write(&file, source).unwrap();
    let mut engine = Interim::new(&file, 1).unwrap();
    engine.open("/").unwrap();
    let sites: std::collections::BTreeMap<_, _> =
        engine.scene().into_iter().map(|m| (m.node.unwrap(), m.site as u32)).collect();
    engine
        .image_layout(|kernel, _, _| {
            kernel
                .preorder_where(&kernel.roots(), |ty, _| ty == NodeType::Svg)
                .into_iter()
                .map(|id| {
                    let node = kernel.node(id).unwrap();
                    let drawing = scene::resolve(kernel, &node, (0., 0., 24., 24.), &|_, _| None, false);
                    let mut rows = vec![];
                    drawing.walk(&mut |item| {
                        if let Kind::Shape(shape) = &item.kind {
                            let (channel, paint) = match (&shape.fill, &shape.stroke) {
                                (Some(fill), None) => (0, fill),
                                (None, Some(stroke)) => (1, stroke),
                                _ => panic!("the fixture binds exactly one paint channel"),
                            };
                            rows.push((sites[&item.id], channel, format!("{paint:?}")));
                        }
                    });
                    rows
                })
                .collect()
        })
        .unwrap()
}
