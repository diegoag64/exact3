use exact_engine_host::Host;
use exact_kernel::Kernel;
use exact_runner::Runner;
use exact_scene::Facts;
use exact_scene_focus::{find, Applied, Publication, Query, Target};

#[test]
#[ignore = "awaits plan selection of the focus publisher"]
fn awaited_host_publishes_authored_focus_order() {
    let plan = contract::compile(concat!(
        "component App\n  view\n    column\n",
        "      button \"First\" tabindex=2\n",
        "      button \"Second\" testId=\"second\" tabindex=1\n",
    ))
    .unwrap();
    let runner = Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
    let kernel = runner.kernel();
    let second = kernel.node_by_key(kernel.find_first_by_test_id("second").unwrap()).unwrap();
    let second = u64::from(second.id) | (u64::from(second.key.generation) << 32);
    let scene = Host::new(7).unwrap().next(kernel, &Facts::default()).unwrap().unwrap();
    let mut applied = Applied::default();
    applied.apply(&Publication { scene, focus: vec![], focus_extent: 0 }).unwrap();
    // The hourly tier counts this row as awaited only when a whole output line is the diagnostic,
    // which an equality assertion's message is not.
    assert!(
        find(&applied, Query::First, |_| true) == Ok(Some(Target::Mounted(second))),
        "host publication lacks authored focus rank",
    );
}
