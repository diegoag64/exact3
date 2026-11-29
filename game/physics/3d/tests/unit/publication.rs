//! The traces re-pinned when an impact became a strike (LLP 1188 D7) changed
//! by publication alone: with every swept response published again, as the
//! earlier rule did, each gives the pin it had before the rule. A changed
//! pose, velocity or other saved row would change these digests too.
#[path = "../architecture/added_shapes.rs"]
mod added_shapes;
#[path = "../common/mod.rs"]
mod common;
#[path = "../architecture/swept.rs"]
mod swept;
#[path = "../../../core/tests/shared/trace_query.rs"]
mod trace_query;
use exact_game_core::World;

fn every_response(w: &mut World) {
    w.capability_mut::<crate::Physics3D>().state.2.ccd.fault =
        crate::support_tests::SupportFault::EveryResponse;
}

#[test]
#[ignore = "hourly: the pinned traces under the earlier publication"]
fn the_repinned_traces_differ_from_their_earlier_pins_by_publication_alone() {
    let digests = [
        swept::digest_armed(every_response),
        added_shapes::prism_armed(every_response),
        added_shapes::point_hull_armed(every_response),
    ];
    println!("earlier publication: {digests:#018x?}");
    assert_eq!(
        digests,
        [0x553f736c517d6519, 0xb62f0c3a8515ad25, 0x9fff35a0c3c4f02a]
    );
}

/// The earlier saves, loaded and stepped twenty ticks: a digest of every
/// body's pose and velocity bits after each tick, with the support-plane cap
/// on a clipped pair and with the cap off.
fn earlier_motion(cap: bool) -> [u64; 4] {
    use exact_game_core::{Game, Input, Registration, Sim, Transform};
    struct Observed;
    impl Game for Observed {
        type Args = ();
        fn registration() -> Registration {
            crate::register(Registration::new())
        }
        fn setup(w: &mut World, _: &()) {
            crate::initialize(w, Some(common::limits()));
        }
        fn tick(w: &mut World, _: &Input, _: &()) {
            let _ = crate::step(w);
        }
    }
    let saves = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/main-saves");
    [
        "generated-119",
        "generated-122",
        "generated-147",
        "generated-408",
    ]
    .map(|name| {
        let text = std::fs::read_to_string(saves.join(format!("{name}.save.hex"))).unwrap();
        let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
        let bytes: Vec<u8> = digits
            .chunks(2)
            .map(|d| u8::from_str_radix(std::str::from_utf8(d).unwrap(), 16).unwrap())
            .collect();
        let mut sim = Sim::load::<Observed>(&bytes).unwrap();
        sim.edit(|w| {
            w.capability_mut::<crate::Physics3D>()
                .state
                .2
                .ccd
                .geometry
                .clipped_gap_seed = !cap
        });
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for _ in 0..20 {
            sim.step(1);
            let w = sim.world();
            let mut rows: Vec<_> = w
                .query::<(&Transform, &crate::Velocity3D)>()
                .iter()
                .map(|(e, (t, v))| {
                    let (p, q) = (t.0.translation, t.0.rotation);
                    let mut row = vec![p.x, p.y, p.z, q.x, q.y, q.z, q.w];
                    row.extend(v.linear.iter().chain(&v.angular));
                    (e.index, row)
                })
                .collect();
            rows.sort_by_key(|r| r.0);
            for x in rows.iter().flat_map(|r| &r.1) {
                h = (h ^ u64::from(x.to_bits())).wrapping_mul(0x0100_0000_01b3);
            }
        }
        h
    })
}

/// The earlier saves move as they do on the earlier sweep, which charged the
/// whole spin and capped only hull pairs: with the cap on a box's or a
/// capsule's clipped gap and with it off, all four give the earlier sweep's
/// digests (read from it).
#[test]
fn earlier_saves_move_as_before() {
    let earlier = [
        0x489f_62b4_6c60_36d1,
        0xcf1c_3127_3253_84a0,
        0x3846_8184_9dfe_1bab,
        0x7794_5ea1_fd53_864e,
    ];
    let (capped, uncapped) = (earlier_motion(true), earlier_motion(false));
    println!("earlier saves' motion: capped {capped:#018x?}, uncapped {uncapped:#018x?}");
    assert_eq!(uncapped, earlier);
    assert_eq!(capped, earlier);
}
