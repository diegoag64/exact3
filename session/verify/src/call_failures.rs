//! Probe the app-call reply family's failures through the same door as the carrier.
use crate::requests::Target;
use crate::walk::{self, Context, Inspect, Seen};
use crate::world::{same_call, CallReleases, World};
use crate::{facts, Seed};
use exact_engine_api::{CallFailure, CallFailureKind, Engine, Reply, Verdict};
use exact_session::{Carries, Provenance};

const OUTCOMES: [CallFailureKind; 3] =
    [CallFailureKind::UnknownSource, CallFailureKind::BadArguments, CallFailureKind::Unavailable];

#[derive(Default)]
pub struct Checks {
    pub releases: u64,
    pub outcomes: u64,
    pub cancelled: u64,
    pub missing: Vec<(CallFailureKind, String)>,
    pub gap: Option<String>,
    #[cfg(test)]
    pub work: (u64, u64, u64),
}

impl Checks {
    pub fn check<E, M>(
        &mut self,
        seen: &Seen,
        calls: &CallReleases<E::Capability>,
        make: &M,
        world: &mut World,
        ctx: &Context<'_>,
        seed: Option<Seed>,
    ) where
        E: Engine + Carries + Provenance + Inspect,
        M: Fn() -> Result<E, String>,
    {
        let cancelled = if seed == Some(Seed::CallSkipsLaterCancelled) {
            &calls.cancelled
        } else {
            &calls.cancelled_at_release
        };
        for &ticket in &calls.latest {
            if cancelled.contains(&ticket) {
                self.cancelled += 1;
                continue;
            }
            self.releases += 1;
            let call = &calls.all[&ticket];
            let Some(target) = Target::of(ctx.plan, &call.target) else {
                self.gap.get_or_insert_with(|| {
                    format!(
                        "app call {} has no declared failure target {}",
                        call.source, call.target
                    )
                });
                continue;
            };
            let outcomes = OUTCOMES.into_iter();
            #[cfg(test)]
            let outcomes = outcomes.chain(
                (seed == Some(Seed::CallExtraFailure)).then_some(CallFailureKind::Unavailable),
            );
            for kind in outcomes {
                let at = format!(
                    "app call {} ({}) ticket {ticket} with {kind:?} after {}",
                    call.source,
                    call.target,
                    facts::joined(&seen.path)
                );
                let run = || -> Result<bool, String> {
                    let mut engine = make()?;
                    let mut released = walk::drive_calls(
                        &mut engine,
                        world,
                        &seen.path,
                        CallReleases::stop_at(ticket),
                    )??;
                    let actual =
                        released.calls.all.get(&ticket).ok_or("the call did not replay")?;
                    if !same_call(call, actual) || released.calls.cancelled.contains(&ticket) {
                        return Err("the replay did not leave the same call live".into());
                    }
                    #[cfg(test)]
                    {
                        self.work.0 += 1;
                        self.work.1 += seen.path.len() as u64;
                    }
                    let failure = CallFailure {
                        kind,
                        message: format!(
                            "{}: the verification world returned {kind:?}",
                            call.source
                        ),
                    };
                    let verdict = engine.deliver(&actual.capability, Reply::Called(Err(failure)));
                    world.settle(&mut engine, &mut released)?;
                    #[cfg(test)]
                    {
                        self.work.2 += released.calls.answered;
                    }
                    if verdict != Verdict::Accepted {
                        return Err(format!("failure delivery was {verdict:?}"));
                    }
                    self.outcomes += 1;
                    Ok(seed == Some(Seed::RequestSkipsPresentation)
                        || engine.failure_read(target, ctx.schema)?)
                };
                match ctx.probe(&at, run).and_then(|result| result) {
                    Ok(true) => {}
                    Ok(false) if !self.missing.iter().any(|(recorded, _)| *recorded == kind) => {
                        self.missing.push((kind, at));
                    }
                    Err(why) => {
                        self.gap.get_or_insert_with(|| format!("{at}: {why}"));
                    }
                    _ => {}
                }
            }
        }
    }
}
