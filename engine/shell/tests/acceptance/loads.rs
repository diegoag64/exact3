use super::*;
use exact_plan::Opcode;
use exact_runner::vm::{Env, Read as Load};

// This projection consumes callbacks from executed VM loads, independently of demand::named.
pub(crate) fn observe(memo: &demand::Memo, (op, i): Load, env: &Env<'_>) {
    let i = i as usize;
    let (kind, name, owner) = match op {
        Opcode::LoadSlot => (
            ReadKind::State,
            env.plan.str(env.plan.slots[i].name).to_owned(),
            env.plan.slots[i].owner,
        ),
        Opcode::LoadDerive => (
            ReadKind::Derive,
            env.plan.str(env.plan.derives[i].name).to_owned(),
            env.plan.derives[i].owner,
        ),
        Opcode::LoadResource
        | Opcode::PendingResource
        | Opcode::FailedResource
        | Opcode::FailureResource
        | Opcode::CurrentResource => (
            ReadKind::Resource,
            env.plan.str(env.plan.resources[i].name).to_owned(),
            None,
        ),
        Opcode::PendingMutation | Opcode::FailedMutation | Opcode::FailureMutation => (
            ReadKind::Mutation,
            env.plan.str(env.plan.mutations[i].name).to_owned(),
            None,
        ),
        Opcode::LoadParam => {
            let Some(name) = memo.params.borrow().get(i).cloned() else {
                return;
            };
            (ReadKind::Param, name, None)
        }
        _ => return,
    };
    let end = owner
        .and_then(|owner| env.frames.iter().position(|f| f.region == Some(owner.0)))
        .map_or(0, |i| i + 1);
    let scope = env.frames[..end]
        .iter()
        .filter_map(|f| f.key.as_ref())
        .map(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| json(v)))
        .collect::<Vec<_>>()
        .join("/");
    let read = Read { kind, name, scope };
    let mut observed = memo.observed.borrow_mut();
    if !observed.contains(&read) {
        observed.push(read);
    }
}
fn compare(shell: &Shell) -> Result<(), String> {
    let expected = shell.state.memo.observed.borrow();
    let actual = &shell.turns.last().unwrap().reads;
    if *expected == *actual {
        Ok(())
    } else {
        Err(format!("VM loads {expected:?} != record {actual:?}"))
    }
}
fn opened(name: &str) -> Shell {
    let mut s = Shell::new(&app(name), 1).unwrap();
    s.state.memo.uncached = true;
    s.open("/").unwrap();
    s
}
#[test]
fn mounted_records_match_vm_observed_loads() {
    for name in [
        "door",
        "shared",
        "rows",
        "unread",
        "unmount",
        "remove-trap",
        "mounted-trap",
        "reply",
    ] {
        compare(&opened(name)).unwrap();
    }
}
#[test]
fn notes_records_match_vm_observed_loads() {
    struct Observed(Shell);
    impl Engine for Observed {
        type Capability = Capability;
        fn info(c: &Capability) -> CapabilityInfo {
            Shell::info(c)
        }
        fn open(&mut self, url: &str) -> Result<String, Refusal> {
            let out = self.0.open(url);
            compare(&self.0).unwrap();
            out
        }
        fn post(&mut self, e: Event) -> Verdict {
            self.0.post(e)
        }
        fn run(&mut self) -> Verdict {
            let v = self.0.run();
            if v == Verdict::Accepted {
                compare(&self.0).unwrap();
            }
            v
        }
        fn sync(&mut self, q: Question) -> Result<Answered, Verdict> {
            let before = self.0.turns.len();
            let out = self.0.sync(q);
            if self.0.turns.len() > before
                && self.0.turns.last().unwrap().verdict == Verdict::Accepted
            {
                compare(&self.0).unwrap();
            }
            out
        }
        fn deliver(&mut self, c: &Capability, r: Reply) -> Verdict {
            let v = self.0.deliver(c, r);
            if v == Verdict::Accepted {
                compare(&self.0).unwrap();
            }
            v
        }
        fn take_work(&mut self) -> Vec<Work<Capability>> {
            self.0.take_work()
        }
        fn take_cancelled(&mut self) -> Vec<Ticket> {
            self.0.take_cancelled()
        }
        fn resize(&mut self, viewport: Viewport) -> Verdict {
            self.0.resize(viewport)
        }
        fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict {
            self.0.acknowledge(shown)
        }
        fn refuse(&mut self, shown: Acknowledgement) -> Verdict {
            self.0.refuse(shown)
        }
        fn take_revision(&mut self) -> Result<Option<Revision>, String> {
            self.0.take_revision()
        }
        fn url(&self) -> String {
            self.0.url()
        }
        fn turns(&self, from: u64) -> Vec<Turn> {
            self.0.turns(from)
        }
    }
    let fixture = notes_fixture::Notes::new("loads");
    let mut shell = Shell::new(&fixture.0.join("app.contract"), 1).unwrap();
    shell.state.memo.uncached = true;
    let report = exact_engine_slice::run_for(
        &mut Observed(shell),
        &fixture.0,
        exact_engine_slice::Construction::Source,
        "shell",
    )
    .unwrap();
    assert_eq!(
        report
            .0
            .iter()
            .enumerate()
            .filter(|(_, o)| !o.failed.is_empty())
            .map(|(i, _)| i + 1)
            .collect::<Vec<_>>(),
        [] as [usize; 0]
    );
}
#[test]
fn seeded_omitted_status_loads_fail_the_vm_comparison() {
    let mut s = Shell::new(&app("door"), 1).unwrap();
    s.state.memo.uncached = true;
    s.seed = Some(Seed::StatusRead);
    s.open("/").unwrap();
    assert!(compare(&s).is_err());
}

#[test]
fn each_status_load_alone_names_its_target() {
    for target in ["answer", "saved"] {
        for status in ["pending", "failed", "failure"] {
            let expr = if status == "failure" {
                format!(
                    "match failure({target}) {{ case some(f) => f.message, case none => \"\" }}"
                )
            } else {
                format!("{status}({target})")
            };
            let source = format!("shape Answer\n  value: number\nsource answer() as shape Answer\n  url \"https://example.test/answer\"\ncomponent App\n  resource answer = answer() as shape Answer else empty()\n  mutation saved as shape Answer\n  view\n    text `${{{expr}}}`\n");
            let plan = contract::compile(&source).unwrap();
            let mut s = Shell::with_sources(plan, 1, Box::new(|_, _| unreachable!())).unwrap();
            s.state.memo.uncached = true;
            s.open("/").unwrap();
            compare(&s).unwrap();
            assert_eq!(
                s.turns
                    .last()
                    .unwrap()
                    .reads
                    .iter()
                    .map(|r| r.name.as_str())
                    .collect::<Vec<_>>(),
                [target]
            );
        }
    }
}
