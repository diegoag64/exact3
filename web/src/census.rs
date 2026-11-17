use crate::plan::Plan;
use crate::{
    active,
    diagnostic::{refusal, STATIC},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct Census {
    pub development: bool,
    pub native: bool,
    pub document: bool,
    pub title: String,
    pub sites: Vec<serde_json::Value>,
    pub styles: BTreeMap<usize, String>,
    /// Some documents of this publication are static and others live, so an item may be markup in one and script in another.
    pub mixed: bool,
    expected: BTreeSet<String>,
    pub emitted_handlers: usize,
    pub emitted: BTreeMap<String, BTreeSet<&'static str>>,
    #[cfg(test)]
    pub omit: Option<String>,
}
impl Census {
    pub fn one_handler(count: u32) -> Result<(), String> {
        if count > 1 {
            Err("one handler per node is required".into())
        } else {
            Ok(())
        }
    }
    pub fn handler_count(&self, plan: &Plan, count: usize) -> Result<(), String> {
        let recorded = self
            .emitted
            .keys()
            .filter(|k| k.starts_with("handler "))
            .count();
        if count == recorded && count == plan.handlers.len() {
            Ok(())
        } else {
            Err(format!(
                "Handler census: {count} emitted, {recorded} recorded, {} planned",
                plan.handlers.len()
            ))
        }
    }

    pub fn want(&mut self, key: String) {
        self.expected.insert(key);
    }
    pub fn record(&mut self, key: String, class: &'static str) {
        self.emitted.entry(key).or_default().insert(class);
    }
    pub fn drops(&self, _key: &str) -> bool {
        #[cfg(test)]
        return self.omit.as_deref() == Some(_key);
        #[cfg(not(test))]
        false
    }
    pub fn plan(&mut self, plan: &Plan) {
        for node in plan.nodes.iter() {
            for id in node.handlers.iter() {
                self.want(format!("handler {}", id.0));
            }
            for id in node.bindings.iter() {
                self.want(format!("binding {}", id.0));
            }
        }
        for (id, _) in plan.resources.iter().enumerate() {
            self.want(format!("resource {id}"));
        }
    }
    pub fn finish(&mut self, plan: &Plan, live: bool) -> Result<(), Box<exact_diag::Diagnostic>> {
        for node in plan.nodes.iter() {
            for id in node.bindings.iter() {
                let key = format!("binding {}", id.0);
                if !live
                    && !self.emitted.contains_key(&key)
                    && !active::depends(plan, plan.binding(id).expr)
                {
                    self.record(key, "build");
                }
            }
        }
        let failures: Vec<_> = self
            .expected
            .iter()
            .filter(|key| {
                self.emitted.get(*key).is_none_or(|c| {
                    c.len() != 1 && !(self.mixed && c.iter().eq(["markup", "script"].iter()))
                })
            })
            .cloned()
            .collect();
        if failures.is_empty() {
            return Ok(());
        }
        Err(refusal(
            STATIC,
            format!("Unaccounted plan items: {}", failures.join(", ")),
            "Emit or settle every named item, or refuse its unsupported feature before publication",
        )
        .into())
    }
}
