#![cfg(debug_assertions)]

use exact_engine_api::*;
use exact_engine_interim::{Interim, Links, DEFAULT_VIEWPORT};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    time::Instant,
};

thread_local! {
    static ALLOCATIONS: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_allocation(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count_allocation(size);
        unsafe { System.realloc(ptr, layout, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn count_allocation(size: usize) {
    let _ = ALLOCATIONS.try_with(|count| {
        if let Some((calls, bytes)) = count.get() {
            count.set(Some((calls + 1, bytes + size)));
        }
    });
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn measured<R>(read: impl FnOnce() -> R) -> (R, (usize, usize)) {
    ALLOCATIONS.set(Some((0, 0)));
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
    let Ok(Answered::Node(Some(view))) = engine.sync(Question::Find {
        test_id: "target".into(),
    }) else {
        panic!("the fixture has a target scroller");
    };
    scroll(&mut engine, view, ScrollMotion::Offset(200.));
    (engine, view)
}

fn scroll(engine: &mut Interim, view: Node, motion: ScrollMotion) {
    assert_eq!(
        engine.post(Event::Scroll {
            node: view,
            motion,
            position: None
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
}

fn position_allocations(engine: &mut Interim, view: Node, copy_rows: bool) -> (usize, usize) {
    let (position, allocations) = measured(|| {
        if copy_rows {
            let rows = engine
                .image_read(|kernel, _, _| kernel.node(view).unwrap().children())
                .unwrap();
            std::hint::black_box(rows);
        }
        engine.probe_scroll_position(view)
    });
    check_bounds(engine, view, position.unwrap(), false);
    allocations
}

// The previous position read built a collection snapshot and took the port
// and paddings from its geometry. Keep that calculation as the oracle.
fn snapshot_bounds(engine: &Interim, view: Node) -> (f64, f64, [f64; 2]) {
    let snapshot = engine.probe_scroll_snapshot(view);
    engine
        .image_read(|kernel, _, _| {
            let node = kernel.node(view).unwrap();
            let (bl, bt, br, bb) = kernel.resolved_border(node.key).unwrap();
            let height = f64::from(node.frame.height - bt - bb);
            let Some(snapshot) = snapshot else {
                return (
                    (f64::from(node.content.1) - height).max(0.),
                    height,
                    [0.; 2],
                );
            };
            let (left, top, right, bottom) = kernel.layout_padding(node.key).unwrap();
            let (port, padding) = match snapshot.axis {
                exact_runner::ListAxis::Horizontal => {
                    (f64::from(node.frame.width - bl - br), [left, right])
                }
                exact_runner::ListAxis::Vertical => (height, [top, bottom]),
            };
            let port = port.max(0.);
            let padding = padding.map(f64::from);
            (
                (snapshot.total_extent + padding.iter().sum::<f64>() - port).max(0.),
                port,
                padding,
            )
        })
        .unwrap()
}

fn check_bounds(engine: &mut Interim, view: Node, position: ScrollPosition, cap: bool) {
    let (maximum, port, padding) = snapshot_bounds(engine, view);
    let measured = if cap {
        position.maximum.min(300.)
    } else {
        position.maximum
    };
    assert_eq!(measured, maximum, "maximum matches the snapshot geometry");
    assert_eq!(engine.probe_scroll_bounds(view).unwrap(), (port, padding));
}

fn exact_end(engine: &mut Interim, view: Node, expected: Option<f64>) {
    scroll(engine, view, ScrollMotion::End);
    let position = engine.probe_scroll_position(view).unwrap();
    check_bounds(engine, view, position, false);
    assert_eq!(position.offset, position.maximum, "end lands on the bound");
    if let Some(expected) = expected {
        assert_eq!(position.offset, expected);
    }
}

fn vertical(rows: usize) -> String {
    format!(
        "component App
  view
    list virtualized=true height=160 width=320 estimated-item-height=40 testId=\"target\"
      for i in range({rows}) key=i
        view height=40
"
    )
}

#[test]
fn quiet_report_position_reads_allocate_no_row_snapshots() {
    let (mut plain, plain_view) = scroller(
        "component App
  view
    scroll height=160 width=320 testId=\"target\"
      view height=8000
",
    );
    let fixed = position_allocations(&mut plain, plain_view, false);
    assert_eq!(
        plain.probe_scroll_position(plain_view).unwrap().offset,
        200.
    );
    exact_end(&mut plain, plain_view, Some(7_840.));
    let mut positions = Vec::new();
    let mut reports = Vec::new();
    for rows in [20, 200, 2_000] {
        let (mut list, view) = scroller(&vertical(rows));
        assert!(list.probe_scroll_snapshot(view).is_some());
        assert_eq!(list.probe_scroll_position(view).unwrap().offset, 200.);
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
        let first = position_allocations(&mut list, view, false);
        let second = position_allocations(&mut list, view, false);
        let seed = position_allocations(&mut list, view, true);
        assert!(
            seed.0 > 0 && seed.1 > 0,
            "copying rows must exceed the position budget"
        );
        println!(
            "{rows} rows | report {report:?} (allocations, bytes) in {} µs | position reads {first:?} + {second:?}, plain {fixed:?} each",
            elapsed.as_micros()
        );
        positions.push((first, second));
        reports.push(report);
        exact_end(&mut list, view, (rows == 20).then_some(640.));
    }
    assert_eq!((fixed, positions), ((0, 0), vec![((0, 0), (0, 0)); 3]));
    assert!(
        reports.windows(2).all(|pair| pair[0] == pair[1]),
        "{reports:?}"
    );
    for rows in [0, 1] {
        let (mut engine, view) = scroller(&vertical(rows));
        assert!(engine.probe_scroll_snapshot(view).is_some());
        assert_eq!(position_allocations(&mut engine, view, false), (0, 0));
        exact_end(&mut engine, view, Some(0.));
    }
    for rows in [20, 200, 2_000] {
        let (mut engine, view) = scroller(&format!(
            "component App
  view
    list virtualized=true display=\"flex\" width=320 height=130 overflow-x=\"scroll\" overflow-y=\"hidden\" estimated-item-width=40 gap=7 padding-left=9 padding-right=17 testId=\"target\"
      for i in range({rows}) key=i
        view width=40 height=100 flex-shrink=0
"
        ));
        assert_eq!(position_allocations(&mut engine, view, false), (0, 0));
        assert_eq!(engine.probe_scroll_bounds(view).unwrap(), (346., [9., 17.]));
        exact_end(&mut engine, view, (rows == 20).then_some(613.));

        let (mut engine, inner) = scroller(&format!(
            "component App
  view
    list virtualized=true height=200 width=320 estimated-item-height=160
      for outer in range(1) key=outer
        list virtualized=true height=160 width=320 estimated-item-height=40 testId=\"target\"
          for i in range({rows}) key=i
            view height=40
"
        ));
        assert!(engine.probe_scroll_snapshot(inner).is_some());
        assert_eq!(position_allocations(&mut engine, inner, false), (0, 0));
        exact_end(&mut engine, inner, (rows == 20).then_some(640.));
    }
}

#[test]
#[should_panic(expected = "maximum matches the snapshot geometry")]
fn a_maximum_capped_at_300_fails_the_bounds_check() {
    let (mut engine, view) = scroller(&vertical(20));
    let position = engine.probe_scroll_position(view).unwrap();
    check_bounds(&mut engine, view, position, true);
}
