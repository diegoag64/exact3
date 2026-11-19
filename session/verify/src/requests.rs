//! In the failure world, one live HTTP release receives a failure at the end of its turn.
use crate::api::{Claim, Counterexample, Evidence, Fact};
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

fn reply(kind: FailureKind, url: &str) -> Reply {
    let message = match kind {
        FailureKind::Network => format!("fetch failed (driver fault): {url}"),
        _ => format!("the verification world returned {kind:?} for {url}"),
    };
    Reply::Failed { kind, message }
}

#[derive(Default)]
pub struct Checks {
    requests: u64,
    outcomes: u64,
    cancelled: u64,
    network: Vec<Failure>,
    missing_words: Vec<(FailureKind, String)>,
    gap: Option<String>,
    app: crate::call_failures::Checks,
    #[cfg(test)]
    forks: u64,
    #[cfg(test)]
    replayed_inputs: u64,
    #[cfg(test)]
    extra_witness: bool,
}

struct Failure {
    path: Vec<walk::Input>,
    base: u64,
    key: u64,
    ticket: u64,
    target: String,
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    forced: bool,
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
        #[cfg(test)]
        {
            self.extra_witness = seed == Some(Seed::RequestExtraWitness);
        }
        self.app.check(seen, &released.calls, make, world, ctx, seed);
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
                    let verdict = fork.deliver(&work.capability, reply(kind, &work.url));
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
                    if seed == Some(Seed::RequestSkipsPresentation)
                        || fork.failure_read(target, ctx.schema)?
                    {
                        return Ok((true, 0));
                    }
                    let key = if kind == FailureKind::Network {
                        walk::observe(&mut fork, replayed.key(), ctx)?.key
                    } else {
                        0
                    };
                    Ok((false, key))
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
                    Ok((false, key)) if kind == FailureKind::Network => {
                        if seed == Some(Seed::RequestStopsAtFirstFailure)
                            && !self.missing_words.is_empty()
                        {
                            continue;
                        }
                        self.network.push(Failure {
                            path: seen.path.clone(),
                            base: seen.observed.key,
                            key,
                            ticket: *ticket,
                            target: request.target.clone(),
                            method: request.method.clone(),
                            url: request.url.clone(),
                            headers: request.headers.clone(),
                            body: request.body.clone(),
                            forced: request.forced,
                        });
                    }
                    Ok((false, _)) if !self.missing_words.iter().any(|(k, _)| *k == kind) => {
                        self.missing_words.push((
                            kind,
                            format!(
                                "{name} ({} {} for {})",
                                request.method, request.url, request.target
                            ),
                        ));
                    }
                    Err(why) if self.gap.is_none() => self.gap = Some(format!("{name}: {why}")),
                    _ => {}
                }
            }
        }
    }

    pub fn claim(
        &self,
        walk: &walk::Walk,
        replay: facts::Replay<'_>,
        app: &Path,
        carrying: Carrying,
        ctx: &walk::Context<'_>,
        calls: bool,
    ) -> Claim {
        let mut walked = walk.walked.clone();
        walked.varied.push("each live HTTP capability receives one Network, Timeout, Refused, Status or Decode failure in a separate fork".into());
        walked.fixed.retain(|x| !x.starts_with("HTTP answers"));
        walked.fixed.push("one failure per path; every other HTTP reply is withheld; inspect the settled scene before more input; a release already cancelled at the turn boundary gets no failure".into());
        let mut coverage = format!("{} failure outcomes delivered for {} live HTTP releases; {} already cancelled at their release boundary", self.outcomes, self.requests, self.cancelled);
        if calls {
            walked.varied.push("each live app call receives one UnknownSource, BadArguments or Unavailable failure in a separate fork".into());
            walked.fixed.push("cached carrier answers before the chosen app-call release batch; all other app-call answers withheld from that batch onward".into());
            coverage += &format!("; {} app-call failure outcomes delivered for {} live app-call releases; {} already cancelled at their release boundary", self.app.outcomes, self.app.releases, self.app.cancelled);
        }
        let evidence = Evidence::of(walked);
        let mut obligations = vec![];
        if !walk.scene_limits.is_empty() {
            obligations.push("a scene that can offer inputs from every reached state".into());
        }
        let mut missing = vec![];
        for (kind, at) in &self.missing_words {
            let word = match kind {
                FailureKind::Timeout => "timeout",
                FailureKind::Refused => "refused",
                FailureKind::Status => "status",
                FailureKind::Decode => "decode",
                FailureKind::Network => unreachable!("fail fetch already expresses Network"),
            };
            obligations
                .push(format!("a Contract `fail fetch … as {word}` step to deliver {kind:?}"));
            missing.push(at.clone());
        }
        for (kind, at) in &self.app.missing {
            obligations.push(format!("a Contract `fail call` step to deliver {kind:?}"));
            missing.push(at.clone());
        }
        let failed = if missing.is_empty() {
            String::new()
        } else {
            format!("; no active failure presentation after {}", missing.join("; "))
        };
        let candidates = self.network.iter();
        #[cfg(test)]
        let candidates = candidates
            .flat_map(|failure| std::iter::repeat_n(failure, 1 + usize::from(self.extra_witness)));
        let limits: Vec<_> = self
            .gap
            .iter()
            .chain(&self.app.gap)
            .map(|why| format!("unread outcome in a failure probe: {why}"))
            .collect();
        let mut network_gap = None;
        for failure in candidates {
            let detail = format!("{} {} ({}) failed with Network, and its settled scene had no active failure presentation; {coverage}{failed}", failure.method, failure.url, failure.target);
            match failure.reproduce(replay, app, carrying.clone(), ctx) {
                Ok(test) => return Claim::refuted(Fact::Requests, evidence, test, detail, limits),
                Err(why) => {
                    network_gap.get_or_insert((why, detail));
                }
            }
        }
        if let Some((why, detail)) = network_gap {
            obligations.push(format!("a replayable Network failure-presentation test ({why})"));
            coverage = detail;
        } else {
            coverage.push_str(&failed);
        }
        for why in self.gap.iter().chain(&self.app.gap) {
            obligations
                .push(format!("a settled failure presentation the session can inspect ({why})"));
        }
        if !obligations.is_empty() {
            return Claim::unknown(Fact::Requests, obligations.join("; "), coverage)
                .assuming(&limits);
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
        steps.insert(0, "before data".into());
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
                let Answer::Tickets(cancelled) = call(Op::TakeCancelled)? else {
                    return Err("no cancelled HTTP work".into());
                };
                if let Some(prefix) = pending {
                    let cancelled: std::collections::BTreeSet<_> = cancelled.into_iter().collect();
                    if let Some(w) = work.iter().find(|w| {
                        w.url.starts_with(prefix) && !cancelled.contains(&w.capability.ticket)
                    }) {
                        if w.url != self.url
                            || w.method != self.method
                            || w.target != self.target
                            || w.headers != self.headers
                            || w.body != self.body
                            || w.forced != self.forced
                            || w.capability.ticket != self.ticket
                        {
                            return Err("the fixture failed a different request".into());
                        }
                        let delivered = call(Op::Answer {
                            capability: w.capability.clone(),
                            reply: reply(FailureKind::Network, &w.url),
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
