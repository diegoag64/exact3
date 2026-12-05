/// The recorded file of the selected catalogue: default, native, native with field
/// events, or image nodes.
fn catalogue(
    default: &'static str,
    native: &'static str,
    fields: &'static str,
    images: &'static str,
) -> &'static str {
    match exact_core_plan::CATALOGUE {
        "" => default,
        "-native" => native,
        "-fields" => fields,
        "-images" => images,
        other => panic!("record a census and a ledger for the catalogue {other:?}"),
    }
}

pub(super) fn compile_entry(apps: &Path, app: &str, entry: &str) -> Plan {
    let dir = apps.join(app);
    if entry == "app" || entry.ends_with(".contract") {
        let path = dir.join(if entry == "app" {
            "app.contract"
        } else {
            entry
        });
        Plan::decode(&contract::compile_path(&path).unwrap().encode()).unwrap()
    } else {
        let manifest = contract::Manifest::read(&dir).unwrap();
        let entries = contract::snapshot::compile_entries(&dir, &manifest).unwrap();
        let plan = &entries.get(entry).unwrap().plan;
        if plan.snapshot_entry.is_empty() {
            Plan::decode(&plan.encode()).unwrap()
        } else {
            Plan::decode_snapshot(&plan.encode(), entry).unwrap()
        }
    }
}

pub(super) fn source_plan_census() -> &'static str {
    include_str!("../../../core-plan/tests/census.tsv")
}

pub(super) fn plan_census() -> &'static str {
    catalogue(
        source_plan_census(),
        include_str!("../../../core-plan/tests/census-native.tsv"),
        include_str!("../../../core-plan/tests/census-fields.tsv"),
        include_str!("../../../core-plan/tests/census-images.tsv"),
    )
}
