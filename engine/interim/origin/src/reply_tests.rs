use super::*;

const NOTE_APP: &str = r#"shape Note
  id: string
  title: string
collection notes: Note key id origin
  order (id)
"#;

fn open<A: Application>(
    source: &str,
) -> (tempfile::TempDir, Collecting<A>, OriginInterim<'static>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.contract");
    std::fs::write(&path, [NOTE_APP, source].concat()).unwrap();
    std::fs::write(
        dir.path().join("app.json"),
        format!(r#"{{"app":{{"id":{APP:?},"name":"Notes"}}}}"#),
    )
    .unwrap();
    let compiled = contract::compile_path_collection_mapped(&path).unwrap();
    let plan = CollectionPlan::decode_flat(&compiled.envelope, Admission::Open).unwrap();
    let selection = CollectionLinks::FLAT.select(plan).unwrap();
    let viewport = exact_engine_interim::DEFAULT_VIEWPORT;
    let mut engine =
        Collecting::opened_with_application(selection, 7, viewport, origin(), |plan, _| {
            let compiled = exact_engine_interim::Compiled::mapped(
                plan,
                &compiled.map,
                compiled.directory.clone(),
            )?;
            Calling::compiled(&compiled, 7)
        })
        .unwrap();
    let writer = port(&compiled);
    engine.open("/").unwrap();
    present(&mut engine);
    (dir, engine, writer)
}

fn app<A: Application>(source: &str) -> (tempfile::TempDir, Collecting<A>, OriginInterim<'static>) {
    let (dir, mut engine, mut writer) = open::<A>(source);
    assert_eq!(
        serve(&mut engine, &mut writer),
        [CollectionKind::Open, CollectionKind::Read]
    );
    (dir, engine, writer)
}

fn press<A: Application>(engine: &mut Collecting<A>, id: &str) {
    let node = node(engine, id);
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    present(engine);
}

fn owe<A: Application>(engine: &mut Collecting<A>, writer: &mut OriginInterim<'_>) -> Ticket {
    writer.uncertain_next(exact_collection_api::origin::Uncertain::Applied);
    press(engine, "add");
    let [work]: [_; 1] = engine.take_collection_work().try_into().unwrap();
    let CollectionOp::Edit(edit) = work.op else {
        panic!("one edit must be released");
    };
    assert_eq!(
        engine.deliver_collection(&work.capability, CollectionReply::Edited(writer.edit(edit))),
        Verdict::CommitRefused
    );
    Collecting::<A>::collection_info(&work.capability).ticket
}

fn failed(message: &str) -> Reply {
    Reply::Called(Err(CallFailure {
        kind: CallFailureKind::Unavailable,
        message: message.into(),
    }))
}

fn published<A: Application>(engine: &Collecting<A>, from: u64, owed: Ticket) {
    let turns = engine.turns(from);
    assert_eq!(turns.len(), 2, "{turns:?}");
    assert_eq!(turns[1].cause, Cause::Deliver(owed));
    assert_eq!(turns[1].verdict, Verdict::Accepted);
    assert!(engine
        .interim()
        .screen()
        .unwrap()
        .iter()
        .any(|line| line == "Collection failed"));
}

#[test]
fn a_changed_failure_message_wakes_a_projection_with_the_same_retained_value() {
    for retained in [1, 8] {
        let (_dir, mut engine, mut writer) = app::<AppSources>(
            r#"component Notes
  state zero = 0
  resource label = heading() as shape string else empty()
  derive message = match failure(label) { case some(f) => f.message, case none => "" }
  action refresh
    refresh label
  action add
    write notes.add(Note(title=label))
  view
    column
      button "Add" press=add testId="add"
      button "Refresh" press=refresh testId="refresh"
      if failed(notes)
        if message != "denied"
          for i in range(1 / zero) key=i
            text "never"
        text "Collection failed"
      list virtualized=true height=192 estimated-item-height=48
        for n in notes
          text n.title height=48
"#,
        );
        let [first]: [_; 1] = engine.take_calls().try_into().unwrap();
        assert_eq!(
            engine.deliver(&first.capability, label_reply("one")),
            Verdict::Accepted
        );
        for _ in 0..retained {
            press(&mut engine, "add");
            assert_eq!(
                serve(&mut engine, &mut writer).first(),
                Some(&CollectionKind::Edit)
            );
        }
        press(&mut engine, "refresh");
        let [offline]: [_; 1] = engine.take_calls().try_into().unwrap();
        assert_eq!(
            engine.deliver(&offline.capability, failed("offline")),
            Verdict::Accepted
        );
        let owed = owe(&mut engine, &mut writer);
        press(&mut engine, "refresh");
        let [denied]: [_; 1] = engine.take_calls().try_into().unwrap();
        let from = engine.next_turn_index();
        assert_eq!(
            engine.deliver(&denied.capability, failed("denied")),
            Verdict::Accepted
        );
        published(&engine, from, owed);
        assert_eq!(
            engine.runner().unwrap().resource("label"),
            Some(&Value::str("one"))
        );
    }
}

#[test]
fn a_failed_app_mutation_wakes_a_projection_without_writing_a_result() {
    let (_dir, mut engine, mut writer) = app::<AppSources>(
        r#"component Notes
  state zero = 0
  mutation saved as shape string
  action sendNote
    send saved = save()
  action add
    write notes.add(Note(title="one"))
  view
    column
      button "Add" press=add testId="add"
      button "Send" press=sendNote testId="send"
      if failed(notes)
        if pending(saved)
          for i in range(1 / zero) key=i
            text "never"
        text "Collection failed"
      list virtualized=true height=192 estimated-item-height=48
        for n in notes
          text n.title height=48
"#,
    );
    press(&mut engine, "send");
    let [save]: [_; 1] = engine.take_calls().try_into().unwrap();
    assert_eq!(save.target, "saved");
    let owed = owe(&mut engine, &mut writer);
    let from = engine.next_turn_index();
    assert_eq!(
        engine.deliver(&save.capability, failed("denied")),
        Verdict::Accepted
    );
    published(&engine, from, owed);
    assert_eq!(
        engine.runner().unwrap().slot("saved"),
        Some(&Value::Option(None))
    );
}

fn response(body: &[u8]) -> Reply {
    Reply::Response {
        status: 200,
        headers: vec![],
        body: body.to_vec(),
    }
}

#[test]
fn an_equal_http_reply_wakes_the_projection_with_and_without_app_calls() {
    http_wait::<AppSources>(false);
    http_wait::<Declared>(false);
    http_wait::<RequestSet>(true);
}

fn http_wait<A: Application>(request_set: bool) {
    let source = if request_set {
        ""
    } else {
        "source heading() as shape string\n  url \"https://example.test/heading\"\n"
    };
    let args = if request_set { "0" } else { "" };
    let app_call = if A::CALLS {
        "  resource extra = status() as shape string else empty()\n"
    } else {
        ""
    };
    let plan = format!(
        r#"{source}component Notes
  state zero = 0
  resource label = heading({args}) as shape string else empty()
{app_call}  action refresh
    refresh label
  action add
    write notes.add(Note(title=label))
  view
    column
      button "Add" press=add testId="add"
      button "Refresh" press=refresh testId="refresh"
      if failed(notes)
        if pending(label)
          for i in range(1 / zero) key=i
            text "never"
        text "Collection failed"
      list virtualized=true height=192 estimated-item-height=48
        for n in notes
          text n.title height=48
"#
    );
    let (_dir, mut engine, mut writer) = app::<A>(&plan);
    let calls = engine.take_calls();
    assert_eq!(calls.len(), usize::from(A::CALLS));
    if let Some(call) = calls.first() {
        assert_eq!(call.target, "extra");
    }
    let body = if request_set {
        &b"same"[..]
    } else {
        br#""one""#
    };
    let first = engine.take_work();
    assert_eq!(first.len(), if request_set { 2 } else { 1 });
    assert_eq!(
        engine.deliver(&first[0].capability, response(body)),
        Verdict::Accepted
    );
    press(&mut engine, "refresh");
    let equal = engine.take_work();
    assert_eq!(equal.len(), first.len());
    let owed = owe(&mut engine, &mut writer);
    let from = engine.next_turn_index();
    assert_eq!(
        engine.deliver(&equal[0].capability, response(body)),
        Verdict::Accepted
    );
    published(&engine, from, owed);
    assert_eq!(
        engine.runner().unwrap().resource("label"),
        Some(&Value::str("one"))
    );
}

#[test]
fn the_live_reply_precedes_the_publication_unblocked_by_an_abort() {
    for recorded in [false, true] {
        abort_and_reply(recorded, true, false).unwrap();
        abort_and_reply(recorded, false, false).unwrap();
    }
}

#[test]
fn seeded_publication_before_the_live_reply_is_refused_by_turn_order() {
    for recorded in [false, true] {
        assert_eq!(
            abort_and_reply(recorded, true, true),
            Err("the owed publication ran before the live reply")
        );
    }
}

fn abort_and_reply(recorded: bool, live: bool, early_publish: bool) -> Result<(), &'static str> {
    let (_dir, mut engine, mut writer) = open::<Fetches>(
        r#"component Notes
  state zero = 0
  resource label = heading() as shape string else empty()
  resource detail = details() as shape string else empty()
  action add
    write notes.add(Note(title=label))
  view
    column
      button "Add" press=add testId="add"
      if current(notes)
        if pending(detail)
          for i in range(1 / zero) key=i
            text "never"
        text label testId="projected"
      list virtualized=true height=192 estimated-item-height=48
        for n in notes
          text n.title height=48
"#,
    );
    let work = engine.take_work();
    let label = work.iter().find(|work| work.target == "label").unwrap();
    let detail = work.iter().find(|work| work.target == "detail").unwrap();
    let [opening]: [_; 1] = engine.take_collection_work().try_into().unwrap();
    let CollectionOp::Open { app_id, name } = opening.op else {
        panic!("collection open")
    };
    assert_eq!(
        engine.deliver_collection(
            &opening.capability,
            CollectionReply::Opened(writer.open(&app_id, &name))
        ),
        Verdict::Accepted
    );
    let [reading]: [_; 1] = engine.take_collection_work().try_into().unwrap();
    let CollectionOp::Read { from, limit } = reading.op else {
        panic!("initial window")
    };
    assert_eq!(
        engine.deliver_collection(
            &reading.capability,
            CollectionReply::Read(writer.read(&from, false, limit))
        ),
        Verdict::CommitRefused
    );
    let owed = Collecting::<Fetches>::collection_info(&reading.capability).ticket;

    engine
        .engine
        .selected_runner()
        .unwrap()
        .data()
        .application
        .aborted = vec![2];
    let from = engine.next_turn_index();
    let publications = engine.counts().publications;
    if early_publish {
        engine.engine.selected_aborts();
        Collecting::<Fetches>::publish_owed(&mut engine.engine);
    }
    let ready = response(b"ready");
    let delivered = if live {
        &label.capability
    } else {
        &detail.capability
    };
    if recorded {
        let verdict = engine.deliver_recorded(delivered, ready.clone(), |reply| {
            assert!(live);
            assert_eq!(reply, &ready);
        });
        assert_eq!(
            verdict,
            if live {
                Ok(Verdict::Accepted)
            } else {
                Err(Verdict::Cancelled)
            }
        );
    } else {
        assert_eq!(
            engine.deliver(delivered, ready),
            if live {
                Verdict::Accepted
            } else {
                Verdict::Cancelled
            }
        );
    }
    let turns = engine.turns(from);
    assert_eq!(turns.len(), if recorded && !live { 2 } else { 3 });
    assert_eq!(
        turns[0].cause,
        Cause::Deliver(Collecting::<Fetches>::info(&detail.capability).ticket)
    );
    if live
        && turns[1].cause != Cause::Deliver(Collecting::<Fetches>::info(&label.capability).ticket)
    {
        return Err("the owed publication ran before the live reply");
    }
    assert_eq!(turns.last().unwrap().cause, Cause::Deliver(owed));
    assert_eq!(turns.last().unwrap().verdict, Verdict::Accepted);
    assert_eq!(engine.counts().publications - publications, 1);
    assert_ne!(node(&mut engine, "projected"), 0);
    if live {
        press(&mut engine, "add");
        assert_eq!(
            serve(&mut engine, &mut writer).first(),
            Some(&CollectionKind::Edit)
        );
        let saved = writer.read(&Cut::Low, false, 8).unwrap();
        let [row] = saved.rows.as_slice() else {
            panic!("expected one saved note");
        };
        assert_eq!(row.row.fields[1], records::Value::Text("ready".into()));
        assert_eq!(
            engine
                .interim()
                .screen()
                .unwrap()
                .iter()
                .filter(|text| *text == "ready")
                .count(),
            2,
            "the projection and the saved row both contain the delivered label"
        );
    }
    Ok(())
}

fn initial_read(
    engine: &mut Collecting<Fetches>,
    writer: &mut OriginInterim<'_>,
) -> (CollectionCapability, CollectionReply) {
    let [opening]: [_; 1] = engine.take_collection_work().try_into().unwrap();
    let CollectionOp::Open { app_id, name } = opening.op else {
        panic!("collection open")
    };
    assert_eq!(
        engine.deliver_collection(
            &opening.capability,
            CollectionReply::Opened(writer.open(&app_id, &name))
        ),
        Verdict::Accepted
    );
    let [reading]: [_; 1] = engine.take_collection_work().try_into().unwrap();
    let CollectionOp::Read { from, limit } = reading.op else {
        panic!("initial window")
    };
    (
        reading.capability,
        CollectionReply::Read(writer.read(&from, false, limit)),
    )
}

#[test]
fn a_writer_read_settles_a_queued_abort_before_publishing() {
    let (_dir, mut engine, mut writer) = open::<Fetches>(
        r#"component Notes
  state zero = 0
  resource detail = details() as shape string else empty()
  view
    column
      if current(notes)
        if pending(detail)
          for i in range(1 / zero) key=i
            text "never"
        text "Window ready"
      list virtualized=true height=192 estimated-item-height=48
        for n in notes
          text n.title height=48
"#,
    );
    let [detail]: [_; 1] = engine.take_work().try_into().unwrap();
    let (capability, reply) = initial_read(&mut engine, &mut writer);
    let from_turn = engine.next_turn_index();
    let publications = engine.counts().publications;
    engine
        .engine
        .selected_runner()
        .unwrap()
        .data()
        .application
        .aborted = vec![1];
    let verdict = engine.deliver_collection(&capability, reply);
    let turns = engine.turns(from_turn);
    assert_eq!(
        turns
            .iter()
            .map(|turn| turn.cause.clone())
            .collect::<Vec<_>>(),
        [
            Cause::Deliver(Collecting::<Fetches>::info(&detail.capability).ticket),
            Cause::Deliver(Collecting::<Fetches>::collection_info(&capability).ticket),
        ]
    );
    assert_eq!(verdict, Verdict::Accepted);
    assert_eq!(engine.counts().publications - publications, 1);
    assert!(engine
        .interim()
        .screen()
        .unwrap()
        .iter()
        .any(|text| text == "Window ready"));
}

// A real public turn retries what the refused writer reply left owed. Only then is
// the projection held until one of its inputs changes.
fn refuse_owed_again<A: Application>(engine: &mut Collecting<A>, owed: Ticket) {
    let from = engine.next_turn_index();
    press(engine, "check");
    let turns = engine.turns(from);
    assert_eq!(turns.len(), 2, "{turns:?}");
    assert_eq!(
        (turns[1].cause.clone(), turns[1].verdict),
        (Cause::Deliver(owed), Verdict::CommitRefused)
    );
}

#[test]
fn an_equal_reply_can_unblock_the_projection_by_starting_another_request() {
    let (_dir, mut engine, mut writer) = app::<Fetches>(
        r#"component Notes
  state zero = 0
  state enabled = false
  resource label = heading() as shape string else empty()
  resource detail = details() when enabled and not pending(label) as shape string else empty()
  action refresh
    enabled = true
    refresh label
  action check
    zero = zero
  action add
    write notes.add(Note(title=label))
  view
    column
      button "Add" press=add testId="add"
      button "Refresh" press=refresh testId="refresh"
      button "Check" press=check testId="check"
      if failed(notes)
        if not pending(detail)
          for i in range(1 / zero) key=i
            text "never"
        text "Collection failed"
      list virtualized=true height=192 estimated-item-height=48
        for n in notes
          text n.title height=48
"#,
    );
    let [first]: [_; 1] = engine.take_work().try_into().unwrap();
    assert_eq!(
        engine.deliver(&first.capability, response(b"one")),
        Verdict::Accepted
    );
    press(&mut engine, "refresh");
    let [equal]: [_; 1] = engine.take_work().try_into().unwrap();
    assert_eq!(equal.target, "label");
    let owed = owe(&mut engine, &mut writer);
    refuse_owed_again(&mut engine, owed);
    let from = engine.next_turn_index();
    assert_eq!(
        engine.deliver(&equal.capability, response(b"one")),
        Verdict::Accepted
    );
    published(&engine, from, owed);
    let [started]: [_; 1] = engine.take_work().try_into().unwrap();
    assert_eq!(started.target, "detail");
}

#[test]
fn an_equal_reply_retries_a_nonfinite_derive() {
    equal_reply_retries_refused_window(
        "  derive divisor = 1 / (current(notes) and pending(label) ? zero : 1)\n",
        "NonFiniteValue",
    );
}

#[test]
fn an_equal_reply_retries_a_trapping_task_key() {
    equal_reply_retries_refused_window(
        "  task gated when current(notes) and pending(label) key=range(1 / zero).length\n    after(10, add)\n",
        "key",
    );
}

fn equal_reply_retries_refused_window(refusal: &str, expected: &str) {
    let source = format!(
        r#"component Notes
  state zero = 0
  resource label = heading() as shape string else empty()
  action refresh
    refresh label
  action check
    zero = zero
  action add
    write notes.add(Note(title=label))
{refusal}  view
    column
      button "Refresh" press=refresh testId="refresh"
      button "Check" press=check testId="check"
      if current(notes)
        text "Window ready"
      list virtualized=true height=192 estimated-item-height=48
        for n in notes
          text n.title height=48
"#
    );
    let (_dir, mut engine, mut writer) = open::<Fetches>(&source);
    let [first]: [_; 1] = engine.take_work().try_into().unwrap();
    assert_eq!(
        engine.deliver(&first.capability, response(b"one")),
        Verdict::Accepted
    );
    press(&mut engine, "refresh");
    let [label]: [_; 1] = engine.take_work().try_into().unwrap();
    let (capability, reply) = initial_read(&mut engine, &mut writer);
    let refused = engine.next_turn_index();
    assert_eq!(
        engine.deliver_collection(&capability, reply),
        Verdict::CommitRefused,
        "{refusal}"
    );
    let error = engine
        .interim()
        .detail(refused)
        .unwrap()
        .refusal
        .as_deref()
        .unwrap();
    assert!(error.contains(expected), "{error}");
    let owed = Collecting::<Fetches>::collection_info(&capability).ticket;
    refuse_owed_again(&mut engine, owed);
    let from = engine.next_turn_index();
    let publications = engine.counts().publications;
    assert_eq!(
        engine.deliver(&label.capability, response(b"one")),
        Verdict::Accepted
    );
    let turns = engine.turns(from);
    assert_eq!(turns.len(), 2, "{refusal}: {turns:?}");
    assert_eq!(
        (turns[1].cause.clone(), turns[1].verdict),
        (Cause::Deliver(owed), Verdict::Accepted)
    );
    assert_eq!(engine.counts().publications - publications, 1);
    assert!(engine
        .interim()
        .screen()
        .unwrap()
        .iter()
        .any(|line| line == "Window ready"));
}

#[test]
fn an_equal_reply_does_not_retry_for_an_unexecuted_conditional_arm() {
    let (_dir, mut engine, mut writer) = app::<Fetches>(
        r#"component Notes
  state zero = 0
  state enabled = true
  state visible = true
  resource label = heading() as shape string else empty()
  action refresh
    refresh label
  action check
    zero = zero
  action add
    write notes.add(Note(title=label))
  view
    column
      button "Add" press=add testId="add"
      button "Refresh" press=refresh testId="refresh"
      button "Check" press=check testId="check"
      if failed(notes)
        if enabled ? visible : pending(label)
          for i in range(1 / zero) key=i
            text "never"
        text "Collection failed"
      list virtualized=true height=192 estimated-item-height=48
        for n in notes
          text n.title height=48
"#,
    );
    let [first]: [_; 1] = engine.take_work().try_into().unwrap();
    assert_eq!(
        engine.deliver(&first.capability, response(b"one")),
        Verdict::Accepted
    );
    press(&mut engine, "refresh");
    let [equal]: [_; 1] = engine.take_work().try_into().unwrap();
    let owed = owe(&mut engine, &mut writer);
    refuse_owed_again(&mut engine, owed);
    let from = engine.next_turn_index();
    let publications = engine.counts().publications;
    assert_eq!(
        engine.deliver(&equal.capability, response(b"one")),
        Verdict::Accepted
    );
    let turns = engine.turns(from);
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(engine.counts().publications, publications);
    assert!(!engine
        .interim()
        .screen()
        .unwrap()
        .iter()
        .any(|line| line == "Collection failed"));
}

/// A wrong-shaped reply whose failure settlement is refused still lets its target go: the
/// status the owed projection read changed, so the projection is retried and stands.
#[test]
fn a_refused_failure_settlement_retries_the_projection_it_unblocks() {
    let (_dir, mut engine, mut writer) = app::<AppSources>(
        r#"component Notes
  state zero = 0
  resource label = heading() as shape string else empty()
  action refresh
    refresh label
  action add
    write notes.add(Note(title=label))
  view
    column
      button "Add" press=add testId="add"
      button "Refresh" press=refresh testId="refresh"
      if failed(label)
        if not failed(notes)
          for i in range(1 / zero) key=i
            text "never"
      if failed(notes)
        if pending(label)
          for i in range(1 / zero) key=i
            text "never"
        text "Collection failed"
      list virtualized=true height=192 estimated-item-height=48
        for n in notes
          text n.title height=48
"#,
    );
    let [first]: [_; 1] = engine.take_calls().try_into().unwrap();
    assert_eq!(
        engine.deliver(&first.capability, label_reply("one")),
        Verdict::Accepted
    );
    press(&mut engine, "refresh");
    let [again]: [_; 1] = engine.take_calls().try_into().unwrap();
    let owed = owe(&mut engine, &mut writer);
    let from = engine.next_turn_index();
    let wrong = Reply::Called(Ok(Value::Number(12.).to_bytes()));
    assert_eq!(
        engine.deliver(&again.capability, wrong),
        Verdict::ReplyRefused
    );
    assert_eq!(engine.turns(from)[0].verdict, Verdict::ReplyRefused);
    published(&engine, from, owed);
}

/// An equal reply whose parse writes the store changes what a store-reading resource
/// answers: the owed projection that read it is retried and stands.
#[test]
fn a_store_writing_equal_reply_retries_the_projection() {
    let (_dir, mut engine, mut writer) = app::<Fetches<true>>(
        r#"component Notes
  state zero = 0
  resource label = noted() as shape string else empty()
  resource kept = kept() as shape string else empty()
  action refresh
    refresh label
  action check
    zero = zero
  action add
    write notes.add(Note(title=label))
  view
    column
      button "Add" press=add testId="add"
      button "Refresh" press=refresh testId="refresh"
      button "Check" press=check testId="check"
      if failed(notes)
        if kept == "1"
          for i in range(1 / zero) key=i
            text "never"
        text "Collection failed"
      list virtualized=true height=192 estimated-item-height=48
        for n in notes
          text n.title height=48
"#,
    );
    let [first]: [_; 1] = engine.take_work().try_into().unwrap();
    assert_eq!(
        engine.deliver(&first.capability, response(b"one")),
        Verdict::Accepted
    );
    press(&mut engine, "refresh");
    let [equal]: [_; 1] = engine.take_work().try_into().unwrap();
    assert_eq!(
        engine.runner().unwrap().resource("kept"),
        Some(&Value::str("1"))
    );
    let owed = owe(&mut engine, &mut writer);
    refuse_owed_again(&mut engine, owed);
    let from = engine.next_turn_index();
    assert_eq!(
        engine.deliver(&equal.capability, response(b"one")),
        Verdict::Accepted
    );
    published(&engine, from, owed);
    assert_eq!(
        engine.runner().unwrap().resource("kept"),
        Some(&Value::str("2"))
    );
}

/// A writer read refused while `detail` is pending owes the window; the app aborts `detail`.
fn owed_with_queued_abort() -> (
    tempfile::TempDir,
    Collecting<Fetches>,
    Vec<Work<Capability>>,
) {
    let (dir, mut engine, mut writer) = open::<Fetches>(
        r#"component Notes
  state zero = 0
  resource label = heading() as shape string else empty()
  resource detail = details() as shape string else empty()
  view
    column
      if current(notes)
        if pending(detail)
          for i in range(1 / zero) key=i
            text "never"
        text "Window ready"
      list virtualized=true height=192 estimated-item-height=48
        for n in notes
          text n.title height=48
"#,
    );
    let work = engine.take_work();
    let label = work.iter().find(|work| work.target == "label").unwrap();
    assert_eq!(
        engine.deliver(&label.capability, response(b"one")),
        Verdict::Accepted
    );
    let (capability, reply) = initial_read(&mut engine, &mut writer);
    assert_eq!(
        engine.deliver_collection(&capability, reply),
        Verdict::CommitRefused
    );
    let runner = engine.engine.selected_runner().unwrap();
    runner.data().application.aborted = vec![2];
    (dir, engine, work)
}

/// A reply the door refuses settles no queued abort and publishes nothing; the next entry
/// settles the abort and then publishes the window.
#[test]
fn a_refused_reply_settles_no_abort_and_publishes_nothing() {
    for recorded in [false, true] {
        let (_dir, mut engine, work) = owed_with_queued_abort();
        let label = work.iter().find(|work| work.target == "label").unwrap();
        let detail = work.iter().find(|work| work.target == "detail").unwrap();
        let from = engine.next_turn_index();
        let publications = engine.counts().publications;
        let reply = response(b"again");
        let refused = if recorded {
            let verdict = engine.deliver_recorded(&label.capability, reply, |_| {
                panic!("a refused reply is not recorded as admitted")
            });
            verdict.unwrap_err()
        } else {
            engine.deliver(&label.capability, reply)
        };
        assert_eq!(refused, Verdict::Consumed, "recorded: {recorded}");
        let turns = engine.turns(from);
        assert!(
            turns.iter().all(|turn| turn.cause
                == Cause::Deliver(Collecting::<Fetches>::info(&label.capability).ticket)),
            "recorded: {recorded}: {turns:?}"
        );
        assert_eq!(engine.counts().publications, publications);
        assert_eq!(engine.run(), Verdict::Accepted);
        let causes: Vec<_> = engine
            .turns(from)
            .into_iter()
            .map(|turn| turn.cause)
            .collect();
        let abort = Cause::Deliver(Collecting::<Fetches>::info(&detail.capability).ticket);
        assert!(causes.contains(&abort), "{causes:?}");
        assert_eq!(engine.counts().publications - publications, 1);
        assert!(engine
            .interim()
            .screen()
            .unwrap()
            .iter()
            .any(|text| text == "Window ready"));
    }
}

/// A resize settles the abort the app queued before it publishes the window, so the window
/// does not read the aborted request as pending. A refused resize, of height zero, settles no
/// abort and publishes nothing.
#[test]
fn a_resize_settles_queued_aborts_before_publishing() {
    let (_dir, mut engine, work) = owed_with_queued_abort();
    let detail = work.iter().find(|work| work.target == "detail").unwrap();
    let abort = Cause::Deliver(Collecting::<Fetches>::info(&detail.capability).ticket);
    let from = engine.next_turn_index();
    let publications = engine.counts().publications;
    let viewport = exact_engine_interim::DEFAULT_VIEWPORT;
    let flat = Viewport {
        height: 0.,
        ..viewport
    };
    assert_eq!(engine.resize(flat), Verdict::AppRefused);
    let turns = engine.turns(from);
    assert!(turns.iter().all(|turn| turn.cause != abort), "{turns:?}");
    assert_eq!(engine.counts().publications, publications);
    let runner = engine.engine.selected_runner().unwrap();
    assert_eq!(
        runner.data().application.aborted,
        [2],
        "the abort stays queued"
    );
    let taller = Viewport {
        height: viewport.height + 96.,
        ..viewport
    };
    assert_eq!(engine.resize(taller), Verdict::Accepted);
    let turns = engine.turns(from);
    let at = turns.iter().position(|turn| turn.cause == abort);
    let last = turns.last().unwrap();
    assert!(at.is_some_and(|at| at + 1 < turns.len()), "{turns:?}");
    assert_eq!(last.verdict, Verdict::Accepted, "{turns:?}");
    assert_eq!(engine.counts().publications - publications, 1);
    assert!(engine
        .interim()
        .screen()
        .unwrap()
        .iter()
        .any(|text| text == "Window ready"));
}

/// HTTP work for every source; with `KEEPS`, the app may keep `noted` in its store.
#[derive(Default)]
struct Fetches<const KEEPS: bool = false> {
    next: u64,
    aborted: Vec<u64>,
    noted: u32,
}

impl<const KEEPS: bool> DataSource for Fetches<KEEPS> {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        unreachable!("the fixture answers with HTTP work")
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        _: &[Value],
    ) -> Result<Answer, DataError> {
        // `kept()` answers from the store; a reply to `noted()` writes it.
        if source == "kept" {
            return Ok(Answer::Now(Value::str(store.get("noted").unwrap_or(""))));
        }
        self.next += 1;
        let mut request = Request::get(&format!("https://example.test/{source}"));
        request.fetch = Some(self.next);
        Ok(Answer::Later(request))
    }

    fn take_aborted(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.aborted)
    }

    fn grants(&self) -> &str {
        match KEEPS {
            true => "net.fetch https://example.test\nsecret.keep noted",
            false => "",
        }
    }

    fn parse(
        &mut self,
        store: &mut Store,
        source: &str,
        _: &[Value],
        reply: Outcome,
    ) -> Result<exact_runner::Answer, DataError> {
        if source == "noted" {
            self.noted += 1;
            store.set("noted", &self.noted.to_string()).unwrap();
        }
        match reply {
            Outcome::Response(response) => {
                Ok(Value::str(std::str::from_utf8(&response.body).unwrap()).into())
            }
            Outcome::Failed { message, .. } => Err(DataError::Unavailable(message)),
            other => panic!("unexpected outcome {other:?}"),
        }
    }
}

impl<const KEEPS: bool> TicketHistory for Fetches<KEEPS> {
    fn finished_ticket(&mut self, _: Ticket, _: Verdict) {}
    fn ticket_verdict(&self, _: Ticket) -> Option<Verdict> {
        None
    }
    #[cfg(exact_app_calls)]
    fn keep_finished_tickets(&self) -> bool {
        false
    }
    #[cfg(exact_app_calls)]
    fn visit_ticket(&self) {}
}

impl<const KEEPS: bool> Answering for Fetches<KEEPS> {
    const CALLS: bool = false;
    type Clock = <Declared as Answering>::Clock;
    fn fresh() -> Self {
        Self::default()
    }
    fn issued(&mut self, _: &RequestOut, _: &InterimCapability) -> bool {
        false
    }
    fn released(&mut self) -> Vec<Call<InterimCapability>> {
        Vec::new()
    }
    fn land(&mut self, _: &Plan, _: Ticket, reply: Reply) -> Result<Outcome, String> {
        exact_engine_interim::http(reply)
    }
    fn wrote(_: &mut Runner<Self>, _: Verdict, _: &mut Vec<exact_engine_api::Write>) {}
}

impl<const KEEPS: bool> Application for Fetches<KEEPS> {
    fn wrote_from<S: DataSource>(
        _: &mut Runner<S>,
        _: fn(&mut S) -> &mut Self,
        _: Verdict,
        _: &mut Vec<exact_engine_api::Write>,
    ) {
    }
}
