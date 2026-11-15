//! A write record is defined by the cells the accepted turn changed, not
//! by another executor's record. The VM's assignment pc joins the site table.
use super::*;
use exact_explore_runner::differential::{Report, Snapshot};
use std::collections::BTreeMap;

type Cells = BTreeMap<(String, u32), Value>;
#[derive(Default)]
pub(crate) struct Observations {
    pub reads: Vec<Read>,
    pub fixture: Option<String>,
    evaluations: Vec<String>,
    pub enabled: bool,
    before: Cells,
    records: Vec<(Snapshot, Snapshot)>,
}
impl std::ops::Deref for Observations {
    type Target = Vec<String>;
    fn deref(&self) -> &Self::Target {
        &self.evaluations
    }
}
impl std::ops::DerefMut for Observations {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.evaluations
    }
}
fn frames(s: &Shell, node: u32) -> Vec<Frame> {
    s.tree
        .as_ref()
        .and_then(|t| t.find(node, |n| s.kernel.node(n).and_then(|n| n.parent), &mut 0))
        .map_or_else(Vec::new, |(_, frames)| frames)
}
fn identity(s: &Shell, frames: &[Frame], end: usize) -> String {
    let Some(row) = &frames[end].row else {
        return "unattributed".into();
    };
    s.tree
        .as_ref()
        .unwrap()
        .state_rows()
        .into_iter()
        .find(|(_, slots)| std::rc::Rc::ptr_eq(row, slots))
        .unwrap()
        .0
}
fn cells(s: &Shell) -> Cells {
    let mut cells: Cells = s
        .plan
        .slots
        .iter()
        .enumerate()
        .filter(|(_, r)| r.owner.is_none())
        .map(|(i, _)| ((String::new(), i as u32), s.state.slots[i].clone()))
        .collect();
    if let Some(tree) = &s.tree {
        for (identity, row) in tree.state_rows() {
            for (&slot, value) in row.borrow().iter() {
                assert!(cells
                    .insert((identity.clone(), slot), value.clone())
                    .is_none());
            }
        }
    }
    cells
}
pub(super) fn begin(s: &Shell) {
    if s.observed_reads.borrow().enabled {
        s.observed_reads.borrow_mut().before = cells(s);
    }
}
pub(crate) fn finish(s: &mut Shell) {
    if let Some(seed) = s.seed {
        let turn = s.turns.last_mut().unwrap();
        match seed {
            Seed::DropRootRecord | Seed::DropInstanceRecord => {
                turn.writes.retain(|w| {
                    let root = s
                        .plan
                        .slots
                        .iter()
                        .find(|r| s.plan.str(r.name) == w.slot)
                        .unwrap()
                        .owner
                        .is_none();
                    root != (seed == Seed::DropRootRecord)
                });
            }
            Seed::WrongRecordSite => {
                for w in &mut turn.writes {
                    if let Some(site) = &mut w.source {
                        site.start += 1;
                    }
                }
            }
            _ => {}
        }
    }
    let turn = s
        .turns(s.turns.len().saturating_sub(1) as u64)
        .pop()
        .unwrap();
    if !s.observed_reads.borrow().enabled || turn.verdict != Verdict::Accepted {
        return;
    }
    let writes = &turn.writes;
    let cause = &turn.cause;
    let after = cells(s);
    let before = s.observed_reads.borrow().before.clone();
    let mut expected = vec![];
    for ((identity, slot), value) in after.iter().filter(|(key, value)| {
        !key.0.is_empty() && before.get(*key).is_some_and(|old| old != *value)
    }) {
        let source = expected_source(s, cause, *slot);
        s.observed_reads.borrow_mut().records.push((
            Snapshot::from([("instance-write-sites".into(), source.is_some().to_string())]),
            Snapshot::from([("instance-write-sites".into(), "true".into())]),
        ));
        expected.push((
            identity.clone(),
            s.plan.str(s.plan.slots[*slot as usize].name).to_owned(),
            json(value),
            source,
        ));
    }
    for (i, slot) in s
        .plan
        .slots
        .iter()
        .enumerate()
        .filter(|(_, r)| r.owner.is_none())
    {
        let key = (String::new(), i as u32);
        if let Some(old) = before.get(&key) {
            if *old != s.state.slots[i] {
                let source = expected_source(s, cause, i as u32);
                expected.push((
                    String::new(),
                    s.plan.str(slot.name).into(),
                    json(&s.state.slots[i]),
                    source,
                ));
            }
        }
    }
    let frames = if let Cause::Event(Event::Press { node }) = cause {
        frames(s, *node)
    } else {
        vec![]
    };
    let mut actual = vec![];
    for w in writes {
        if let Some(slot) = s.plan.slots.iter().find(|r| s.plan.str(r.name) == w.slot) {
            let Some(region) = s.plan.owner_region(slot) else {
                actual.push((
                    String::new(),
                    w.slot.clone(),
                    w.value.clone(),
                    w.source.clone(),
                ));
                continue;
            };
            let region = region.0;
            let scope = frames
                .iter()
                .position(|f| f.region == Some(region))
                .map_or_else(|| "unattributed".into(), |end| identity(s, &frames, end));
            actual.push((scope, w.slot.clone(), w.value.clone(), w.source.clone()));
        }
    }
    actual.sort_by_key(|v| (v.0.clone(), v.1.clone()));
    expected.sort_by_key(|v| (v.0.clone(), v.1.clone()));
    for (field, root) in [("root-writes", true), ("instance-writes", false)] {
        let actual = actual
            .iter()
            .filter(|w| w.0.is_empty() == root)
            .collect::<Vec<_>>();
        let expected = expected
            .iter()
            .filter(|w| w.0.is_empty() == root)
            .collect::<Vec<_>>();
        s.observed_reads.borrow_mut().records.push((
            Snapshot::from([(field.into(), format!("{actual:?}"))]),
            Snapshot::from([(field.into(), format!("{expected:?}"))]),
        ));
    }
}
pub(super) fn compare(s: &Shell, report: &mut Report, history: &str) {
    for (actual, expected) in s.observed_reads.borrow_mut().records.drain(..) {
        report.compare(&actual, &expected, history, &[]);
    }
}

pub(crate) fn evaluation(s: &Shell, name: exact_plan::StrId) {
    s.observed_reads.borrow_mut().push(s.plan.str(name).into());
}

fn expected_source(s: &Shell, cause: &Cause, slot: u32) -> Option<Source> {
    let observations = s.observed_reads.borrow();
    let source = observations.fixture.as_ref()?;
    let name = s.plan.str(s.plan.slots[slot as usize].name);
    let name = name.split('#').next().unwrap().rsplit('.').next().unwrap();
    let action = match cause {
        Cause::Event(Event::Press { node }) => {
            let test = s.kernel.node(*node)?.props.str(PropId::TestId)?;
            if name == "enabled" {
                "gate"
            } else if test.starts_with("bump2-") {
                "bump2"
            } else if test.starts_with("bump-") {
                "bump"
            } else {
                return None;
            }
        }
        Cause::Edit(action) => action.strip_prefix("then ").unwrap_or(action),
        _ => return None,
    };
    let start = source.find(&format!("  action {action}"))?;
    let body = &source[start..];
    let offset = body.find(&format!("    {name} = "))? + 4;
    let start = start + offset;
    let end = start + source[start..].find('\n').unwrap_or(source.len() - start);
    Some(Source {
        file: 0,
        start: start as u32,
        end: end as u32,
    })
}
