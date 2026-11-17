//! A plan with the facts projection reads from all of it. Each expression
//! lowered reads them, so each is computed once per plan, not once per read.

use std::{cell::OnceCell, collections::BTreeSet, ops::Deref};

pub(crate) struct Plan<'p> {
    plan: &'p exact_plan::Plan,
    pub(crate) facts: Facts,
}

#[derive(Default)]
pub(crate) struct Facts {
    /// Slots the page reads or writes, in id order (`resource::slots`).
    pub(crate) slots: OnceCell<Vec<u32>>,
    /// Slots a handler's action writes (`active::writable`).
    pub(crate) writable: OnceCell<BTreeSet<u32>>,
    /// Whether any reachable code does arithmetic (`resource::guarded`).
    pub(crate) guarded: OnceCell<bool>,
    pub(crate) commands: OnceCell<bool>,
    pub(crate) transactional: OnceCell<bool>,
    pub(crate) joined: OnceCell<bool>,
    pub(crate) indexed: OnceCell<bool>,
}

impl<'p> Plan<'p> {
    pub(crate) fn new(plan: &'p exact_plan::Plan) -> Self {
        Plan {
            plan,
            facts: Facts::default(),
        }
    }
}

impl Deref for Plan<'_> {
    type Target = exact_plan::Plan;
    fn deref(&self) -> &exact_plan::Plan {
        self.plan
    }
}
