use super::*;
use exact_explore_runner::{catalogue_replays, replay_checked_on, Prepared, RawWork, Subject};
use exact_model::{fixtures::Fixture, Answer, Command, Completion, State as Observed};

pub(super) struct ShellSubject<const SEED: u8 = 0>(
    pub(super) Shell,
    Fixture,
    pub(super) std::collections::BTreeMap<u64, Capability>,
);
impl<const SEED: u8> ShellSubject<SEED> {
    pub(super) fn prepared(p: &Prepared, seed: Option<Seed>) -> Self {
        let mut shell = Shell::with_sources(
            p.plan().clone(),
            1,
            Box::new(|source, _| match source {
                "reply" => Ok(exact_runner::Request::get("https://example.test/reply")),
                "mutate" => Ok(exact_runner::Request::post_json(
                    "https://example.test/reply",
                    "{}",
                )),
                _ => Err(format!("bind source {source}")),
            }),
        )
        .unwrap();
        if SEED == 1 {
            shell.seed = Some(super::Seed::KeepRefused);
        }
        if SEED == 2 {
            for m in &mut shell.plan.mutations {
                m.then = None;
            }
        }
        if SEED == 3 {
            shell.sources = Box::new(|_, _| Err("bind the fixture source".into()));
        }
        shell.seed = seed.or(shell.seed);
        let _ = shell.open("/");
        Self(
            shell,
            Fixture::from_id(p.subject_id()).unwrap(),
            Default::default(),
        )
    }
}
impl<const SEED: u8> Subject for ShellSubject<SEED> {
    fn boot(p: &Prepared, _: Vec<(String, Vec<u8>)>) -> Self {
        Self::prepared(p, None)
    }
    fn reload(self, _: &Prepared) -> Self {
        panic!("reload is refused by can_step")
    }
    fn action(&mut self, action: u16, refuse: bool) -> bool {
        if action == 0 && !refuse {
            let Ok(Answered::Node(Some(node))) = self.0.sync(Question::Find {
                test_id: "ask".into(),
            }) else {
                return false;
            };
            assert_eq!(self.0.post(Event::Press { node }), Verdict::Queued);
            self.0.run() == Verdict::Accepted
        } else {
            self.act(&format!("a{action}"), vec![Value::Bool(refuse)])
                .is_ok()
        }
    }

    fn act(&mut self, name: &str, args: Vec<Value>) -> Result<(), String> {
        let action = self
            .0
            .plan
            .actions
            .iter()
            .position(|a| self.0.plan.str(a.name) == name)
            .unwrap();
        let verdict = self
            .0
            .turn(Cause::Edit(name.into()), |me, state, _, router| {
                me.action(
                    state,
                    router,
                    exact_plan::ActionsId(action as u32),
                    &[],
                    &args,
                )
            });
        (verdict == Verdict::Accepted)
            .then_some(())
            .ok_or(format!("{verdict:?}"))
    }
    fn deliver_work(
        &mut self,
        work: &RawWork,
        completion: Completion,
        refuse: bool,
    ) -> Option<exact_explore_runner::Delivery> {
        let RawWork::Request(ticket) = work else {
            unreachable!()
        };
        let c = &self.2[ticket];
        let (value, failed) = match completion.answer {
            Answer::Value(v) => (v, false),
            Answer::Failed(_) => (0, true),
        };
        let body = serde_json::to_vec(&serde_json::json!({"value": value, "sequence": completion.sequence, "failed": failed, "reject": refuse})).unwrap();
        let verdict = self.0.deliver(
            c,
            Reply::Response {
                status: 200,
                headers: vec![],
                body,
            },
        );
        if verdict == Verdict::Accepted {
            self.0.land();
        }
        matches!(verdict, Verdict::Accepted | Verdict::CommitRefused)
            .then_some(exact_explore_runner::Delivery::Reported(verdict))
    }
    fn take_requests(
        &mut self,
    ) -> Vec<(u64, exact_explore_runner::differential::RequestDescription)> {
        self.0
            .take_work()
            .into_iter()
            .map(|work| {
                let ticket = Shell::info(&work.capability).ticket;
                self.2.insert(ticket, work.capability);
                (
                    ticket,
                    exact_explore_runner::differential::RequestDescription {
                        method: work.method,
                        url: work.url,
                        headers: work.headers,
                        body: work.body,
                    },
                )
            })
            .collect()
    }

    fn take_cancelled(&mut self) -> Vec<u64> {
        self.0.take_cancelled()
    }
    fn holds(&self, ticket: u64) -> bool {
        self.0
            .state
            .issued
            .get(&ticket)
            .is_some_and(|(_, v)| *v == Verdict::Queued)
    }
    fn pending(&self) -> Vec<(String, u64)> {
        self.0
            .state
            .issued
            .iter()
            .filter(|(_, (_, v))| *v == Verdict::Queued)
            .map(|(t, (target, _))| {
                let name = match target {
                    Target::Mutation(m, _, _) => self.0.plan.str(self.0.plan.mutations[*m].name),
                    Target::Resource(r) => self.0.plan.str(self.0.plan.resources[*r].name),
                };
                (name.into(), *t)
            })
            .collect()
    }
    fn timer(&self) -> Option<(f64, u64)> {
        None
    }
    fn state(&self) -> Observed {
        ["p0", "p1", "p2"]
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let slot = self
                    .0
                    .plan
                    .slots
                    .iter()
                    .position(|s| self.0.plan.str(s.name) == *n)
                    .unwrap();
                let Value::Number(v) = self.0.state.slots[slot] else {
                    panic!("numeric fixture state")
                };
                (i as u16, v as i64)
            })
            .collect()
    }
    fn key(&self) -> String {
        format!("{:?}", self.0.state)
    }
    fn stored(self) -> Vec<(String, Vec<u8>)> {
        panic!("end is refused by can_step")
    }
    fn can_step(&self, command: &Command) -> Result<(), String> {
        let lacks = if !self.0.plan.timers.is_empty() {
            Some("timer capability delivery is not implemented")
        } else if self.1 == Fixture::Subscription {
            Some("subscription binding and ordered delivery are not implemented")
        } else if matches!(command, Command::Reload | Command::End | Command::Restore) {
            Some("generation reload and stored session restoration are not implemented")
        } else {
            None
        };
        lacks.map_or(Ok(()), |s| Err(s.into()))
    }
}

/// A reply whose commit is refused, delivered again, and its control.
fn refused_reply() -> (exact_model::Schedule, exact_model::Schedule) {
    let schedule = |refuse: &str| {
        exact_model::Schedule::from_text(&format!(
            "exact-schedule 2 1 0\ncreate 0 Visit 1\ncreate 1 Component 2\ncreate 2 Argument 3\n\
             call post 3 0\ndrain\n{refuse}deliver 1 0 value 1\ndeliver 1 0 value 1\n"
        ))
        .unwrap()
    };
    (schedule("refuse\n"), schedule(""))
}

#[test]
fn explorer_replays_a_refused_reply_spent_and_its_control_on_the_shell() {
    let (schedule, control) = refused_reply();
    let p = Prepared::compile(Fixture::RetiredReply).unwrap();
    assert_eq!(replay_checked_on::<ShellSubject>(&p, &control), Ok(None));
    assert_eq!(replay_checked_on::<ShellSubject>(&p, &schedule), Ok(None));
}

#[test]
fn seeded_keeping_missing_continuation_and_unbound_source_fail_the_explorer() {
    let (schedule, control) = refused_reply();
    let p = Prepared::compile(Fixture::RetiredReply).unwrap();
    let failure = replay_checked_on::<ShellSubject<1>>(&p, &schedule)
        .unwrap()
        .unwrap();
    assert_eq!(failure.law, exact_explore::Law::RefusedCheckpoint);
    assert!(replay_checked_on::<ShellSubject<2>>(&p, &control)
        .unwrap()
        .is_some());
    assert!(replay_checked_on::<ShellSubject<3>>(&p, &control)
        .unwrap()
        .is_some());
}

#[test]
fn catalogue_findings_and_regressions_are_attempted_on_the_shell() {
    let rows = catalogue_replays().unwrap();
    let count = rows.len();
    let mut kept = 0;
    for (name, host, schedule, control) in rows {
        let p = Prepared::compile(Fixture::from_id(schedule.scenario).unwrap())
            .unwrap()
            .with_host(host);
        let finding = replay_checked_on::<ShellSubject>(&p, &schedule);
        let control = replay_checked_on::<ShellSubject>(&p, &control);
        let result = |r: &Result<
            Option<exact_explore::Failure>,
            exact_explore_runner::CannotTake,
        >| match r {
            Ok(None) => "keeps the law".into(),
            Ok(Some(f)) => format!("breaks {:?}: {}", f.law, f.detail),
            Err(e) => format!("cannot run yet: {e}"),
        };
        println!(
            "{} | {} | control: {}",
            name,
            result(&finding),
            result(&control)
        );
        assert!(!matches!(finding, Ok(Some(_))), "{name}: {finding:?}");
        assert!(
            !matches!(control, Ok(Some(_))),
            "{name} control: {control:?}"
        );
        kept += usize::from(finding == Ok(None) && control == Ok(None));
    }
    // Every remaining row needs reload, restoration, subscriptions or timers,
    // which the shell does not take yet; none may break the law.
    println!("{kept} of {count} rows run on the shell and keep the law");
}
