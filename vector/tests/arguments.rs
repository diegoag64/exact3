//! Literal arguments select each instance's shapes before the catalogue is baked.
#[test]
fn literal_arguments_bake_each_instances_selected_children() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/arguments/app.contract");
    let plan = contract::compile_path(&path).unwrap();
    let result = exact_vector::bake(&plan);
    assert!(result.is_ok(), "{}", result.unwrap_err());
    let (records, refused) = exact_vector::lower::lower_plan(&plan, None);
    assert!(refused.is_empty());
    assert_eq!(records.len(), 3);
    assert_eq!(records[0].record, records[2].record);
    assert_ne!(records[0].record, records[1].record);
    assert_eq!(records.iter().map(|r| r.record.nodes.len()).collect::<Vec<_>>(), [2, 2, 2]);
}

fn generated(count: usize) -> String {
    let values: Vec<String> = serde_json::from_str(include_str!("arguments/values.json")).unwrap();
    let (_, icon) = include_str!("arguments/app.contract").split_once("component Icon").unwrap();
    let mut source = "component App\n  view\n    row gap=8\n".to_string();
    for value in values.iter().cycle().take(count) {
        source += &format!("      Icon(name={value:?})\n");
    }
    source + "\ncomponent Icon" + icon
}

#[test]
fn every_declared_argument_combination_is_admitted() {
    let plan = contract::compile(&generated(8)).unwrap();
    let (records, refused) = exact_vector::lower::lower_plan(&plan, None);
    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!(records.len(), 8);
    for (a, b) in records[..4].iter().zip(&records[4..]) {
        assert_eq!(a.record, b.record);
    }
    assert_eq!(records.iter().map(|r| r.record.nodes.len()).collect::<Vec<_>>(), [2, 2, 1, 1, 2, 2, 1, 1]);
}

#[test]
fn unresolved_conditions_name_the_site_and_operand_and_publish_nothing() {
    for (declaration, argument) in [("state choice = \"cart\"", "choice"), ("derive choice = \"cart\"", "choice")] {
        let source = generated(1).replacen("  view", &format!("  {declaration}\n  view"), 1).replacen(
            "name=\"cart\"",
            &format!("name={argument}"),
            1,
        );
        let plan = contract::compile(&source).unwrap();
        let refusal = exact_vector::bake(&plan).unwrap_err();
        assert!(refusal.contains("svg plan node 1"), "{refusal}");
        assert!(refusal.contains("non-constant operand") && refusal.contains("choice"), "{refusal}");
        assert!(exact_vector::lower::lower_plan(&plan, None).0.is_empty());
        eprintln!("{refusal}");
    }
}

fn record_count(bytes: &[u8]) -> usize {
    let word = |at| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let (mut at, mut records) = (4, 0);
    for _ in 0..word(0) {
        let length = word(at + 4);
        records += usize::from(length != 0);
        at += 8 + if length == 0 { 4 } else { length };
    }
    assert_eq!(at, bytes.len());
    records
}

#[test]
fn records_grow_with_four_selections_and_refuse_one_record_per_instance() {
    for count in [8, 64] {
        let start = std::time::Instant::now();
        let plan = contract::compile(&generated(count)).unwrap();
        assert!(plan.regions.is_empty(), "no SVG selection reaches runtime");
        let bytes = exact_vector::bake(&plan).unwrap();
        assert_eq!(record_count(&bytes), 4);
        let (records, _) = exact_vector::lower::lower_plan(&plan, None);
        let mut seed = (count as u32).to_le_bytes().to_vec();
        for r in records {
            let record = exact_vector::record::encode(&r.record);
            seed.extend(r.site.to_le_bytes());
            seed.extend((record.len() as u32).to_le_bytes());
            seed.extend(record);
        }
        assert_ne!(record_count(&seed), 4, "one record per instance must exceed the declared bound");
        eprintln!(
            "instances={count} records=4 unshared-seed={} milliseconds={:.3}",
            record_count(&seed),
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
}

#[test]
fn state_owning_constant_conditions_lower_but_refuse_vector_baking() {
    for condition in ["true", "false", "name == \"cart\"", "name == \"search\""] {
        let source = format!(
            "component App\n  view\n    Icon(name=\"cart\")\n\ncomponent Icon\n  props\n    name: string\n  view\n    svg width=24 height=24 viewBox=\"0 0 24 24\"\n      if {condition}\n        Dot()\n\ncomponent Dot\n  state ink = \"red\"\n  view\n    circle cx=12 cy=12 r=8 fill=ink\n"
        );
        let plan = contract::compile(&source).unwrap();
        assert_eq!(plan.regions.len(), 1);
        assert!(plan.slots[0].owner.is_some());
        let (records, refused) = exact_vector::lower::lower_plan(&plan, None);
        assert!(records.is_empty());
        assert_eq!(refused.len(), 1);
        assert_eq!(refused[0].site, 0);
        assert!(refused[0].what.contains("When condition"), "{refused:?}");
        let refusal = exact_vector::bake(&plan).unwrap_err();
        assert!(refusal.contains("svg plan node 0"), "{refusal}");
    }
}
