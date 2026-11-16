//! Measurement carries resolved defaults; authored presence stays on the node.
use exact_kernel::text::Paragraph;
use exact_kernel::{
    Kernel, NodeType, Offer, Op, PropId, PropValue, StyleId, StyleProps, StyleValue,
    TextMeasureRequest, TextMeasurer, TextMetrics, TextStyle,
};
use std::{cell::RefCell, rc::Rc};
type Requests = Rc<RefCell<Vec<(Vec<TextStyle>, Paragraph)>>>;
struct Capture(Requests);
impl TextMeasurer for Capture {
    fn measure(&mut self, request: &TextMeasureRequest<'_>) -> TextMetrics {
        self.0.borrow_mut().push((
            request.runs.iter().map(|run| run.style).collect(),
            request.paragraph,
        ));
        TextMetrics {
            width: 40.,
            height: 20.,
            first_baseline: Some(15.),
            pending: false,
        }
    }
}

fn requests(weight: Option<f64>) -> Vec<(Vec<TextStyle>, Paragraph)> {
    let captured = Requests::default();
    let mut kernel = Kernel::new(Box::new(Capture(captured.clone())));
    let mut ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::Text,
        },
        Op::SetProp {
            id: 1,
            prop: PropId::Text,
            value: PropValue::Str("body".into()),
        },
        Op::AttachRoot { id: 1 },
    ];
    if let Some(weight) = weight {
        let mut patch = StyleProps::default();
        patch
            .set_dynamic(StyleId::FontWeight, &StyleValue::Number(weight))
            .unwrap();
        patch.written.set(StyleId::FontWeight);
        ops.push(Op::SetStyle {
            id: 1,
            patch: Box::new(patch),
        });
    }
    kernel.apply(0, 1, &ops).unwrap();
    assert_eq!(
        kernel.node(1).unwrap().style.mask.has(StyleId::FontWeight),
        weight.is_some()
    );
    kernel
        .compute_layout(1, Offer::definite(320., 568.))
        .unwrap();
    let result = captured.borrow().clone();
    assert!(!result.is_empty(), "layout must call the platform measurer");
    result
}

#[test]
fn measurement_probe_observes_a_changed_weight() {
    assert!(requests(None) != requests(Some(700.)));
}

#[test]
fn authored_regular_weight_equals_the_resolved_default() {
    assert!(
        requests(None) == requests(Some(400.)),
        "measurement must carry the resolved regular weight in both cases"
    );
}
