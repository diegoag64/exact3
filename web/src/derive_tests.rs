use super::*;
fn run(source: &str, seed: bool) -> bool {
    let compiled = contract::compile(source).unwrap();
    let mut plan = Plan::new(&compiled);
    plan.facts.development = true;
    plan.facts.derive_cache.set(true);
    let call = call(&plan, 1, &Scope::default()).unwrap();
    let definitions = plan
        .facts
        .derive_functions
        .borrow()
        .values()
        .cloned()
        .collect::<String>();
    let equal = crate::expr::HELPERS
        .iter()
        .find(|(name, _)| *name == "equal")
        .unwrap()
        .1;
    let runtime = if seed {
        assert_eq!(RUNTIME.matches("if(old&&").count(), 1);
        RUNTIME.replace("if(old&&", "if(false&&old&&")
    } else {
        RUNTIME.into()
    };
    let finite = include_str!("finite.js");
    let script=format!("{}{equal}{finite}const $work={{derives:{{}}}};let s0=0;{runtime}{definitions}{call};{call};s0=2;{call};if($work.derives[0]!==2||$work.derives[1]!==1)process.exit(1);",crate::bindings::EQUALITY);
    std::process::Command::new("bun")
        .args(["-e", &script])
        .status()
        .unwrap()
        .success()
}
#[test]
fn derives_pull_once_and_equal_values_cut_off_their_readers() {
    let source="component App\n  state n = 0\n  derive parity = n % 2\n  derive label = `${parity}`\n  action change\n    n = n + 2\n  view\n    text label\n";
    assert!(run(source, false));
    assert!(
        !run(source, true),
        "seeded repeated derive work must fail the same count check"
    );
}
#[test]
fn conditional_dependencies_do_not_pull_an_unread_trap() {
    let source="component App\n  state show = false\n  state zero = 0\n  derive unused = zero\n  derive value = show ? 1 / zero : 1\n  view\n    text `${value}`\n";
    let compiled = contract::compile(source).unwrap();
    let runner = exact_runner::Runner::boot(
        compiled.clone(),
        exact_engine_interim::Declared,
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    );
    assert!(
        runner.is_ok(),
        "the copied runner decides when an unread derive traps"
    );
    let plan = Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    let expr = call(&plan, 1, &Scope::default()).unwrap();
    let definitions = plan
        .facts
        .derive_functions
        .borrow()
        .values()
        .cloned()
        .collect::<String>();
    let equal = crate::expr::HELPERS
        .iter()
        .find(|(name, _)| *name == "equal")
        .unwrap()
        .1;
    let finite = include_str!("finite.js");
    let script=format!("{}{equal}{finite}let s0=false,s1=0;{RUNTIME}{definitions}if({expr}!==1)process.exit(1);s0=true;let trapped=false;try{{{expr}}}catch{{trapped=true}}if(!trapped)process.exit(1);",crate::bindings::EQUALITY);
    assert!(std::process::Command::new("bun")
        .args(["-e", &script])
        .status()
        .unwrap()
        .success());
}
#[test]
fn unread_root_refusals_keep_the_copied_runners_turn_boundary() {
    let source="component App\n  state zero = 1\n  derive bad = 1 / zero\n  action change\n    zero = 0\n  view\n    button press=change\n      text \"safe\"\n";
    let compiled = contract::compile(source).unwrap();
    let mut runner = exact_runner::Runner::boot(
        compiled.clone(),
        exact_engine_interim::Declared,
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert!(runner.act("change", vec![]).is_err());
    assert_eq!(runner.slot("zero").unwrap().as_number(), Some(1.));
    let plan = Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    let checks = validation(&plan).unwrap();
    let definitions = plan
        .facts
        .derive_functions
        .borrow()
        .values()
        .cloned()
        .collect::<String>();
    let equal = crate::expr::HELPERS
        .iter()
        .find(|(name, _)| *name == "equal")
        .unwrap()
        .1;
    let finite = include_str!("finite.js");
    for (seed, check) in [(false, checks.as_str()), (true, "")] {
        let script=format!("{}{equal}{finite}let s0=1;{RUNTIME}{definitions}{checks}s0=0;let trapped=false;try{{{check}}}catch{{trapped=true;s0=1}}if(!trapped||s0!==1)process.exit(1);",crate::bindings::EQUALITY);
        assert_eq!(
            std::process::Command::new("bun")
                .args(["-e", &script])
                .status()
                .unwrap()
                .success(),
            !seed
        );
    }
}

#[test]
fn cache_leaves_distinguish_signed_zero_and_retain_nan() {
    let accepts = |comparison: &str| {
        let script = format!("{comparison}{RUNTIME}if(cacheEqual(-0,0)||cacheEqual([-0],[0])||cacheEqual([[-0]],[[0]])||!cacheEqual(NaN,NaN))process.exit(1);let calls=0;derived(0,'',[NaN],()=>{{calls++;return NaN}});derived(0,'',[NaN],()=>{{calls++;return NaN}});if(calls!==1)process.exit(2);");
        std::process::Command::new("bun")
            .args(["-e", &script])
            .status()
            .unwrap()
            .success()
    };
    assert!(accepts(crate::bindings::EQUALITY));
    assert!(!accepts(
        &crate::bindings::EQUALITY.replace("Object.is(a,b)", "(a===b)")
    ));
}
