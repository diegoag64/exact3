use super::*;
#[path = "../../../api/tests/completions/private_fields.rs"]
mod fields;

#[test]
fn completion_capability_fields_match_the_inventory() {
    let plan = contract::compile(include_str!("../../../api/tests/completions/app.contract"))
        .unwrap()
        .encode();
    let failures = fields::run(
        &["q-http", "x-executor", "j-reply"],
        || {
            Shell::from_plan(
                &plan,
                7,
                Box::new(fields::Fixed),
                DEFAULT_VIEWPORT,
                Links::ALL,
            )
            .unwrap()
        },
        |engine| engine.take_work().remove(0).capability,
        |field, cap| field.alter(&mut cap.0),
        fields::http,
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn completion_capability_replaced_owner_with_reused_ticket() {
    let plan = contract::compile(include_str!(
        "../../../api/tests/completions/keyed.contract"
    ))
    .unwrap()
    .encode();
    let engine = Shell::from_plan(
        &plan,
        7,
        Box::new(fields::Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap();
    fields::replaced(
        engine,
        |e| e.take_work().remove(0).capability,
        |cap, ticket| cap.0.ticket = ticket,
        fields::number,
    );
}

#[test]
fn reply_turns_do_not_copy_an_extra_owner_per_retained_ticket() {
    use std::{fmt::Write, mem, time::Instant};

    // One candidate clone for a delivery and none for a refusal. The existing
    // candidate map copies R entries. The reply lease may add zero bytes per entry.
    let check = |retained, cloned, extra| {
        (cloned == retained && extra == 0)
            .then_some(())
            .ok_or((cloned, extra))
    };
    let mut failures = Vec::new();
    for retained in [8, 64] {
        let mut source = String::from(
            "source read(id: number) as shape number\n  url \"https://fixture.example/{id}\"\ncomponent App\n",
        );
        for i in 0..retained {
            writeln!(source, "  resource answer{i} = read({i}) as shape number").unwrap();
        }
        source.push_str("  view\n    column\n");
        for i in 0..retained {
            writeln!(source, "      text `${{answer{i}}}`").unwrap();
        }
        let bytes = contract::compile(&source).unwrap().encode();
        for seed in [false, true] {
            let mut engine = Shell::from_plan(
                &bytes,
                7,
                Box::new(fields::Fixed),
                DEFAULT_VIEWPORT,
                Links::ALL,
            )
            .unwrap();
            engine.open("/").unwrap();
            let work = engine.take_work();
            assert_eq!(work.len(), retained);
            assert_eq!(engine.state.issued.len(), retained);
            engine.seed_owner_copy = seed;
            let capability = &work[0].capability;
            let run = |e: &mut Shell, cap: &Capability, expected| {
                e.reply_clone_counts.set([0; 2]);
                let start = Instant::now();
                assert_eq!(e.deliver(cap, fields::number()), expected);
                let [cloned, extra] = e.reply_clone_counts.get();
                println!("{retained} leases: {expected:?}, seeded={seed}, {cloned} candidate entries cloned, {extra} extra entry bytes, {:?}", start.elapsed());
                (cloned, extra)
            };
            let mut false_owner = capability.clone();
            false_owner.0.owner += 1;
            assert_eq!(run(&mut engine, &false_owner, Verdict::OwnerGone), (0, 0));
            let (cloned, extra) = run(&mut engine, capability, Verdict::Accepted);
            assert_eq!(run(&mut engine, capability, Verdict::Consumed), (0, 0));
            let law = check(retained, cloned, extra);
            if seed {
                assert!(extra >= retained * mem::size_of::<u64>());
                assert!(
                    law.is_err(),
                    "copying every retained owner passed the bound"
                );
            } else if let Err(observed) = law {
                failures.push((retained, observed));
            }
        }
    }
    assert!(failures.is_empty(), "candidate clone law: {failures:?}");
}
