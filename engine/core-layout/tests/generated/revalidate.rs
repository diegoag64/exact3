use exact_layout::*;
pub(super) fn revalidate(
    job: &mut LayoutJob,
    roots: &[(NodeKey, ConstraintSpace, Solver)],
    units: u32,
) -> Result<RevalidationResult, LayoutRefusal> {
    let slices = LayoutCheckpoints::default();
    let mut task = std::pin::pin!(job.txn_revalidate_roots(roots, &slices));
    loop {
        if let std::task::Poll::Ready(result) = slices.poll(task.as_mut(), &mut Budget::new(units))
        {
            return result;
        }
    }
}
