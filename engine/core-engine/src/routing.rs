use super::*;
use exact_scene::{Entry, Presentation, Rows};

#[derive(Default)]
pub(super) struct Entries {
    pub rows: Rows<Entry>,
    #[cfg(exact_native)]
    pub pushed: std::collections::BTreeSet<u64>,
}
/// A committed router has a top visit and a representable order for each entry. The URL
/// is the location table's canonical one for the top visit, which an action may have
/// written in another spelling; a visit the table does not hold keeps its own. A product
/// that links no router (`ROUTES` false) has none, and links none of this.
pub(super) fn projection<const DATA: bool, const ROUTES: bool>(
    plan: &Plan,
    session: &Session<'_, DATA>,
) -> (String, Entries) {
    let route = if ROUTES { session.route() } else { None };
    let Some((routes, value)) = route else {
        return ("/".into(), Entries::default());
    };
    let router = routes.router(value).expect("validated router");
    let written = exact_route::top(&router)
        .expect("validated visit")
        .location();
    let url = exact_engine_host::canonical_url(plan, Some(&written)).unwrap_or(written);
    let mut entries = Entries::default();
    let declared = &routes.table.routes;
    #[cfg(exact_native)]
    let selected = declared.iter().position(|r| r.tab && r.name == router.tab);
    let visits = router.tabs.iter().flat_map(|t| t.stack.iter().enumerate());
    for (order, (_position, visit)) in visits.enumerate() {
        let route = declared
            .iter()
            .position(|r| r.name == visit.name)
            .map_or(0, |i| i as u32 + 1);
        let push = Presentation::Push as u32;
        #[allow(unused_mut)]
        let mut row = Entry::new(visit.id, 0, 0, order as u32, push, route);
        #[cfg(exact_native)]
        {
            if let Some(tab) = selected {
                let active = visit.tab == router.tab;
                row.presented_stack = if active { tab as u32 + 1 } else { 0 };
                row.order = if active { _position as u32 } else { 0 };
            }
            if selected.map_or(order > 0, |_| _position > 0) {
                entries.pushed.insert(visit.id);
            }
        }
        entries.rows.insert(visit.id, (row, visit.url.clone()));
    }
    (url, entries)
}

/// The router link an engine's session runs: the product's, and beside its check the
/// location table's check of the visit a written router selects. A turn that writes a URL
/// the table refuses (a repeated query parameter, a path parameter that encodes a
/// separator, a fragment) is a refused turn, as it is on the current engine, whose router
/// makes the same check in each commit (`engine/interim/src/checked.rs`).
pub(super) fn checked(routes: exact_core_plan::RouteLinks) -> exact_core_plan::RouteLinks {
    exact_core_plan::RouteLinks {
        location: Some(|plan, routes, value| {
            let Some(router) = routes.router(value) else {
                return false;
            };
            exact_route::top(&router).is_some_and(|top| {
                exact_engine_host::canonical_url(plan, Some(&top.location())).is_ok()
            })
        }),
        ..routes
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool> CoreEngine<'_, DATA, EDITS, ROUTES>
where
    Self: DataPath,
{
    pub(super) fn go(&mut self, location: &str, writes: &mut Vec<Write>) -> Verdict {
        self.navigate(
            |table, router| exact_route::go(table, router, location).0,
            writes,
        )
    }

    /// Pop the selected stack; a root is unchanged.
    pub(super) fn back(&mut self, writes: &mut Vec<Write>) -> Verdict {
        self.navigate(|table, router| exact_route::back(table, router).0, writes)
    }

    /// Set the router to `router` as one navigation turn: how a test brings a fresh session
    /// to a committed stack without the history that numbered its visits.
    #[cfg(test)]
    pub(super) fn set_router(&mut self, router: exact_route::Router) -> Verdict {
        let mut writes = Vec::new();
        let verdict = self.navigate(|_, _| router, &mut writes);
        self.record(Cause::Open(self.url.clone()), verdict, writes);
        verdict
    }

    /// Apply the router's next value through the transactional route setter.
    fn navigate(
        &mut self,
        step: impl FnOnce(&exact_route::Table, exact_route::Router) -> exact_route::Router,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        // Boot refuses a router a product does not link, so without one there is no route.
        if !ROUTES {
            return Verdict::CommitRefused;
        }
        let sample = self.clock.as_mut().map(|clock| clock());
        let session = self.session.as_mut().expect("open document");
        let Some((routes, current)) = session.route() else {
            return Verdict::CommitRefused;
        };
        let router = routes.router(current).expect("settled router");
        let next = step(&routes.table, router);
        let value = routes.value(&next);
        if &value != current {
            if session.set_route(value, sample).is_err() {
                return Verdict::CommitRefused;
            }
            let slot = self.plan.router.unwrap();
            writes.push(journal::write(self.plan, slot, session.slot(slot).unwrap()));
            (self.url, self.entries) = projection::<DATA, ROUTES>(self.plan, session);
            self.publication.changed(true);
        }
        Verdict::Accepted
    }
}
