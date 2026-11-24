use exact_kernel::{Kernel, ViewId};
use exact_plan::Value;
use exact_runner::{
    Advanced, Answer, DataError, DataSource, Event, Outcome, Request, RequestOut, Response, Runner,
    RunnerError, Store, TIMER_FIRE_LIMIT,
};

fn boot(source: &str) -> Runner<()> {
    boot_with(contract::compile(source).unwrap(), ())
}

fn boot_with<D: DataSource>(plan: exact_plan::Plan, data: D) -> Runner<D> {
    Runner::boot(
        plan,
        data,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

const SOURCE: &str = r#"component App
  state input = 1
  state enabled = true
  state seen = 0
  state fired = 0
  state at = -1
  action apply
    seen = input
    fired = fired + 1
    at = performanceNow()
  action set(value: number)
    input = value
  action enable(value: bool)
    enabled = value
  task sync when enabled key=input
    change(apply)
  view
    text `${seen}`
"#;

#[test]
fn first_active_commit_and_latest_key_run_once_without_advancing_time() {
    let mut r = boot(SOURCE);
    assert_eq!(r.slot("fired"), Some(&Value::Number(0.0)));
    assert_eq!(r.timer_due_ms(), Some(0.0));
    assert_eq!(r.land_then().receipts.len(), 1);
    assert_eq!(r.slot("seen"), Some(&Value::Number(1.0)));
    assert_eq!(r.slot("at"), Some(&Value::Number(0.0)));
    assert_eq!(r.timer_due_ms(), None);
    r.act("set", vec![Value::Number(2.0)]).unwrap();
    r.act("set", vec![Value::Number(3.0)]).unwrap();
    assert_eq!(r.slot("fired"), Some(&Value::Number(1.0)));
    assert_eq!(r.land_then().receipts.len(), 1);
    assert_eq!(r.slot("seen"), Some(&Value::Number(3.0)));
    assert_eq!(r.slot("fired"), Some(&Value::Number(2.0)));
    r.act("set", vec![Value::Number(3.0)]).unwrap();
    assert!(r.land_then().receipts.is_empty());
    assert_eq!(r.now_ms(), 0.0);
}

#[test]
fn closed_gate_discards_pending_work_and_reactivation_runs_the_current_key() {
    let mut r = boot(SOURCE);
    r.act("enable", vec![Value::Bool(false)]).unwrap();
    assert!(r.land_then().receipts.is_empty());
    r.act("set", vec![Value::Number(9.0)]).unwrap();
    assert!(r.advance(10000.0).unwrap().is_empty());
    r.act("enable", vec![Value::Bool(true)]).unwrap();
    assert_eq!(r.slot("seen"), Some(&Value::Number(0.0)));
    r.land_then();
    assert_eq!(r.slot("seen"), Some(&Value::Number(9.0)));
    assert_eq!(r.slot("at"), Some(&Value::Number(10000.0)));
    assert_eq!(r.timer_due_ms(), None);
}

#[test]
fn refused_keys_and_actions_restore_state_without_requeuing_the_firing() {
    let mut r = boot(&SOURCE.replace("key=input", "key=1 / input"));
    r.land_then();
    assert!(r.act("set", vec![Value::Number(0.0)]).is_err());
    assert_eq!(r.slot("input"), Some(&Value::Number(1.0)));
    assert!(r.land_then().receipts.is_empty());
    let mut r = boot(&SOURCE.replace(
        "  view\n",
        "  task valid key=1 / (input - fired)\n    after(100, apply)\n  view\n",
    ));
    assert!(r.land_then().error.is_some());
    assert_eq!(r.slot("fired"), Some(&Value::Number(0.0)));
    assert_eq!(r.tasks()[0].1, None);
    r.act("set", vec![Value::Number(2.0)]).unwrap();
    assert!(r.land_then().error.is_none());
    assert_eq!(r.slot("seen"), Some(&Value::Number(2.0)));
}

#[test]
fn each_change_yields_its_receipt_before_the_next_action() {
    let source = SOURCE.replace("  view\n", "  state copied = -1\n  action copy\n    copied = seen\n  task following key=seen\n    change(copy)\n  task later mount\n    after(5, apply)\n  view\n");
    let mut r = boot(&source);
    let first = r.advance_timed(10.0);
    assert_eq!(first.receipts.len(), 1);
    assert!(first.needs_apply);
    assert_eq!(first.now_ms, 0.0);
    assert_eq!(r.slot("copied"), Some(&Value::Number(-1.0)));
    let second = r.advance_timed(10.0);
    assert_eq!(second.receipts.len(), 1);
    assert!(second.needs_apply);
    assert_eq!(r.slot("copied"), Some(&Value::Number(1.0)));
    let last = r.advance_timed(10.0);
    assert_eq!(last.receipts.len(), 1);
    assert_eq!(last.now_ms, 10.0);
    assert_eq!(r.slot("at"), Some(&Value::Number(5.0)));
}

#[test]
fn ordinary_timer_receipts_precede_the_change_they_queue() {
    let source = SOURCE.replace("enabled = true", "enabled = false").replace(
        "  view\n",
        "  action start\n    enabled = true\n  task later mount\n    after(5, start)\n  view\n",
    );
    let mut r = boot(&source);
    let first = r.advance_timed(20.0);
    assert_eq!(first.receipts.len(), 1);
    assert!(first.needs_apply);
    assert_eq!(first.now_ms, 5.0);
    assert_eq!(r.slot("fired"), Some(&Value::Number(0.0)));
    let second = r.advance_timed(20.0);
    assert_eq!(second.receipts.len(), 1);
    assert!(second.needs_apply);
    assert_eq!(second.now_ms, 5.0);
    assert_eq!(r.slot("at"), Some(&Value::Number(5.0)));
    assert_eq!(r.advance_timed(20.0).now_ms, 20.0);
}

#[test]
fn live_delivery_keeps_changes_out_of_native_timers() {
    let mut r = boot(SOURCE);
    r.set_live_clock(Some(Box::new(|| 100.0)));
    r.use_native_timers(true);
    assert!(r.native_timers().is_empty());
    assert_eq!(r.land_then_first().receipts.len(), 1);
    assert_eq!(r.slot("fired"), Some(&Value::Number(1.0)));
    assert_eq!(r.timer_due_ms(), None);
}

#[test]
fn change_tasks_require_keys_and_reject_direct_and_indirect_cycles() {
    for source in [
        SOURCE.replace(" when enabled key=input", " mount"),
        SOURCE.replace("change(apply)", "change(apply, wait=frame)"),
    ] {
        assert!(contract::compile(&source)
            .unwrap_err()
            .to_string()
            .contains("lower-change-task"));
    }
    for source in [
        SOURCE.replace("seen = input", "input = input + 1"),
        SOURCE
           .replace("key=input", "key=derived")
           .replace("  view\n", "  derive derived = input + 1\n  view\n")
           .replace("seen = input", "input = input + 1"),
        SOURCE.replace(
            "  view\n",
            "  action back\n    input = seen + 1\n  task loop key=seen\n    change(back)\n  view\n",
        ),
        SOURCE.replace("key=input", "key=value").replace("seen = input", "input = input + 1").replace("  view\n", "  resource value = read(input) as shape number\n  view\n"),
        SOURCE.replace("key=input", "key=pending(saved)").replace("seen = input", "send saved = save()").replace("  view\n", "  mutation saved as shape number\n  view\n"),
        SOURCE.replace("seen = input", "send saved = save()").replace("  view\n", "  mutation saved as shape number then back\n  action back\n    input = input + 1\n  view\n"),
        SOURCE.replace("key=input", "key=pending(saved)").replace("seen = input", "saved = none").replace("  view\n", "  mutation saved as shape number\n  view\n"),
        SOURCE.replace("seen = input", "mutate()").replace(
            "  view\n",
            "  action mutate\n    input = input + 1\n  view\n",
        ),
    ] {
        assert!(contract::compile(&source)
           .unwrap_err()
           .to_string()
           .contains("analyze-change-cycle"));
    }
}

#[test]
fn clearing_a_mutation_result_does_not_follow_its_then_action() {
    let source = SOURCE.replace("seen = input", "saved = none").replace(
        "  view\n",
        "  mutation saved as shape number then back\n  action back\n    input = input + 1\n  view\n",
    );
    let mut r = boot(&source);
    assert_eq!(r.land_then().receipts.len(), 1);
    assert_eq!(r.slot("input"), Some(&Value::Number(1.0)));
    assert_eq!(r.slot("fired"), Some(&Value::Number(1.0)));
    assert_eq!(r.timer_due_ms(), None);
}

const INPUT: &str = r#"component App
  state seed = 1
  state other = 1
  state shown = true
  state changes = ""
  state timerSeen = -1
  state eventSeen = -1
  state eventAt = -1
  action changed
    changes = `${changes}a`
  action otherChanged
    changes = `${changes}b`
  action timed
    timerSeen = performanceNow()
  action tapped
    eventSeen = timerSeen
    eventAt = performanceNow()
  task changeSeed key=seed
    change(changed)
  task changeOther key=other
    change(otherChanged)
  task timer mount
    after(50, timed)
  view
    column
      if shown
        button "Tap" testId="tap" press=tapped
"#;

fn view(r: &Runner<impl DataSource>, test_id: &str) -> ViewId {
    let key = r.kernel().find_first_by_test_id(test_id).unwrap();
    r.kernel().node_by_key(key).unwrap().id
}

const REPLY_CYCLE: &str = include_str!("../fixtures/held_reply_cycle.contract");

struct ReplyNow;

impl DataSource for ReplyNow {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        assert_eq!((source, args), ("reply", [Value::Bool(true)].as_slice()));
        Ok(Value::Bool(true))
    }
}

fn cycle() -> Runner<ReplyNow> {
    cycle_plan(contract::compile(REPLY_CYCLE).unwrap())
}

fn cycle_plan(plan: exact_plan::Plan) -> Runner<ReplyNow> {
    boot_with(plan, ReplyNow)
}

fn is_fire_limit(step: &Advanced) -> bool {
    matches!(step.error, Some(RunnerError::TimerFireLimit { limit }) if limit == TIMER_FIRE_LIMIT)
}

fn resume_before_arrival(advance: fn(&mut Runner<ReplyNow>, f64) -> Advanced, max_resumes: usize) {
    let mut readings = Vec::new();
    for at in [1., 100.] {
        let mut r = cycle();
        let go = view(&r, "go");
        let first = r.dispatch_at(go, Event::Press, at);
        assert!(first.needs_apply && first.error.is_none());
        assert_eq!(first.receipts.len(), 1);
        let started = std::time::Instant::now();
        let mut receipts = 1;
        let mut limited = false;
        for _ in 0..max_resumes {
            let step = advance(&mut r, 0.);
            receipts += step.receipts.len();
            limited |= is_fire_limit(&step);
            if r.slot("hits") == Some(&Value::Number(1.)) {
                break;
            }
        }
        let hits = r.slot("hits").unwrap().clone();
        let fires = r.slot("fires").unwrap().clone();
        eprintln!(
            "arrival {at}: fires={fires:?}, hits={hits:?} in {:?}",
            started.elapsed()
        );
        readings.push((at, limited, receipts, hits, fires));
    }
    let expected = [1., 100.].map(|at| {
        (
            at,
            true,
            TIMER_FIRE_LIMIT + 1,
            Value::Number(1.),
            Value::Number(TIMER_FIRE_LIMIT as f64),
        )
    });
    assert_eq!(
        readings, expected,
        "(arrival, limit reported, receipts, hits, due fires)"
    );
}

#[test]
fn full_advances_before_arrival_spend_the_held_allowance() {
    resume_before_arrival(Runner::advance_timed, 2);
}

#[test]
fn single_advances_before_arrival_spend_the_held_allowance() {
    resume_before_arrival(Runner::advance_one_timed, 10_000);
}

#[test]
fn the_last_permitted_fire_gets_its_own_single_advance() {
    let mut r = cycle();
    let go = view(&r, "go");
    assert_eq!(r.dispatch_at(go, Event::Press, 0.).receipts.len(), 1);
    for fire in 2..=TIMER_FIRE_LIMIT {
        let step = r.advance_one_timed(0.);
        assert_eq!(step.receipts.len(), 1, "fire {fire}: {:?}", step.error);
        assert!(step.needs_apply && step.error.is_none(), "fire {fire}");
        assert_eq!(r.slot("hits"), Some(&Value::Number(0.)));
    }
    let step = r.advance_one_timed(0.);
    assert!(is_fire_limit(&step));
    assert_eq!(step.receipts.len(), 1);
    assert_eq!(r.slot("hits"), Some(&Value::Number(1.)));
}

#[test]
fn land_then_keeps_the_arrival_behind_an_ordinary_timer() {
    let mut r = boot(
        r#"component App
  state open = false
  state ready = false
  state seen = false
  action openGate
    open = true
  action prepare
    ready = true
  action changed
    let value = open
  action go
    seen = ready
  task gated when open key=0
    change(changed)
  task first mount
    after(1, openGate)
  task second mount
    after(1, prepare)
  view
    button "Go" press=go testId="go"
"#,
    );
    let go = view(&r, "go");
    assert_eq!(r.advance_one_timed(1.).receipts.len(), 1);
    let first = r.dispatch_at(go, Event::Press, 1.);
    assert!(first.needs_apply && first.error.is_none());
    assert_eq!(first.receipts.len(), 1);
    let resumed = r.land_then();
    assert!(resumed.error.is_none(), "{resumed:?}");
    assert_eq!(r.slot("seen"), Some(&Value::Bool(true)));
    assert_eq!(resumed.receipts.len(), 2);
}

#[test]
fn a_visible_wake_can_arm_a_then_before_the_arrival() {
    use exact_plan::{builder::PlanBuilder, generated::ActionsId};

    let plan = contract::compile(
        r#"component App
  state ready = false
  state seen = false
  mutation pulled as shape bool then prepare
  action onWake
    send pulled = reply(true)
  action prepare
    ready = true
  action go
    seen = ready
  view
    button "Go" press=go testId="go"
"#,
    )
    .unwrap();
    let on_wake = plan
        .actions
        .iter()
        .position(|action| plan.str(action.name) == "onWake")
        .unwrap();
    let mut builder = PlanBuilder::from_plan(plan);
    builder.module_event(
        ("fixture", "fixture"),
        "pull",
        ActionsId(on_wake as u32),
        "wake",
        1,
        1000,
    );
    let mut r = cycle_plan(builder.finish().unwrap());
    let go = view(&r, "go");
    r.raise_wake("fixture", "pull", "[]", exact_runner::WakeHow::default())
        .unwrap();
    let step = r.dispatch_at(go, Event::Press, 0.);
    assert!(step.error.is_none(), "{step:?}");
    assert_eq!(
        r.slot("seen"),
        Some(&Value::Bool(true)),
        "ready={:?}, due={:?}",
        r.slot("ready"),
        r.timer_due_ms()
    );
    assert_eq!(step.receipts.len(), 3);
}

#[test]
fn a_limited_press_and_its_continuation_inherit_its_arrival_time() {
    let mut r = cycle();
    let go = view(&r, "go");
    r.act(
        "finishAfter",
        vec![Value::Number((TIMER_FIRE_LIMIT + 1) as f64)],
    )
    .unwrap();
    assert!(r.dispatch_at(go, Event::Press, 1.).needs_apply);
    let step = r.advance_timed(1.);
    assert!(is_fire_limit(&step));
    assert_eq!(step.receipts.last().unwrap().at_ms, 1.);
    assert_eq!(r.slot("pressAt"), Some(&Value::Number(1.)));
    assert_eq!(r.slot("afterPress"), Some(&Value::Bool(false)));
    assert_eq!(r.timer_due_ms(), Some(0.));
    assert_eq!(r.advance_one_timed(1.).receipts.len(), 1);
    assert_eq!(r.slot("afterPress"), Some(&Value::Bool(false)));
    assert_eq!(r.timer_due_ms(), Some(1.));
    assert_eq!(r.advance_one_timed(1.).receipts[0].at_ms, 1.);
    assert_eq!(r.slot("afterPress"), Some(&Value::Bool(true)));
}

// The poll arms a change at the arrival, but the same advance dispatches the press.
// The held-allowance change's parent also dispatched without checking work armed by the poll.
#[test]
#[ignore = "awaited: a poll yields its receipt and the change it arms runs before the press"]
fn a_poll_armed_change_runs_before_the_held_press() {
    use exact_plan::{builder::PlanBuilder, generated::SourcesId};

    let plan = contract::compile(
        r#"component App
  resource meter = readMeter() as shape number else empty()
  state enabled = false
  state ready = false
  state seen = false
  state hits = 0
  action enable
    enabled = true
  action noop
    let value = 0
  action prepare
    ready = true
  action go
    seen = ready
    hits = hits + 1
  task initial key=0
    change(noop)
  task prepareMeter when enabled && pending(meter) key=0
    change(prepare)
  view
    column
      text `${meter}`
      button "Go" press=go testId="go"
"#,
    )
    .unwrap();
    let source = plan
        .sources
        .iter()
        .position(|row| plan.str(row.name) == "readMeter")
        .unwrap();
    let mut builder = PlanBuilder::from_plan(plan);
    builder.module(
        SourcesId(source as u32),
        ("meter", "@fixture/meter"),
        "readMeter",
        false,
        true,
        "always",
        "",
        r#"{"takes":[],"poll":{"option":"period","default":50}}"#,
    );
    let mut r = boot_with(builder.finish().unwrap(), ());
    r.bind_extensions(&["meter"], &[]);
    let (_, error) = r.apply_announced();
    assert!(error.is_none(), "{error:?}");
    let [initial]: [RequestOut; 1] = r
        .take_requests()
        .try_into()
        .expect("one initial meter request");
    assert_eq!(initial.target, "meter");
    assert!(r.fulfill(initial.ticket, response(b"1")).unwrap().is_some());
    assert_eq!(r.resource("meter"), Some(&Value::Number(1.)));
    r.act("enable", vec![]).unwrap();

    let go = view(&r, "go");
    let first = r.dispatch_at(go, Event::Press, 50.);
    assert!(first.needs_apply && first.error.is_none(), "{first:?}");
    assert_eq!(first.receipts.len(), 1);
    assert_eq!(first.receipts[0].at_ms, 0.);
    assert_eq!(r.slot("hits"), Some(&Value::Number(0.)));
    let poll = r.advance_one_timed(50.);
    let [request]: [RequestOut; 1] = r
        .take_requests()
        .try_into()
        .expect("one meter poll request");
    assert_eq!(request.target, "meter");
    assert!(r.polls_asking());
    assert_eq!(r.timer_due_ms(), Some(50.));
    assert_eq!(
        (
            poll.receipts.len(),
            r.slot("hits"),
            r.slot("ready"),
            r.slot("seen")
        ),
        (
            1,
            Some(&Value::Number(0.)),
            Some(&Value::Bool(false)),
            Some(&Value::Bool(false))
        ),
        "only the poll can commit before its change action"
    );
    assert!(poll.needs_apply && poll.error.is_none(), "{poll:?}");
    assert_eq!(poll.receipts[0].at_ms, 50.);

    let change = r.advance_one_timed(50.);
    assert!(change.needs_apply && change.error.is_none(), "{change:?}");
    assert_eq!(change.receipts.len(), 1);
    assert_eq!(change.receipts[0].at_ms, 50.);
    assert_eq!(r.slot("ready"), Some(&Value::Bool(true)));
    assert_eq!(r.slot("hits"), Some(&Value::Number(0.)));
    let press = r.advance_one_timed(50.);
    assert!(press.error.is_none(), "{press:?}");
    assert_eq!(press.receipts.len(), 1);
    assert_eq!(press.receipts[0].at_ms, 50.);
    assert_eq!(r.slot("hits"), Some(&Value::Number(1.)));
    assert_eq!(r.slot("seen"), Some(&Value::Bool(true)));
}

// A settled press samples the live clock for its handler and receipt.
// The held-allowance change's parent also used the live clock at dispatch.
#[test]
#[ignore = "awaited: a settled press uses its stored arrival for the handler and receipt"]
fn a_held_press_keeps_its_arrival_on_a_later_live_clock() {
    let mut r = boot(
        r#"component App
  state at = -1
  action noop
    let value = 0
  action go
    at = performanceNow()
  task initial key=0
    change(noop)
  view
    button "Go" press=go testId="go"
"#,
    );
    let go = view(&r, "go");
    let first = r.dispatch_at(go, Event::Press, 1.);
    assert!(first.needs_apply && first.error.is_none(), "{first:?}");
    assert_eq!(first.receipts.len(), 1);
    assert_eq!(first.receipts[0].at_ms, 0.);
    assert_eq!(r.slot("at"), Some(&Value::Number(-1.)));

    let start = std::time::Instant::now();
    r.set_live_clock(Some(Box::new(move || {
        2. + start.elapsed().as_secs_f64() * 1000.
    })));
    let press = r.advance_timed(1.);
    assert!(press.error.is_none(), "{press:?}");
    assert_eq!(press.receipts.len(), 1);
    assert_eq!(
        (r.slot("at"), press.receipts[0].at_ms),
        (Some(&Value::Number(1.)), 1.),
        "handler clock and receipt must both use the stored arrival"
    );
}

struct DeferredSave;

impl DataSource for DeferredSave {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        panic!("unexpected query: {source} {args:?}");
    }

    fn answer(&mut self, _: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        assert_eq!(source, "save");
        match args {
            [Value::Number(1.)] => Ok(Answer::Later(Request::native(b"{}".to_vec()))),
            [Value::Number(2.)] => Ok(Answer::Now(Value::Bool(false))),
            _ => panic!("unexpected save arguments: {args:?}"),
        }
    }

    fn parse(
        &mut self,
        _: &mut Store,
        source: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        assert_eq!((source, args), ("save", [Value::Number(1.)].as_slice()));
        match outcome {
            Outcome::Response(_) => Ok(Answer::Now(Value::Number(1.))),
            Outcome::Failed { message, .. } => Err(DataError::Unavailable(message)),
            other => panic!("unexpected save outcome: {other:?}"),
        }
    }
}

fn response(body: &[u8]) -> Outcome {
    Outcome::Response(Response {
        status: 200,
        headers: Vec::new(),
        body: body.to_vec(),
    })
}

// The cleanup receipt takes one fire, so the press sees 4,095 bumps.
// The held-allowance change's parent counted that receipt against its cap too.
#[test]
#[ignore = "awaited: a refused queued send's cleanup receipt leaves all 4,096 fires available"]
fn refused_queue_cleanup_does_not_spend_a_held_fire() {
    let plan = contract::compile(
        r#"component App
  mutation sent as shape number queue
  state bumps = 0
  state seen = -1
  state waiting = true
  action first
    send sent = save(1)
  action second
    send sent = save(2)
  action bump
    bumps = bumps + 1
  action go
    seen = bumps
    waiting = pending(sent)
  task ticks mount
    every(1, bump)
  view
    button "Go" press=go testId="go"
"#,
    )
    .unwrap();
    let mut r = boot_with(plan, DeferredSave);
    r.act("first", vec![]).unwrap();
    let [first]: [RequestOut; 1] = r.take_requests().try_into().expect("one in-flight send");
    assert_eq!(first.target, "sent");
    r.act("second", vec![]).unwrap();
    assert!(r.take_requests().is_empty());
    assert_eq!(r.queued(), [("sent".into(), 1)]);
    assert!(r.fulfill(first.ticket, response(b"1")).unwrap().is_some());
    assert_eq!(r.timer_due_ms(), Some(0.));

    let go = view(&r, "go");
    let press = r.dispatch_at(go, Event::Press, 4096.);
    assert_eq!(
        press.receipts.first().map(|receipt| receipt.at_ms),
        Some(0.)
    );
    assert!(r.queued().is_empty());
    assert!(r.take_requests().is_empty());
    assert_eq!(r.slot("sent"), Some(&Value::some(Value::Number(1.))));
    assert_eq!(r.slot("waiting"), Some(&Value::Bool(false)));
    assert_eq!(
        (r.slot("seen"), is_fire_limit(&press)),
        (Some(&Value::Number(4096.)), false),
        "press must see every bump without a limit error"
    );
    assert!(press.error.is_none(), "{:?}", press.error);
    assert_eq!(press.receipts.len(), 4098);
}

// Expiry starts a fresh cap within the same advance, so all 4,097 bumps run.
// The held-allowance change's parent also gave each wake segment its own cap.
#[test]
#[ignore = "awaited: an unheld advance leaves the 4,097th fire due across wake expiry"]
fn an_unheld_advance_shares_the_fire_cap_across_wake_expiry() {
    use exact_plan::{builder::PlanBuilder, generated::ActionsId};

    let plan = contract::compile(
        r#"component App
  mutation sent as shape number
  state bumps = 0
  action pull
    send sent = save(1)
  action bump
    bumps = bumps + 1
  task ticks mount
    every(1, bump)
  view
    text `${bumps}`
"#,
    )
    .unwrap();
    let pull = plan
        .actions
        .iter()
        .position(|row| plan.str(row.name) == "pull")
        .unwrap();
    let mut builder = PlanBuilder::from_plan(plan);
    builder.module_event(
        ("fixture", "@fixture/wake"),
        "pull",
        ActionsId(pull as u32),
        "wake",
        1,
        1000,
    );
    let mut r = boot_with(builder.finish().unwrap(), DeferredSave);
    r.raise_wake("fixture", "pull", "[]", exact_runner::WakeHow::default())
        .unwrap();
    let start = r.advance_timed(0.);
    assert!(start.error.is_none(), "{start:?}");
    let [request]: [RequestOut; 1] = r
        .take_requests()
        .try_into()
        .expect("one outstanding wake request");
    assert_eq!(request.target, "sent");
    let wake = r.wake_state().expect("wake is running");
    assert_eq!(wake["invocations"][0]["state"], "running");
    assert_eq!(
        wake["deadline"].as_f64().unwrap() - wake["started"].as_f64().unwrap(),
        1000.
    );

    let advance = r.advance_timed(4097.);
    let ended = r.take_ended_wakes();
    assert_eq!(ended.len(), 1);
    let wake: serde_json::Value = serde_json::from_str(&ended[0]).unwrap();
    assert_eq!(wake["outcome"], "expired");
    assert_eq!(
        (r.slot("bumps"), r.timer_due_ms(), is_fire_limit(&advance)),
        (Some(&Value::Number(4096.)), Some(4097.), true),
        "one call must leave its 4097th bump due"
    );
    let last = r.advance_timed(4097.);
    assert!(last.error.is_none(), "{last:?}");
    assert_eq!(last.receipts.len(), 1);
    assert_eq!(r.slot("bumps"), Some(&Value::Number(4097.)));
    assert_eq!(r.timer_due_ms(), Some(4098.));
}

#[test]
fn a_batch_before_a_change_yield_spends_one_fire_per_authored_receipt() {
    let source = REPLY_CYCLE.replace(
        "  task start key=0\n    change(start)",
        "  state open = false\n  action bump\n    fires = fires + 1\n  action openGate\n    open = true\n    fires = fires + 1\n  task start when open key=0\n    change(start)\n  task firstTick mount\n    after(1, bump)\n  task secondTick mount\n    after(2, openGate)",
    );
    let mut r = cycle_plan(contract::compile(&source).unwrap());
    let go = view(&r, "go");
    let first = r.dispatch_at(go, Event::Press, 100.);
    assert!(first.needs_apply && first.error.is_none());
    assert_eq!(first.receipts.len(), 2);
    for fire in 3..=TIMER_FIRE_LIMIT {
        let step = r.advance_one_timed(2.);
        assert_eq!(step.receipts.len(), 1, "fire {fire}: {:?}", step.error);
        assert!(step.needs_apply && step.error.is_none(), "fire {fire}");
        assert_eq!(r.slot("fires"), Some(&Value::Number(fire as f64)));
    }
    let step = r.advance_one_timed(2.);
    assert!(
        is_fire_limit(&step),
        "after {TIMER_FIRE_LIMIT} fires: {step:?}"
    );
    assert_eq!(step.receipts.len(), 1);
    assert_eq!(
        r.slot("fires"),
        Some(&Value::Number(TIMER_FIRE_LIMIT as f64))
    );
    assert_eq!(r.slot("hits"), Some(&Value::Number(1.)));
}

#[test]
fn a_held_press_spends_one_due_budget_in_both_advance_modes() {
    let run = |advance: fn(&mut Runner<ReplyNow>, f64) -> Advanced| {
        let started = std::time::Instant::now();
        let mut r = cycle();
        let go = view(&r, "go");
        let (receipts, trace) = r.trace_commits(|r| {
            let mut step = r.dispatch_at(go, Event::Press, 0.0);
            assert!(step.needs_apply && step.error.is_none());
            assert_eq!(step.receipts.len(), 1);
            let mut receipts = 1;
            for _ in 0..TIMER_FIRE_LIMIT {
                assert_eq!(r.slot("hits"), Some(&Value::Number(0.0)));
                step = advance(r, 0.0);
                receipts += step.receipts.len();
                if !step.needs_apply || step.error.is_some() {
                    break;
                }
            }
            assert!(
                matches!(step.error, Some(RunnerError::TimerFireLimit { limit }) if limit == TIMER_FIRE_LIMIT),
                "after {receipts} receipts: {:?}, hits={:?}", step.error, r.slot("hits")
            );
            receipts
        });
        assert_eq!(receipts, TIMER_FIRE_LIMIT + 1);
        assert_eq!(
            r.slot("fires"),
            Some(&Value::Number(TIMER_FIRE_LIMIT as f64))
        );
        assert_eq!(r.slot("hits"), Some(&Value::Number(1.0)));
        assert_eq!(r.slot("afterPress"), Some(&Value::Bool(false)));
        let ran: Vec<_> = trace
            .into_iter()
            .filter(|line| line.starts_with("ran "))
            .collect();
        assert_eq!(ran.len(), receipts);
        assert_eq!(ran[0], "ran task start ok");
        for (index, line) in ran[1..TIMER_FIRE_LIMIT].iter().enumerate() {
            assert_eq!(
                line,
                if index % 2 == 0 {
                    "ran then again ok"
                } else {
                    "ran then back ok"
                }
            );
        }
        assert_eq!(ran[TIMER_FIRE_LIMIT], "ran handler go ok");
        eprintln!(
            "held press: {} due receipts, one press in {:?}",
            receipts - 1,
            started.elapsed()
        );
        ran
    };
    assert_eq!(run(Runner::advance_one_timed), run(Runner::advance_timed));
}

#[test]
fn a_later_held_press_gets_its_own_due_budget() {
    let mut r = cycle();
    let go = view(&r, "go");
    assert!(r.dispatch_at(go, Event::Press, 0.0).needs_apply);
    let first = r.dispatch_at(go, Event::Press, 0.0);
    assert!(matches!(
        first.error,
        Some(RunnerError::TimerFireLimit { .. })
    ));
    assert_eq!(r.slot("hits"), Some(&Value::Number(1.0)));
    assert_eq!(r.slot("afterPress"), Some(&Value::Bool(false)));
    let second = r.advance_timed(0.0);
    assert!(matches!(
        second.error,
        Some(RunnerError::TimerFireLimit { .. })
    ));
    assert_eq!(second.receipts.len(), TIMER_FIRE_LIMIT + 1);
    assert_eq!(
        r.slot("fires"),
        Some(&Value::Number((2 * TIMER_FIRE_LIMIT - 1) as f64))
    );
    assert_eq!(r.slot("hits"), Some(&Value::Number(2.0)));
    assert_eq!(r.slot("afterPress"), Some(&Value::Bool(true)));
}

#[test]
fn a_held_press_accepts_due_work_that_settles_at_the_budget() {
    let mut r = cycle();
    let go = view(&r, "go");
    r.act("finishAfter", vec![Value::Number(TIMER_FIRE_LIMIT as f64)])
        .unwrap();
    let mut step = r.dispatch_at(go, Event::Press, 0.0);
    let mut receipts = step.receipts.len();
    for _ in 0..TIMER_FIRE_LIMIT {
        assert!(step.error.is_none(), "{:?}", step.error);
        if r.slot("hits") == Some(&Value::Number(1.0)) {
            break;
        }
        assert!(step.needs_apply);
        step = r.advance_one_timed(0.0);
        receipts += step.receipts.len();
    }
    assert!(step.error.is_none(), "{:?}", step.error);
    assert_eq!(receipts, TIMER_FIRE_LIMIT + 1);
    assert_eq!(
        r.slot("fires"),
        Some(&Value::Number(TIMER_FIRE_LIMIT as f64))
    );
    assert_eq!(r.slot("hits"), Some(&Value::Number(1.0)));
    assert_eq!(r.slot("afterPress"), Some(&Value::Bool(false)));
}

#[test]
fn dropping_the_runner_aborts_its_held_arrival() {
    let mut r = cycle();
    let go = view(&r, "go");
    let (committed, outcome) = std::sync::mpsc::channel();
    let first = r.dispatch_at_with_receipt(go, Event::Press, 0.0, move |stood| {
        committed.send(stood).unwrap();
    });
    assert!(first.needs_apply);
    for _ in 1..8 {
        assert_eq!(r.advance_one_timed(0.0).receipts.len(), 1);
    }
    assert_eq!(r.slot("hits"), Some(&Value::Number(0.0)));
    drop(r);
    assert_eq!(
        outcome.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Disconnected)
    );
}

#[test]
fn ordinary_change_receipts_precede_a_handled_press_and_an_inert_tap_leaves_them_due() {
    for tasks in [1, 8] {
        let started = std::time::Instant::now();
        let mut source = String::from("component App\n  state due = 0\n  state hits = 0\n  action fire\n    due = due + 1\n  action go\n    hits = hits + 1\n");
        for index in 0..tasks {
            source.push_str(&format!("  task task{index} key=0\n    change(fire)\n"));
        }
        source.push_str("  view\n    column\n      text \"Inert\" testId=\"inert\"\n      button \"Go\" press=go testId=\"go\"\n");
        let mut r = boot(&source);
        let inert = view(&r, "inert");
        assert!(matches!(
            r.dispatch(inert, Event::Press),
            Err(RunnerError::NoHandler { .. })
        ));
        assert_eq!(r.timer_due_ms(), Some(0.0));
        assert_eq!(r.slot("due"), Some(&Value::Number(0.0)));
        let go = view(&r, "go");
        let mut step = r.dispatch_at(go, Event::Press, 0.0);
        for index in 0..tasks {
            assert!(step.needs_apply && step.error.is_none());
            assert_eq!(step.receipts.len(), 1);
            assert_eq!(r.slot("due"), Some(&Value::Number((index + 1) as f64)));
            assert_eq!(r.slot("hits"), Some(&Value::Number(0.0)));
            step = r.advance_one_timed(0.0);
        }
        assert!(step.error.is_none());
        assert_eq!(step.receipts.len(), 1);
        assert_eq!(r.slot("hits"), Some(&Value::Number(1.0)));
        assert_eq!(r.timer_due_ms(), None);
        eprintln!(
            "{tasks} change receipts and one press in {:?}",
            started.elapsed()
        );
    }
}

/// The host's part after a batch that needs applying: apply it (here,
/// nothing to apply) and advance again toward the same time.
fn resume(r: &mut Runner<()>, mut a: Advanced, now_ms: f64) -> (usize, Advanced) {
    let mut yields = 0;
    while a.needs_apply {
        yields += 1;
        assert_eq!(r.timer_due_ms().map(|due| due <= now_ms), Some(true));
        a = r.advance_timed(now_ms);
    }
    (yields, a)
}

/// An input behind due change actions waits for each one's receipt, then the
/// timer due before it, and runs at its own time last.
#[test]
fn an_input_waits_for_the_change_actions_and_timers_due_before_it() {
    let mut r = boot(INPUT);
    let tap = view(&r, "tap");
    let first = r.dispatch_at(tap, Event::Press, 100.0);
    assert!(
        first.needs_apply && first.error.is_none(),
        "{:?}",
        first.error
    );
    assert_eq!(r.slot("eventSeen"), Some(&Value::Number(-1.0)), "held");
    let (yields, last) = resume(&mut r, first, 100.0);
    assert!(yields >= 1 && last.error.is_none(), "{:?}", last.error);
    assert_eq!(r.slot("changes"), Some(&Value::str("ab")));
    assert_eq!(r.slot("timerSeen"), Some(&Value::Number(50.0)));
    assert_eq!(
        r.slot("eventSeen"),
        Some(&Value::Number(50.0)),
        "after the timer"
    );
    assert_eq!(
        r.slot("eventAt"),
        Some(&Value::Number(100.0)),
        "at its arrival"
    );
    assert_eq!(last.receipts.last().map(|t| t.at_ms), Some(100.0));
    assert_eq!(r.timer_due_ms(), None);
}

/// A change action that removes the input's target refuses the input when
/// it runs; the change's commit stands.
#[test]
fn an_input_whose_target_a_change_action_removed_is_refused() {
    let mut r = boot(&INPUT.replace(
        "    changes = `${changes}a`\n",
        "    changes = `${changes}a`\n    shown = false\n",
    ));
    let tap = view(&r, "tap");
    let first = r.dispatch_at(tap, Event::Press, 100.0);
    let (_, last) = resume(&mut r, first, 100.0);
    assert!(
        matches!(last.error, Some(RunnerError::UnknownView(v)) if v == tap),
        "{:?}",
        last.error
    );
    assert_eq!(r.slot("shown"), Some(&Value::Bool(false)));
    assert_eq!(r.slot("eventSeen"), Some(&Value::Number(-1.0)));
    assert_eq!(r.timer_due_ms(), None, "nothing is held");
}

/// A timer refused before an input rides along: the work due after it still
/// runs, and the input observes its own arrival.
#[test]
fn an_input_after_a_refused_timer_runs_at_its_arrival() {
    let source = INPUT
        .replace("  task changeSeed key=seed\n    change(changed)\n", "")
        .replace(
            "  task changeOther key=other\n    change(otherChanged)\n",
            "",
        )
        .replace(
            "  action timed\n",
            "  action broken\n    seed = 1 / 0\n  action timed\n",
        )
        .replace(
            "  task timer mount\n",
            "  task early mount\n    after(10, broken)\n  task timer mount\n",
        );
    let mut r = boot(&source);
    let tap = view(&r, "tap");
    let a = r.dispatch_at(tap, Event::Press, 100.0);
    assert!(!a.needs_apply);
    assert!(a.error.is_some(), "the timer's refusal rides along");
    assert_eq!(r.slot("timerSeen"), Some(&Value::Number(50.0)));
    assert_eq!(r.slot("eventSeen"), Some(&Value::Number(50.0)));
    assert_eq!(r.slot("eventAt"), Some(&Value::Number(100.0)));
    assert_eq!(r.now_ms(), 100.0);
}
