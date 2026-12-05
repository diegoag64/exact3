use crate::pacing::tests;

#[test]
#[ignore = "requires a Vulkan driver"]
fn idle_executor_polls_while_warming_and_delivers_worker_loss() {
    tests::idle_executor_polls_while_warming_and_delivers_worker_loss();
}

#[test]
#[ignore = "requires a Vulkan driver"]
fn recovery_delivers_warming_loss_discovered_while_joining() {
    tests::recovery_delivers_warming_loss_discovered_while_joining();
}

#[test]
#[ignore = "requires a Vulkan driver"]
fn executor_recovery_delivers_an_unread_source_fault_once() {
    tests::executor_recovery_delivers_an_unread_source_fault_once();
}

#[test]
#[ignore = "requires a Vulkan driver"]
fn detached_offscreen_rate_request_preserves_the_attached_surfaces_cap() {
    tests::detached_offscreen_rate_request_preserves_the_attached_surfaces_cap();
}

#[test]
#[ignore = "requires a Vulkan driver"]
fn recovery_ends_the_old_source_and_names_a_generation_mismatch() {
    tests::recovery_ends_the_old_source_and_names_a_generation_mismatch();
}
