use super::*;
use exact_runner::{DataError, DataSource, Outcome, Response, Runner};

struct Declared;
impl DataSource for Declared {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
}
struct Compared {
    shell: Shell,
    runner: Runner<Declared>,
}
impl Compared {
    fn new() -> Self {
        let mut shell = Shell::new(&app("door"), 1).unwrap();
        let runner = Runner::boot(
            shell.plan.clone(),
            Declared,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        shell.open("/").unwrap();
        Self { shell, runner }
    }
    fn act(&mut self, name: &str) {
        self.runner.act(name, vec![]).unwrap();
        let id = self
            .shell
            .plan
            .actions
            .iter()
            .position(|r| self.shell.plan.str(r.name) == name)
            .unwrap();
        assert_eq!(
            self.shell
                .turn(Cause::Edit(name.into()), |s, state, _, router| s.action(
                    state,
                    router,
                    exact_plan::ActionsId(id as u32),
                    &[],
                    &[]
                )),
            Verdict::Accepted
        );
    }
    fn work(&mut self) -> (Capability, u64) {
        let a = self.shell.take_work();
        let b = self.runner.take_requests();
        assert_eq!(a.len(), b.len());
        (a[0].capability.clone(), b[0].ticket)
    }
    fn deliver(&mut self, work: &(Capability, u64), reply: Reply) -> Verdict {
        let outcome = match reply.clone() {
            Reply::Response {
                status,
                headers,
                body,
            } => Outcome::Response(Response {
                status,
                headers,
                body,
            }),
            Reply::Failed { kind, message } => Outcome::Failed {
                kind: match kind {
                    exact_engine_api::FailureKind::Network => exact_runner::FailureKind::Network,
                    exact_engine_api::FailureKind::Timeout => exact_runner::FailureKind::Timeout,
                    exact_engine_api::FailureKind::Refused => exact_runner::FailureKind::Refused,
                    _ => exact_runner::FailureKind::Aborted,
                },
                message,
            },
            Reply::Called(_) => unreachable!("the shell issues no app calls"),
            Reply::Durable(_) => unreachable!("the shell issues no durable work"),
            #[cfg(exact_canvas_draw)]
            Reply::Drawn(_) => unreachable!("the shell issues no canvas draws"),
        };
        self.runner.fulfill(work.1, outcome).unwrap();
        self.shell.deliver(&work.0, reply)
    }
    fn compare(&self) -> Result<(), String> {
        for name in [
            "isCurrent",
            "isPending",
            "isFailed",
            "why",
            "saving",
            "saveFailed",
            "saveWhy",
        ] {
            let row = self
                .shell
                .plan
                .derives
                .iter()
                .find(|r| self.shell.plan.str(r.name) == name)
                .unwrap();
            let actual = self
                .shell
                .value(&self.shell.state, None, row.body, &[], &[])
                .unwrap();
            if Some(&actual) != self.runner.derive(name) {
                return Err(format!(
                    "{name}: {actual:?} != {:?}",
                    self.runner.derive(name)
                ));
            }
        }
        let actual = self.shell.state.resources[0]
            .value
            .as_ref()
            .unwrap()
            .read(&self.shell.plan);
        if Some(&actual) != self.runner.resource("answer") {
            return Err("answer differs".into());
        }
        Ok(())
    }
}
fn response(status: u16, value: u8) -> Reply {
    Reply::Response {
        status,
        headers: vec![],
        body: format!("{{\"value\":{value}}}").into_bytes(),
    }
}
pub(crate) fn seed_reply(seed: Option<Seed>, reply: Reply) -> Reply {
    if seed == Some(Seed::HttpDecode) {
        if let Reply::Response { headers, body, .. } = reply {
            return Reply::Response {
                status: 200,
                headers,
                body,
            };
        }
    }
    if seed == Some(Seed::Http)
        && !matches!(
            reply,
            Reply::Response {
                status: 200..=299,
                ..
            }
        )
    {
        Reply::Failed {
            kind: exact_engine_api::FailureKind::Network,
            message: format!("{reply:?}"),
        }
    } else {
        reply
    }
}
#[test]
fn http_answers_and_transport_failure_compare_with_the_copied_runner() {
    for reply in [
        response(200, 2),
        response(299, 3),
        response(404, 4),
        response(500, 5),
        Reply::Failed {
            kind: exact_engine_api::FailureKind::Network,
            message: "connection closed".into(),
        },
    ] {
        let mut p = Compared::new();
        let work = p.work();
        assert_eq!(p.deliver(&work, reply.clone()), Verdict::Accepted);
        p.compare().unwrap();
    }
}
#[test]
fn seeded_status_refusal_and_debug_failure_fail_the_reply_check() {
    for (seed, reply) in [
        (Seed::Http, response(404, 4)),
        (Seed::Http, response(500, 5)),
        (
            Seed::Http,
            Reply::Failed {
                kind: exact_engine_api::FailureKind::Network,
                message: "connection closed".into(),
            },
        ),
        (Seed::HttpDecode, response(404, 4)),
        (Seed::HttpDecode, response(500, 5)),
    ] {
        let mut p = Compared::new();
        p.shell.seed = Some(seed);
        let work = p.work();
        assert_eq!(p.deliver(&work, reply), Verdict::Accepted);
        assert!(p.compare().is_err());
    }
}
#[test]
fn non_2xx_bodies_are_not_decoded() {
    for status in [199, 300, 404, 500] {
        let mut p = Compared::new();
        let work = p.work();
        assert_eq!(
            p.deliver(
                &work,
                Reply::Response {
                    status,
                    headers: vec![],
                    body: b"not JSON".to_vec(),
                }
            ),
            Verdict::Accepted
        );
        p.compare().unwrap();
    }
}

#[test]
fn superseded_save_refuses_its_late_failure() {
    let mut p = Compared::new();
    p.work();
    p.act("save");
    let older = p.work();
    p.act("save");
    let newer = p.work();
    assert_eq!(p.shell.take_cancelled(), [Shell::info(&older.0).ticket]);
    assert_eq!(p.deliver(&newer, response(200, 2)), Verdict::Accepted);
    assert_eq!(
        p.deliver(
            &older,
            Reply::Failed {
                kind: exact_engine_api::FailureKind::Network,
                message: "late failure".into()
            }
        ),
        Verdict::Cancelled
    );
    p.compare().unwrap();
}
#[test]
fn current_tracks_shown_identity_against_the_copied_runner() {
    let mut p = Compared::new();
    p.compare().unwrap();
    let first = p.work();
    assert_eq!(
        p.deliver(
            &first,
            Reply::Failed {
                kind: exact_engine_api::FailureKind::Network,
                message: "first failure".into()
            }
        ),
        Verdict::Accepted
    );
    p.compare().unwrap();
    p.act("refresh");
    let work = p.work();
    assert_eq!(p.deliver(&work, response(200, 1)), Verdict::Accepted);
    p.compare().unwrap();
    p.act("refresh");
    p.compare().unwrap();
    let refresh = p.work();
    assert_eq!(p.deliver(&refresh, response(200, 2)), Verdict::Accepted);
    p.act("change");
    p.compare().unwrap();
    let changed = p.work();
    assert_eq!(
        p.deliver(
            &changed,
            Reply::Failed {
                kind: exact_engine_api::FailureKind::Network,
                message: "changed failure".into()
            }
        ),
        Verdict::Accepted
    );
    p.compare().unwrap();
    p.act("change");
    let changed = p.work();
    assert_eq!(p.deliver(&changed, response(200, 3)), Verdict::Accepted);
    p.compare().unwrap();
}

#[test]
fn seeded_superseded_authority_fails_the_copied_runner_comparison() {
    let mut p = Compared::new();
    p.shell.seed = Some(Seed::Superseded);
    p.work();
    p.act("save");
    let older = p.work();
    p.act("save");
    let newer = p.work();
    assert_eq!(p.deliver(&newer, response(200, 2)), Verdict::Accepted);
    assert_eq!(
        p.deliver(
            &older,
            Reply::Failed {
                kind: exact_engine_api::FailureKind::Network,
                message: "late failure".into()
            }
        ),
        Verdict::Accepted
    );
    assert!(p.compare().is_err());
}
#[test]
fn seeded_ticket_based_current_fails_the_copied_runner_comparison() {
    let mut p = Compared::new();
    p.shell.seed = Some(Seed::Current);
    let first = p.work();
    assert_eq!(
        p.deliver(
            &first,
            Reply::Failed {
                kind: exact_engine_api::FailureKind::Network,
                message: "first failure".into()
            }
        ),
        Verdict::Accepted
    );
    assert!(p.compare().is_err());
}

#[test]
fn only_the_surviving_staged_send_is_released() {
    let released = |seed| {
        let mut shell = Shell::new(&app("door"), 1).unwrap();
        shell.open("/").unwrap();
        shell.take_work();
        shell.seed = seed;
        assert_eq!(
            shell.turn(Cause::Edit("two sends".into()), |me, state, _, _| {
                me.stage_send(state, 0, "save", &[])?;
                me.stage_send(state, 0, "save", &[])
            }),
            Verdict::Accepted
        );
        shell.take_work().len()
    };
    assert_eq!(released(None), 1);
    assert_ne!(released(Some(Seed::Superseded)), 1);
}
