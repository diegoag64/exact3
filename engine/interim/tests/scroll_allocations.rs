#![cfg(all(exact_native, debug_assertions))]

use exact_engine_api::*;
use exact_engine_interim::{Interim, Links, DEFAULT_VIEWPORT};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    time::Instant,
};

thread_local! {
    static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
}

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|count| count.set(count.get().map(|n| n + 1)));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn measured<R>(read: impl FnOnce() -> R) -> (R, usize) {
    ALLOCATIONS.set(Some(0));
    let result = read();
    (result, ALLOCATIONS.take().unwrap())
}

struct NoText;
impl Platform for NoText {
    fn measure(&self, _: &str, _: f32, _: f32) -> Metrics {
        unreachable!("the fixture contains only fixed-height views");
    }
}

fn scroller(source: &str) -> (Interim, Node) {
    let plan = contract::compile(source).unwrap().encode();
    let mut engine =
        Interim::from_plan(&plan, 1, Box::new(NoText), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    engine.open("/").unwrap();
    let [view] = engine.scrollable().try_into().expect("one scroller");
    assert_eq!(
        engine.post(Event::Scroll {
            node: view,
            motion: ScrollMotion::Offset(200.),
            position: None
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    (engine, view)
}

fn position_allocations(engine: &mut Interim, view: Node) -> usize {
    let (position, allocations) = measured(|| engine.probe_scroll_position(view));
    assert_eq!(position.unwrap().offset, 200.);
    allocations
}

#[test]
#[ignore = "awaits list position reads without copying mounted row measurements"]
fn quiet_report_position_reads_allocate_no_row_snapshots() {
    let (mut plain, plain_view) = scroller(
        "component App
  view
    scroll height=160 width=320
      view height=8000
",
    );
    let fixed = position_allocations(&mut plain, plain_view);
    let mut extra = Vec::new();
    for rows in [20, 200] {
        let (mut list, view) = scroller(&format!(
            "component App
  view
    list virtualized=true height=160 width=320 estimated-item-height=40
      for i in range({rows}) key=i
        view height=40
",
        ));
        let window = |engine: &Interim| {
            engine
                .image_read(|kernel, _, _| kernel.node(view).unwrap().children())
                .unwrap()
        };
        let before = window(&list);
        let record = Observation {
            node: view,
            ..Observation::default()
        };
        let start = Instant::now();
        let (verdict, report) = measured(|| list.image_scroll(record, Vec::new(), 200., true));
        let elapsed = start.elapsed();
        assert_eq!(verdict, Verdict::Accepted);
        assert_eq!(window(&list), before);
        let first = position_allocations(&mut list, view);
        let second = position_allocations(&mut list, view);
        println!(
            "{rows} rows | {report} report allocations in {} µs | position reads {first} + {second}, plain baseline {fixed} each",
            elapsed.as_micros()
        );
        extra.push((first + second).saturating_sub(2 * fixed));
    }
    assert_eq!(extra, [0; 2], "two position reads need geometry alone");
}
