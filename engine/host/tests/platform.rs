use exact_engine_api::*;
use exact_engine_host::{valid, Host, Measure};
use exact_kernel::{Kernel, NodeType, Offer, Op, PropId, PropValue};
use exact_scene::{Facts, Snapshot};
use std::rc::Rc;
struct Fixed;
impl Platform for Fixed {
    fn measure(&self, _: &str, _: f32, _: f32) -> Metrics {
        Metrics {
            width: 123.,
            height: 47.,
            baseline: 31.,
        }
    }
}
#[test]
fn platform_metrics_reach_the_published_scene() {
    let mut kernel = Kernel::new(Box::new(Measure(Rc::new(Fixed))));
    kernel
        .apply(
            0,
            1,
            &[
                Op::CreateView {
                    id: 1,
                    node_type: NodeType::Text,
                },
                Op::SetProp {
                    id: 1,
                    prop: PropId::Text,
                    value: PropValue::Str("hello".into()),
                },
                Op::AttachRoot { id: 1 },
            ],
        )
        .unwrap();
    kernel
        .compute_layout(1, Offer::definite(320., 568.))
        .unwrap();
    let mut host = Host::new(7).unwrap();
    let r = host.next(&kernel, &Facts::default()).unwrap().unwrap();
    let mut snapshot = Snapshot::default();
    snapshot.apply(&r).unwrap();
    assert_eq!(snapshot.item(1).unwrap().node.height, 47.);
    assert_eq!(
        host.acknowledge(Acknowledgement::new(7, r.header.revision, 1)),
        Verdict::Accepted
    );
    assert!(host.next(&kernel, &Facts::default()).unwrap().is_none());
}
#[test]
fn invalid_viewports_are_refused() {
    let good = Viewport {
        width: 320.,
        height: 568.,
        font: 17.,
    };
    assert!(valid(good));
    for value in [0., -1., f32::INFINITY, f32::NAN] {
        for v in [
            Viewport {
                width: value,
                ..good
            },
            Viewport {
                height: value,
                ..good
            },
            Viewport {
                font: value,
                ..good
            },
        ] {
            assert!(!valid(v));
        }
    }
}
