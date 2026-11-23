use exact_game_core::*;
use exact_game_input::*;
#[cfg(debug_assertions)]
use std::panic::catch_unwind;

fn key(down: bool) -> RawEvent {
    RawEvent::Key {
        code: "Space".into(),
        down,
    }
}
fn hub(table: &str, seed: Option<HubFault>) -> Hub {
    let mut h = Hub::new(Bindings::parse(table).unwrap());
    for (id, kind) in [
        (0, DeviceKind::Keyboard),
        (1, DeviceKind::Gamepad),
        (2, DeviceKind::Pointer),
        (3, DeviceKind::Pointer),
    ] {
        h.join(
            ConnectionId(id),
            Device::new(kind, "control"),
            Some(Player(0)),
            Tick(0),
        )
        .unwrap();
    }
    if let Some(f) = seed {
        h.inject_fault(f);
    }
    h
}
fn lost_clock(seed: Option<HubFault>) {
    let mut h = hub("p0 action jump Space", seed);
    assert!(h.lost(ConnectionId(99), Tick(5)).is_empty());
    assert_eq!(
        h.raw(ConnectionId(0), key(true), Tick(4))[0].kind,
        InputKind::Pressed("jump".into())
    );
}
#[test]
fn unknown_loss_does_not_move_clock() {
    lost_clock(None);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_unknown_loss_clock_is_refused() {
    assert!(catch_unwind(|| lost_clock(Some(HubFault::RefusalMovesClock))).is_err());
}
fn rebind(seed: Option<HubFault>, axis_first: bool) {
    let tables = ["p0 action move Space", "p0 axis move GamepadLeftX"];
    let mut h = hub(tables[usize::from(axis_first)], seed);
    let axis = RawEvent::GamepadAxis {
        axis: GamepadAxis::LeftX,
        value: 1.0,
    };
    let (id, raw, old_end, next) = if axis_first {
        (1, axis.clone(), InputKind::Axis("move".into(), [0.0; 2]), 0)
    } else {
        (0, key(true), InputKind::Released("move".into()), 1)
    };
    assert_eq!(h.raw(ConnectionId(id), raw, Tick(1)).len(), 1);
    let out = h
        .rebind(Bindings::parse(tables[next]).unwrap(), Tick(2))
        .unwrap();
    assert_eq!(
        out.iter().map(|e| e.kind.clone()).collect::<Vec<_>>(),
        [old_end]
    );
    let (id, raw) = if axis_first {
        (0, key(true))
    } else {
        (1, axis)
    };
    assert_eq!(h.raw(ConnectionId(id), raw, Tick(2)).len(), 1);
}
#[test]
fn rebind_releases_each_old_kind() {
    rebind(None, false);
    rebind(None, true);
}

#[derive(Clone, Copy, Default, Data)]
struct Args {
    paused: bool,
}
#[derive(Clone, Default, Data)]
struct Seen {
    #[data(owned)]
    positions: Vec<i32>,
}
components! { resources: [Seen] }
struct PointerGame;
impl Game for PointerGame {
    type Args = Args;
    fn registration() -> Registration {
        Registration::new().list(list()).pause("paused")
    }
    fn setup(w: &mut World, _: &Args) {
        w.insert_resource(Seen::default());
    }
    fn tick(w: &mut World, i: &Input, _: &Args) {
        w.resource_mut::<Seen>().positions = i
            .player(Player(0))
            .pointers()
            .map(|p| p.position[0])
            .collect();
    }
}
fn pointer(
    h: &mut Hub,
    s: &mut Sim,
    id: u64,
    phase: PointerPhase,
    position: i32,
) -> Vec<InputEvent> {
    let out = h.raw(
        ConnectionId(id),
        RawEvent::Pointer(Pointer {
            position: [position, 0],
            view_size: [64; 2],
            view: 0,
            phase,
            ray: None,
        }),
        s.tick(),
    );
    for e in &out {
        s.input(e.clone()).unwrap();
    }
    out
}
fn contacts(seed: Option<HubFault>, paused: bool, end_owner_first: bool) {
    let mut h = hub("", seed);
    let mut s = Sim::new::<PointerGame>(Args::default(), 0, Identity::default()).unwrap();
    assert_eq!(pointer(&mut h, &mut s, 2, PointerPhase::Down, 10).len(), 1);
    s.step(1);
    if paused {
        s.set_args(Args { paused: true });
    }
    assert!(pointer(&mut h, &mut s, 3, PointerPhase::Down, 20).is_empty());
    if end_owner_first {
        assert_eq!(pointer(&mut h, &mut s, 2, PointerPhase::Up, 11).len(), 1);
    }
    assert!(pointer(&mut h, &mut s, 3, PointerPhase::Move, 21).is_empty());
    assert!(pointer(&mut h, &mut s, 3, PointerPhase::Up, 22).is_empty());
    if !end_owner_first {
        assert_eq!(pointer(&mut h, &mut s, 2, PointerPhase::Up, 11).len(), 1);
    }
    if paused {
        s.set_args(Args { paused: false });
    }
    s.step(1);
    assert_eq!(s.world().resource::<Seen>().positions, [11]);
    assert_eq!(pointer(&mut h, &mut s, 3, PointerPhase::Down, 30).len(), 1);
    s.step(1);
    assert_eq!(s.world().resource::<Seen>().positions, [30]);
}
#[test]
fn one_contact_owns_a_view_until_its_end() {
    for paused in [false, true] {
        for end_owner_first in [false, true] {
            contacts(None, paused, end_owner_first);
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_rebind_kind_is_refused() {
    for axis_first in [false, true] {
        assert!(catch_unwind(|| rebind(Some(HubFault::RebindKeepsKind), axis_first)).is_err());
    }
}
#[cfg(debug_assertions)]
#[test]
fn seeded_shared_contact_is_refused() {
    assert!(catch_unwind(|| contacts(Some(HubFault::ShareContact), true, false)).is_err());
}

#[test]
fn lifecycle_ends_the_owned_pointer_without_adopting_competitors() {
    for operation in 0..3 {
        let mut h = hub("", None);
        let mut s = Sim::new::<PointerGame>(Args::default(), 0, Identity::default()).unwrap();
        pointer(&mut h, &mut s, 2, PointerPhase::Down, 10);
        assert!(pointer(&mut h, &mut s, 3, PointerPhase::Down, 20).is_empty());
        let end = match operation {
            0 => h.lost(ConnectionId(2), Tick(0)),
            1 => h.leave(ConnectionId(2), Tick(0)).unwrap(),
            _ => h
                .reassign(ConnectionId(2), Some(Player(1)), Tick(0))
                .unwrap(),
        };
        assert_eq!(end.len(), 1);
        assert!(matches!(
            end[0].kind,
            InputKind::Pointer(Pointer {
                phase: PointerPhase::Cancel,
                ..
            })
        ));
        assert_eq!(end[0].player, Player(0));
        assert!(pointer(&mut h, &mut s, 3, PointerPhase::Move, 21).is_empty());
        assert!(pointer(&mut h, &mut s, 3, PointerPhase::Cancel, 22).is_empty());
        assert_eq!(pointer(&mut h, &mut s, 3, PointerPhase::Down, 30).len(), 1);
    }
}
