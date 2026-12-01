//! Every point at which the store can refuse a served collection's window read or replace
//! busy or fail its handle, walked: from the first window read at open, through the reply's
//! replace and the window that shows it, each store call is failed once (busy, a host
//! failure, and at a commit also a host failure after the batch was written), then each
//! call and the call that follows it are failed in a row. Against the model (a fault that
//! passes changes nothing a user sees once it has passed: the reply's rows are committed and
//! shown), every run is checked for three properties:
//!
//! 1. Nothing landed is settled as refused: a refused settlement only while the store does
//!    not hold the reply.
//! 2. Nothing unattempted is settled as a success: a success only while it does.
//! 3. Nothing stale is left at rest: when no work is posted or released, no request is
//!    pending, and the screen shows what the store holds whenever `current(items)` is true.
//!
//! The law (W10): one fault costs at most one more run of the unit it hit (the replace, or
//! one window read) and one reopen of at most eight calls; time is not asserted.
//!
//! Seeds: the earlier forms of the three defects the walk is for (an unchanged head answered
//! as a replace's after a failed lookup, an unknown outcome settled as refused after a failed
//! recovery, a read the store refused for now answered with that refusal), and a read asked
//! twice after it waited; the walk refuses each.

use super::served_tests::*;
use crate::tests::*;
use crate::*;
use exact_collection_door::Collections;
use exact_plan::Value as PlanValue;

/// The rows stored before the walk and the rows the reply serves.
const OLD: usize = 1;
const NEW: usize = 3;

/// Steps one answer may take before the walk calls it lost.
const STEPS: usize = 64;

fn titles(n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("Product {i:05}")).collect()
}

fn slot(served: &Served, subject: &str) -> bool {
    let runner = served.engine.runner().expect("open");
    runner.slot(&format!("#collection:{subject}:items")) == Some(&PlanValue::Bool(true))
}

/// One walk run: what its store calls were, and what it broke.
struct Run {
    trace: String,
    /// The index of the first store call each posted unit could make.
    units: Vec<usize>,
    broken: Vec<String>,
}

/// The most store calls a reopen makes before the unit runs again: the open and the
/// catalog's reads.
const REOPEN: usize = 8;

/// The faults the walk injects at a call of letter `kind`.
fn faults(kind: char) -> &'static [Injected] {
    match kind {
        'c' => &[Injected::Busy, Injected::Lost, Injected::Written],
        _ => &[Injected::Busy, Injected::Lost],
    }
}

/// Post what the engine releases and step the writer to each answer, checking properties
/// 1 and 2 after each delivery, until nothing is released. `arm` is set before the first
/// window read is posted.
fn settle(served: &mut Served, dir: &Dir, arm: &mut Option<Vec<(usize, Injected)>>, run: &mut Run) {
    loop {
        let work = served.engine.take_collection_work();
        if work.is_empty() {
            return;
        }
        for item in work {
            if matches!(item.op, CollectionOp::Read { .. }) {
                if let Some(faults) = arm.take() {
                    dir.schedule(&faults);
                }
            }
            if arm.is_none() {
                run.units.push(dir.meter.lock().unwrap().calls);
            }
            if let Ok(Some(Answer::Origin { capability, reply })) =
                served.writer.post(Posted::Origin(item))
            {
                served.engine.deliver_collection(&capability, reply);
                continue;
            }
            let mut steps = 0;
            let answered = loop {
                steps += 1;
                match served.writer.step() {
                    Step::Answered(answer) => break Some(answer),
                    Step::Idle => break None,
                    _ if steps == STEPS => break None,
                    _ => {}
                }
            };
            let Some(Answer::Origin { capability, reply }) = answered else {
                run.broken.push(format!("no answer after {steps} steps"));
                return;
            };
            served.engine.deliver_collection(&capability, reply);
            present(&mut served.engine);
            properties_at_settlement(served, dir, run);
        }
    }
}

/// Properties 1 and 2, after an answer was delivered.
fn properties_at_settlement(served: &Served, dir: &Dir, run: &mut Run) {
    let landed = dir.meter.lock().unwrap().landed > 0;
    let (pending, failure) = (slot(served, "pending"), served.failure());
    let refused = failure
        .as_deref()
        .is_some_and(|f| f.contains("collection-served"));
    if !pending && refused && landed {
        run.broken
            .push(format!("1: settled refused while landed ({failure:?})"));
    }
    // Before the reply `pending` holds; it clears with no failure only at the window that
    // shows a replace's rows.
    if !pending && failure.is_none() && !landed {
        run.broken
            .push("2: settled as a success with nothing landed".into());
    }
}

/// Property 3 and the model, at rest: nothing posted, nothing released.
fn properties_at_rest(served: &Served, dir: &Dir, run: &mut Run, last: bool) {
    let landed = dir.meter.lock().unwrap().landed > 0;
    let held = titles(if landed { NEW } else { OLD });
    let (pending, current, shown) = (
        slot(served, "pending"),
        slot(served, "current"),
        served.shown(),
    );
    if last && pending {
        run.broken
            .push("3: pending at rest, nothing scheduled".into());
    }
    if current && shown != held {
        run.broken.push(format!(
            "3: current with {shown:?} shown and {held:?} stored"
        ));
    }
    if last && (!landed || shown != titles(NEW) || served.failure().is_some()) {
        run.broken.push(format!(
            "model: landed {landed}, shown {shown:?}, failure {:?}",
            served.failure()
        ));
    }
}

/// The walk's run with `faults` (by call index, from the first window read), the writer
/// seeded with `seed`.
fn run(faults: &[(usize, Injected)], seed: Seed) -> Run {
    let (dir, (_root, path)) = (Dir::default(), directory());
    let mut first = launch(&dir, &path, Door::Posts);
    first.answer(&reply(OLD));
    drop(first);
    let mut served = launch_held(&dir, &path, Door::Posts, PRODUCTS);
    served.writer.served.as_mut().expect("served").seed = seed;
    let mut run = Run {
        trace: String::new(),
        units: Vec::new(),
        broken: Vec::new(),
    };
    let mut arm = Some(faults.to_vec());
    settle(&mut served, &dir, &mut arm, &mut run);
    properties_at_rest(&served, &dir, &mut run, false);
    let work = served.request();
    let reply = exact_engine_api::Reply::Response {
        status: 200,
        headers: vec![],
        body: reply(NEW),
    };
    exact_engine_api::Engine::deliver(&mut served.engine, &work.capability, reply);
    present(&mut served.engine);
    settle(&mut served, &dir, &mut arm, &mut run);
    properties_at_rest(&served, &dir, &mut run, true);
    run.trace = dir.meter.lock().unwrap().trace.clone();
    run
}

/// Every single fault, then every fault followed by one at the next call, or at every
/// later call (`all`); the broken runs, each with its faults. The law: one fault costs at
/// most one more run of the unit it hit and one reopen, so a single-fault run makes at
/// most that many store calls more than the clean run. `only` keeps the walk to the calls
/// of one kind.
fn walk(seed: Seed, all: bool, only: Option<char>) -> (usize, Vec<String>) {
    let clean = run(&[], seed);
    let mut broken: Vec<String> = (clean.broken.iter())
        .map(|why| format!("no fault: {why}"))
        .collect();
    let mut runs = 1;
    let mut most = 0;
    for (at, kind) in clean.trace.chars().enumerate() {
        if only.is_some_and(|only| only != kind) {
            continue;
        }
        let start = clean.units.iter().rev().find(|&&start| start <= at);
        let end = clean.units.iter().find(|&&start| start > at);
        let unit = end.unwrap_or(&clean.trace.len()) - start.unwrap_or(&0);
        for &first in faults(kind) {
            let once = run(&[(at, first)], seed);
            runs += 1;
            for why in &once.broken {
                broken.push(format!("{kind}{at} {first:?}: {why}"));
            }
            let extra = once.trace.len().saturating_sub(clean.trace.len());
            most = most.max(extra);
            if extra > unit + REOPEN {
                broken.push(format!(
                    "{kind}{at} {first:?}: law: {extra} calls more, over {unit} + {REOPEN}"
                ));
            }
            let later = match all {
                true => (at + 1..once.trace.len()).collect::<Vec<_>>(),
                false => vec![at + 1],
            };
            for next in later {
                let Some(then) = once.trace.chars().nth(next) else {
                    continue;
                };
                for &second in faults(then) {
                    let twice = run(&[(at, first), (next, second)], seed);
                    runs += 1;
                    for why in &twice.broken {
                        broken.push(format!(
                            "{kind}{at} {first:?}, {then}{next} {second:?}: {why}"
                        ));
                    }
                }
            }
        }
    }
    println!("{seed:?}: at most {most} store calls more for one fault");
    (runs, broken)
}

/// The walk at the replace's commit alone, which every landing runs: each fault there, and
/// each followed by one at the next call.
#[test]
fn a_failure_at_the_commit_leaves_the_request_out_or_settled_with_what_the_store_holds() {
    let (runs, broken) = walk(Seed::None, false, Some('c'));
    println!("runs: {runs}, broken: {}", broken.len());
    assert!(runs > 1 && broken.is_empty(), "{broken:#?}");
}

/// The walk over single faults and faults at consecutive calls: no run breaks a property,
/// and every run ends as the model says. 238 engine launches: hourly
/// (`partition-writer-faults-hourly`).
#[test]
#[ignore = "238 launches, about 40 s: hourly"]
fn every_store_failure_point_leaves_the_request_out_or_settled_with_what_the_store_holds() {
    let clean = run(&[], Seed::None);
    println!("calls: {} ({})", clean.trace.len(), clean.trace);
    assert!(clean.broken.is_empty(), "{:?}", clean.broken);
    assert!(clean.trace.contains('c') && clean.trace.contains('r'));
    let (runs, broken) = walk(Seed::None, false, None);
    println!("runs: {runs}, broken: {}", broken.len());
    assert!(broken.is_empty(), "{broken:#?}");
}

/// The walk over every pair of a fault and any later one.
#[test]
#[ignore = "every pair of points: about ten times the default walk"]
fn every_pair_of_store_failure_points_leaves_the_request_out_or_settled() {
    let (runs, broken) = walk(Seed::None, true, None);
    println!("runs: {runs}, broken: {}", broken.len());
    assert!(broken.is_empty(), "{broken:#?}");
}

/// Each seeded defect breaks the walk, for its own reason. Four walks: hourly
/// (`partition-writer-faults-hourly`).
#[test]
#[ignore = "four walks of 238 launches: hourly"]
fn seeded_defects_fail_the_walk() {
    for (seed, reason) in [
        (Seed::UnattemptedAck, "3: pending at rest"),
        (Seed::SettleUnknown, "1: settled refused while landed"),
        (Seed::AnswerFailedRead, "model: landed true"),
        (Seed::DoubleAttempt, "law:"),
    ] {
        let (runs, broken) = walk(seed, false, None);
        println!(
            "{seed:?}: {} of {runs} runs broken; first: {:?}",
            broken.len(),
            broken.first()
        );
        assert!(
            broken.iter().any(|why| why.contains(reason)),
            "{seed:?}: {broken:#?}"
        );
        // A seed breaks no run for want of an answer: each fails for its own reason.
        assert!(
            !broken.iter().any(|why| why.contains("no answer")),
            "{seed:?}"
        );
    }
}

/// The real worker, on its thread with its rest: a served read the store refuses busy and
/// then fails is answered once, unasked, with the stored rows, after the thread rested and
/// reopened its handle.
fn worker_reads_again(seed: Seed) -> Result<(), String> {
    use exact_plan::collection::{Admission, CollectionPlan};
    let (dir, (_root, path)) = (Dir::default(), directory());
    let mut first = launch(&dir, &path, Door::Posts);
    first.answer(&reply(OLD));
    drop(first);
    let bytes = envelope(PRODUCTS);
    let opened = CollectionPlan::decode(&bytes, Admission::Open).unwrap();
    let app_id = "dev.exact.products";
    let start = Start {
        directory: dir.fresh(),
        path: path.clone(),
        schema: exact_engine_origin::descriptor(&opened, app_id).unwrap(),
        app_id: app_id.into(),
        name: "items".into(),
    };
    let (send, reports) = std::sync::mpsc::channel();
    let send = std::sync::Mutex::new(send);
    let reply = move |report| drop(send.lock().unwrap().send(report));
    let worker: Worker<u32> = Worker::start(start, reply, || {}).unwrap();
    // An answer returns at once; the seed's missing answer is waited for in full, twenty of
    // the worker's rests.
    let wait = if matches!(seed, Seed::BlockOwed) {
        1
    } else {
        5
    };
    let bound = std::time::Duration::from_secs(wait);
    let next = || {
        reports
            .recv_timeout(bound)
            .map_err(|e| format!("no report: {e}"))
    };
    assert!(matches!(next()?, Report::Launched(Ok(_))));
    worker.seed(seed);
    let post = |op| worker.post(Posted::Origin(CollectionWork { capability: 1, op }));
    post(CollectionOp::Open {
        app_id: app_id.into(),
        name: "items".into(),
    })
    .unwrap();
    let Report::Answered(Answer::Origin { reply, .. }) = next()? else {
        panic!("an answer")
    };
    assert!(matches!(reply, CollectionReply::Opened(Ok(_))), "{reply:?}");
    let (rests, opens) = (worker.rests(), dir.counts().opens);
    dir.schedule(&[(0, Injected::Busy), (1, Injected::Lost)]);
    post(CollectionOp::Read {
        from: exact_collection_api::Cut::Low,
        limit: 8,
    })
    .unwrap();
    let Report::Answered(Answer::Origin { reply, .. }) = next()? else {
        panic!("an answer")
    };
    let CollectionReply::Read(Ok(window)) = reply else {
        return Err(format!("the read is answered with the rows: {reply:?}"));
    };
    assert_eq!(window.rows.len(), OLD);
    assert!(
        worker.rests() >= rests + 2,
        "the thread rested before each attempt"
    );
    assert_eq!(
        dir.counts().opens,
        opens + 1,
        "it reopened the failed handle"
    );
    let again = reports.recv_timeout(std::time::Duration::from_millis(200));
    assert!(again.is_err(), "one answer: {again:?}");
    Ok(())
}

#[test]
fn the_worker_reads_again_after_a_rest() {
    worker_reads_again(Seed::None).unwrap();
}

/// Seed: the thread waits for the next post instead of resting: the read is never answered.
#[test]
fn seeded_a_worker_that_waits_for_a_post_never_reads_again() {
    let refused = worker_reads_again(Seed::BlockOwed).unwrap_err();
    assert!(refused.contains("no report"), "{refused}");
}
