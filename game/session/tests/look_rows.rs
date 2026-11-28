//! Session rows are read only by presentation, across changes of world.
use exact_game_core::*;
use exact_game_core::{data::Named, math::Pose};
use exact_game_session::{Origin, Session};

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Daylight {
    sun: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Body;
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Shown(f32);
components! { saved: [Body], looks: [Shown], }
authored! { Authored { params: [], tables: [], looks: [Daylight => &["clear", "night"]] } }

struct Picture;
impl Game for Picture {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn(Body);
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Body>(w, |_, _, out| {
            let row = out.look_row::<Daylight>("clear");
            out.look(Shown(row.sun));
        });
        p.global(|out| {
            let row = out.look_row::<Daylight>("night");
            out.instance("fill").look(Shown(row.sun));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        let row = v.look_row::<Daylight>("clear");
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(row.sun)));
    }
}

fn rows(sun: f32) -> LookRows {
    let mut rows = LookRows::default();
    rows.set("clear", Daylight { sun });
    rows.set("night", Daylight { sun: 0.25 });
    rows
}

fn picture(s: &Session, expected: f32) {
    let sim = s.sim().unwrap();
    let e = sim.world().query::<&Body>().iter().next().unwrap().0;
    assert_eq!(sim.looks().get::<Shown>(e), Some(&Shown(expected)));
    assert_eq!(
        sim.looks().instances::<Shown>().next().unwrap().1,
        &Shown(0.25)
    );
    assert_eq!(
        s.view(ViewId(0)).unwrap().camera().unwrap().0.lens,
        Lens::orthographic(expected)
    );
}

fn exercise(seed: bool) {
    let mut s = Session::new(1, 1);
    s.install_look_rows(rows(3.4)).unwrap();
    s.make(|| {
        Ok(Origin::of::<Picture>(
            Identity::default(),
            data::encode(&()),
            1,
            |_| {},
        ))
    })
    .unwrap();
    s.attach(ViewId(0), [64.0, 48.0], 1.0).unwrap();
    picture(&s, 3.4);
    let hash = s.hash().unwrap();
    let save = s.save().unwrap();
    s.hold().unwrap();
    s.install_look_rows(rows(if seed { 3.4 } else { 5.0 }))
        .unwrap();
    picture(&s, 5.0);
    assert_eq!(s.next_tick(), Some(Tick(0)));
    assert!(!s.sim().unwrap().input_waits());
    assert_eq!(s.hash().unwrap(), hash);
    assert_eq!(s.save().unwrap(), save);
    s.advance(2).unwrap();
    s.rewind().unwrap();
    picture(&s, 5.0);
    s.load(&save).unwrap();
    picture(&s, 5.0);
    assert_eq!(s.hash().unwrap(), hash);
}

#[test]
fn session_rows_reach_both_readers_and_survive_world_replacement() {
    exercise(false);
}

#[test]
#[cfg(debug_assertions)]
fn seeded_install_keeps_old_values_is_refused() {
    assert!(std::panic::catch_unwind(|| exercise(true)).is_err());
}

fn capsule(seed: bool) {
    fn opened() -> Session {
        let mut s = Session::new(1, 1);
        s.install_look_rows(rows(1.0)).unwrap();
        s.make(|| {
            Ok(Origin::of::<Picture>(
                Identity::default(),
                data::encode(&()),
                1,
                |_| {},
            ))
        })
        .unwrap();
        s
    }
    let (mut a, mut b) = (opened(), opened());
    let mut ra = exact_game_replay::Recorder::start(a.sim().unwrap(), 1).unwrap();
    let mut rb = exact_game_replay::Recorder::start(b.sim().unwrap(), 1).unwrap();
    for i in 0..8 {
        a.install_look_rows(rows(2.0 + i as f32)).unwrap();
        if seed {
            a.input(InputEvent {
                at: a.next_tick().unwrap(),
                player: Player(0),
                kind: InputKind::Pressed("look-edit".into()),
            })
            .unwrap();
        }
        a.advance(1).unwrap();
        b.advance(1).unwrap();
        ra.observe(a.sim().unwrap()).unwrap();
        rb.observe(b.sim().unwrap()).unwrap();
        assert_eq!(a.hash().unwrap(), b.hash().unwrap());
        assert_eq!(a.save().unwrap(), b.save().unwrap());
    }
    assert_eq!(ra.finish().unwrap().encode(), rb.finish().unwrap().encode());
}
#[test]
fn installs_leave_the_capsule_byte_for_byte_unchanged() {
    capsule(false);
}
#[test]
#[cfg(debug_assertions)]
fn seeded_install_as_input_is_refused() {
    assert!(std::panic::catch_unwind(|| capsule(true)).is_err());
}

#[derive(Clone, Copy, Default, Data)]
struct PausedArgs {
    paused: bool,
}
struct Paused;
impl Game for Paused {
    type Args = PausedArgs;
    fn registration() -> Registration {
        Picture::registration().pause("paused")
    }
    fn setup(w: &mut World, _: &PausedArgs) {
        Picture::setup(w, &());
    }
    fn tick(_: &mut World, _: &Input, _: &PausedArgs) {
        panic!("paused tick ran");
    }
    fn present(w: &Read, p: &mut Present, s: &Settings) {
        Picture::present(w, p, s);
    }
    fn view(w: &Read, v: &mut ViewTick) {
        Picture::view(w, v);
    }
}
#[test]
fn a_paused_world_presents_a_part_without_a_tick() {
    let mut s = Session::new(1, 1);
    s.install_look_rows(rows(1.0)).unwrap();
    s.make(|| {
        Ok(Origin::of::<Paused>(
            Identity::default(),
            data::encode(&PausedArgs { paused: true }),
            1,
            |_| {},
        ))
    })
    .unwrap();
    s.attach(ViewId(0), [64.0, 48.0], 1.0).unwrap();
    let mut rows = [("clear", 7.0), ("night", 0.25)]
        .map(|(key, sun)| LookBytes {
            row: data::fnv1a(Daylight::NAME.as_bytes()),
            key: data::fnv1a(key.as_bytes()),
            bytes: data::encode(&Daylight { sun }),
            spelling: key.into(),
        })
        .to_vec();
    rows.sort_by_key(|r| (r.row, r.key));
    let mut part = HostPart {
        description: 17,
        checksum: 0,
        rows,
    };
    let mut hash = data::Hasher::new();
    hash.bytes(&part.description.to_le_bytes());
    hash.bytes(&data::encode(&part.rows));
    part.checksum = hash.finish();
    let part = LookPart::decode(&data::encode(&part)).unwrap();
    s.install_look_part::<Authored>(17, &part).unwrap();
    picture(&s, 7.0);
    s.advance(8).unwrap();
    assert_eq!(s.next_tick(), Some(Tick(0)));
    assert!(s.install_look_part::<Authored>(18, &part).is_err());
    picture(&s, 7.0);
}

#[derive(Clone, Data)]
struct HostPart {
    description: u64,
    checksum: u64,
    #[data(owned)]
    rows: Vec<LookBytes>,
}
#[derive(Clone, Data)]
struct LookBytes {
    row: u64,
    key: u64,
    #[data(owned)]
    bytes: Vec<u8>,
    #[data(owned)]
    spelling: String,
}

#[test]
fn an_undeclared_read_returns_its_typed_refusal_and_leaves_the_session_poisoned() {
    struct Unlisted;
    impl Game for Unlisted {
        type Args = ();
        fn registration() -> Registration {
            Picture::registration()
        }
        fn setup(w: &mut World, _: &()) {
            Picture::setup(w, &());
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn present(read: &Read, p: &mut Present, _: &Settings) {
            p.global(|out| {
                let key = if read.tick().0 == 0 {
                    "clear"
                } else {
                    "written"
                };
                let row = out.look_row::<Daylight>(key);
                out.instance("light").look(Shown(row.sun));
            });
        }
    }
    let mut session = Session::new(1, 1);
    let mut rows = rows(3.4);
    rows.set("written", Daylight { sun: 7.0 });
    session.install_look_rows(rows).unwrap();
    session
        .make(|| {
            Ok(Origin::of::<Unlisted>(
                Identity::default(),
                data::encode(&()),
                1,
                |_| {},
            ))
        })
        .unwrap();
    session.attach(ViewId(0), [64.0, 48.0], 1.0).unwrap();
    let refusal = session.advance(1).unwrap_err();
    assert_eq!(refusal.code, "E0751");
    assert_eq!(refusal.sentence, "look row `Daylight` key `written` is unavailable or undeclared; add it to `looks: [Daylight => KEYS]` and bake its `looks of Daylight` text");
    assert!(session.poisoned());
    assert!(session.healthy().is_err());
    assert!(session.advance(0).is_err());
}
