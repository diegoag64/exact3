//! Compile the actual native and fixture entries with an optional test clock origin.

use crate::{
    home_data::HomeAnswers,
    timetable::{Caltrain, DAY_START_MS},
    ROOT,
};
use exact_plan::Plan;
use exact_static_web::RustBakeEntry;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) fn native_plan(day_start: bool) -> Plan {
    let directory = Path::new(ROOT).join("../apps/caltrain");
    let plan = compile(&directory.join("app.contract"), day_start);
    let entries = contract::snapshot::entries(&directory).unwrap();
    contract::snapshot::bake_app(&entries, plan, Caltrain, Caltrain).unwrap()
}

pub(super) fn fixture_entry() -> PathBuf {
    Path::new(ROOT).join("tests/caltrain-home/app.contract")
}

pub(super) fn fixture_plan(day_start: bool) -> Plan {
    let plan = compile(&fixture_entry(), day_start);
    let entry = RustBakeEntry::new(&plan).unwrap();
    let baked = contract::bake(plan.clone(), HomeAnswers::read()).unwrap();
    entry.fold(baked).unwrap()
}

fn compile(path: &Path, day_start: bool) -> Plan {
    if !day_start {
        return contract::compile_path(path).unwrap();
    }
    let mut source = fs::read_to_string(path).unwrap();
    let clock = "state seededEpoch = 1787915400000";
    let start = once(&source, clock);
    source.replace_range(
        start..start + clock.len(),
        &format!("state seededEpoch = {DAY_START_MS}"),
    );
    contract::compile_path_source(path, &source).unwrap()
}

pub(super) fn once(source: &str, anchor: &str) -> usize {
    assert_eq!(source.matches(anchor).count(), 1, "expected one {anchor:?}");
    source.find(anchor).unwrap()
}
