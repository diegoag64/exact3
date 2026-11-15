//! Replay the copied runner under typed admission, keeping every observation after a refusal.
use super::*;
use exact_engine_host::canonical_url;

pub(super) fn check(plan: &Plan, case: &Case, actual: &[String]) -> Result<bool, String> {
    if let Err(error) = canonical_url(plan, None) {
        let expected = vec![format!("adapter error: {error}")];
        return if actual == expected {
            Ok(true)
        } else {
            Err("typed table refusal differs".into())
        };
    }
    let (mut driver, mut expected) =
        observe::Driver::new(plan.clone(), Oracle::for_case(plan, case));
    let mut accepted = Vec::new();
    let mut refusals = 0;
    let mut previous = expected
        .iter()
        .filter(|l| is_state(l))
        .cloned()
        .collect::<Vec<_>>();
    for event in &case.events {
        let mut candidate = driver.step(event);
        let url = driver
            .location()
            .ok_or("typed admission requires a live router")?;
        if canonical_url(plan, Some(url.split('#').next().unwrap())).is_err() {
            refusals += 1;
            let ran = candidate
                .iter()
                .filter(|l| l.starts_with("ran "))
                .map(|l| {
                    l.strip_suffix(" ok")
                        .map_or_else(|| l.clone(), |s| format!("{s} refused"))
                })
                .collect::<Vec<_>>();
            candidate = vec![format!("== {}", event.label()), "outcome refused".into()];
            candidate.extend(ran);
            candidate.push("# CommitRefused kept-state=true".into());
            candidate.extend(previous.clone());
            driver = observe::Driver::new(plan.clone(), Oracle::for_case(plan, case)).0;
            for kept in &accepted {
                driver.step(kept);
            }
        } else {
            accepted.push(event.clone());
            previous = candidate.iter().filter(|l| is_state(l)).cloned().collect();
        }
        expected.extend(candidate);
    }
    if refusals == 0 {
        return Err("declared typed link no longer refuses; remove its declaration".into());
    }
    let fields = differing_fields(&expected, actual);
    if fields.is_empty() {
        Ok(true)
    } else {
        Err(format!("typed admission differs: {}", fields.join(", ")))
    }
}
fn is_state(line: &str) -> bool {
    [
        "slot ",
        "derive ",
        "resource ",
        "queued ",
        "view ",
        "store ",
    ]
    .iter()
    .any(|prefix| line.starts_with(prefix))
}
