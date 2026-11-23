use super::*;
use exact_engine_api::{Answered, DrawSession, Platform, Question};
use exact_engine_interim::{Calling, Links};
use exact_scene::{Metrics, Snapshot, Target};

struct Fixed;
impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 20.,
            height: size,
            baseline: size,
        }
    }
}

#[test]
fn canvas_with_a_key_receiver_admits_edits_and_presses_after_publication() {
    let plan = contract::compile(
        r#"component App
  state value = "A"
  state taps = 0
  action edit(text: string)
    value = text
  action key(name: string)
    taps = taps + 10
  action press
    taps = taps + 1
  view
    column
      canvas surface=tile width=40 height=40
      input input=edit key=key value=value testId="field" aria-label="Editor"
      button "Tap" press=press testId="button"
      text `${value}:${taps}` testId="read"
"#,
    )
    .unwrap()
    .encode();
    let core = Calling::<InputSource>::from_plan_inputs::<true>(
        &plan,
        7,
        Box::new(Fixed),
        Viewport {
            width: 390.,
            height: 700.,
            font: 17.,
        },
        Links::ALL,
    )
    .unwrap();
    let mut engine = Drawing::new(core, DrawSession::new(7).advance(), &["tile"], 1.).unwrap();
    engine.install_field_policy();
    engine.install_key_receiver();
    let mut session = Session::prepared::<true>(engine).unwrap();
    let engine = session.engine().unwrap();
    let publication = engine.engine.take_canvas_revision().unwrap().unwrap();
    let mut snapshot = Snapshot::default();
    snapshot.apply(&publication.scene).unwrap();
    assert_eq!(
        engine
            .engine
            .acknowledge_canvas(&publication.acknowledgement),
        Verdict::Accepted
    );
    let h = publication.scene.header;
    let target = |engine: &mut Interim, id: &str| {
        let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find { test_id: id.into() })
        else {
            panic!("missing {id}");
        };
        Target::new(
            h.revision,
            node,
            snapshot.item(node).unwrap().node.generation,
        )
    };
    let field = target(&mut engine.engine, "field");
    let button = target(&mut engine.engine, "button");
    let read = target(&mut engine.engine, "read").node;
    let raw = (&mut session as *mut Session).cast::<c_void>();
    unsafe {
        let shown = shown_native::exact_canvas_shown_identity(raw);
        assert!(!shown.is_null());
        assert!(!crate::exact_session_text(raw, &field, b"B".as_ptr(), 1));
        assert!(!crate::exact_session_press(raw, &button));
        let mut queued = false;
        let text =
            shown_native::exact_canvas_post_text(raw, &field, shown, b"B".as_ptr(), 1, &mut queued);
        assert!(queued);
        let mut ran = false;
        let text_ran = shown_native::exact_canvas_run_native(raw, &mut ran);
        assert!(ran);
        let press = shown_native::exact_canvas_post_press(raw, &button, shown, &mut queued);
        assert!(queued);
        let press_ran = shown_native::exact_canvas_run_native(raw, &mut ran);
        assert!(ran);
        shown_native::exact_canvas_shown_identity_release(shown);
        assert_eq!([text, text_ran, press, press_ran], [true; 4]);
    }
    let engine = session.engine().unwrap();
    assert_eq!(
        engine.sync(Question::Text { node: read }),
        Ok(Answered::Texts(vec!["B:1".into()]))
    );
    assert_eq!(engine.turns(0).len(), 3);
}
