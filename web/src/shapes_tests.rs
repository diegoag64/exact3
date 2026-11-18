use super::*;

const LABELS: &str = include_str!("../../apps/web-fixture/turn-startup/slots/app.contract");
const VISITS: &str = include_str!("../../apps/web-fixture/turn-startup/8/app.contract");

fn selected(source: &str) -> Shapes {
    let compiled = contract::compile(source).unwrap();
    let plan = Plan::new(&compiled);
    plan.facts.binding_graph.set(true);
    Shapes::select(&plan, &Census::default())
}

#[test]
fn only_explicit_columns_with_matching_operations_and_constant_arguments_share() {
    let controls = selected(LABELS);
    assert_eq!(controls.sites.len(), 6);
    assert_ne!(controls.groups[0][0][5], controls.groups[0][1][5]);
    assert_eq!(selected(VISITS).sites.len(), 24);
    let (prefix, columns) = LABELS.split_once("      column\n").unwrap();
    for source in [
        LABELS.replace("choose(\"South\")", "choose(label)"),
        LABELS.replace("choose(\"South\")", "rename(\"South\")"),
        LABELS.replace("          text label", "          text (label + title)"),
        format!(
            "{prefix}      for ix in [1] key=ix\n{}",
            format!("      column\n{columns}")
                .lines()
                .map(|line| format!("  {line}\n"))
                .collect::<String>()
        ),
        VISITS
            .replace("testId=\"activation-", "testId=`a-${e.name}-")
            .replace(
                "\"\n                  text `${count}`",
                "`\n                  text `${count}`",
            ),
    ] {
        assert!(selected(&source).sites.is_empty());
    }
}

#[test]
fn seeded_visit_derive_ownership_controls_shape_admission() {
    let source = include_str!("../../apps/web-fixture/turn-startup/owned-visit/app.contract")
        .replace("derive selection = url +", "derive selection = label +")
        .replace("press=select(selection)", "press=select(\"Choose!\")");
    let mut compiled = contract::compile(&source).unwrap();
    let label = compiled
        .slots
        .iter()
        .position(|s| compiled.str(s.name) == "label")
        .unwrap();
    let derive = compiled
        .derives
        .iter()
        .position(|d| {
            d.owner.is_some()
                && exact_runner::vm::instructions(compiled.code(d.body))
                    .map(Result::unwrap)
                    .any(|op| op.op == Opcode::LoadSlot && op.args[0] == label as u64)
        })
        .unwrap();
    assert!(compiled.derives[derive].owner.is_some());
    let chosen = compiled
        .slots
        .iter()
        .position(|s| compiled.str(s.name) == "chosen")
        .unwrap();
    let action = compiled.handlers.last().unwrap().action;
    assert_eq!(
        compiled.handlers[compiled.handlers.len() - 2].action,
        action
    );
    // The compiler inlines derives in authored actions. Exercise the selector's
    // action-body guard with the typed plan in addition to the authored handler argument.
    let mut body = exact_plan::asm::Asm::new();
    body.load_derive(exact_plan::DerivesId(derive as u32))
        .store_slot(exact_plan::SlotsId(chosen as u32))
        .simple(Opcode::Return);
    let body = body.finish();
    compiled.actions[action.0 as usize].body = exact_plan::Code {
        offset: compiled.code.len() as u32,
        len: body.len() as u32,
    };
    compiled.code.to_mut().extend(body);
    let admitted = |compiled: &exact_plan::Plan| {
        let plan = Plan::new(compiled);
        plan.facts.binding_graph.set(true);
        Shapes::select(&plan, &Census::default()).sites.len()
    };
    assert_eq!(admitted(&compiled), 0);
    compiled.derives[derive].owner = None;
    assert_eq!(admitted(&compiled), 6);
}

#[test]
fn seeded_shape_table_requires_one_activation_script() {
    assert_eq!(
        beside_script("<script>run()".into(), "rows").unwrap(),
        "rows<script>run()"
    );
    for seed in ["", "<script><script>"] {
        assert!(beside_script(seed.into(), "rows").is_err());
    }
}

#[test]
fn seeded_shared_cache_requires_once_per_selected_signature() {
    for (runtime, rows) in [
        (include_str!("binding-scopes.js"), SCOPE),
        (include_str!("leaf-updates.js"), LEAF),
        (include_str!("host-dev.js"), HOST),
    ] {
        assert!(hooks(runtime.into(), rows).is_ok());
        for (from, _) in rows {
            for seed in [String::new(), from.repeat(2)] {
                assert!(hooks(runtime.replace(from, &seed), rows).is_err());
            }
        }
    }
    let compiled = contract::compile(LABELS).unwrap();
    let plan = Plan::new(&compiled);
    plan.facts.binding_graph.set(true);
    plan.facts
        .shapes
        .get_or_init(|| Shapes::select(&plan, &Census::default()));
    for (scoped, compute) in [(false, COMPUTE), (true, COMPUTE_SCOPED)] {
        let runtime = crate::bindings::runtime(scoped).unwrap();
        assert!(kept(&plan, runtime.clone(), scoped).is_ok());
        for (from, _) in [KEPT, SAME_INPUTS, compute, (REGION, "")] {
            for seed in [String::new(), from.repeat(2)] {
                assert!(kept(&plan, runtime.replacen(from, &seed, 1), scoped).is_err());
            }
        }
    }
}
