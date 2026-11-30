use exact_engine_api::{Answered, Cause, Engine, Event, Node, Question, Verdict};
use exact_engine_interim::Interim;

fn open(source: &str) -> Interim {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app.contract");
    std::fs::write(&app, source).unwrap();
    let mut engine = Interim::new(&app, 1).unwrap();
    engine.open("/").unwrap();
    engine
}

fn node(engine: &mut Interim, test_id: &str) -> Node {
    match engine.sync(Question::Find {
        test_id: test_id.into(),
    }) {
        Ok(Answered::Node(Some(node))) => node,
        other => panic!("missing {test_id}: {other:?}"),
    }
}

fn event(engine: &mut Interim, event: Event) -> Verdict {
    assert_eq!(engine.post(event), Verdict::Queued);
    engine.run()
}

fn press(engine: &mut Interim, test_id: &str) -> Verdict {
    let node = node(engine, test_id);
    event(engine, Event::Press { node })
}

fn refusal(engine: &Interim, cause: &str) {
    let turn = engine.turns(0).pop().unwrap();
    assert!(matches!(turn.cause, Cause::Event(Event::Press { .. })));
    let detail = engine
        .detail(turn.index)
        .unwrap()
        .refusal
        .as_deref()
        .unwrap();
    assert!(detail.contains(cause), "{detail}");
}

fn seek_source(nested: bool, preceding_seek: bool) -> String {
    let target = if preceding_seek { 180 } else { 80 };
    let request = if nested {
        r#"scrollIntoView("inner", 80, row=80)"#.to_string()
    } else {
        format!(r#"scrollIntoView("feed", {target})"#)
    };
    let rows = if nested {
        r#"          column
            time datetime=((j + divisor) * 60000) format="timer"
            list id="inner" virtualized=true height=60 estimated-item-height=20
              for child in range(100) key=child
                column
                  text `${child}`
                  for probe in range(1 / (j == 80 and child == 80 ? divisor : 1)) key=probe
                    text "probe"
"#
        .to_string()
    } else {
        format!(
            r#"          column
            text `${{j}}`
            for probe in range(1 / (j == {target} ? divisor : 1)) key=probe
              text "probe"
"#
        )
    };
    format!(
        r#"component App
  state label = "old"
  state divisor = 1
  action first
    scrollIntoView("feed", 80)
  action edit
    label = "new"
    divisor = 0
    {request}
  action read
    label = "read"
  view
    column
      button press=first testId="first"
        text "first"
      button press=edit testId="edit"
        text "edit"
      button press=read testId="read"
        text "read"
      text label testId="label"
      time datetime=(divisor * 60000) format="timer"
      list id="feed" testId="feed" virtualized=true height=60 estimated-item-height=20
        for j in range(256) key=j
{rows}"#
    )
}

fn seek_refusal(nested: bool, preceding_seek: bool) {
    let mut engine = open(&seek_source(nested, preceding_seek));
    if preceding_seek {
        assert_eq!(press(&mut engine, "first"), Verdict::Accepted);
    }
    assert_eq!(press(&mut engine, "edit"), Verdict::CommitRefused);
    refusal(&engine, "RangeCount");
    assert_eq!(engine.state(&["label".into()]).unwrap(), ["\"old\""]);
    following_read(&mut engine);
}

/// The kernel ends a document whose later phase refused and restores what the
/// applied phase wrote (LLP 1196 D1b), so the next action is accepted.
fn following_read(engine: &mut Interim) {
    assert_eq!(press(engine, "read"), Verdict::Accepted);
    assert_eq!(engine.state(&["label".into()]).unwrap(), ["\"read\""]);
}

#[test]
#[ignore = "reachable refusal after the first document phase"]
fn outer_seek_refuses_in_a_later_phase() {
    seek_refusal(false, false);
}

#[test]
#[ignore = "reachable refusal after mounting the outer row's list"]
fn nested_seek_refuses_in_a_later_phase() {
    seek_refusal(true, false);
}

#[test]
#[ignore = "reachable refusal while replacing an accepted seek"]
fn a_later_seek_refuses_with_an_earlier_seek_already_present() {
    seek_refusal(false, true);
}

#[test]
fn nested_seek_can_refuse_while_probing_rows_it_would_never_mount() {
    for candidates in [1, 8] {
        for divisor in [0, 1] {
            let source = format!(
                r#"component App
  state divisor = 1
  state label = "old"
  action edit
    divisor = {divisor}
    label = "new"
    scrollIntoView("inner", 999, row=80)
  action read
    label = "read"
  view
    column
      button press=edit testId="edit"
        text "edit"
      button press=read testId="read"
        text "read"
      text label testId="label"
      for owner in range({candidates}) key=owner
        list virtualized=true height=60 estimated-item-height=20
          for j in range(100) key=j
            column
              text `${{j}}` testId=`row-${{owner}}-${{j}}`
              for probe in range(1 / (owner == {last} and j == 80 ? divisor : 1)) key=probe
                text "probe"
              list id="inner" virtualized=true height=60 estimated-item-height=20
                for child in range(1) key=child
                  text `${{child}}`
"#,
                last = candidates - 1,
            );
            let mut engine = open(&source);
            let target_exists = |engine: &mut Interim, owner: usize| {
                matches!(
                    engine.sync(Question::Find {
                        test_id: format!("row-{owner}-80"),
                    }),
                    Ok(Answered::Node(Some(_)))
                )
            };
            for owner in 0..candidates {
                assert!(!target_exists(&mut engine, owner));
            }
            if divisor == 0 {
                assert_eq!(press(&mut engine, "edit"), Verdict::CommitRefused);
                refusal(&engine, "RangeCount");
                following_read(&mut engine);
            } else {
                assert_eq!(press(&mut engine, "edit"), Verdict::Accepted);
                for owner in 0..candidates {
                    assert!(!target_exists(&mut engine, owner));
                }
                assert_eq!(press(&mut engine, "read"), Verdict::Accepted);
            }
        }
    }
}

#[test]
fn a_valid_plan_can_reach_kernel_batch_validation_in_a_seek_phase() {
    let mut source = String::from(
        r#"component App
  state label = "old"
  action edit
    label = "new"
    scrollIntoView("feed", 80)
  action read
    label = "read"
  view
    column
      button press=edit testId="edit"
        text "edit"
      button press=read testId="read"
        text "read"
      text label testId="label"
      list id="feed" virtualized=true height=60 estimated-item-height=20
        for j in range(100) key=j
          column
            text `${j}`
            if j == 80
"#,
    );
    for depth in 0..129 {
        source.push_str(&format!("{}column\n", " ".repeat(14 + 2 * depth)));
    }
    source.push_str(&format!("{}text \"deep\"\n", " ".repeat(14 + 2 * 129)));
    let mut engine = open(&source);
    assert_eq!(press(&mut engine, "edit"), Verdict::CommitRefused);
    refusal(&engine, "TooDeep");
    following_read(&mut engine);
}

#[test]
fn a_valid_plan_can_reach_kernel_batch_validation_on_an_ordinary_apply() {
    let mut source = String::from(
        r#"component App
  state shown = false
  state label = "old"
  action edit
    shown = true
    label = "new"
  action read
    label = "read"
  view
    column
      button press=edit testId="edit"
        text "edit"
      button press=read testId="read"
        text "read"
      text label testId="label"
      if shown
"#,
    );
    for depth in 0..129 {
        source.push_str(&format!("{}column\n", " ".repeat(8 + 2 * depth)));
    }
    source.push_str(&format!("{}text \"deep\"\n", " ".repeat(8 + 2 * 129)));
    let mut engine = open(&source);
    let before = engine.walk().unwrap();
    assert_eq!(press(&mut engine, "edit"), Verdict::CommitRefused);
    refusal(&engine, "TooDeep");
    assert_eq!(engine.walk().unwrap(), before);
    assert_eq!(press(&mut engine, "read"), Verdict::Accepted);
    assert_eq!(engine.state(&["label".into()]).unwrap(), ["\"read\""]);
    let mut control = open(&source);
    assert_eq!(press(&mut control, "read"), Verdict::Accepted);
    assert_eq!(engine.walk().unwrap(), control.walk().unwrap());
}

#[test]
fn covered_lists_cannot_queue_held_edges_through_the_host() {
    use exact_engine_api::{Acknowledgement, Observation, ScrollMotion};
    use exact_scene::{Observed, Phase, Snapshot};

    let mut engine = open(
        r#"routes nav
  tab home "/"
    detail "/detail"
component App
  state edges = 0
  action show
    nav = push(nav, "/detail")
  action edge
    edges = edges + 1
  view
    main navigationKey=`${top(nav).id}` navigationBack="back"
      for visit in stack(nav) key=visit.id
        column navigationKey=`${visit.id}`
          if visit.name == "home"
            button press=show testId="show"
              text "detail"
            list virtualized=true height=64 width=64 estimated-item-height=32 reach-margin="0px" reachend=edge testId="list"
              for row in range(8) key=row
                text `${row}` height=32
          else
            text "detail"
"#,
    );
    let list = node(&mut engine, "list");
    let scroll = Event::Scroll {
        node: list,
        motion: ScrollMotion::End,
        position: None,
    };
    let mut snapshot = Snapshot::default();
    let present = |engine: &mut Interim, snapshot: &mut Snapshot| {
        while let Some(revision) = engine.take_revision().unwrap() {
            let h = revision.header;
            snapshot.apply(&revision).unwrap();
            assert_eq!(
                engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
                Verdict::Accepted
            );
        }
    };
    present(&mut engine, &mut snapshot);
    let generation = snapshot.item(list).unwrap().node.generation;
    assert_eq!(press(&mut engine, "show"), Verdict::Accepted);
    // The acknowledged home is still on screen while the engine has selected detail.
    assert_eq!(event(&mut engine, scroll.clone()), Verdict::Dropped);
    let observe = |snapshot: &Snapshot| Event::Observed {
        record: Observation {
            session: 1,
            revision: snapshot.header.revision,
            generation: snapshot.header.generation,
            node: list,
            node_generation: generation,
            interaction: 1,
            kind: Observed::Scroll as u32,
            phase: Phase::Changed as u32,
            value_offset: 0,
            value_count: 3,
        },
        value: b"192".to_vec(),
    };
    assert_eq!(event(&mut engine, observe(&snapshot)), Verdict::Dropped);
    present(&mut engine, &mut snapshot);
    assert_eq!(event(&mut engine, scroll.clone()), Verdict::Dropped);
    assert_eq!(event(&mut engine, observe(&snapshot)), Verdict::Dropped);
    assert_eq!(engine.state(&["edges".into()]).unwrap(), ["0"]);
    assert_eq!(event(&mut engine, Event::Back), Verdict::Accepted);
    assert_eq!(engine.state(&["edges".into()]).unwrap(), ["0"]);
    assert_eq!(event(&mut engine, scroll), Verdict::Accepted);
    assert_eq!(engine.state(&["edges".into()]).unwrap(), ["1"]);
}

#[test]
fn both_edges_can_leave_end_deferred_until_a_host_reply() {
    use exact_engine_api::{Reply, ScrollMotion};

    let mut engine = open(
        r#"shape Page
  title: string

source load() as shape Page
  url "https://list.example/page"

component App
  mutation loaded as shape Page
  state ends = 0
  action start
    send loaded = load()
  action end
    ends = ends + 1
  view
    list virtualized=true height=64 width=64 estimated-item-height=32 reach-margin="0px" reachstart=start reachend=end testId="list"
      for row in [0] key=row
        text `${row}` height=32
"#,
    );
    let list = node(&mut engine, "list");
    let report = || Event::Scroll {
        node: list,
        motion: ScrollMotion::By(0.0),
        position: None,
    };
    assert_eq!(event(&mut engine, report()), Verdict::Accepted);
    let [request] = engine.take_work().try_into().expect("reachstart asks once");
    assert_eq!(request.url, "https://list.example/page");
    assert_eq!(engine.state(&["ends".into()]).unwrap(), ["0"]);
    assert_eq!(
        engine.deliver(
            &request.capability,
            Reply::Response {
                status: 200,
                headers: vec![],
                body: br#"{"title":"ready"}"#.to_vec(),
            }
        ),
        Verdict::Accepted
    );
    assert_eq!(engine.state(&["ends".into()]).unwrap(), ["0"]);
    assert_eq!(event(&mut engine, report()), Verdict::Accepted);
    assert_eq!(engine.state(&["ends".into()]).unwrap(), ["1"]);
    assert!(engine.take_work().is_empty());
}

#[test]
fn a_manual_navigation_root_can_hold_a_list_edge() {
    use exact_engine_api::ScrollMotion;

    let mut engine = open(
        r#"component App
  state selected = "home"
  state edges = 0
  action cover
    selected = "detail"
  action uncover
    selected = "home"
  action edge
    edges = edges + 1
  view
    main navigationKey=selected navigationBack="back"
      column navigationKey="home"
        button press=cover testId="cover"
          text "cover"
        list virtualized=true height=64 width=64 estimated-item-height=32 reach-margin="0px" reachend=edge testId="list"
          for row in range(8) key=row
            text `${row}` height=32
      column navigationKey="detail"
        button press=uncover testId="uncover"
          text "uncover"
"#,
    );
    let list = node(&mut engine, "list");
    let scroll = Event::Scroll {
        node: list,
        motion: ScrollMotion::End,
        position: None,
    };
    assert_eq!(press(&mut engine, "cover"), Verdict::Accepted);
    assert_eq!(event(&mut engine, scroll.clone()), Verdict::Accepted);
    assert_eq!(engine.state(&["edges".into()]).unwrap(), ["0"]);
    assert_eq!(press(&mut engine, "uncover"), Verdict::Accepted);
    assert_eq!(engine.state(&["edges".into()]).unwrap(), ["0"]);
    assert_eq!(event(&mut engine, scroll), Verdict::Accepted);
    assert_eq!(engine.state(&["edges".into()]).unwrap(), ["1"]);
}
