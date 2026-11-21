use super::*;
use exact_runner::vm::Demand;
#[path = "../support/notes.rs"]
mod notes_fixture;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Seed {
    Eager,
    Omit,
    KeepRefused,
    SilentSpend,
    Allocator,
    Released,
    Leak,
    Provenance,
    Http,
    HttpDecode,
    Superseded,
    Current,
    StatusRead,
    Queue,
    ParallelPending,
    ParallelOlder,
    Revisit,
    CloseFailure,
    GateOrder,
    Cancellation,
    RequestUrl,
    Clock,
    Commands,
    Boundary,
    EarlyThen,
    ReplyOutcome,
    ThenDrain,
    KernelScale,
    KernelSlot,
    KernelEmptyCommit,
    Arrival,
    QueueStop,
    NestedTrace,
    DropRootRecord,
    DropInstanceRecord,
    WrongRecordSite,
    HeadTime,
    DrainThen,
    MemberEarly,
    LateQueueArgument,
    RefreshEarly,
    UnreadBasis,
    WrongDuplicate,
}

pub(super) fn prepare_seed(
    shell: &Shell,
    state: &mut State,
    router: Option<&dyn Routing>,
) -> Result<(), String> {
    record::begin(shell);
    state.memo.lose_pending_trace = shell.seed == Some(Seed::NestedTrace);
    if shell.seed == Some(Seed::Current) {
        for r in &mut state.resources {
            r.placeholder = !(r.gate && r.ticket.is_none());
            r.answered_args = r.args.clone();
        }
    }
    if shell.seed == Some(Seed::Eager) {
        state.with_env(&shell.plan, &shell.strings, router, |env| {
            for i in 0..shell.plan.derives.len() {
                state
                    .memo
                    .derive(i as u32, &env, 0)
                    .map_err(|e| format!("{e:?}"))?;
            }
            Ok::<(), String>(())
        })?;
    }
    Ok(())
}
pub(super) fn finish(
    shell: &mut Shell,
    observation: (&State, Verdict, &[Write], &Cause),
    reads: &mut Vec<Read>,
) {
    let (state, verdict, writes, cause) = observation;
    let _ = writes;
    // A fault is injected into a delivery's own refused turn, not again into
    // the turn that shows its spend (whose ticket is already consumed).
    let showing_spend = matches!(cause, Cause::Deliver(t)
        if shell.state.issued.get(t).is_some_and(|(_, v)| *v == Verdict::Consumed));
    let refused = verdict == Verdict::CommitRefused && !showing_spend;
    shell
        .observed_reads
        .borrow_mut()
        .extend(state.memo.evaluated().into_iter().map(|i| {
            shell
                .plan
                .str(shell.plan.derives[i as usize].name)
                .to_owned()
        }));
    shell.observed_reads.borrow_mut().reads = state.memo.observed.borrow().clone();
    match shell.seed {
        Some(Seed::KernelEmptyCommit) if refused => {
            shell
                .kernel
                .begin_document_commit(0, 900, &[], None)
                .unwrap();
        }
        Some(Seed::KernelScale) if refused => {
            shell.kernel.set_display_scale(2.0).unwrap();
        }
        Some(Seed::KernelSlot) if refused => {
            shell
                .kernel
                .begin_document_commit(
                    0,
                    900,
                    &[
                        exact_kernel::Op::CreateView {
                            id: 900,
                            node_type: exact_kernel::NodeType::Text,
                        },
                        exact_kernel::Op::DestroyView { id: 900 },
                    ],
                    None,
                )
                .unwrap();
        }
        Some(Seed::Provenance) => shell.at = None,
        Some(Seed::StatusRead) => {
            reads.retain(|r| r.kind != ReadKind::Mutation && r.kind != ReadKind::Resource)
        }
        Some(Seed::Omit) => {
            reads.pop();
        }
        Some(Seed::Allocator) if refused => {
            shell.state.next_ticket += 1;
        }
        Some(Seed::Released) if refused => {
            let mut epoch = shell.state.reply_epoch.clone();
            let (info, stamp) = epoch.issue_for_owner(1, 1, 1);
            shell.work.push(Work {
                capability: Capability(info, stamp),
                target: "answer".into(),
                method: "GET".into(),
                url: "https://example.test/leaked".into(),
                headers: vec![],
                body: vec![],
                forced: false,
            });
        }
        Some(Seed::Leak) if refused => shell.state.memo = state.memo.clone(),
        _ => {}
    }
}

/// What the spend rule must refuse: a refused reply left deliverable, and
/// one consumed with its target left pending.
pub(super) fn spend_seed(shell: &Shell, state: &mut State) {
    match shell.seed {
        Some(Seed::KeepRefused) => *state = shell.state.clone(),
        Some(Seed::SilentSpend) => {
            state.resources = shell.state.resources.clone();
            state.failed_mutations = shell.state.failed_mutations.clone();
        }
        _ => {}
    }
}
fn app(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/apps")
        .join(format!("{name}.contract"))
}
fn published(s: &Shell) -> Vec<u8> {
    format!(
        "{:?}|{:?}|{}|{:?}|{:?}",
        s.state,
        s.kernel.export(None),
        s.url,
        s.work,
        s.cancelled
    )
    .into_bytes()
}
fn state(s: &Shell) -> String {
    let mut state = s.state.clone();
    state.memo = demand::Memo::default();
    format!("{state:?}")
}
fn compare(a: &Shell, b: &Shell) -> Result<(), String> {
    if state(a) != state(b) {
        return Err("published state differs".into());
    }
    if a.kernel.export(None) != b.kernel.export(None) {
        return Err("tree text differs".into());
    }
    if a.turns.last().map(|t| &t.reads) != b.turns.last().map(|t| &t.reads) {
        return Err("read ledger differs".into());
    }
    Ok(())
}

/// Every accepted turn runs with memo reuse disabled and a fresh Tree and Kernel.
fn oracle_turn<R>(s: &mut Shell, f: impl FnOnce(&mut Shell) -> R) -> R {
    s.state.memo.clear();
    s.state.memo.uncached = true;
    f(s)
}

struct Pair {
    candidate: Shell,
    oracle: Shell,
}
impl Pair {
    fn new(candidate_path: &Path, oracle_path: &Path) -> Self {
        let mut candidate = Shell::new(candidate_path, 1).unwrap();
        let mut oracle = Shell::new(oracle_path, 1).unwrap();
        // Compare the evaluators under the same lease. Construction isolation has its own check.
        candidate.state.reply_epoch.issue_for_owner(1, 0, 0);
        oracle.state.reply_epoch = candidate.state.reply_epoch.clone();
        Self { candidate, oracle }
    }
    fn fixture(name: &str) -> Self {
        let path = app(name);
        Self::new(&path, &path)
    }
    fn check(&self, verdict: Verdict, other: Verdict) -> Verdict {
        assert_eq!(verdict, other);
        if verdict == Verdict::Accepted {
            compare(&self.candidate, &self.oracle).unwrap();
        }
        verdict
    }
    fn press(&mut self, id: &str) -> Verdict {
        let Answered::Node(Some(node)) = self.sync(Question::Find { test_id: id.into() }).unwrap()
        else {
            panic!("mounted input")
        };
        assert_eq!(self.post(Event::Press { node }), Verdict::Queued);
        self.run()
    }
}
impl Engine for Pair {
    type Capability = (Capability, Capability);
    fn info(c: &Self::Capability) -> CapabilityInfo {
        Shell::info(&c.0)
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        let a = self.candidate.open(url);
        let b = oracle_turn(&mut self.oracle, |s| s.open(url));
        assert_eq!(a, b);
        if a.is_ok() {
            compare(&self.candidate, &self.oracle).unwrap();
        }
        a
    }
    fn post(&mut self, event: Event) -> Verdict {
        let a = self.candidate.post(event.clone());
        let b = self.oracle.post(event);
        assert_eq!(a, b);
        a
    }
    fn run(&mut self) -> Verdict {
        let a = self.candidate.run();
        let b = oracle_turn(&mut self.oracle, Shell::run);
        self.check(a, b)
    }
    fn sync(&mut self, q: Question) -> Result<Answered, Verdict> {
        while self.run() != Verdict::Idle {}
        let edit = matches!(q, Question::SetToken { .. });
        let a = self.candidate.sync(q.clone());
        let b = oracle_turn(&mut self.oracle, |s| s.sync(q));
        assert_eq!(a, b);
        if edit && a.is_ok() {
            compare(&self.candidate, &self.oracle).unwrap();
        }
        a
    }
    fn deliver(&mut self, c: &Self::Capability, reply: Reply) -> Verdict {
        let a = self.candidate.deliver(&c.0, reply.clone());
        let b = oracle_turn(&mut self.oracle, |s| s.deliver(&c.1, reply));
        self.check(a, b)
    }
    fn take_work(&mut self) -> Vec<Work<Self::Capability>> {
        let a = self.candidate.take_work();
        let b = self.oracle.take_work();
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        a.into_iter()
            .zip(b)
            .map(|(a, b)| Work {
                capability: (a.capability, b.capability),
                target: a.target,
                method: a.method,
                url: a.url,
                headers: a.headers,
                body: a.body,
                forced: a.forced,
            })
            .collect()
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        let a = self.candidate.take_cancelled();
        assert_eq!(a, self.oracle.take_cancelled());
        a
    }
    fn resize(&mut self, viewport: Viewport) -> Verdict {
        let a = self.candidate.resize(viewport);
        assert_eq!(a, self.oracle.resize(viewport));
        a
    }
    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict {
        let a = self.candidate.acknowledge(shown);
        assert_eq!(a, self.oracle.acknowledge(shown));
        a
    }
    fn refuse(&mut self, shown: Acknowledgement) -> Verdict {
        let a = self.candidate.refuse(shown);
        assert_eq!(a, self.oracle.refuse(shown));
        a
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        let a = self.candidate.take_revision();
        let b = self.oracle.take_revision();
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        a
    }
    fn url(&self) -> String {
        self.candidate.url()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        self.candidate.turns(from)
    }
}

#[test]
fn every_accepted_notes_turn_equals_fresh_evaluation() {
    let candidate = notes_fixture::Notes::new("candidate");
    let oracle = notes_fixture::Notes::new("oracle");
    let app = candidate.0.clone();
    let mut pair = Pair::new(&app.join("app.contract"), &oracle.0.join("app.contract"));
    let report = exact_engine_slice::run_for(
        &mut pair,
        &app,
        exact_engine_slice::Construction::Source,
        "shell",
    )
    .unwrap();
    let outstanding: Vec<_> = report
        .0
        .iter()
        .enumerate()
        .filter(|(_, o)| !o.failed.is_empty())
        .map(|(i, _)| i + 1)
        .collect();
    assert_eq!(outstanding, [] as [usize; 0]);
}
#[test]
fn two_mounted_readers_share_a_derive() {
    let mut p = Pair::fixture("shared");
    p.open("/").unwrap();
    let shared = p
        .candidate
        .plan
        .derives
        .iter()
        .position(|r| p.candidate.plan.str(r.name) == "shared")
        .unwrap() as u32;
    assert_eq!(
        p.candidate
            .state
            .memo
            .evaluated()
            .iter()
            .filter(|&&i| i == shared)
            .count(),
        1
    );
    assert_eq!(p.press("change"), Verdict::Accepted);
    assert_eq!(p.candidate.state.memo.evaluated(), [shared]);
}
#[test]
fn an_unread_trap_is_not_evaluated() {
    let mut p = Pair::fixture("unread");
    p.open("/").unwrap();
    assert!(p.candidate.state.memo.evaluated().is_empty());
}
#[test]
fn an_arm_unmounts_its_reader() {
    let mut p = Pair::fixture("unmount");
    p.open("/").unwrap();
    assert_eq!(p.press("remove"), Verdict::Accepted);
    assert!(p.candidate.state.memo.evaluated().is_empty());
}
#[test]
fn removing_a_reader_can_make_its_derive_trap() {
    let mut p = Pair::fixture("remove-trap");
    p.open("/").unwrap();
    assert_eq!(p.press("remove"), Verdict::Accepted);
    assert!(p.candidate.state.memo.evaluated().is_empty());
}
#[test]
fn a_mounted_trap_preserves_published_state_byte_for_byte() {
    let mut p = Pair::fixture("mounted-trap");
    p.open("/").unwrap();
    let before = published(&p.candidate);
    assert_eq!(p.press("trap"), Verdict::CommitRefused);
    assert_eq!(published(&p.candidate), before);
}
fn reply(value: u8) -> Reply {
    Reply::Response {
        status: 200,
        headers: vec![],
        body: format!("{{\"divisor\":{value}}}").into_bytes(),
    }
}
#[test]
fn seeded_eager_settlement_is_refused() {
    let mut p = Pair::fixture("unread");
    p.candidate.seed = Some(Seed::Eager);
    let a = p.candidate.open("/");
    let b = p.oracle.open("/");
    assert!(a.is_err() && b.is_ok(), "eager settlement must be refused");
}
#[test]
fn seeded_stale_memo_is_refused() {
    let mut p = Pair::fixture("shared");
    p.open("/").unwrap();
    p.candidate.state.memo.stale = true;
    // Change parity, so a stale shared result changes both mounted texts.
    let change = |s: &Shell, state: &mut State, _: Option<&Tree>, _: Option<&dyn Routing>| {
        let i = s
            .plan
            .slots
            .iter()
            .position(|r| s.plan.str(r.name) == "input")
            .unwrap();
        state.slots[i] = Value::Number(2.0);
        Ok(())
    };
    assert_eq!(
        p.candidate.turn(Cause::Edit("input".into()), change),
        Verdict::Accepted
    );
    assert_eq!(
        oracle_turn(&mut p.oracle, |s| s
            .turn(Cause::Edit("input".into()), change)),
        Verdict::Accepted
    );
    assert_eq!(
        compare(&p.candidate, &p.oracle),
        Err("tree text differs".into())
    );
}
#[test]
fn seeded_omitted_read_is_refused() {
    let mut p = Pair::fixture("shared");
    p.candidate.seed = Some(Seed::Omit);
    p.candidate.open("/").unwrap();
    p.oracle.open("/").unwrap();
    assert_eq!(
        compare(&p.candidate, &p.oracle),
        Err("read ledger differs".into())
    );
}
/// A reply whose commit is refused is spent: a second delivery is consumed,
/// its resource keeps its value and is failed with the cause, and it is not
/// asked again (LLP 1172.005 E12).
#[test]
fn refused_reply_is_spent_and_reported_and_seeded_keeping_or_silence_is_refused() {
    let mut p = Pair::fixture("reply");
    p.open("/").unwrap();
    let c = p.take_work().remove(0).capability;
    assert_eq!(p.deliver(&c, reply(0)), Verdict::CommitRefused);
    let r = &p.candidate.state.resources[0];
    assert_eq!(r.ticket, None, "no longer pending");
    let why = r
        .failed
        .as_ref()
        .expect("the resource is failed with the cause");
    assert_eq!(why.message, "a mounted reader loaded a trapping derive");
    assert_eq!(p.deliver(&c, reply(1)), Verdict::Consumed);
    assert!(p.take_work().is_empty(), "a spent reply is not asked again");
    for seed in [Seed::KeepRefused, Seed::SilentSpend] {
        let mut p = Pair::fixture("reply");
        p.open("/").unwrap();
        let c = p.take_work().remove(0).capability;
        p.candidate.seed = Some(seed);
        assert_eq!(p.candidate.deliver(&c.0, reply(0)), Verdict::CommitRefused);
        assert_eq!(p.oracle.deliver(&c.1, reply(0)), Verdict::CommitRefused);
        assert_eq!(
            compare(&p.candidate, &p.oracle),
            Err("published state differs".into()),
            "seed {}",
            seed as u8
        );
    }
}
#[test]
fn seeded_refused_memo_leak_is_refused() {
    let mut p = Pair::fixture("mounted-trap");
    p.open("/").unwrap();
    p.candidate.seed = Some(Seed::Leak);
    let before = published(&p.candidate);
    assert_eq!(p.press("trap"), Verdict::CommitRefused);
    assert_ne!(
        published(&p.candidate),
        before,
        "memo leak must fail the same rollback check"
    );
}

#[test]
fn whole_tree_and_candidate_clone_work_at_ten_a_thousand_and_ten_thousand_rows() {
    for count in [10, 1_000, 10_000] {
        let mut p = Pair::fixture("rows");
        for s in [&mut p.candidate, &mut p.oracle] {
            let i = s
                .plan
                .slots
                .iter()
                .position(|r| s.plan.str(r.name) == "rows")
                .unwrap();
            s.state.slots[i] = Value::list((1..=count).map(|i| Value::Number(i as f64)).collect());
        }
        p.open("/").unwrap();
        let clone = p.candidate.state.clone();
        assert_eq!(
            clone.memo.clone_counts(),
            p.candidate.state.memo.clone_counts()
        );
        // A second unchanged turn measures the preparation and clone seam per turn.
        assert_eq!(p.post(Event::Back), Verdict::Queued);
        assert_eq!(p.run(), Verdict::Accepted);
        let tree = p.candidate.tree.as_ref().unwrap();
        let retained = p.candidate.state.memo.retention_comparisons();
        assert_eq!(retained, count * count);
        println!("rows={count} memo_retention_comparisons={retained}");
        println!("rows={count} prepare_tree={:?} kernel_nodes={} clone_slots={} clone_memo_entries_frames_edges_trace_ledger={:?}",
            tree.last_work, p.candidate.kernel.live_count(), clone.slots.len(), clone.memo.clone_counts());
        assert_eq!(tree.last_work.rows_keyed, count);
        assert_eq!(tree.last_work.nodes_visited, count + 1);
        let reads = &p.candidate.turns.last().unwrap().reads;
        assert!(
            reads
                .iter()
                .any(|r| r.kind == ReadKind::Derive && r.scope == count.to_string()),
            "{reads:?}"
        );
    }
}

mod explorer;
mod provenance;

#[test]
fn seeded_missing_provenance_fails_the_notes_acceptance() {
    let fixture = notes_fixture::Notes::new("missing-provenance");
    let mut shell = Shell::new(&fixture.0.join("app.contract"), 1).unwrap();
    shell.seed = Some(Seed::Provenance);
    let report = exact_engine_slice::run_for(
        &mut shell,
        &fixture.0,
        exact_engine_slice::Construction::Source,
        "shell",
    )
    .unwrap();
    for step in [9, 11, 26, 27, 29, 30] {
        assert!(!report.0[step - 1].failed.is_empty(), "step {step}");
    }
}

mod transaction;

pub(crate) mod door;

pub(crate) mod loads;

mod differential;

mod host;

mod instances;

mod pending;

mod pass6a;

pub(crate) mod record;

mod pass6b;

mod pass6c;
