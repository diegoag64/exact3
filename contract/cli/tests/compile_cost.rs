//! Whole-compile cost: fixed sources, process instructions, five warm repetitions.
//! Instrument ceiling: 180 Rust lines. LLP 1172.010 E2, LLP 1177.010 W6.

use std::{path::Path, time::Instant};

#[cfg(not(target_os = "macos"))]
fn instructions() -> u64 {
    panic!("compile-cost needs macOS ri_instructions; use a counter-capable host");
}
#[cfg(target_os = "macos")]
fn instructions() -> u64 {
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    let status =
        unsafe { libc::proc_pid_rusage(std::process::id() as i32, 4, usage.as_mut_ptr().cast()) };
    assert_eq!(status, 0, "proc_pid_rusage failed; expose process counters");
    let n = unsafe { usage.assume_init() }.ri_instructions;
    assert!(
        n > 0,
        "instruction counter unavailable; expose ri_instructions"
    );
    n
}
fn ceiling(count: u64, limit: u64) -> Result<(), String> {
    if count > limit {
        Err(format!(
            "{count} instructions exceed {limit}; reduce compile work"
        ))
    } else {
        Ok(())
    }
}
fn acceptance(repeat: bool) -> Result<(), String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let table: toml::Value = toml::from_str(include_str!("compile-cost.toml")).unwrap();
    let mut failures = Vec::new();
    for row in table["program"].as_array().unwrap() {
        let name = row["path"].as_str().unwrap();
        let path = root.join(name);
        let expected = row["outcome"].as_str().unwrap();
        let outcome = |r: &Result<_, contract::CompileError>| {
            r.as_ref()
                .map(|_| "accepted".to_owned())
                .unwrap_or_else(|e| e.id.clone())
        };
        let got = outcome(&contract::compile_path(&path));
        if got != expected {
            failures.push(format!(
                "{name}: outcome {got}, expected {expected}; repair the fixture or compiler"
            ));
            continue;
        }
        let mut counts = Vec::new();
        let mut times = Vec::new();
        for _ in 0..5 {
            let before = instructions();
            let start = Instant::now();
            let plan = contract::compile_path(&path);
            if repeat {
                std::hint::black_box(contract::compile_path(&path)).ok();
            }
            times.push(start.elapsed().as_micros());
            counts.push(instructions() - before);
            let got = outcome(&plan);
            if got != expected {
                failures.push(format!("{name}: outcome {got}, expected {expected}"));
            }
            std::hint::black_box(plan).ok();
        }
        let count = *counts.iter().min().unwrap();
        let limit = row["ceiling"].as_integer().unwrap() as u64;
        println!(
            "seed={repeat} {name}: instructions={counts:?}, wall_us={times:?}, ceiling={limit}"
        );
        if let Err(e) = ceiling(count, limit) {
            failures.push(format!("{name}: {e}"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}
#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "requires macOS ri_instructions")]
fn compile_cost() {
    acceptance(false).unwrap();
    let refused = acceptance(true).expect_err("repeated compilation survived the cost check");
    assert_eq!(
        refused.lines().count(),
        4,
        "every program must refuse repeated work: {refused}"
    );
}
#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "requires macOS ri_instructions")]
fn the_same_acceptance_refuses_extra_work_and_accepts_shrinkage() {
    assert!(
        include_str!("compile_cost.rs").lines().count() <= 180,
        "reduce the instrument below its 180-line ceiling"
    );
    let before = instructions();
    for i in 0..100_000u64 {
        std::hint::black_box(i.wrapping_mul(17));
    }
    let work = instructions() - before;
    assert!(ceiling(work, work - 1).is_err());
    assert!(ceiling(work, work).is_ok());
    assert!(ceiling(work - 1, work).is_ok());
}

#[test]
#[ignore = "sampling profile of repeated Duo Lab compiles"]
fn profile_duo() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/duo-lab/app.contract");
    let start = Instant::now();
    while start.elapsed().as_secs() < 8 {
        std::hint::black_box(contract::compile_path(&path).unwrap());
    }
}
