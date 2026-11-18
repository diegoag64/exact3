//! The router this engine runs: the runner's, with the location table's check in each commit.
//! A change whose URL the location table refuses refuses the commit that made it; the runner
//! then puts back the commit's state and effects, and the session stands where it was (LLP
//! 1172.005 E12). A change it admits carries the table's canonical URL, which the engine
//! publishes as it is. Every way a router reaches this engine selects it: each host registry's
//! router link, [`crate::Linked`] from [`crate::Links`], and the development engine. A plan
//! with no routes selects no router link, so its host links none of this.
use exact_plan::{Plan, Stdlib, Value};
use exact_route::Router;
use exact_runner::runner::router::{routing, RouterChange, Routing};
use exact_runner::runner::RunnerError;
use exact_runner::share_in::Claims;
use std::cell::RefMut;

pub fn checked(plan: &Plan) -> Result<Option<Box<dyn Routing>>, RunnerError> {
    let Some(inner) = routing(plan)? else {
        return Ok(None);
    };
    Ok(Some(Box::new(Checked {
        inner,
        plan: plan.clone(),
        #[cfg(exact_native)]
        tabs: crate::presented_stack::declared_tabs(plan),
    })))
}

struct Checked {
    inner: Box<dyn Routing>,
    plan: Plan,
    #[cfg(exact_native)]
    tabs: std::collections::BTreeSet<String>,
}

impl Checked {
    /// The declared route whose pattern the change's top matched.
    fn route(&self, change: &RouterChange) -> &str {
        let plan = &self.plan;
        let row = plan
            .routes
            .iter()
            .find(|r| plan.str(r.pattern) == change.pattern);
        row.map_or("no declared route", |r| plan.str(r.name))
    }
}

impl Routing for Checked {
    fn change(&self, value: &Value) -> Result<Option<RouterChange>, RunnerError> {
        let Some(mut change) = self.inner.change(value)? else {
            return Ok(None);
        };
        #[cfg(exact_native)]
        for tab in crate::presented_stack::tab_records(value).1.iter() {
            let (name, _) = crate::presented_stack::tab_stack(tab);
            if !self.tabs.contains(name) {
                return Err(RunnerError::Router(format!(
                    "undeclared tab `{name}` in assigned router. Use a tab from the routes table"
                )));
            }
        }
        // The table refuses a fragment, so an admitted location is the URL alone.
        let url = change.location();
        match exact_engine_host::canonical_url(&self.plan, Some(&url)) {
            Ok(canonical) => change.url = canonical,
            Err(e) => {
                let route = self.route(&change);
                let why = format!("the location table refuses `{url}` (route `{route}`): {e}");
                return Err(RunnerError::Router(why));
            }
        }
        Ok(Some(change))
    }
    fn slot(&self) -> exact_plan::SlotsId {
        self.inner.slot()
    }
    fn call(&self, plan: &Plan, f: Stdlib, args: &[Value]) -> Option<Value> {
        self.inner.call(plan, f, args)
    }
    fn refuse(&self, intent: &str, message: &str) {
        self.inner.refuse(intent, message)
    }
    fn initial(&self, carried: Option<&Router>, launch: &str) -> Result<Value, RunnerError> {
        self.inner.initial(carried, launch)
    }
    fn read(&self, value: &Value) -> Option<Router> {
        self.inner.read(value)
    }
    fn back_to(&self, value: &Value, source: u64, destination: u64) -> Option<Value> {
        self.inner.back_to(value, source, destination)
    }
    fn root(&self, value: &Value, location: &str) -> Option<Value> {
        self.inner.root(value, location)
    }
    fn commit(&mut self, value: Value, change: Option<RouterChange>) {
        self.inner.commit(value, change)
    }
    fn take_refusals(&self) -> Vec<String> {
        self.inner.take_refusals()
    }
    fn take_change(&mut self) -> Option<RouterChange> {
        self.inner.take_change()
    }
    fn ahead(&self) -> Option<&str> {
        self.inner.ahead()
    }
    fn set_forward(&mut self, forward: bool) {
        self.inner.set_forward(forward)
    }
    fn matches_pattern(&self, location: &str) -> bool {
        self.inner.matches_pattern(location)
    }
    fn one_location(&self) -> bool {
        self.inner.one_location()
    }
    fn share(&self, token: &str, files: Value) -> bool {
        self.inner.share(token, files)
    }
    fn claims(&self, seed: f64) -> RefMut<'_, Claims> {
        self.inner.claims(seed)
    }
    fn fragment_due(&self) -> bool {
        self.inner.fragment_due()
    }
    fn take_fragment(&mut self) -> Option<(u64, String, u64)> {
        self.inner.take_fragment()
    }
    fn activated(&self) -> bool {
        self.inner.activated()
    }
    fn forget_activation(&self) {
        self.inner.forget_activation()
    }
}
