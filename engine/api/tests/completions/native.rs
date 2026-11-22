//! The optional receiver checks node lifetime, but has no session or UI-generation lease.
use super::harness::*;
use exact_engine_api::*;
use exact_engine_interim::Interim;
use exact_scene::{NativeEvent, Target};

const SOURCE: &str = r#"routes nav
  home "/"
component App
  state identity = 1
  state count = 0
  state draft = "start"
  state visible = true
  state disabled = false
  action add
    count = count + 1
  action hide
    visible = false
  action disable
    disabled = true
  action navigate(value: string)
    count = count + 1
  action cancel
    count = count + 1
    preventDefault()
  action focusField
    draft = "focused"
  action blurField
    draft = "blurred"
  view
    column navigationKey="root" navigate=navigate
      button press=add testId="add"
        text "Add"
      button press=hide testId="hide"
        text "Hide"
      button press=disable testId="disable"
        text "Disable"
      if visible
        input focus=focusField blur=blurField disabled=disabled testId="field" aria-label="Draft"
        button press=add disabled=disabled testId="action"
          text "Action"
        dialog id="dialog" close=add cancel=cancel testId="dialog"
          text "Dialog"
      text `${count}` testId="state"
"#;
fn target(d: &mut Drive<Interim>, id: &str) -> Target {
    let node = node(&mut d.e, id);
    Target::new(
        d.shown.header.revision,
        node,
        d.shown.item(node).unwrap().node.generation,
    )
}
fn input(target: Target, kind: NativeEvent) -> Event {
    let Target {
        revision,
        node,
        generation,
    } = target;
    Event::Native {
        target: Target::new(revision, node, generation),
        kind,
        request: 37,
        value: "/".into(),
    }
}
#[test]
pub(super) fn completion_native_identity_matrix() {
    let count = NativeEvent::SPELLINGS.split_whitespace().count();
    assert!(
        count >= 4 + 2 * usize::from(cfg!(exact_canvas_field_events)),
        "the native product must accept every current callback kind"
    );
    for kind in (0..count as u32)
        .map(|id| NativeEvent::of(id).expect("each declared native kind is accepted"))
    {
        let (id, draft) = match kind {
            NativeEvent::Activate | NativeEvent::Navigate => ("action", "start"),
            NativeEvent::Close | NativeEvent::RequestClose => ("dialog", "start"),
            #[cfg(exact_canvas_field_events)]
            NativeEvent::Focus => ("field", "focused"),
            #[cfg(exact_canvas_field_events)]
            NativeEvent::Blur => ("field", "blurred"),
        };
        let mut d = Drive::new(interim(SOURCE, 7));
        let t = if id == "field" {
            target(&mut d, id)
        } else {
            // The core callbacks still accept a foreign target with an unshown revision.
            let mut origin = Drive::new(interim(SOURCE, 8));
            let mut t = target(&mut origin, id);
            t.revision = u64::MAX;
            t
        };
        let before = d.capture();
        assert_eq!(d.e.post(input(t, kind)), Verdict::Queued);
        assert_eq!(
            d.capture().state,
            before.state,
            "native input waits for its turn"
        );
        assert_eq!(d.e.run(), Verdict::Accepted);
        assert_ne!(
            d.capture().state,
            before.state,
            "{kind:?}: the callback runs its handler"
        );
        assert_eq!(
            d.e.state(&["draft".into()]).unwrap(),
            [serde_json::to_string(draft).unwrap()]
        );
        if kind == NativeEvent::RequestClose {
            let decision = d.e.native_decision();
            assert_eq!((decision.request, decision.allowed), (37, 0));
        }
        d.usable();
        for fault in ["node-generation", "retired-owner", "disabled-owner"] {
            let mut d = Drive::new(interim(SOURCE, 7));
            let mut t = target(&mut d, id);
            match fault {
                "node-generation" => t.generation += 1,
                "retired-owner" => assert_eq!(press(&mut d.e, "hide"), Verdict::Accepted),
                "disabled-owner" => {
                    if id == "dialog" {
                        continue;
                    }
                    assert_eq!(press(&mut d.e, "disable"), Verdict::Accepted);
                }
                _ => unreachable!(),
            }
            let before = d.capture();
            let verdict = event(&mut d.e, input(t, kind));
            assert_eq!(verdict, Verdict::Dropped, "{kind:?}: {fault}");
            unchanged(&before, &d.capture(), verdict).unwrap();
            d.usable();
        }
    }
    let mut d = Drive::new(shell(super::harness::SOURCE, 7));
    let node = node(&mut d.e, "add");
    let t = Target::new(
        d.shown.header.revision,
        node,
        d.shown.item(node).unwrap().node.generation,
    );
    let before = d.capture();
    let verdict = event(&mut d.e, input(t, NativeEvent::Activate));
    assert_eq!(verdict, Verdict::CommitRefused);
    unchanged(&before, &d.capture(), verdict).unwrap();
    d.usable();
}
