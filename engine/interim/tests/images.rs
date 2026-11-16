use exact_engine_api::*;
use exact_engine_images::Imaged;
use exact_engine_interim::{Interim, Links, DEFAULT_VIEWPORT};
use exact_image_api::*;
use exact_scene_images::{ImageSource, Revision, Snapshot};
struct Fixed;
impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: size,
            height: size,
            baseline: size,
        }
    }
}
fn engine() -> Imaged {
    let source = "component App\n  view\n    column align-items=\"flex-start\"\n      for i in [0,1,2,3,4,5,6,7,8,9,10,11] key=i\n        image `http://localhost/image-${i}` aria-label=`Image ${i}`\n";
    let plan = contract::compile(source).unwrap();
    let mut e = Interim::from_plan(
        &plan.encode(),
        83,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap();
    e.open("/").unwrap();
    Imaged::new(e, 83).unwrap()
}
fn take(e: &mut Imaged, s: &mut Snapshot) -> Option<Revision> {
    let r = e.take_revision().unwrap()?;
    s.apply(&r).unwrap();
    assert_eq!(
        e.acknowledge(Acknowledgement::new(
            r.header.session,
            r.header.revision,
            r.header.generation
        )),
        Verdict::Accepted
    );
    Some(r)
}
fn observations(s: &Snapshot) -> Vec<ImageSize> {
    s.tables()
        .items
        .iter()
        .filter_map(|i| {
            let (_, source) = s.row::<ImageSource>(i.node.node)?;
            Some(ImageSize {
                session: s.header.session,
                revision: s.header.revision,
                node: i.node.node,
                generation: i.node.generation,
                source: source.clone(),
                width: 40.,
                height: 20.,
            })
        })
        .collect()
}
fn acceptance(seed_duplicate: bool) -> Result<(), String> {
    let mut e = engine();
    let mut s = Snapshot::default();
    take(&mut e, &mut s).unwrap();
    let sizes = observations(&s);
    assert_eq!(sizes.len(), 12);
    let before = e.turns(0).len();
    assert_eq!(e.image_sizes(&sizes), Verdict::Accepted);
    if take(&mut e, &mut s).is_none() {
        return Err("natural size did not publish layout".into());
    }
    for i in s
        .tables()
        .items
        .iter()
        .filter(|i| s.row::<ImageSource>(i.node.node).is_some())
    {
        if (i.node.width, i.node.height) != (40., 20.) {
            return Err("natural geometry differs".into());
        }
    }
    if seed_duplicate {
        e.seed_duplicate_size(&observations(&s));
    }
    assert_eq!(e.image_sizes(&observations(&s)), Verdict::Idle);
    if e.turns(0).len() != before + 1 {
        return Err("duplicate dimensions made a second turn".into());
    }
    assert!(take(&mut e, &mut s).is_none());
    Ok(())
}
#[test]
fn natural_size_batches_twelve_and_repeated_dimensions_make_no_turn() {
    acceptance(false).unwrap();
}
#[test]
fn seeded_duplicate_dimensions_turn_is_refused() {
    assert_eq!(
        acceptance(true).unwrap_err(),
        "duplicate dimensions made a second turn"
    );
}
#[test]
fn twelve_independent_arrivals_in_any_order_have_twelve_turns_and_no_echo() {
    for order in [
        vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
        vec![11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
        vec![4, 0, 11, 8, 1, 10, 5, 2, 9, 6, 3, 7],
    ] {
        let mut e = engine();
        let mut s = Snapshot::default();
        take(&mut e, &mut s);
        let before = e.turns(0).len();
        for index in order {
            let report = observations(&s)[index].clone();
            assert_eq!(e.image_sizes(&[report.clone()]), Verdict::Accepted);
            take(&mut e, &mut s).unwrap();
            assert_eq!(e.image_sizes(&[report]), Verdict::Idle);
            assert!(take(&mut e, &mut s).is_none());
        }
        assert_eq!(e.turns(0).len(), before + 12);
    }
}
#[test]
fn stale_source_generation_session_and_invalid_dimensions_do_not_mutate_layout() {
    let mut e = engine();
    let mut s = Snapshot::default();
    take(&mut e, &mut s);
    let report = observations(&s)[0].clone();
    let before = e.turns(0).len();
    for which in 0..5 {
        let mut bad = report.clone();
        match which {
            0 => bad.session += 1,
            1 => bad.generation += 1,
            2 => bad.source += "/old",
            3 => bad.width = f32::NAN,
            _ => bad.revision += 1,
        }
        assert_ne!(e.image_sizes(&[bad]), Verdict::Accepted);
    }
    assert_eq!(e.turns(0).len(), before);
    assert!(take(&mut e, &mut s).is_none());
}

#[test]
fn a_stale_member_does_not_discard_the_other_images_natural_sizes() {
    let mut e = engine();
    let mut s = Snapshot::default();
    take(&mut e, &mut s);
    let mut sizes = observations(&s);
    sizes[0].source.push_str("/stale");
    let before = e.turns(0).len();
    assert_eq!(e.image_sizes(&sizes), Verdict::Accepted);
    take(&mut e, &mut s).unwrap();
    assert_eq!(e.turns(0).len(), before + 1);
    let valid = observations(&s);
    assert_eq!(e.image_sizes(&valid[1..]), Verdict::Idle);
}

#[test]
fn image_companion_keeps_each_visits_route_and_refuses_a_missing_route_seed() {
    use exact_scene::Side;
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/app.contract");
    let plan = contract::compile_path(&path).unwrap();
    let mut base = Interim::from_plan(
        &plan.encode(),
        83,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap();
    base.open("/").unwrap();
    let core = base.walk().unwrap().unwrap();
    let expected: Vec<_> = exact_scene::Entry::of(&core.sides)
        .values()
        .map(|(r, _)| (r.visit, r.route))
        .collect();
    assert!(!expected.is_empty() && expected.iter().all(|(_, route)| *route > 0));
    let mut e = Imaged::new(base, 83).unwrap();
    let revision = e.take_revision().unwrap().unwrap();
    let accepts = |r: &Revision| {
        r.entries
            .iter()
            .map(|r| (r.visit, r.route))
            .collect::<Vec<_>>()
            == expected
    };
    assert!(
        accepts(&revision),
        "the image companion drops retained route identities"
    );
    let mut seed = revision.clone();
    seed.entries[0].route = 0;
    assert!(!accepts(&seed));
}
