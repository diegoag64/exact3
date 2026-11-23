use super::Snapshot;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Debug)]
pub struct Report {
    pub steps: usize,
    pub reached: BTreeSet<String>,
    pub schedules: usize,
    pub not_compared: BTreeMap<String, usize>,
    pub defects: BTreeMap<String, (usize, String)>,
}
impl Report {
    pub fn compare(&mut self, left: &Snapshot, right: &Snapshot, schedule: &str) {
        for key in left.keys().chain(right.keys()).collect::<BTreeSet<_>>() {
            if left.get(key) == right.get(key) {
                continue;
            }
            let rows = &mut self.defects;
            let detail = format!(
                "{schedule}\nshell={:?}; runner={:?}",
                left.get(key),
                right.get(key)
            );
            let row = rows.entry(key.clone()).or_insert((0, detail.clone()));
            row.0 += 1;
            if detail.lines().count() < row.1.lines().count() {
                row.1 = detail;
            }
        }
    }
    pub fn clean(&self) -> bool {
        self.defects.is_empty()
    }
}
