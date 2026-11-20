//! Deadlines use the runner's gate/key transition (LLP 1172.011 E10).
use crate::{expr::Scope, plan::Plan, resource};
use exact_plan::{Opcode, Stdlib};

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

fn reads(plan: &Plan, body: exact_plan::Code) -> bool {
    crate::active::walk(plan, vec![body])
        .iter()
        .any(|op| op.op == Opcode::Call && op.args[0] == Stdlib::PerformanceNow as u64)
}

pub(crate) fn cold_origin(plan: &Plan, timers: &[&exact_plan::TimersRow]) -> &'static str {
    let reads = |timer: &exact_plan::TimersRow| reads(plan, plan.action(timer.action).body);
    if plan.timers.iter().any(reads) && !timers.iter().any(|timer| reads(timer)) {
        "r._exactClockOrigin=globalThis.exactClock?.now()??performance.now();"
    } else {
        ""
    }
}

pub(crate) fn wire(plan: &Plan, runtime: String) -> Result<String, String> {
    if !enabled(plan) {
        return Ok(runtime
            .replace("/*clock.sample*/", "")
            .replace(HOOKS[1], "")
            .replace(HOOKS[2], "")
            .replace(HOOKS[3], ""));
    }
    for &anchor in if plan.facts.cold_region.is_some() {
        &HOOKS[1..]
    } else {
        &HOOKS[..]
    } {
        let count = runtime.matches(anchor).count();
        if count != 1 {
            return Err(format!("Timer hook {anchor} occurs {count} times; restore exactly one hook in the emitted runtime"));
        }
    }
    let mut rows = Vec::new();
    let mut keys = Vec::new();
    let mut reads_clock = false;
    for t in &plan.timers {
        let body = plan.action(t.action).body;
        let timer_clock = reads(plan, body);
        reads_clock |= timer_clock;
        let mut scope = Scope::default();
        scope.timer_clock = timer_clock;
        rows.push(format!(
            "{{d:{},{}k:null,at:Infinity,f:({})=>{{{}{}}}}}",
            t.interval_ms,
            if t.once { "" } else { "repeat:true," },
            crate::window_mode::argument(plan),
            if timer_clock {
                "const $clockAt=c.now()-$clockOrigin;"
            } else {
                ""
            },
            crate::expr::lower(plan, body, &scope)?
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
    let helper = if plan.timers.iter().any(|t| !t.once) {
        interval(include_str!("clock.js"))?
    } else {
        include_str!("clock.js").into()
    };
    let origin = match (reads_clock, plan.facts.cold_region.is_some()) {
        (true, true) => "const $clockOrigin=c.now();r._exactClockOrigin=$clockOrigin;",
        (true, false) => "const $clockOrigin=r._exactClockOrigin??c.now();",
        (false, _) => "",
    };
    Ok(format!(
        "const T=[{}];{helper}{origin}{runtime}",
        rows.join(",")
    ))
}

fn interval(source: &str) -> Result<String, String> {
    crate::active::events::replace_once(source, "t.at=Infinity;turn(t.f);", "const at=t.at,key=t.k;t.at=t.repeat?at+t.d:Infinity;turn(t.f);if(t.repeat&&t.k===key&&t.at===at+t.d&&!globalThis.exactClock)t.at=at+(Math.floor((c.now()-at)/t.d)+1)*t.d;")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeded_interval_hook_refuses_missing_and_duplicate_firing() {
        let source = include_str!("clock.js");
        let anchor = "t.at=Infinity;turn(t.f);";
        assert!(interval(source).is_ok());
        for replacement in [String::new(), anchor.repeat(2)] {
            assert!(interval(&source.replace(anchor, &replacement)).is_err());
        }
    }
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
        let plan = crate::plan::Plan::new(&plan);
        let runtime = include_str!("mutation.js");
        assert!(wire(&plan, runtime.into()).is_ok());
        for &anchor in if plan.facts.cold_region.is_some() {
            &HOOKS[1..]
        } else {
            &HOOKS[..]
        } {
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
