//! One-shot deadlines use the runner's gate/key transition (LLP 1172.011 E10).
use crate::resource;
use exact_plan::Plan;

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
        return Ok(runtime);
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
        .replace("sample=()=>performance.now()", "sample=c.now")
        .replace(
            "prepared=view();",
            &format!("const timing=[{}];prepared=view();", keys.join(",")),
        )
        .replace(
            "release();scan(true);",
            "tick(timing);release();scan(true);",
        )
        .replace("hidden=true;", "hidden=true;c.clear(h);");
    Ok(format!(
        "const T=[{}];{}{runtime}",
        rows.join(","),
        include_str!("clock.js")
    ))
}
