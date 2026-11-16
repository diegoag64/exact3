//! One-shot deadlines use the runner's gate/key transition (LLP 1172.011 E10).
use crate::resource;
use exact_plan::Plan;

const HOOKS: [&str; 4] = [
    "/*clock.sample*/()=>performance.now()",
    "/*clock.prepare*/",
    "/*clock.release*/",
    "/*clock.retire*/",
];

pub(crate) fn enabled(plan: &Plan) -> bool {
    !plan.timers.is_empty()
}

pub(crate) fn requirement(plan: &Plan, snapshot: bool) -> Option<&'static str> {
    if snapshot && enabled(plan) {
        return Some("a timer in a build-time snapshot");
    }
    plan.timers.iter().find_map(|t| {
        if t.frame {
            Some("an animation clock")
        } else if !t.once {
            Some("a repeating timer")
        } else if t.change {
            Some("a change task")
        } else if t.wait != 0 {
            Some("a timer with a wait policy")
        } else if t.tolerance_ms != 0 {
            Some("a timer with wake tolerance")
        } else {
            None
        }
    })
}

pub(crate) fn wire(plan: &Plan, runtime: String) -> Result<String, String> {
    if !enabled(plan) {
        return Ok(runtime
            .replace("/*clock.sample*/", "")
            .replace(HOOKS[1], "")
            .replace(HOOKS[2], "")
            .replace(HOOKS[3], ""));
    }
    for anchor in HOOKS {
        let count = runtime.matches(anchor).count();
        if count != 1 {
            return Err(format!("Timer hook {anchor} occurs {count} times; restore exactly one hook in the emitted runtime"));
        }
    }
    let mut rows = Vec::new();
    let mut keys = Vec::new();
    for t in &plan.timers {
        rows.push(format!(
            "{{d:{},k:null,at:Infinity,f:()=>{{{}}}}}",
            t.interval_ms,
            resource::expr(plan, plan.action(t.action).body)?
        ));
        keys.push(format!(
            "({})?({}):null",
            resource::expr(plan, t.gate)?,
            if t.keyed {
                resource::expr(plan, t.key)?
            } else {
                "true".into()
            }
        ));
    }
    let runtime = runtime
        .replace(HOOKS[0], "c.now")
        .replace(HOOKS[2], "tick(timing);")
        .replace(HOOKS[3], "c.clear(h);")
        .replace(HOOKS[1], &format!("const timing=[{}];", keys.join(",")));
    Ok(format!(
        "const T=[{}];{}{runtime}",
        rows.join(","),
        include_str!("clock.js")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeded_clock_hooks_refuse_missing_and_duplicate_anchors() {
        let plan = contract::compile_path(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .ancestors()
                .find(|p| p.join("apps/web-fixture/clock/app.contract").is_file())
                .expect("the repository's clock fixture")
                .join("apps/web-fixture/clock/app.contract")
                .as_path(),
        )
        .unwrap();
        let runtime = include_str!("mutation.js");
        assert!(wire(&plan, runtime.into()).is_ok());
        for anchor in HOOKS {
            for changed in [
                runtime.replace(anchor, ""),
                runtime.replace(anchor, &anchor.repeat(2)),
            ] {
                let error = wire(&plan, changed).unwrap_err();
                assert!(error.contains(anchor), "{error}");
                assert!(error.contains("exactly one"), "{error}");
            }
        }
    }
}
