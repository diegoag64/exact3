//! In the failure world, one live HTTP release receives a failure at the end of its turn.
use crate::api::{Claim, Counterexample, Evidence, Fact, Walked};
use crate::world::{Released, World};
use crate::{facts, replay, walk, Seed};
use contract_syntax::Step;
use exact_engine_api::{Answered, Engine, FailureKind, Question, Reply, Verdict, Work};
use exact_session::api::{Answer, Op, Range};
use exact_session::{Carries, Carrying, Provenance, Resolved};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

pub use crate::failure_view::{failure_read, Target};

const FAILURES: [FailureKind; 5] = [
    FailureKind::Network,
    FailureKind::Timeout,
    FailureKind::Refused,
    FailureKind::Status,
    FailureKind::Decode,
];

fn reply(kind: FailureKind) -> Reply {
    Reply::Failed { kind, message: "the verification world failed this request".into() }
}

#[derive(Default)]
pub struct Checks {
    requests: u64,
    outcomes: u64,
    cancelled: u64,
    first: Option<Failure>,
    gap: Option<String>,
    #[cfg(test)]
    forks: u64,
    #[cfg(test)]
    replayed_inputs: u64,
}

struct Failure {
    path: Vec<walk::Input>,
    base: u64,
    key: u64,
    kind: FailureKind,
    target: String,
    method: String,
    url: String,
    body: Vec<u8>,
}

impl Checks {
    pub fn check<E, M>(
        &mut self,
        seen: &walk::Seen,
        released: &Released<E::Capability>,
        make: &M,
        world: &mut World,
        ctx: &walk::Context<'_>,
        seed: Option<Seed>,
    ) where
        E: Engine + Carries + Resolved + Provenance + walk::Inspect,
        M: Fn() -> Result<E, String>,
    {
        for ticket in &released.latest {
            let Some(request) = released.pending.get(ticket) else {
                self.cancelled += 1;
                continue;
            };
            self.requests += 1;
            let Some(target) = Target::of(ctx.plan, &request.target) else {
                self.gap.get_or_insert_with(|| {
                    format!("release for {} has no declared failure target", request.target)
                });
                continue;
            };
            let failures = FAILURES.into_iter();
            #[cfg(test)]
            let failures = failures
                .chain((seed == Some(Seed::RequestExtraFailure)).then_some(FailureKind::Network));
            for kind in failures {
                let name = format!(
                    "HTTP {kind:?} for ticket {ticket} after {}",
                    facts::joined(&seen.path)
                );
                let mut run = || -> Result<(bool, u64), String> {
                    let mut fork = make()?;
                    #[cfg(test)]
                    {
                        self.forks += 1;
                        self.replayed_inputs += seen.path.len() as u64;
                    }
                    let mut replayed = walk::drive(&mut fork, world, &seen.path)??;
                    let work =
                        replayed.pending.remove(ticket).ok_or("the HTTP release did not replay")?;
                    if !same_work(request, &work) {
                        return Err("the replay released a different request".into());
                    }
                    let before = fork.turns(0).len() as u64;
                    let verdict = fork.deliver(&work.capability, reply(kind));
                    replayed.latest.clear();
                    world.settle(&mut fork, &mut replayed)?;
                    if verdict != Verdict::Accepted
                        || fork.turns(before).iter().any(|t| t.verdict != Verdict::Accepted)
                    {
                        return Err(format!(
                            "failure delivery or a consequent turn was refused ({verdict:?})"
                        ));
                    }
                    self.outcomes += 1;
                    if seed == Some(Seed::RequestSkipsPresentation) || fork.failure_read(target)? {
                        return Ok((true, 0));
                    }
                    let observed = walk::observe(&fork, replayed.key(), ctx.router)?;
                    Ok((false, observed.key))
                };
                let settled = if let Some(why) = ctx.journal.panicked(&name) {
                    Err(format!("the engine panicked ({why})"))
                } else {
                    ctx.journal.fork(&name);
                    let result = catch_unwind(AssertUnwindSafe(&mut run));
                    ctx.journal.done();
                    result.unwrap_or_else(|_| Err("the engine panicked".into()))
                };
                match settled {
                    Ok((false, key)) if self.first.is_none() => {
                        self.first = Some(Failure {
                            path: seen.path.clone(),
                            base: seen.observed.key,
                            key,
                            kind,
                            target: request.target.clone(),
                            method: request.method.clone(),
                            url: request.url.clone(),
                            body: request.body.clone(),
                        });
                    }
                    Err(why) if self.gap.is_none() => self.gap = Some(format!("{name}: {why}")),
                    _ => {}
                }
            }
        }
    }

    pub fn claim(
        &self,
        walked: &Walked,
        replay: facts::Replay<'_>,
        app: &Path,
        carrying: Carrying,
        ctx: &walk::Context<'_>,
        calls: bool,
    ) -> Claim {
        let mut walked = walked.clone();
        walked.varied.push("each live HTTP capability receives one Network, Timeout, Refused, Status or Decode failure in a separate fork".into());
        walked.fixed.retain(|x| !x.starts_with("HTTP answers"));
        walked.fixed.push("one failure per path; every other HTTP reply is withheld; inspect the settled scene before more input; a release already cancelled at the turn boundary gets no failure".into());
        let evidence = Evidence::of(walked);
        let coverage = format!("{} failure outcomes delivered for {} live HTTP releases; {} already cancelled at their release boundary", self.outcomes, self.requests, self.cancelled);
        if let Some(failure) = &self.first {
            let detail = format!("{} {} ({}) failed with {:?}, and its settled scene had no active failure presentation; {coverage}", failure.method, failure.url, failure.target, failure.kind);
            return match failure.reproduce(replay, app, carrying, ctx) {
                Ok(test) => Claim::refuted(Fact::Requests, evidence, test, detail, vec![]),
                Err(why) => Claim::unknown(
                    Fact::Requests,
                    format!("a replayable failure-presentation test ({why})"),
                    detail,
                ),
            };
        }
        if let Some(why) = &self.gap {
            return Claim::unknown(
                Fact::Requests,
                format!("a settled failure presentation the session can inspect ({why})"),
                coverage,
            );
        }
        if calls {
            return Claim::unknown(
                Fact::Requests,
                "declared app-call failure fixtures and a session test step to deliver them".into(),
                coverage,
            );
        }
        Claim::held(Fact::Requests, evidence, coverage, vec![])
    }
}

fn same_work<A, B>(a: &Work<A>, b: &Work<B>) -> bool {
    a.url == b.url
        && a.method == b.method
        && a.target == b.target
        && a.headers == b.headers
        && a.body == b.body
        && a.forced == b.forced
}

impl Failure {
    fn reproduce(
        &self,
        replay: facts::Replay<'_>,
        app: &Path,
        carrying: Carrying,
        ctx: &walk::Context<'_>,
    ) -> Result<crate::api::Replayed, String> {
        if self.kind != FailureKind::Network {
            return Err(format!(
                "Contract's `fail fetch` can replay a network failure; {:?} needs a test step",
                self.kind
            ));
        }
        let target =
            Target::of(ctx.plan, &self.target).ok_or("the failure target is undeclared")?;
        let witness = crate::failure_view::witness(ctx.plan, target)
            .ok_or("declare a named failure view under the target's `failed` guard")?;
        let base = replay(&self.path, false)?;
        if self.base != base.key {
            return Err("the session reached a different state before delivery".into());
        }
        let mut steps = replay::test_steps(&base.inputs)?;
        let trigger = steps.pop().ok_or("the release has no triggering input")?;
        steps.push(format!("fail fetch {} times 1", replay::quote(&self.url)));
        steps.push(trigger);
        steps.push(format!("expect tree has {}", replay::quote(witness)));
        let source =
            format!("test \"the failed request is presented\"\n  {}\n", steps.join("\n  "));
        let tests = contract::tests(&source).map_err(|e| e.to_string())?;
        let [test] = &tests[..] else { return Err("expected one failure test".into()) };
        let Some((Step::ExpectTree { target, present: true, .. }, steps)) = test.steps.split_last()
        else {
            return Err("the failure test needs a visible witness".into());
        };
        replay::with_session(app, carrying, None, |client| {
            let call = |op| client.call(op).map_err(|r| r.message);
            let mut pending = None;
            let mut deliveries = 0;
            for step in steps {
                if let Step::FailFetch { prefix, times: Some(1), .. } = step {
                    if pending.replace(prefix).is_some() {
                        return Err("the failure test arms more than one fetch".into());
                    }
                    continue;
                }
                replay::test_step(client, step)?;
                let Answer::Work(work) = call(Op::TakeWork)? else {
                    return Err("no released HTTP work".into());
                };
                if let Some(prefix) = pending {
                    if let Some(w) = work.iter().find(|w| w.url.starts_with(prefix)) {
                        if (w.url.as_str(), w.method.as_str(), w.target.as_str(), w.body.as_slice())
                            != (
                                self.url.as_str(),
                                self.method.as_str(),
                                self.target.as_str(),
                                self.body.as_slice(),
                            )
                        {
                            return Err("the fixture failed a different request".into());
                        }
                        let delivered = call(Op::Answer {
                            capability: w.capability.clone(),
                            reply: reply(self.kind),
                        })?;
                        if !matches!(delivered, Answer::Verdict(Verdict::Accepted)) {
                            return Err(format!(
                                "the session did not accept the failure: {delivered:?}"
                            ));
                        }
                        deliveries += 1;
                        pending = None;
                        replay::settle(client)?;
                    }
                }
            }
            if deliveries != 1 {
                return Err(format!("the fixture delivered {deliveries} failures, expected one"));
            }
            let find = Question::Find { test_id: target.clone() };
            if !matches!(call(Op::Sync(find))?, Answer::Answered(Answered::Node(None))) {
                return Err("the expected failure witness was present or could not be read".into());
            }
            let checkpoint = client.checkpoint();
            let Answer::Record(record) = call(Op::Record(Range::Since(None)))? else {
                return Err("no session record".into());
            };
            let inputs: Vec<String> = record.into_iter().map(|r| r.input.to_string()).collect();
            let observed = replay::observe(client, ctx.router)?;
            let counterexample = Counterexample { inputs: inputs.clone() };
            let replayed = counterexample.replayed(
                self.key,
                observed.key,
                checkpoint.clone(),
                inputs.clone(),
            )?;
            let replayed = replayed.with_test_contract(source.clone(), &inputs, &checkpoint)?;
            Ok((replayed, false))
        })
    }
}

#[cfg(test)]
#[path = "requests_tests.rs"]
mod tests;
