#![cfg(all(exact_native, target_os = "macos"))]

use exact_engine_api::Event;
use exact_engine_host::Host;
use exact_kernel::style::metrics::{set_column, Column};
use exact_kernel::{Kernel, NodeType, Op, PropId};
use exact_scene::{Facts, Target};

fn instructions() -> u64 {
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v4>::uninit();
    // The kernel writes the structure for RUSAGE_INFO_V4 before returning success.
    let status = unsafe {
        libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V4,
            usage.as_mut_ptr().cast(),
        )
    };
    assert_eq!(status, 0);
    unsafe { usage.assume_init() }.ri_instructions
}

fn retained_tablist(rows: u32) -> (Host, Kernel, Target) {
    let mut kernel = Kernel::with_monospace();
    let prop = |id, prop, value: &str| Op::SetProp {
        id,
        prop,
        value: value.into(),
    };
    let last = rows + 1;
    let mut ops: Vec<_> = (1..=last)
        .map(|id| Op::CreateView {
            id,
            node_type: if id == 2 {
                NodeType::Control
            } else {
                NodeType::View
            },
        })
        .collect();
    ops.extend([
        prop(1, PropId::AccessibilityRole, "tablist"),
        prop(2, PropId::Type, "button"),
        prop(last, PropId::AccessibilityRole, "tab"),
        prop(last, PropId::AccessibilityControls, "panel"),
        Op::SetChildren {
            id: 1,
            children: (2..=last).collect(),
        },
        Op::AttachRoot { id: 1 },
    ]);
    kernel.apply(0, 1, &ops).unwrap();
    let mut host = Host::new(1).unwrap();
    host.retain(&kernel);
    let revision = host.next(&kernel, &Facts::default()).unwrap().unwrap();
    let key = kernel.arena().key_of(2).unwrap();
    (
        host,
        kernel,
        Target::new(revision.header.revision, 2, key.generation),
    )
}

#[test]
#[ignore = "awaits a kernel pointer-events lookup independent of neutral tablist siblings"]
fn inherited_pointer_events_cost_is_independent_of_tablist_width() {
    set_column(Column::Neutral);
    let mut counts = Vec::new();
    for rows in [8, 64, 512] {
        let (host, kernel, target) = retained_tablist(rows);
        let facts = Facts::default();
        let start = std::time::Instant::now();
        let before = instructions();
        for _ in 0..2048 {
            let result = host.shown(
                target.revision,
                target.generation,
                Event::Press { node: target.node },
                &kernel,
                &facts,
            );
            assert!(std::hint::black_box(result).is_ok());
        }
        let count = instructions() - before;
        eprintln!(
            "{rows} tablist children: {count} instructions for 2048 presses in {:?}",
            start.elapsed()
        );
        counts.push(count);
    }
    let bound = counts[0] + counts[0] / 4;
    assert!(
        counts.iter().all(|&count| count <= bound),
        "{counts:?} exceed {bound}"
    );
}
