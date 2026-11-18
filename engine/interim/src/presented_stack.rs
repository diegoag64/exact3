//! Project the accepted router value onto the native publication.
use super::*;
use std::collections::BTreeSet;

pub(super) fn facts<'a>(at: &'a Ledger, base: Facts<'a>) -> Facts<'a> {
    Facts {
        presented: at.presented.as_ref().map(Selection::fact),
        ..base
    }
}

pub(super) fn commit<S: Answering>(at: &mut Ledger, plan: &Plan, runner: &Runner<S>) {
    at.presented = Selection::read(plan, runner, at.top);
}

#[derive(Default)]
pub(super) struct Selection {
    route: u32,
    visits: Vec<u64>,
    roots: BTreeSet<u64>,
}

impl Selection {
    fn read<S: Answering>(plan: &Plan, runner: &Runner<S>, top: u64) -> Option<Self> {
        let slot = plan.router?;
        // The router has already validated its record and every visit before committing.
        let (selected, tabs) = tab_records(runner.slot(plan.str(plan.slot(slot).name))?);
        let Some(route) = plan
            .routes
            .iter()
            .position(|r| r.tab && plan.str(r.name) == selected)
        else {
            return None;
        };
        let mut roots = BTreeSet::new();
        let mut selected_stack = None;
        for tab in tabs.iter() {
            let (name, stack) = tab_stack(tab);
            roots.insert(visit_id(&stack[0]));
            if name == selected {
                selected_stack = Some(stack);
            }
        }
        let visits: Vec<_> = selected_stack
            .expect("committed router holds the selected tab")
            .iter()
            .map(visit_id)
            .collect();
        assert_eq!(
            visits.last(),
            Some(&top),
            "selection follows the committed router change"
        );
        Some(Self {
            route: route as u32 + 1,
            visits,
            roots,
        })
    }

    pub(super) fn fact(&self) -> exact_scene::PresentedStack<'_> {
        exact_scene::PresentedStack {
            route: self.route,
            visits: &self.visits,
            roots: &self.roots,
        }
    }
}

pub(super) fn declared_tabs(plan: &Plan) -> BTreeSet<String> {
    let mut names: BTreeSet<_> = plan
        .routes
        .iter()
        .filter(|route| route.tab)
        .map(|route| plan.str(route.name).to_owned())
        .collect();
    if names.is_empty() {
        if let Some(root) = plan.routes.first() {
            names.insert(plan.str(root.name).to_owned());
        }
    }
    names
}

pub(super) fn tab_records(value: &Value) -> (&str, &exact_plan::Items) {
    let Value::Record(nav) = value else {
        unreachable!("validated router is a record")
    };
    let Value::List(tabs) = &nav[1] else {
        unreachable!("validated router holds tabs")
    };
    (
        nav[0].as_str().expect("validated router names its tab"),
        tabs,
    )
}

pub(super) fn tab_stack(value: &Value) -> (&str, &exact_plan::Items) {
    let Value::Record(tab) = value else {
        unreachable!("validated tab is a record")
    };
    let Value::List(stack) = &tab[1] else {
        unreachable!("validated tab holds visits")
    };
    (tab[0].as_str().expect("validated tab has a name"), stack)
}

fn visit_id(entry: &Value) -> u64 {
    let Value::Record(entry) = entry else {
        unreachable!("committed visit is a record");
    };
    entry[0]
        .as_number()
        .expect("committed visit has an identity") as u64
}
