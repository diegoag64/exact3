use super::*;
use std::{fmt::Write as _, time::Instant};

fn opened() -> Interim {
    let plan = contract::compile(
        "component App\n  state n = 0\n  action add\n    n = n + 1\n  view\n    button testId=\"add\" press=add\n      text \"Add\"\n",
    )
    .unwrap();
    let mut engine = Interim::from_plan(
        &plan.encode(),
        1,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap();
    engine.map = Some(Box::new(|_, _| None));
    engine.open("/").unwrap();
    engine
}

struct Fixed;
impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: size,
            height: size,
            baseline: size,
        }
    }
}

fn press(engine: &mut impl Engine) -> Turn {
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "add".into(),
    }) else {
        panic!("the counter has a button");
    };
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    engine.turns(0).pop().unwrap()
}

#[test]
fn an_ignored_commit_loses_the_accepted_slot_write() {
    let run = |uncached, ignore_commit| {
        let mut engine = opened();
        engine.slot_work.uncached = uncached;
        engine.slot_work.ignore_commit = ignore_commit;
        let turn = press(&mut engine);
        assert_eq!(
            engine.runner.as_ref().unwrap().slot("n"),
            Some(&Value::Number(1.))
        );
        turn
    };
    let expect = run(true, false);
    assert_eq!(expect.writes[0].value, "1");
    assert_eq!(run(false, false), expect);
    let refused = run(false, true);
    assert_eq!(refused.verdict, expect.verdict);
    assert!(refused.writes.is_empty());
    assert_ne!(refused, expect);
    println!("ignored commit refused: accepted press omitted the write of n = 1");
}

#[test]
fn reset_forgets_the_slots_even_when_the_new_runner_repeats_the_sequence() {
    let run = |ignore_reset| {
        let mut engine = opened();
        let initial = engine.turns(0)[0].writes.clone();
        assert_eq!(initial[0].value, "0");
        let sequence = engine.runner.take().unwrap().seq();
        engine.slot_work.ignore_reset = ignore_reset;
        engine.open("/").unwrap();
        assert_eq!(engine.runner.as_ref().unwrap().seq(), sequence);
        let reset = engine.turns(1).pop().unwrap();
        assert_eq!(reset.verdict, Verdict::Accepted);
        (reset.writes, initial)
    };
    let (actual, expected) = run(false);
    assert_eq!(actual, expected);
    let (refused, expected) = run(true);
    assert!(refused.is_empty());
    assert_ne!(refused, expected);
    println!("reset seed refused: the second open omitted the initial write of n = 0");
}

#[test]
fn a_commit_between_turns_refreshes_the_before_values() {
    let run = |uncached| {
        let mut engine = opened();
        engine.slot_work.uncached = uncached;
        engine.runner.as_mut().unwrap().act("add", vec![]).unwrap();
        let turn = press(&mut engine);
        let old = engine.detail(turn.index).unwrap().old.clone();
        assert_eq!(turn.writes[0].value, "2");
        assert_eq!(old, [Some("1".into())]);
        (turn, old)
    };
    assert_eq!(run(false), run(true));
}

struct Restoring;

impl DataSource for Restoring {
    fn query(&mut self, name: &str, args: &[Value]) -> Result<Value, DataError> {
        Declared.query(name, args)
    }
}

impl TicketHistory for Restoring {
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

impl Answering for Restoring {
    const CALLS: bool = true;
    type Clock = Clockless;

    fn fresh() -> Self {
        Self
    }
    fn issued(&mut self, _: &RequestOut, _: &Capability) -> bool {
        false
    }
    fn released(&mut self) -> Vec<Call<Capability>> {
        vec![]
    }
    fn land(&mut self, _: &Plan, _: Ticket, reply: Reply) -> Result<Outcome, String> {
        http(reply)
    }
    fn wrote(runner: &mut Runner<Self>, _: &mut Vec<Write>) {
        if runner.slot("n") == Some(&Value::Number(0.)) {
            let seq = runner.seq();
            assert!(
                runner
                    .adopt_store(vec![("exact.state.n".into(), b"1".to_vec())])
                    .unwrap()
                    .any
            );
            assert_eq!(runner.seq(), seq);
        }
    }
}

#[test]
fn a_store_adopted_by_the_write_hook_is_the_next_turns_old_value() {
    for slots in [4, 64] {
        let mut source = String::from("component App\n  state n = 0 persist\n");
        for slot in 1..slots {
            writeln!(source, "  state padding{slot} = 0").unwrap();
        }
        source.push_str(
            "  action zero\n    n = 0\n  view\n    button testId=\"add\" press=zero\n      text \"Zero\"\n",
        );
        let plan = contract::compile(&source).unwrap().encode();
        let run = |keep_after_write_hook| {
            let mut engine =
                Calling::<Restoring>::new(&plan, 1, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL)
                    .unwrap();
            engine.slot_work.keep_after_write_hook = keep_after_write_hook;
            engine.map = Some(Box::new(|_, _| None));
            engine.open("/").unwrap();
            assert_eq!(engine.turns(0)[0].writes[0].value, "0");
            assert_eq!(
                engine.runner.as_ref().unwrap().slot("n"),
                Some(&Value::Number(1.))
            );
            engine.take_slot_work();
            let start = Instant::now();
            let turn = press(&mut engine);
            let work = engine.take_slot_work();
            if !keep_after_write_hook {
                assert_eq!(work, [2 * slots; 2]);
                println!(
                    "{slots} slots | press after a write hook | {work:?} | {} µs",
                    start.elapsed().as_micros()
                );
            }
            let old = engine.detail(turn.index).unwrap().old.clone();
            (turn, old)
        };

        let (turn, old) = run(false);
        assert_eq!(turn.writes.len(), 1, "the press restores n to zero");
        assert_eq!(turn.writes[0].slot, "n");
        assert_eq!(turn.writes[0].value, "0");
        assert_eq!(old, [Some("1".into())]);
        let (seeded, old) = run(true);
        assert!(seeded.writes.is_empty() && old.is_empty());
    }
    println!("kept write-hook snapshot refused: the press omitted n = 0 with old n = 1");
}

fn check_slot_work_limit(counts: [usize; 2]) {
    let mut engine = opened();
    engine.slot_work.counts.set(counts);
    let turn = press(&mut engine);
    assert_eq!(turn.writes[0].value, "1");
    assert_eq!(engine.detail(turn.index).unwrap().old, [Some("0".into())]);
    assert_eq!(engine.take_slot_work(), counts.map(|n| n.saturating_add(1)));
}

#[test]
fn slot_byte_work_at_its_limit_cannot_interrupt_a_turn() {
    check_slot_work_limit([0, usize::MAX]);
}

#[test]
fn slot_encoding_work_at_its_limit_cannot_interrupt_a_turn() {
    check_slot_work_limit([usize::MAX, 0]);
}

#[cfg(debug_assertions)]
#[test]
fn scroll_slot_work_at_its_limit_cannot_interrupt_a_turn() {
    let mut engine = opened();
    engine.at.scroll_work.set([0, 0, 0, usize::MAX, 0]);
    let turn = press(&mut engine);
    assert_eq!(turn.writes[0].value, "1");
    assert_eq!(engine.take_scroll_work()[3], usize::MAX);
}
