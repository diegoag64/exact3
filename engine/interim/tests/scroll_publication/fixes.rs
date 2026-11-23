use super::*;

fn scroll(engine: &mut Imaged, node: Node, motion: ScrollMotion) -> Verdict {
    send(
        engine,
        Event::Scroll {
            node,
            motion,
            position: None,
        },
    )
}

fn position(engine: &Imaged) -> ScrollPosition {
    let turns = engine.turns(0);
    let Cause::Event(Event::Scroll {
        position: Some(position),
        ..
    }) = &turns.last().unwrap().cause
    else {
        panic!("an accepted scroll records its position");
    };
    *position
}

#[test]
fn a_refused_edge_keeps_the_last_committed_scroll_window() {
    let mut engine = image_fixture(
        "component App
  state armed = true
  state count = 200
  action end
    if armed
      count = count / (count - count)
  action disarm
    armed = false
  view
    column
      button press=disarm testId=\"disarm\"
        text \"Disarm\"
      list virtualized=true height=160 width=320 estimated-item-height=40 reach-margin=\"0px\" reachend=end testId=\"list\"
        for i in range(count) key=i
          text `${i}` height=40
",
    );
    let list = node(&mut engine, "list");
    let window = |engine: &Imaged| {
        engine
            .image_read(|k, _, _| k.node(list).unwrap().children())
            .unwrap()
    };
    assert_eq!(
        scroll(&mut engine, list, ScrollMotion::Start),
        Verdict::Accepted
    );
    assert_eq!(position(&engine).offset, 0.);
    let start = window(&engine);

    assert_eq!(
        scroll(&mut engine, list, ScrollMotion::End),
        Verdict::CommitRefused
    );
    let end = window(&engine);
    assert_ne!(start, end, "the window committed before the action refused");
    let disarm = node(&mut engine, "disarm");
    assert_eq!(
        send(&mut engine, Event::Press { node: disarm }),
        Verdict::Accepted
    );
    assert_eq!(window(&engine), end);

    assert_eq!(
        scroll(&mut engine, list, ScrollMotion::By(0.)),
        Verdict::Accepted
    );
    let settled = position(&engine);
    assert_eq!(settled.offset, settled.maximum);
    assert!(settled.offset > 0.);
    assert_eq!(window(&engine), end);
}

fn acknowledge(engine: &mut Imaged, header: scene::Header) {
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(
            header.session,
            header.revision,
            header.generation
        )),
        Verdict::Accepted
    );
}

fn take(engine: &mut Imaged, access: Option<scene::Access>) -> Option<scene::Revision> {
    engine
        .scene
        .take_with_access(&mut engine.engine, access)
        .unwrap()
}

#[test]
fn reader_selection_waits_for_the_revision_in_flight() {
    let reader = Some(scene::access::read as scene::Access);
    for (first, wanted) in [(None, reader), (reader, None)] {
        for duplicate in [false, true] {
            let (mut engine, list) = certified_list();
            let mark = node(&mut engine, "mark");
            assert_eq!(
                send(&mut engine, Event::Press { node: mark }),
                Verdict::Accepted
            );
            publish::<true>(&mut engine, first);
            let old = engine.scene.producer.snapshot().header;
            assert_eq!(report::<true>(&mut engine, list, 481.), Verdict::Accepted);
            let in_flight = take(&mut engine, first).unwrap().header;
            let held = engine.scene.producer.snapshot().header;
            assert!(in_flight.revision > old.revision);
            if duplicate {
                acknowledge(&mut engine, old);
            }
            assert!(take(&mut engine, wanted).is_none());
            assert_eq!(engine.scene.producer.snapshot().header, held);
            assert_eq!(
                engine
                    .scene
                    .producer
                    .snapshot()
                    .row::<scene::Authored>(mark)
                    .is_some(),
                first.is_some()
            );
            acknowledge(&mut engine, in_flight);
            let next = take(&mut engine, wanted).expect("the reader change is still owed");
            assert_eq!(next.header.base, in_flight.revision);
            assert_eq!(
                engine
                    .scene
                    .producer
                    .snapshot()
                    .row::<scene::Authored>(mark)
                    .is_some(),
                wanted.is_some()
            );
            assert_eq!(
                engine.scene.producer.snapshot().tables(),
                cold_tables(&engine, wanted)
            );
            acknowledge(&mut engine, next.header);
            assert!(take(&mut engine, wanted).is_none());
        }
    }
}

#[test]
fn selecting_then_clearing_a_reader_in_flight_owes_no_row() {
    let mut engine = fixture(20, false);
    let mark = node(&mut engine, "mark");
    assert_eq!(
        send(&mut engine, Event::Press { node: mark }),
        Verdict::Accepted
    );
    let first = take(&mut engine, None).unwrap().header;
    assert!(take(&mut engine, Some(scene::access::read)).is_none());
    assert!(take(&mut engine, None).is_none());
    acknowledge(&mut engine, first);
    assert!(take(&mut engine, None).is_none());
    assert_eq!(
        engine.scene.producer.snapshot().tables(),
        cold_tables(&engine, None)
    );
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
fn quiet_takes_reuse_native_preparation_after_an_ordinary_turn() {
    for rows in [20, 200] {
        let (mut engine, _) = certify(fixture(rows, false));
        let mark = node(&mut engine, "mark");
        assert_eq!(
            send(&mut engine, Event::Press { node: mark }),
            Verdict::Accepted
        );
        engine.take_scroll_work();
        let start = Instant::now();
        assert!(take(&mut engine, None).is_none());
        let first = engine.take_scroll_work()[4];
        assert!(take(&mut engine, None).is_none());
        let second = engine.take_scroll_work()[4];
        println!(
            "{rows} rows | {first}, {second} native preparations | {} µs",
            start.elapsed().as_micros()
        );
        assert_eq!([first, second], [1, 0]);
        assert_eq!(
            engine.scene.producer.snapshot().tables(),
            cold_tables(&engine, None)
        );
    }
}

#[test]
#[ignore = "awaits receipt coverage scoped to the kernel allocation namespace"]
fn a_replaced_kernel_publishes_its_different_rows() {
    let (mut held, list) = certified_list();
    let (replacement, other_list) = certify(fixture_with_lists(20, false, false, "More"));
    assert_eq!(list, other_list);
    held.engine = replacement.engine;
    assert_eq!(report::<true>(&mut held, list, 203.), Verdict::Dropped);
    let cold = cold_tables(&held, None);
    assert_ne!(held.scene.producer.snapshot().tables(), cold);
    publish::<true>(&mut held, None).expect("equal counters do not cover the replacement rows");
    assert_eq!(held.scene.producer.snapshot().tables(), cold);
}

fn natural_size_fixture() -> (Imaged, Node, ImageSize) {
    let mut engine = image_fixture(
        "component App
  view
    scroll width=320 height=120 testId=\"scroll\"
      column
        view height=200
        image \"https://image.example/tall\" width=40
",
    );
    assert!(publish::<true>(&mut engine, None).is_some());
    let scroller = node(&mut engine, "scroll");
    assert_eq!(
        scroll(&mut engine, scroller, ScrollMotion::Offset(50.)),
        Verdict::Accepted
    );
    assert_eq!(position(&engine).offset, 50.);
    let shown = engine.scene.producer.snapshot();
    let (node, source) = shown
        .tables()
        .items
        .iter()
        .find_map(|item| {
            shown
                .row::<scene::ImageSource>(item.node.node)
                .map(|(_, source)| (item.node, source.clone()))
        })
        .unwrap();
    let size = ImageSize {
        session: SESSION,
        revision: shown.header.revision,
        node: node.node,
        generation: node.generation,
        source,
        width: 40.,
        height: 400.,
    };
    (engine, scroller, size)
}

pub(super) fn natural_size_scroll<const STAMP: bool, const STALE: bool>(
) -> (ScrollPosition, Vec<u8>) {
    let (mut reference, view, size) = natural_size_fixture();
    let old = position(&reference).maximum;
    assert_eq!(reference.image_sizes(&[size]), Verdict::Accepted);
    let maximum = reference
        .image_scene(|kernel, _| {
            let scroller = kernel.node(view).unwrap();
            let (_, top, _, bottom) = kernel.resolved_border(scroller.key).unwrap();
            f64::from(scroller.content.1 - (scroller.frame.height - top - bottom)).max(0.)
        })
        .unwrap();
    assert!(maximum > old, "the natural size changes the scroll extent");

    let (mut engine, view, size) = natural_size_fixture();
    let advance = |engine: &mut Imaged| {
        assert_eq!(
            scroll(engine, view, ScrollMotion::By(maximum)),
            Verdict::Accepted
        );
        position(engine)
    };
    let actual = if STALE {
        let actual = advance(&mut engine);
        assert_eq!(engine.image_sizes(&[size]), Verdict::Accepted);
        actual
    } else {
        assert_eq!(engine.image_sizes(&[size]), Verdict::Accepted);
        advance(&mut engine)
    };
    assert_eq!(
        actual,
        ScrollPosition {
            offset: maximum,
            maximum
        },
        "clamp uses the new natural geometry"
    );
    let revision = publish::<STAMP>(&mut engine, None).unwrap();
    assert_eq!(
        engine.scene.producer.snapshot().tables(),
        cold_tables(&engine, None)
    );
    (actual, serde_json::to_vec(&revision).unwrap())
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "clamp uses the new natural geometry")]
fn old_geometry_fails_the_natural_size_clamp_check() {
    natural_size_scroll::<true, true>();
}
