use super::*;
use exact_core_scene::NativeEvent;
use exact_engine_interim::Links;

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

#[cfg(not(feature = "shown-archive"))]
type Source = captured::both::Source;
#[cfg(feature = "shown-archive")]
type Source = captured::shown::Source;

#[derive(Clone, Copy, Debug)]
enum Input {
    Text,
    Key,
    Hover,
}
impl Input {
    fn event(self, target: Target) -> Event {
        let (kind, value) = match self {
            Self::Text => {
                return Event::Text {
                    node: target.node,
                    text: "new".into(),
                }
            }
            Self::Key => (NativeEvent::Key, "x\nKeyX\nfalse\nfalse"),
            Self::Hover => (NativeEvent::HoverEnter, ""),
        };
        Event::Native {
            target,
            kind,
            request: 0,
            value: value.into(),
        }
    }

    fn post(self, raw: *mut c_void, target: Target, shown: ShownIdentity) -> bool {
        let mut queued = false;
        let accepted = unsafe {
            match self.event(target) {
                Event::Text { text, .. } => {
                    exact_images_text(raw, &target, &shown, text.as_ptr(), text.len(), &mut queued)
                }
                Event::Native { kind, value, .. } => exact_images_native(
                    raw,
                    &target,
                    &shown,
                    kind as u32,
                    0,
                    value.as_ptr(),
                    value.len(),
                    &mut queued,
                ),
                _ => unreachable!(),
            }
        };
        accepted && queued
    }
}

fn order(input: Input, rows: usize, overtakes: bool) -> Result<(), String> {
    let plan = contract::compile(&format!(
        r#"component App
  state visible = true
  state draft = "old"
  state changes = 0
  action remove
    visible = false
  action edit(value: string)
    draft = value
    changes = changes + 1
  action hearKey(value: string)
    changes = changes + 1
  action hearHover(entered: bool)
    changes = changes + 1
  view
    column
      image "symbol:star"
      button "Remove" press=remove testId="remove"
      if visible
        input value=draft input=edit key=hearKey hover=hearHover testId="owner" aria-label="owner"
      for row in range({rows}) key=row
        text `${{row}}`
"#,
    ))
    .unwrap()
    .encode();
    let mut session = ImageSession::<Source>::build::<true>(7, || {
        let mut engine = Calling::from_plan_inputs::<false>(
            &plan,
            7,
            Box::new(Fixed),
            exact_engine_interim::DEFAULT_VIEWPORT,
            Links::ALL,
        )?;
        engine.install_field_policy();
        engine.install_key_receiver();
        engine.install_hover_receiver();
        Ok(engine)
    })
    .unwrap();
    let revision = unsafe { Box::from_raw(session.take(None).cast::<Revision>()) };
    assert!(revision.nodes.len() >= rows);
    let h = revision.header;
    assert_eq!(
        session
            .images
            .acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    let shown = unsafe { *Box::from_raw(capture(&mut session)) };
    let mut find = |name: &str| {
        let Ok(Answered::Node(Some(node))) = session.base.engine().unwrap().sync(Question::Find {
            test_id: name.into(),
        }) else {
            panic!("missing {name}")
        };
        let item = session.images.producer.snapshot().item(node).unwrap();
        Target::new(h.revision, node, item.node.generation)
    };
    let remove = find("remove");
    let owner = find("owner");
    let raw = (&mut session as *mut ImageSession<Source>).cast();
    let before = session.base.engine().unwrap().turns(0).len();
    let mut queued = false;
    assert!(unsafe { exact_images_press(raw, &remove, &shown, &mut queued) } && queued);
    assert!(input.post(raw, owner, shown));
    if overtakes {
        // The broken bridge lets the second post reach dispatch before the queued press.
        session.pending.swap(0, 1);
    }
    let started = std::time::Instant::now();
    assert!(unsafe { exact_images_run(raw) });
    assert!(unsafe { exact_images_run(raw) });
    let turns = session.base.engine().unwrap().turns(0);
    let changes = session
        .base
        .engine()
        .unwrap()
        .engine
        .state(&["changes".into()])
        .unwrap();
    eprintln!("{input:?} with {rows} retained rows, overtakes={overtakes}: {} turns, state={changes:?}, {:?}", turns.len() - before, started.elapsed());
    if turns.len() != before + 1 || changes != ["0"] {
        return Err(format!("{input:?} ran a turn before its owner retired"));
    }
    assert!(matches!(
        &turns[before].cause, Cause::Event(Event::Press { node }) if *node == remove.node
    ));
    assert!(session.pending.is_empty());
    Ok(())
}

#[test]
fn an_image_press_retires_the_later_edit_key_and_hover_before_they_run() {
    for rows in [8, 64] {
        for input in [Input::Text, Input::Key, Input::Hover] {
            order(input, rows, false).unwrap();
            assert_eq!(
                order(input, rows, true),
                Err(format!("{input:?} ran a turn before its owner retired"))
            );
        }
    }
}
