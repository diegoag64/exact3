#[path = "support/receipt_subjects.rs"]
mod subjects;
// Instruction readings for ordinary layout and receipt publication over the cost subjects.
#[allow(dead_code)]
#[path = "support/receipt_reference.rs"]
mod reference;
use exact_kernel::{Kernel, Offer};
use exact_runner::{Outcome, Response, Runner};
use exact_scene::{Facts, Producer};
use std::path::Path;
#[cfg(target_os = "macos")]
fn instructions() -> u64 {
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    let status =
        unsafe { libc::proc_pid_rusage(std::process::id() as i32, 4, usage.as_mut_ptr().cast()) };
    assert_eq!(
        status, 0,
        "instruction counter unavailable; run on macOS with process counters"
    );
    let count = unsafe { usage.assume_init() }.ri_instructions;
    assert!(
        count > 0,
        "instruction counter is zero; use a host exposing retired instructions"
    );
    count
}
#[cfg(target_os = "macos")]
fn compare(p: &mut Producer, q: &mut reference::Producer, k: &Kernel) -> u64 {
    let before = instructions();
    let a = p.publish(k, &Facts::default()).unwrap();
    let cost = instructions() - before;
    let b = q.publish(k, &Facts::default()).unwrap();
    assert_eq!(
        serde_json::to_vec(&a).unwrap(),
        serde_json::to_vec(&b).unwrap()
    );
    if let Some(r) = a {
        let ack = exact_scene::Acknowledgement::new(1, r.header.revision, 1);
        p.acknowledge(&ack).unwrap();
        q.acknowledge(&ack).unwrap();
    }
    cost
}
#[test]
#[cfg(target_os = "macos")]
#[ignore = "instruction measurements run alone in release mode"]
fn layout_and_receipt_instructions() {
    read_layouts(true);
}
#[test]
#[cfg(target_os = "macos")]
#[ignore = "layout-only instruction comparison; run alone in release mode"]
fn layout_instructions() {
    read_layouts(false);
}
#[cfg(target_os = "macos")]
fn read_layouts(check: bool) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for family in ["notes", "rows"] {
        for n in [10, 100, 1000, 10000] {
            let plan = if family == "notes" {
                contract::compile_path(&root.join("apps/notes/app.contract")).unwrap()
            } else {
                contract::compile(include_str!("../../cost/src/rows.contract")).unwrap()
            };
            let mut r =
                Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
            let requests = r.take_requests();
            assert_eq!(requests.len(), 1);
            let body = serde_json::to_vec(
                &(1..=n)
                    .map(|id| serde_json::json!({"id": id, "title": format!("Note {id}")}))
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            r.fulfill(
                requests[0].ticket,
                Outcome::Response(Response {
                    status: 200,
                    headers: vec![],
                    body,
                }),
            )
            .unwrap();
            // A concrete row proves the declared subject mounted its entire reply.
            assert!(r
                .kernel()
                .find_first_by_test_id(&format!("row-{n}"))
                .is_some());
            let roots = r.roots();
            let mut p = Producer::new(1, 1).unwrap();
            let mut q = reference::Producer::new(1, 1).unwrap();
            compare(&mut p, &mut q, r.kernel());
            let mut layout = Vec::new();
            for width in [390., 391., 392., 393., 394., 395., 396.] {
                let before = instructions();
                for &id in &roots {
                    r.kernel_mut()
                        .compute_layout(id, Offer::definite(width, 844.))
                        .unwrap();
                }
                let count = instructions() - before;
                if width >= 392. {
                    layout.push(count);
                }
                if check {
                    compare(&mut p, &mut q, r.kernel());
                }
            }
            if !check {
                p = Producer::new(1, 1).unwrap();
                let whole = p.publish(r.kernel(), &Facts::default()).unwrap().unwrap();
                p.acknowledge(&exact_scene::Acknowledgement::new(
                    1,
                    whole.header.revision,
                    1,
                ))
                .unwrap();
            }
            let before = instructions();
            assert!(p.publish(r.kernel(), &Facts::default()).unwrap().is_none());
            let empty = instructions() - before;
            if check {
                compare(&mut p, &mut q, r.kernel());
            }
            let row = r
                .kernel()
                .node_by_key(r.kernel().find_first_by_test_id("row-1").unwrap())
                .unwrap()
                .id;
            r.dispatch(row, exact_runner::runner::Event::Press).unwrap();
            for root in r.roots() {
                r.kernel_mut()
                    .compute_layout(root, Offer::definite(396., 844.))
                    .unwrap();
            }
            if check {
                let changed = compare(&mut p, &mut q, r.kernel());
                println!("PRODUCER {family} {n}: changed {changed} instructions");
            }
            layout.sort_unstable();
            println!(
                "LAYOUT {family} {n}: {} instructions (min after warm-up), empty producer {empty}",
                layout[0]
            );
        }
    }
}
