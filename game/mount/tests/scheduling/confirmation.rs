use super::*;

fn reply_to(d: Drawable, body: ReplyBody) -> Reply {
    Reply {
        submission: d.submission,
        generation: d.generation,
        body,
    }
}

fn lost(d: Drawable) -> Reply {
    reply_to(
        d,
        ReplyBody::DeviceLost {
            generation: d.generation,
        },
    )
}

#[test]
fn a_lost_surface_is_closed_when_its_holder_is_answered() {
    let mut h = Host::new();
    h.frame(clock(0, 0, P)).unwrap();
    h.replies(&[lost(h.drawable.unwrap())]);
    let end = h.handle.end_window(WindowId::INITIAL, WallTime(4)).unwrap();
    assert_eq!(
        end.wait(Duration::ZERO),
        WindowEnd::TimedOut { first: true }
    );
    h.handle.unmount(WallTime(5), false).unwrap();
    assert!(matches!(h.mount.turn(BOUND).unwrap(), Turn::Ended));
    assert_eq!(end.wait(Duration::ZERO), WindowEnd::Completed);
    let t = h.trace.borrow();
    let completion = t.log.iter().position(|s| *s == "completion").unwrap();
    assert!(
        t.log[..completion].contains(&"native closed"),
        "{:?}",
        t.log
    );
}

// Open the world's own envelope at its save mark and run its first live tick.
fn reopen(bytes: &[u8], at: WallTime) -> interim::Interim {
    let mut world = interim::Interim::new("{}").unwrap();
    assert!(world.load(bytes, at));
    world.tape = Some(Vec::new());
    world
        .shaders(Format::Rgba8Unorm, 7, &mut |_| Ok(()))
        .unwrap();
    world.view(facts()).unwrap();
    for t in [0, P] {
        world
            .frame(
                clock(t, t, P),
                &mut Frame {
                    commands: vec![],
                    bytes: vec![],
                },
            )
            .unwrap();
    }
    world
}

#[test]
fn the_stop_save_and_the_live_world_agree_on_the_absence() {
    let (mount, handle, trace) =
        script::open_fixture("{}", None, Format::Rgba8Unorm, true).unwrap();
    let mut h = Host::from_parts(mount, handle, trace.clone());
    h.handle.stop(WallTime(10)).unwrap();
    h.handle
        .end_window(WindowId::INITIAL, WallTime(20))
        .unwrap();
    h.handle
        .window(
            WindowId(2),
            script::Window::default(),
            facts(),
            WallTime(30),
        )
        .unwrap();
    h.handle.start(WallTime(40)).unwrap();
    h.frame(clock(0, 0, P)).unwrap();
    h.frame(clock(P, P, P)).unwrap();
    let t = trace.borrow();
    let saved = reopen(t.saved.as_ref().unwrap(), WallTime(10));
    let away = |w: &interim::Tick| w.away;
    assert_eq!(
        (
            t.tape.iter().find_map(away),
            saved.tape.unwrap().iter().find_map(away)
        ),
        (Some(30), Some(0))
    );
    assert_eq!(
        t.states,
        [
            (Event::Interrupt, WallTime(10)),
            (Event::Hide, WallTime(20)),
            (Event::Show, WallTime(30)),
            (Event::Restore, WallTime(40))
        ]
    );
}

fn focus_save(n: usize) {
    let mut h = Host::new();
    for _ in 0..n {
        h.post(1, "set 17").unwrap();
    }
    h.handle.focus(HostTime(2), WallTime(10), false).unwrap();
    h.mount.turn(BOUND).unwrap();
    let t = h.trace.borrow();
    let bytes = t.saved.as_ref().unwrap();
    let world = reopen(bytes, WallTime(10));
    assert!(!world.play.focused, "focus after reopening with {n} posts");
    let tape = world.tape.unwrap();
    let inputs = &tape[0].inputs;
    assert_eq!(inputs.len(), n + 1);
    assert_eq!(inputs.last(), Some(&Message::Focus(false)));
    assert!(inputs[..n]
        .iter()
        .all(|i| matches!(i, Message::Post(s) if s.as_ref() == "set 17")));
    assert_eq!(t.saves, [WallTime(10)]);
    assert!(Host::mount("{}", Some(bytes), Format::Rgba8Unorm)
        .unwrap()
        .aside
        .is_none());
}

#[test]
fn focus_loss_is_in_the_envelope_that_it_requested() {
    focus_save(1);
}

#[test]
fn a_reserved_loss_is_durable_behind_every_ordinary_input() {
    focus_save(MAX_INPUTS);
}

#[test]
fn a_presentation_ready_during_detach_is_measured_before_loss() {
    let mut h = Host::new();
    h.frame(clock(0, 0, P)).unwrap();
    h.post(P, "set 1").unwrap();
    h.frame(clock(P, P, P)).unwrap();
    let d = h.drawable.unwrap();
    {
        let mut t = h.trace.borrow_mut();
        t.lose_at_end = true;
        t.during_detach.extend([
            lost(d),
            reply_to(
                d,
                ReplyBody::Presentation(Presentation::Presented { at: 77 }),
            ),
        ]);
    }
    h.handle.end_window(WindowId::INITIAL, WallTime(3)).unwrap();
    h.mount.turn(BOUND).unwrap();
    let t = h.trace.borrow();
    assert!(t.readings.contains(&Reading::Input {
        stamp: HostTime(P),
        shown: HostTime(77)
    }));
    assert_eq!(t.events.iter().filter(|e| **e == Event::Lose).count(), 1);
}

#[test]
fn loss_measures_a_shown_picture_whose_commit_has_yet_to_arrive() {
    let mut h = Host::new();
    h.frame(clock(0, 0, P)).unwrap();
    h.post(P, "set 1").unwrap();
    h.trace.borrow_mut().hold_commits = true;
    h.frame(clock(P, P, P)).unwrap();
    let d = h.drawable.unwrap();
    h.presented(d, HostTime(81));
    assert!(h.measurements.is_empty());
    h.replies(&[lost(d)]);
    assert_eq!(h.measurements, [(HostTime(P), HostTime(81))]);
    assert_eq!(h.mount.counts().presented, 1);
}

#[test]
fn an_omitted_present_waits_for_commands_without_a_ticket() {
    let mut h = Host::mount(r#"{"start":0}"#, None, Format::Rgba8Unorm).unwrap();
    h.trace.borrow_mut().hold_commits = true;
    h.trace.borrow_mut().mismatch = true;
    assert!(h.frame(clock(0, 0, P)).unwrap().1.picture().is_none());
    assert!(h.trace.borrow().expiry_requests.is_empty());
    h.trace.borrow_mut().now = 3_000_000_000;
    assert!(matches!(
        h.mount.turn(BOUND).unwrap(),
        Turn::Wait(Next::Rest)
    ));
    h.replies(&[reply_to(h.drawable.unwrap(), ReplyBody::Committed)]);
    h.trace.borrow_mut().mismatch = false;
    assert!(h
        .frame(clock(3_000_000_000, 3_000_000_000, P))
        .unwrap()
        .1
        .picture()
        .is_some());
}

#[test]
fn the_world_receives_one_skip_and_redraws_the_owed_picture() {
    let mut h = Host::mount(r#"{"start":0}"#, None, Format::Rgba8Unorm).unwrap();
    h.frame(clock(0, 0, P)).unwrap();
    let d = h.drawable.unwrap();
    let r = reply_to(d, ReplyBody::PresentSkipped { surface: SURFACE });
    h.replies(&[r.clone(), r]);
    let skips = h
        .trace
        .borrow()
        .delivered
        .iter()
        .filter(|r| {
            matches!(
                r.body,
                ReplyBody::PresentSkipped { .. }
                    | ReplyBody::Presentation(Presentation::PresentSkipped)
            )
        })
        .count();
    assert_eq!(skips, 1);
    assert!(h.frame(clock(P, P, P)).unwrap().1.picture().is_some());
}

#[test]
fn a_fault_of_the_only_picture_redraws_at_rest() {
    let mut h = Host::mount(r#"{"start":0}"#, None, Format::Rgba8Unorm).unwrap();
    h.frame(clock(0, 0, P)).unwrap();
    h.replies(&[reply_to(
        h.drawable.unwrap(),
        ReplyBody::Fault {
            command_index: None,
            reason: "command failed".into(),
        },
    )]);
    assert!(h.frame(clock(P, P, P)).unwrap().1.picture().is_some());
    assert!(!h.trace.borrow().delivered.iter().any(|r| matches!(
        r.body,
        ReplyBody::PresentSkipped { .. } | ReplyBody::Presentation(Presentation::PresentSkipped)
    )));
    assert_eq!(h.mount.counts(), Outcomes::default());
}

#[test]
fn unmount_retires_a_world_that_never_received_a_view() {
    let (mut handle, notices) = channel();
    let end = handle.end_window(WindowId::INITIAL, WallTime(1)).unwrap();
    let mut mount = Mount::open(
        Forecast::new(1.try_into().unwrap()).unwrap(),
        Recorder::new(1, Capabilities(0)),
        notices,
        Launch {
            at: WallTime(0),
            make: interim::ROW.make,
            args: "{}",
            kept: None,
            window: (),
            facts: facts(),
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(end.wait(Duration::ZERO), WindowEnd::Completed);
    handle.unmount(WallTime(2), true).unwrap();
    assert!(matches!(mount.turn(BOUND).unwrap(), Turn::Ended));
    assert!(mount.host().saved.is_some());
}

#[test]
fn a_silent_notifier_wakes_at_the_earliest_picture_expiry() {
    let mut h = Host::mount(r#"{"start":0}"#, None, Format::Rgba8Unorm).unwrap();
    h.trace.borrow_mut().earlier_expiry = Some((SubmissionId(1), 27));
    h.frame(clock(0, 0, P)).unwrap();
    assert!(matches!(
        h.mount.turn(BOUND).unwrap(),
        Turn::Wait(Next::Sleep(HostTime(27)))
    ));
    let t = h.trace.clone();
    h.trace.borrow_mut().on_update = Some(Box::new(move |_| {
        assert_eq!(t.borrow().deadlines.last(), Some(&Some(27)));
        t.borrow_mut().now = 27;
    }));
    assert!(h
        .mount
        .run(BOUND)
        .unwrap_err()
        .why
        .0
        .contains("presentation expiry"));
}

#[test]
fn a_binding_acquired_before_an_end_is_released_at_completion() {
    let (mut mount, handle, t) = script::open("{}", None, Format::Rgba8Unorm).unwrap();
    let handle = std::rc::Rc::new(handle);
    let sender = handle.clone();
    t.borrow_mut().after_binding = Some(Box::new(move || {
        let end = sender.end_window(WindowId::INITIAL, WallTime(1)).unwrap();
        assert_eq!(
            end.wait(Duration::ZERO),
            WindowEnd::TimedOut { first: true }
        );
    }));
    t.borrow_mut().update = Some(clock(0, 0, P));
    mount.turn(BOUND).unwrap();
    assert_eq!(t.borrow().releases_at_completion, [1]);
    assert!(t.borrow().frames.is_empty());
}
