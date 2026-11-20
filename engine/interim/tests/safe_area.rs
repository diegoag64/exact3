#![cfg(exact_native)]

use exact_engine_api::{
    Acknowledgement, Engine, InsetViewport, Metrics, Platform, SafeAreaInsets, Verdict, Viewport,
};
use exact_engine_interim::{Interim, Links};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

struct NoText;
impl Platform for NoText {
    fn measure(&self, _: &str, _: f32, _: f32) -> Metrics {
        unreachable!("the safe-area fixture has no text")
    }
}

const PORTRAIT: Viewport = Viewport {
    width: 402.,
    height: 874.,
    font: 17.,
};
const INSETS: SafeAreaInsets = SafeAreaInsets {
    top: 62.,
    right: 3.,
    bottom: 34.,
    left: 5.,
};

fn engine(padding: &str) -> Interim {
    let source = format!(
        "component App\n  view\n    view width=\"100%\" height=\"100%\" box-sizing=\"border-box\" {padding}\n      view width=\"100%\" height=\"100%\"\n"
    );
    engine_from(&source)
}

fn engine_from(source: &str) -> Interim {
    let plan = contract::compile(source).unwrap().encode();
    Interim::from_plan(&plan, 1, Box::new(NoText), PORTRAIT, Links::CORE).unwrap()
}

#[test]
fn equal_samples_need_no_allocations_to_find_viewport_fit() {
    let mut failures = Vec::new();
    for retained in [8, 64] {
        for (name, fit, covered) in [
            ("absent", "", false),
            ("cover", "      main viewport-fit=\"cover\"\n", true),
            (
                "first match",
                "      main viewport-fit=\"contain\"\n      main viewport-fit=\"cover\"\n",
                false,
            ),
        ] {
            let mut session = engine_from(&format!(
                "component App\n  view\n    view\n      for item in range({retained}) key=item\n        view width=1 height=1\n{fit}"
            ));
            session.open("/").unwrap();
            let first = session.take_revision().unwrap().unwrap();
            assert!(first.nodes.len() >= retained);
            let h = first.header;
            assert_eq!(
                session.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
                Verdict::Accepted
            );
            let layout = session.viewport_layout_pass();
            for extra_allocation in [false, true] {
                let start = Instant::now();
                let before = ALLOCATIONS.with(Cell::get);
                if extra_allocation {
                    std::hint::black_box(Box::new(1_u8));
                }
                let cover = session.viewport_cover();
                let sample = session.resize_with_insets(PORTRAIT, SafeAreaInsets::default());
                let count = ALLOCATIONS.with(Cell::get) - before;
                let elapsed = start.elapsed();
                assert_eq!((cover, sample), (covered, Verdict::Idle));
                assert_eq!(session.viewport_layout_pass(), layout);
                assert!(session.take_revision().unwrap().is_none());
                eprintln!("{name}, {retained} retained: {count} allocations in {elapsed:?}, seed={extra_allocation}");
                match (extra_allocation, count) {
                    (false, 0) | (true, 1) => {}
                    _ => failures.push(format!(
                        "{name}, {retained} retained, seed={extra_allocation}: {count} allocations"
                    )),
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn safe_area_is_available_at_boot_and_invalid_samples_preserve_the_held_frame() {
    let mut engine = engine(
        "padding-top=\"env(safe-area-inset-top)\" padding-right=\"env(safe-area-inset-right)\" \
         padding-bottom=\"env(safe-area-inset-bottom)\" padding-left=\"env(safe-area-inset-left)\"",
    );
    assert_eq!(
        engine.resize_with_insets(PORTRAIT, INSETS),
        Verdict::Accepted
    );
    assert!(engine.open("/missing").is_err());
    assert!(engine.take_revision().unwrap().is_none());
    engine.open("/").unwrap();
    let first = engine.take_revision().unwrap().unwrap();
    let marker = first.nodes.last().unwrap();
    assert_eq!(
        [marker.x, marker.y, marker.width, marker.height],
        [5., 62., 394., 778.]
    );
    let pass = engine.viewport_layout_pass();
    let h = first.header;
    assert_eq!(
        engine.refuse(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    let resend = engine.take_revision().unwrap().unwrap();
    assert_eq!(resend.nodes, first.nodes);
    let h = resend.header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    assert_eq!(
        engine.resize_with_insets(
            PORTRAIT,
            SafeAreaInsets {
                bottom: f32::NAN,
                ..INSETS
            }
        ),
        Verdict::AppRefused
    );
    assert_eq!(engine.resize_with_insets(PORTRAIT, INSETS), Verdict::Idle);
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(engine.viewport_layout_pass(), pass);
}

#[test]
fn a_changed_inset_without_readers_needs_no_layout_or_publication() {
    let mut engine = engine("");
    engine.open("/").unwrap();
    let h = engine.take_revision().unwrap().unwrap().header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    let pass = engine.viewport_layout_pass();
    for _ in 0..2 {
        assert_eq!(engine.resize_with_insets(PORTRAIT, INSETS), Verdict::Idle);
        assert!(engine.take_revision().unwrap().is_none());
        assert_eq!(engine.viewport_layout_pass(), pass);
    }
}

#[test]
fn a_rotated_layout_matches_the_same_viewport_opened_cold() {
    let padding =
        "padding-top=\"env(safe-area-inset-top)\" padding-left=\"env(safe-area-inset-left)\"";
    let mut live = engine(padding);
    live.open("/").unwrap();
    let first = live.take_revision().unwrap().unwrap().header;
    assert_eq!(
        live.acknowledge(Acknowledgement::new(
            first.session,
            first.revision,
            first.generation
        )),
        Verdict::Accepted,
    );
    let landscape = Viewport {
        width: 874.,
        height: 402.,
        ..PORTRAIT
    };
    let insets = SafeAreaInsets {
        left: 62.,
        ..SafeAreaInsets::default()
    };
    let pass = live.viewport_layout_pass();
    assert_eq!(
        live.resize_with_insets(landscape, insets),
        Verdict::Accepted
    );
    let rotated = live.take_revision().unwrap().unwrap();
    assert_eq!(live.viewport_layout_pass() - pass, 1);

    let mut cold = engine(padding);
    assert_eq!(
        cold.resize_with_insets(landscape, insets),
        Verdict::Accepted
    );
    cold.open("/").unwrap();
    let first = cold.take_revision().unwrap().unwrap();
    assert_eq!(rotated.nodes, first.nodes);
    assert_eq!(first.nodes.last().unwrap().x, 62.);
}
