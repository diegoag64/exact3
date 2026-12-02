//! Only a bound slot a gesture reads needs the value shown during dispatch.
use crate::plan::Plan;
use std::collections::BTreeMap;

pub(crate) fn slots<'a>(plan: &'a Plan) -> &'a BTreeMap<usize, u32> {
    &super::admission::for_plan(plan).frozen
}
