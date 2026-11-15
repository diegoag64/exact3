//! The owned-initializer law against the copied runner with each answer delivered separately.
use super::*;
use exact_kernel::Kernel;
use exact_plan::Value;
use exact_runner::{Answer, DataError, Outcome, Request, Response, Runner, Store};

struct Delayed(Oracle);
impl DataSource for Delayed {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        self.0.query(source, args)
    }
    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        Ok(Answer::Later(Request::get("https://example.test/oracle")))
    }
    fn parse(
        &mut self,
        _: &mut Store,
        source: &str,
        args: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        self.query(source, args).map(Answer::Now)
    }
}

fn drain(r: &mut Runner<Delayed>) -> Result<(), String> {
    for _ in 0..64 {
        let requests = r.take_requests();
        if requests.is_empty() {
            return Ok(());
        }
        for request in requests {
            r.fulfill(
                request.ticket,
                Outcome::Response(Response {
                    status: 200,
                    headers: vec![],
                    body: vec![],
                }),
            )
            .map_err(|e| format!("asynchronous initializer reply refused: {e:?}"))?;
        }
    }
    Err("asynchronous initializer settlement exceeded 64 rounds".into())
}

fn run(plan: &Plan, case: &Case) -> Result<Vec<String>, String> {
    let mut r = Runner::boot(
        plan.clone(),
        Delayed(Oracle::for_case(plan, case)),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .map_err(|e| format!("asynchronous initializer boot refused: {e:?}"))?;
    drain(&mut r)?;
    let mut out = vec!["== boot".into(), "outcome ok".into()];
    observe::state(&mut r, plan, &mut out);
    for event in &case.events {
        out.push(format!("== {}", event.label()));
        let ((result, _), ran) = r.trace_commits(|r| observe::apply(r, event));
        result.map_err(|e| format!("asynchronous initializer input refused: {e:?}"))?;
        drain(&mut r)?;
        out.push("outcome ok".into());
        out.extend(ran);
        observe::state(&mut r, plan, &mut out);
    }
    Ok(out)
}

pub(super) fn check(plan: &Plan, case: &Case, actual: &[String]) -> Result<bool, String> {
    let expected = run(plan, case)?;
    let fields = differing_fields(&expected, actual);
    if fields.is_empty() {
        Ok(true)
    } else {
        Err(format!(
            "owned initializer law differs: {}",
            fields.join(", ")
        ))
    }
}
