use super::harness::*;
use exact_engine_api::*;

const TIMER: &str = r#"component App
  state identity = 1
  state count = 0
  state draft = "start"
  state visible = true
  action add
    count = count + 1
  action edit(v: string)
    draft = v
  action hide
    visible = false
  task tick when visible key=draft
    after(10, add)
  view
    column testId="root"
      input value=draft input=edit testId="field" aria-label="Draft"
      button press=add testId="add"
        text "Add"
      button press=hide testId="hide"
        text "Hide"
      text `${count}` testId="state"
"#;

fn clocks(real: bool) {
    let mut d = Drive::new(interim(TIMER, 7));
    let start = std::time::Instant::now();
    if real {
        assert_eq!(
            d.e.live_clock(Box::new(
                move || 1000. + start.elapsed().as_secs_f64() * 1000.
            )),
            Verdict::Accepted
        );
    }
    let deadline = d.e.deadline().unwrap();
    assert!(deadline.at_ms.is_finite());
    assert!(deadline.tolerance_ms >= 0.);
    let before = d.capture();
    let verdict = event(&mut d.e, Event::Clock { by_ms: Some(-1.) });
    let after = d.capture();
    unchanged(&before, &after, verdict).unwrap();
    assert_eq!(d.e.state(&["count".into()]).unwrap(), ["0"]);
    d.usable();
    assert_eq!(d.e.state(&["count".into()]).unwrap(), ["1"]);
    if real {
        let due = d.e.deadline().unwrap();
        let wait = due.at_ms - (1000. + start.elapsed().as_secs_f64() * 1000.);
        if wait > 0. {
            std::thread::sleep(std::time::Duration::from_secs_f64(wait / 1000.));
        }
        let now = 1000. + start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(
            event(
                &mut d.e,
                Event::Clock {
                    by_ms: Some(now - due.now_ms)
                }
            ),
            Verdict::Accepted
        );
        assert_eq!(d.e.state(&["count".into()]).unwrap(), ["2"]);
        assert_eq!(d.e.deadline(), None);
    }
    if !real {
        // Cancel the task's owner before its previously armed wake. Clock is current input:
        // it is accepted, but the cancelled task cannot act.
        assert_eq!(press(&mut d.e, "hide"), Verdict::Accepted);
        d.capture();
        let before = d.capture();
        assert_eq!(
            event(&mut d.e, Event::Clock { by_ms: Some(10.) }),
            Verdict::Accepted
        );
        let after = d.capture();
        assert_eq!(before.state, after.state);
        assert_eq!(before.scene.header.revision, after.scene.header.revision);
        assert_eq!(d.e.deadline(), None);
    }
}
#[test]
pub(super) fn completion_deadlines_use_both_seek_and_platform_monotonic_clocks() {
    clocks(false);
    clocks(true);
}

#[test]
pub(super) fn completion_known_clock_has_no_session_or_arming_generation() {
    let mut origin = Drive::new(interim(TIMER, 8));
    let mut target = Drive::new(interim(TIMER, 7));
    let old = origin.e.deadline().unwrap();
    // Re-arm target after a keystroke. An interval captured from the old session/arming is
    // indistinguishable from a current input and can fire the replacement task.
    let field = node(&mut target.e, "field");
    assert_eq!(
        event(
            &mut target.e,
            Event::Text {
                node: field,
                text: "new".into()
            }
        ),
        Verdict::Accepted
    );
    let before = target.capture();
    assert_eq!(
        event(
            &mut target.e,
            Event::Clock {
                by_ms: Some(old.at_ms - old.now_ms)
            }
        ),
        Verdict::Accepted
    );
    let after = target.capture();
    assert_ne!(before.state, after.state);
    assert!(after.scene.header.revision > before.scene.header.revision);
    target.usable();
    // An invalid clock refusal did not poison either engine.
    origin.usable();
}

#[test]
pub(super) fn completion_shell_names_clock_and_scroll_as_unimplemented_and_stays_usable() {
    let mut d = Drive::new(shell(SOURCE, 7));
    let node = node(&mut d.e, "root");
    for input in [
        Event::Clock { by_ms: Some(10.) },
        Event::Scroll {
            node,
            motion: ScrollMotion::By(10.),
            position: None,
        },
    ] {
        let before = d.capture();
        let verdict = event(&mut d.e, input);
        let after = d.capture();
        unchanged(&before, &after, verdict).unwrap();
        assert_eq!(verdict, Verdict::CommitRefused);
        d.usable();
    }
    let plan = contract::compile(TIMER).unwrap();
    assert_eq!(
        exact_engine_shell::Shell::refused_class(&plan),
        Some("timers and sequences")
    );
}
