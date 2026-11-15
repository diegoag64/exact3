//! Ordinary VM cost with no demand hook: ten runs of one million slot loads.
use exact_plan::{asm::Asm, builder::PlanBuilder, TypeKind, Value};
use exact_runner::vm::{self, Env};
use std::{hint::black_box, time::Instant};

#[test]
fn demand_absent_million_loads_ten_runs() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let number = b.primitive(TypeKind::Number);
    let init = b.constant(&Value::Number(1.0));
    let slot = b.slot("value", number, init);
    let plan = b.finish().unwrap();
    let strings = vm::intern(&plan);
    let slots = [Value::Number(1.0)];
    let mut code = Asm::new();
    code.load_slot(slot);
    let code = code.finish();
    let env = Env {
        demand: None,
        plan: &plan,
        strings: &strings,
        router: None,
        lists: None,
        format: None,
        geometry: None,
        slots: &slots,
        derives: &[],
        resources: (&[]).into(),
        params: &[],
        frames: &[],
        now_ms: 0.0,
        pending_resources: (&[]).into(),
        current_resources: (&[]).into(),
        failed_resources: (&[]).into(),
        failed_why: (&[]).into(),
        pending_mutations: &[],
        failed_mutations: &[],
        store_dependent_derives: &[],
        store_dependent_resources: (&[]).into(),
    };
    for run in 0..10 {
        let start = Instant::now();
        for _ in 0..1_000_000 {
            black_box(vm::eval(black_box(&code), black_box(&env), &[]).unwrap());
        }
        println!("run={run} elapsed_us={}", start.elapsed().as_micros());
    }
}
