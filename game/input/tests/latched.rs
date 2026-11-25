//! A forced release suppresses repeated downs until the physical release.
use exact_game_core::{InputEvent, InputKind, Player, Tick};
use exact_game_input::{Bindings, ConnectionId, Control, Device, Hub, HubFault, RawEvent};

#[derive(Clone, Copy)]
enum Release {
    Rebind,
    Reassign,
    LetGo,
}

fn raw(hub: &mut Hub, name: &str, down: bool, at: u64) -> Vec<InputEvent> {
    hub.raw(
        ConnectionId(1),
        RawEvent::Key {
            code: name.into(),
            down,
        },
        Tick(at),
    )
}

fn check(path: Release, unknown: bool, fault: Option<HubFault>) {
    let mut hub = Hub::new(Bindings::parse("p0 action jump Space\np1 action jump Space").unwrap());
    hub.join(
        ConnectionId(1),
        Device::keyboard("keys"),
        Some(Player(0)),
        Tick(0),
    )
    .unwrap();
    if let Some(fault) = fault {
        hub.inject_fault(fault);
    }
    let key = if unknown { "UnlistedKey" } else { "Space" };
    let control = Control::Key(key.into());
    let press = |player, name: &str, at| InputEvent {
        at: Tick(at),
        player: Player(player),
        kind: InputKind::Pressed(name.into()),
    };
    let first = raw(&mut hub, key, true, 1);
    assert_eq!(
        first,
        if unknown {
            vec![]
        } else {
            vec![press(0, "jump", 1)]
        }
    );
    assert!(hub.down(ConnectionId(1), &control));
    let (released, player, name) = match path {
        Release::Rebind => (
            hub.rebind(Bindings::parse("p0 action fire Space").unwrap(), Tick(2))
                .unwrap(),
            0,
            "fire",
        ),
        Release::Reassign => (
            hub.reassign(ConnectionId(1), Some(Player(1)), Tick(2))
                .unwrap(),
            1,
            "jump",
        ),
        Release::LetGo => {
            hub.let_go(Player(0), "jump");
            (vec![], 0, "jump")
        }
    };
    let expected = if unknown || matches!(path, Release::LetGo) {
        vec![]
    } else {
        vec![InputEvent {
            at: Tick(2),
            player: Player(0),
            kind: InputKind::Released("jump".into()),
        }]
    };
    assert_eq!(released, expected);
    assert!(!hub.down(ConnectionId(1), &control));
    for at in 3..5 {
        assert!(
            raw(&mut hub, key, true, at).is_empty(),
            "latched control pressed again"
        );
        assert!(
            !hub.down(ConnectionId(1), &control),
            "latched unknown key reopened"
        );
        assert!(hub.holding(Tick(at)).is_empty());
    }
    assert!(raw(&mut hub, key, false, 5).is_empty());
    assert!(!hub.down(ConnectionId(1), &control));
    assert_eq!(
        raw(&mut hub, key, true, 6),
        if unknown {
            vec![]
        } else {
            vec![press(player, name, 6)]
        }
    );
    assert!(hub.down(ConnectionId(1), &control));
}

#[test]
fn rebind_latches_until_up() {
    check(Release::Rebind, false, None);
}

#[test]
fn reassign_latches_until_up() {
    check(Release::Reassign, false, None);
}

#[test]
fn let_go_latches_until_up() {
    check(Release::LetGo, false, None);
}

#[test]
fn unknown_key_latches_until_up() {
    check(Release::Reassign, true, None);
}

#[cfg(debug_assertions)]
macro_rules! seed {
    ($name:ident, $path:expr, $unknown:expr) => {
        #[test]
        fn $name() {
            assert!(
                std::panic::catch_unwind(|| check($path, $unknown, Some(HubFault::DropLatch)))
                    .is_err()
            );
        }
    };
}
#[cfg(debug_assertions)]
seed!(seeded_rebind_drops_latch, Release::Rebind, false);
#[cfg(debug_assertions)]
seed!(seeded_reassign_drops_latch, Release::Reassign, false);
#[cfg(debug_assertions)]
seed!(seeded_let_go_drops_latch, Release::LetGo, false);
#[cfg(debug_assertions)]
seed!(seeded_unknown_key_drops_latch, Release::Reassign, true);
