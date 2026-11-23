//! Acceptance checks 1, 2, 3, 4 and 7 for `exact-game-input`:
//! multi-player routing and swaps, lost connections, bindings validation and
//! round-trip, axis shaping and quantization, and save cleanliness
//! (LLP 1183.000 F5).

use exact_game_core::*;
use exact_game_data::{Reader, Shape};
use exact_game_input::*;

type Check = Result<(), String>;

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

#[track_caller]
fn refused(check: Check, why: &str) {
    let found = check.expect_err("the check passed a seeded failure");
    assert!(
        found.contains(why),
        "refused, but not because {why:?}: {found}"
    );
}

// Small two-player game used to drive `Sim` with events from `Hub`.

#[derive(Clone, Debug, Default, PartialEq, Eq, Data)]
struct LoggedEvent {
    tick: u64,
    player: u8,
    #[data(owned)]
    action: String,
    kind: u8, // 1 = pressed, 2 = released
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Data)]
struct HeldEntry {
    player: u8,
    #[data(owned)]
    action: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Data)]
struct ActionLog {
    #[data(owned)]
    events: Vec<LoggedEvent>,
    #[data(owned)]
    held_at_end: Vec<HeldEntry>,
}

components! { resources: [ActionLog] }

struct Arena;

impl Game for Arena {
    type Args = ();

    fn registration() -> Registration {
        Registration::new().list(list())
    }

    fn setup(w: &mut World, _: &()) {
        w.insert_resource(ActionLog::default());
    }

    fn tick(w: &mut World, input: &Input, _: &()) {
        let now = w.tick().0;
        let mut log = w.resource_mut::<ActionLog>();
        log.held_at_end.clear();
        for p in 0u8..2 {
            let pi = input.player(Player(p));
            for action in ["jump", "fire", "dash", "act", "act2"] {
                if pi.pressed(action) {
                    log.events.push(LoggedEvent {
                        tick: now,
                        player: p,
                        action: action.into(),
                        kind: 1,
                    });
                }
                if pi.released(action) {
                    log.events.push(LoggedEvent {
                        tick: now,
                        player: p,
                        action: action.into(),
                        kind: 2,
                    });
                }
                if pi.held(action) {
                    log.held_at_end.push(HeldEntry {
                        player: p,
                        action: action.into(),
                    });
                }
            }
        }
    }
}

fn two_player_bindings() -> Bindings {
    let text = "\
        p0 action jump Space\n\
        p0 action jump GamepadSouth\n\
        p0 action fire KeyF\n\
        p0 action fire GamepadR1\n\
        p0 action fire MouseLeft\n\
        p0 action dash ShiftLeft\n\
        p0 action dash GamepadEast\n\
        p0 composite move KeyW KeyS KeyA KeyD\n\
        p0 axis move GamepadLeftStick dead_zone=0.2 scale=1\n\
        p1 action jump Space\n\
        p1 action jump GamepadSouth\n\
        p1 action fire KeyF\n\
        p1 action fire GamepadR1\n\
        p1 action dash ShiftLeft\n\
        p1 action dash GamepadEast\n\
        p1 composite move KeyW KeyS KeyA KeyD\n\
        p1 axis move GamepadLeftStick dead_zone=0.2 scale=1\n";
    Bindings::parse(text).expect("valid two-player bindings")
}

// Check 1: Two players, one keyboard and one pad, with swap at a stated tick.

fn check_two_players_and_swap(fault: Option<HubFault>) -> Check {
    let mut hub = Hub::new(two_player_bindings());
    if let Some(f) = fault {
        hub.inject_fault(f);
    }
    let kb = ConnectionId(101);
    let pad = ConnectionId(202);
    hub.join(kb, Device::keyboard("kb-main"), Some(Player(0)), Tick(0))
        .map_err(|e| e.to_string())?;
    hub.join(pad, Device::gamepad("pad-main"), Some(Player(1)), Tick(0))
        .map_err(|e| e.to_string())?;

    // Prompt reflects each player's assigned device kind.
    ensure!(
        hub.prompt(Player(0), "jump")
            == Some(Prompt {
                kind: DeviceKind::Keyboard,
                control: "Space".into(),
            }),
        "player 0 prompt should be Keyboard Space, got {:?}",
        hub.prompt(Player(0), "jump")
    );
    ensure!(
        hub.prompt(Player(1), "jump")
            == Some(Prompt {
                kind: DeviceKind::Gamepad,
                control: "GamepadSouth".into(),
            }),
        "player 1 prompt should be Gamepad GamepadSouth, got {:?}",
        hub.prompt(Player(1), "jump")
    );

    let mut script = Vec::new();
    // Tick 2: kb presses jump (p0), pad presses fire (p1).
    let ev_kb = hub.raw(
        kb,
        RawEvent::Key {
            code: "Space".into(),
            down: true,
        },
        Tick(2),
    );
    ensure!(
        ev_kb.len() == 1
            && ev_kb[0]
                == InputEvent {
                    at: Tick(2),
                    player: Player(0),
                    kind: InputKind::Pressed("jump".into()),
                },
        "keyboard press leaked or misrouted: {ev_kb:?}"
    );
    script.extend(ev_kb);

    let ev_pad = hub.raw(
        pad,
        RawEvent::GamepadButton {
            button: GamepadButton::R1,
            down: true,
        },
        Tick(3),
    );
    ensure!(
        ev_pad.len() == 1
            && ev_pad[0]
                == InputEvent {
                    at: Tick(3),
                    player: Player(1),
                    kind: InputKind::Pressed("fire".into()),
                },
        "pad press leaked or misrouted: {ev_pad:?}"
    );
    script.extend(ev_pad);

    // Tick 10: swap connections while both actions are held.
    let swap_kb = hub
        .reassign(kb, Some(Player(1)), Tick(10))
        .map_err(|e| e.to_string())?;
    let swap_pad = hub
        .reassign(pad, Some(Player(0)), Tick(10))
        .map_err(|e| e.to_string())?;
    ensure!(
        swap_kb
            == [InputEvent {
                at: Tick(10),
                player: Player(0),
                kind: InputKind::Released("jump".into()),
            }],
        "swapping keyboard did not release player 0's held action at tick 10: {swap_kb:?}"
    );
    ensure!(
        swap_pad
            == [InputEvent {
                at: Tick(10),
                player: Player(1),
                kind: InputKind::Released("fire".into()),
            }],
        "swapping pad did not release player 1's held action at tick 10: {swap_pad:?}"
    );
    script.extend(swap_kb);
    script.extend(swap_pad);

    // Prompts swap with connections.
    ensure!(
        hub.prompt(Player(0), "jump")
            == Some(Prompt {
                kind: DeviceKind::Gamepad,
                control: "GamepadSouth".into(),
            }),
        "after swap, player 0 prompt did not switch to Gamepad"
    );
    ensure!(
        hub.prompt(Player(1), "jump")
            == Some(Prompt {
                kind: DeviceKind::Keyboard,
                control: "Space".into(),
            }),
        "after swap, player 1 prompt did not switch to Keyboard"
    );

    // Release previously latched physical keys, then press fresh actions on swapped players.
    script.extend(hub.raw(
        kb,
        RawEvent::Key {
            code: "Space".into(),
            down: false,
        },
        Tick(11),
    ));
    script.extend(hub.raw(
        pad,
        RawEvent::GamepadButton {
            button: GamepadButton::R1,
            down: false,
        },
        Tick(11),
    ));
    let after_kb = hub.raw(
        kb,
        RawEvent::Key {
            code: "ShiftLeft".into(),
            down: true,
        },
        Tick(12),
    );
    ensure!(
        after_kb
            == [InputEvent {
                at: Tick(12),
                player: Player(1),
                kind: InputKind::Pressed("dash".into()),
            }],
        "after swap, keyboard did not route to player 1: {after_kb:?}"
    );
    script.extend(after_kb);

    let after_pad = hub.raw(
        pad,
        RawEvent::GamepadButton {
            button: GamepadButton::South,
            down: true,
        },
        Tick(13),
    );
    ensure!(
        after_pad
            == [InputEvent {
                at: Tick(13),
                player: Player(0),
                kind: InputKind::Pressed("jump".into()),
            }],
        "after swap, pad did not route to player 0: {after_pad:?}"
    );
    script.extend(after_pad);

    // Drive a real Sim with the script and confirm isolation and swap timing.
    let mut sim = Sim::new::<Arena>((), 1, Identity::default()).map_err(|e| e.to_string())?;
    for ev in script {
        sim.input(ev).map_err(|e| e.to_string())?;
    }
    sim.step(15);
    let log = sim.world().resource::<ActionLog>();
    let expected: Vec<LoggedEvent> = [
        (2, 0, "jump", 1),
        (3, 1, "fire", 1),
        (10, 0, "jump", 2),
        (10, 1, "fire", 2),
        (12, 1, "dash", 1),
        (13, 0, "jump", 1),
    ]
    .into_iter()
    .map(|(tick, player, action, kind)| LoggedEvent {
        tick,
        player,
        action: action.into(),
        kind,
    })
    .collect();
    ensure!(
        log.events == expected,
        "sim saw wrong player events: {:?} vs {:?}",
        log.events,
        expected
    );

    Ok(())
}

#[test]
fn two_players_receive_only_their_own_actions_and_swap_releases_held() {
    check_two_players_and_swap(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_hub_leaking_press_to_other_player_is_refused() {
    refused(
        check_two_players_and_swap(Some(HubFault::LeakToOtherPlayer)),
        "leaked or misrouted",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_swap_not_releasing_held_is_refused() {
    refused(
        check_two_players_and_swap(Some(HubFault::SwapKeepsHeld)),
        "did not release",
    );
}

// Check 2: A lost connection releases every action it held, once.

fn check_lost_connection(fault: Option<HubFault>) -> Check {
    let mut bindings = Bindings::new();
    bindings
        .bind_action(Player(0), "jump", "Space")
        .map_err(|e| e.to_string())?;
    bindings
        .bind_action(Player(0), "fire", "KeyF")
        .map_err(|e| e.to_string())?;
    bindings
        .bind_action(Player(0), "fire", "KeyJ")
        .map_err(|e| e.to_string())?;
    bindings
        .bind_action(Player(0), "dash", "ShiftLeft")
        .map_err(|e| e.to_string())?;
    bindings
        .bind_composite(
            Player(0),
            "move",
            ["KeyW", "KeyS", "KeyA", "KeyD"],
            AxisConfig::default(),
        )
        .map_err(|e| e.to_string())?;

    let mut hub = Hub::new(bindings);
    if let Some(f) = fault {
        hub.inject_fault(f);
    }
    let kb = ConnectionId(7);
    hub.join(kb, Device::keyboard("kb"), Some(Player(0)), Tick(0))
        .map_err(|e| e.to_string())?;

    let mut all = Vec::new();
    for code in ["Space", "KeyF", "KeyJ", "ShiftLeft", "KeyD"] {
        all.extend(hub.raw(
            kb,
            RawEvent::Key {
                code: code.into(),
                down: true,
            },
            Tick(1),
        ));
    }

    let released = hub.lost(kb, Tick(5));
    let mut released_actions: Vec<&str> = released
        .iter()
        .filter_map(|e| match &e.kind {
            InputKind::Released(a) if e.at == Tick(5) && e.player == Player(0) => Some(a.as_str()),
            _ => None,
        })
        .collect();
    released_actions.sort();
    ensure!(
        released_actions == ["dash", "fire", "jump"],
        "lost connection did not release every held action once: {released_actions:?}"
    );
    let zeroed_move = released.iter().any(|e| {
        e.at == Tick(5)
            && e.player == Player(0)
            && e.kind == InputKind::Axis("move".into(), [0.0, 0.0])
    });
    ensure!(zeroed_move, "lost connection did not zero its held axis");

    // Calling `lost` a second time must emit nothing.
    let second = hub.lost(kb, Tick(6));
    ensure!(
        second.is_empty(),
        "second lost call emitted events: {second:?}"
    );

    all.extend(released);
    let mut sim = Sim::new::<Arena>((), 2, Identity::default()).map_err(|e| e.to_string())?;
    for ev in all {
        sim.input(ev).map_err(|e| e.to_string())?;
    }
    sim.step(7);
    ensure!(
        sim.world().resource::<ActionLog>().held_at_end.is_empty(),
        "actions remained held after connection was lost"
    );
    Ok(())
}

#[test]
fn lost_connection_releases_every_held_action_once() {
    check_lost_connection(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_lost_dropping_releases_is_refused() {
    refused(
        check_lost_connection(Some(HubFault::LostDropsReleases)),
        "did not release every held action once",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_lost_double_releasing_is_refused() {
    refused(
        check_lost_connection(Some(HubFault::LostDoubleRelease)),
        "did not release every held action once",
    );
}

// Check 3: Bindings validation, text round-trip, and rebind not in world hash.

fn check_bindings(fault: Option<BindingsFault>) -> Check {
    let parse = |text: &str| match fault {
        Some(f) => Bindings::parse_seeded(text, f),
        None => Bindings::parse(text),
    };

    // Unknown controls refused by name.
    for (line, bad) in [
        ("p0 action jump KeyBanana", "KeyBanana"),
        ("p0 action jump GamepadTurbo", "GamepadTurbo"),
        ("p0 axis move GamepadWheel", "GamepadWheel"),
        ("p0 action fire MouseFoot", "MouseFoot"),
    ] {
        let err = parse(line).err();
        ensure!(
            err.as_ref().is_some_and(|e| e.to_string().contains(bad)),
            "unknown control `{bad}` was not refused by name: {err:?}"
        );
    }

    // Ambiguous pairs refused naming both.
    let dup_action = parse("p0 action jump Space\np0 action shoot Space\n").err();
    ensure!(
        dup_action.as_ref().is_some_and(|e| {
            let s = e.to_string();
            s.contains("jump") && s.contains("shoot") && s.contains("Space")
        }),
        "ambiguous same-key pair was not refused naming both: {dup_action:?}"
    );

    let overlap_axes = parse("p0 axis move GamepadLeftStick\np0 axis steer GamepadLeftX\n").err();
    ensure!(
        overlap_axes.as_ref().is_some_and(|e| {
            let s = e.to_string();
            s.contains("GamepadLeftStick")
                && s.contains("GamepadLeftX")
                && s.contains("move")
                && s.contains("steer")
        }),
        "ambiguous overlapping axes were not refused naming both: {overlap_axes:?}"
    );

    let composite_conflict =
        parse("p0 composite move KeyW KeyS KeyA KeyD\np0 action jump KeyW\n").err();
    ensure!(
        composite_conflict.as_ref().is_some_and(|e| {
            let s = e.to_string();
            s.contains("move") && s.contains("jump") && s.contains("KeyW")
        }),
        "ambiguous composite/action pair was not refused naming both: {composite_conflict:?}"
    );

    // Text round-trip.
    let original = two_player_bindings();
    let text = original.to_text();
    let reparsed = Bindings::parse(&text).map_err(|e| e.to_string())?;
    ensure!(
        reparsed == original,
        "bindings text form did not round-trip to equal Bindings"
    );
    ensure!(
        reparsed.to_text() == text,
        "reparsed bindings text form was not canonical"
    );

    // Rebind takes effect at a tick and does not affect the world hash.
    let kb = ConnectionId(1);
    let b_initial = Bindings::parse("p0 action jump Space\n").map_err(|e| e.to_string())?;
    let b_rebound = Bindings::parse("p0 action jump KeyK\n").map_err(|e| e.to_string())?;
    let b_fixed = Bindings::parse("p0 action jump KeyF\n").map_err(|e| e.to_string())?;

    let mut hub_rebind = Hub::new(b_initial);
    hub_rebind
        .join(kb, Device::keyboard("kb-a"), Some(Player(0)), Tick(0))
        .map_err(|e| e.to_string())?;
    let mut hub_fixed = Hub::new(b_fixed);
    hub_fixed
        .join(kb, Device::keyboard("kb-b"), Some(Player(0)), Tick(0))
        .map_err(|e| e.to_string())?;

    let mut sim_rebind =
        Sim::new::<Arena>((), 42, Identity::default()).map_err(|e| e.to_string())?;
    let mut sim_fixed =
        Sim::new::<Arena>((), 42, Identity::default()).map_err(|e| e.to_string())?;

    // Tick 5: both press jump (Space vs KeyF) and hold it; release at tick 10 via rebind vs KeyF up.
    for ev in hub_rebind.raw(
        kb,
        RawEvent::Key {
            code: "Space".into(),
            down: true,
        },
        Tick(5),
    ) {
        sim_rebind.input(ev).map_err(|e| e.to_string())?;
    }
    for ev in hub_fixed.raw(
        kb,
        RawEvent::Key {
            code: "KeyF".into(),
            down: true,
        },
        Tick(5),
    ) {
        sim_fixed.input(ev).map_err(|e| e.to_string())?;
    }

    // Tick 10: hub_rebind rebinds Space -> KeyK (releasing held jump at tick 10); hub_fixed releases KeyF at tick 10.
    let rebind_out = hub_rebind
        .rebind(b_rebound, Tick(10))
        .map_err(|e| e.to_string())?;
    ensure!(
        rebind_out
            == [InputEvent {
                at: Tick(10),
                player: Player(0),
                kind: InputKind::Released("jump".into()),
            }],
        "rebind while held did not release jump at tick 10: {rebind_out:?}"
    );
    for ev in rebind_out {
        sim_rebind.input(ev).map_err(|e| e.to_string())?;
    }
    for ev in hub_fixed.raw(
        kb,
        RawEvent::Key {
            code: "KeyF".into(),
            down: false,
        },
        Tick(10),
    ) {
        sim_fixed.input(ev).map_err(|e| e.to_string())?;
    }

    // Old key (Space) after rebind produces nothing; new key (KeyK) fires jump at tick 15.
    let _ = hub_rebind.raw(
        kb,
        RawEvent::Key {
            code: "Space".into(),
            down: false,
        },
        Tick(11),
    );
    let stale = hub_rebind.raw(
        kb,
        RawEvent::Key {
            code: "Space".into(),
            down: true,
        },
        Tick(12),
    );
    ensure!(
        stale.is_empty(),
        "old key still fired after rebind: {stale:?}"
    );
    for ev in hub_rebind.raw(
        kb,
        RawEvent::Key {
            code: "KeyK".into(),
            down: true,
        },
        Tick(15),
    ) {
        sim_rebind.input(ev).map_err(|e| e.to_string())?;
    }
    for ev in hub_fixed.raw(
        kb,
        RawEvent::Key {
            code: "KeyF".into(),
            down: true,
        },
        Tick(15),
    ) {
        sim_fixed.input(ev).map_err(|e| e.to_string())?;
    }

    sim_rebind.step(20);
    sim_fixed.step(20);
    ensure!(
        sim_rebind.hash() == sim_fixed.hash(),
        "a rebind moved the world's hash"
    );
    ensure!(
        sim_rebind.save() == sim_fixed.save(),
        "a rebind changed the world's save"
    );
    Ok(())
}

#[test]
fn bindings_refuse_unknown_and_ambiguous_round_trip_and_rebind_outside_hash() {
    check_bindings(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_bindings_accepting_unknown_control_is_refused() {
    refused(
        check_bindings(Some(BindingsFault::AcceptUnknown)),
        "was not refused by name",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_bindings_accepting_ambiguous_pair_is_refused() {
    refused(
        check_bindings(Some(BindingsFault::AcceptAmbiguous)),
        "was not refused naming both",
    );
}

// Check 4: Axes — dead zone, scale, composite of 4 keys (opposite cancel), quantization.

fn check_axes(fault: Option<HubFault>) -> Check {
    let text = "\
        p0 axis stick GamepadLeftStick dead_zone=0.2 scale=2\n\
        p0 axis inv GamepadRightX dead_zone=0.25 scale=-1\n\
        p0 composite wasd KeyW KeyS KeyA KeyD scale=1.5\n";
    let bindings = Bindings::parse(text).map_err(|e| e.to_string())?;
    let make_hub = || -> Result<Hub, String> {
        let mut h = Hub::new(bindings.clone());
        if let Some(f) = fault {
            h.inject_fault(f);
        }
        h.join(
            ConnectionId(1),
            Device::gamepad("pad"),
            Some(Player(0)),
            Tick(0),
        )
        .map_err(|e| e.to_string())?;
        h.join(
            ConnectionId(2),
            Device::keyboard("kb"),
            Some(Player(0)),
            Tick(0),
        )
        .map_err(|e| e.to_string())?;
        Ok(h)
    };

    let mut host_a = make_hub()?;
    let mut host_b = make_hub()?;
    let pad = ConnectionId(1);
    let kb = ConnectionId(2);

    // Inside dead zone (0.19 <= 0.2): emits nothing (stays zero).
    let inside = host_a.raw(
        pad,
        RawEvent::GamepadAxis {
            axis: GamepadAxis::LeftX,
            value: 0.19,
        },
        Tick(1),
    );
    ensure!(
        inside.is_empty(),
        "value inside dead zone produced axis event: {inside:?}"
    );

    // Past dead zone: (0.6 - 0.2) / 0.8 = 0.5, times scale 2.0 = 1.0.
    let past = host_a.raw(
        pad,
        RawEvent::GamepadAxis {
            axis: GamepadAxis::LeftX,
            value: 0.6,
        },
        Tick(2),
    );
    let val_of = |evs: &[InputEvent]| -> Result<[f32; 2], String> {
        match evs.first() {
            Some(InputEvent {
                kind: InputKind::Axis(_, v),
                ..
            }) => Ok(*v),
            other => Err(format!("expected Axis event, got {other:?}")),
        }
    };
    let pv = val_of(&past)?;
    ensure!(
        (pv[0] - 1.0).abs() < 1e-5 && pv[1] == 0.0,
        "dead zone + scale gave wrong value: {past:?}"
    );

    // Negative scale inverts 1D axis: (0.625 - 0.25) / 0.75 = 0.5, * -1 = -0.5.
    let inv = host_a.raw(
        pad,
        RawEvent::GamepadAxis {
            axis: GamepadAxis::RightX,
            value: 0.625,
        },
        Tick(3),
    );
    ensure!(
        inv == [InputEvent {
            at: Tick(3),
            player: Player(0),
            kind: InputKind::Axis("inv".into(), [-0.5, 0.0]),
        }],
        "negative scale gave wrong value: {inv:?}"
    );

    // Quantization: two hosts with slightly different raw values admit identical bits.
    let ev_a = host_a.raw(
        pad,
        RawEvent::GamepadAxis {
            axis: GamepadAxis::LeftX,
            value: 0.7001,
        },
        Tick(4),
    );
    let ev_b = host_b.raw(
        pad,
        RawEvent::GamepadAxis {
            axis: GamepadAxis::LeftX,
            value: 0.6999,
        },
        Tick(4),
    );
    let (va, vb) = (val_of(&ev_a)?, val_of(&ev_b)?);
    ensure!(
        va[0].to_bits() == vb[0].to_bits() && va[1].to_bits() == vb[1].to_bits(),
        "two hosts admitted different quantized values: {va:?} vs {vb:?}"
    );
    let steps = va[0] / AXIS_STEP;
    ensure!(
        (steps - exact_game_core::math::round(steps)).abs() == 0.0,
        "axis value {} is not an exact multiple of AXIS_STEP ({})",
        va[0],
        AXIS_STEP
    );

    // Composite of 4 keys: right -> [1.5, 0], left+right cancel -> [0, 0], up+right normalized diagonal.
    let mut key = |code: &str, down: bool, at: u64| {
        host_a.raw(
            kb,
            RawEvent::Key {
                code: code.into(),
                down,
            },
            Tick(at),
        )
    };
    let right = key("KeyD", true, 10);
    ensure!(
        val_of(&right)? == [1.5, 0.0],
        "composite right expected [1.5, 0.0], got {right:?}"
    );
    let cancel = key("KeyA", true, 11);
    ensure!(
        val_of(&cancel)? == [0.0, 0.0],
        "opposite keys did not cancel: {cancel:?}"
    );
    let _ = key("KeyA", false, 12); // back to right [1.5, 0.0]
    let diag = key("KeyW", true, 13);
    let dv = val_of(&diag)?;
    let expected_diag = f32::from_bits(0x3f88_0000);
    ensure!(
        dv == [expected_diag, expected_diag],
        "composite diagonal expected [{expected_diag}, {expected_diag}], got {dv:?}"
    );
    let cancel_y = key("KeyS", true, 14);
    ensure!(
        val_of(&cancel_y)? == [1.5, 0.0],
        "opposite up/down keys did not cancel: {cancel_y:?}"
    );
    Ok(())
}

#[test]
fn axes_apply_dead_zone_scale_composite_cancellation_and_quantization() {
    check_axes(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_unquantized_axes_are_refused() {
    refused(
        check_axes(Some(HubFault::SkipQuantize)),
        "different quantized values",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_missing_dead_zone_is_refused() {
    refused(check_axes(Some(HubFault::SkipDeadZone)), "inside dead zone");
}

// Check 7: Nothing of a device, connection or binding is saved.

mod leaky_device_game {
    use exact_game_core::*;

    #[derive(Clone, Debug, Default, PartialEq, Eq, Data)]
    pub struct SavedDeviceMarker {
        #[data(owned)]
        pub device: String,
    }

    components! { resources: [SavedDeviceMarker] }

    pub struct LeakyGame;

    impl Game for LeakyGame {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(w: &mut World, _: &()) {
            w.insert_resource(SavedDeviceMarker {
                device: "DEVMARKER".into(),
            });
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
}

type HeaderTable = (Vec<u64>, Vec<u64>, Vec<String>);

/// Parses a save header's tables: returns `(column_ids, resource_ids, capability_names)`.
fn save_header_table(bytes: &[u8]) -> Result<HeaderTable, String> {
    let r = &mut Reader::new(bytes);
    r.take(8).map_err(|e| e.to_string())?; // magic
    let _version = r.u32().map_err(|e| e.to_string())?;
    let _identity = Identity::decode(r).map_err(|e| e.to_string())?;
    let _hz = r.u32().map_err(|e| e.to_string())?;
    let _chance = r.u64().map_err(|e| e.to_string())?;
    let _args_shape = Shape::decode(r).map_err(|e| e.to_string())?;

    let read_ids = |r: &mut Reader| -> Result<Vec<u64>, String> {
        let mut ids = Vec::new();
        for _ in 0..r.count().map_err(|e| e.to_string())? {
            ids.push(r.u64().map_err(|e| e.to_string())?);
            let _storage = r.u8().map_err(|e| e.to_string())?;
            let _shape = Shape::decode(r).map_err(|e| e.to_string())?;
        }
        Ok(ids)
    };
    let columns = read_ids(r)?;
    let resources = read_ids(r)?;

    // Skip tick, seed, args, allocator, columns, resources, input, messages, cues, digest.
    r.take(16).map_err(|e| e.to_string())?;
    for _ in 0..(columns.len() + resources.len() + 5) {
        r.bytes().map_err(|e| e.to_string())?;
    }
    let _digest = r.u64().map_err(|e| e.to_string())?;
    let mut capabilities = Vec::new();
    for _ in 0..r.count().map_err(|e| e.to_string())? {
        capabilities.push(r.str().map_err(|e| e.to_string())?.to_owned());
        r.bytes().map_err(|e| e.to_string())?;
    }
    r.finish().map_err(|e| e.to_string())?;
    Ok((columns, resources, capabilities))
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn check_nothing_of_device_is_saved(hub_fault: Option<HubFault>, leaky_resource: bool) -> Check {
    let conn_marker = u64::from_le_bytes(*b"CONNMARK");
    let device_marker = "DEVMARKER";
    let binding_marker_pad = "GamepadNorth";
    let binding_marker_key = "KeyQ";

    let bindings = Bindings::parse(&format!(
        "p0 action act {binding_marker_pad}\np0 action act2 {binding_marker_key}\n"
    ))
    .map_err(|e| e.to_string())?;

    let mut hub = Hub::new(bindings);
    if let Some(f) = hub_fault {
        hub.inject_fault(f);
    }
    let pad = ConnectionId(conn_marker);
    let kb = ConnectionId(u64::from_le_bytes(*b"KBDCONN!"));
    hub.join(
        pad,
        Device::gamepad(device_marker),
        Some(Player(0)),
        Tick(0),
    )
    .map_err(|e| e.to_string())?;
    hub.join(kb, Device::keyboard("KBDMARKER"), Some(Player(0)), Tick(0))
        .map_err(|e| e.to_string())?;

    let mut events = hub.raw(
        pad,
        RawEvent::GamepadButton {
            button: GamepadButton::North,
            down: true,
        },
        Tick(1),
    );
    events.extend(hub.raw(
        kb,
        RawEvent::Key {
            code: binding_marker_key.into(),
            down: true,
        },
        Tick(2),
    ));

    let bytes = if leaky_resource {
        let mut sim = Sim::new::<leaky_device_game::LeakyGame>((), 1, Identity::default())
            .map_err(|e| e.to_string())?;
        for ev in events {
            sim.input(ev).map_err(|e| e.to_string())?;
        }
        sim.step(3);
        sim.save()
    } else {
        ensure!(
            events.len() == 2,
            "hub did not emit both bound actions before saving: {events:?}"
        );
        let mut sim = Sim::new::<Arena>((), 1, Identity::default()).map_err(|e| e.to_string())?;
        for ev in events {
            sim.input(ev).map_err(|e| e.to_string())?;
        }
        sim.step(3);
        sim.save()
    };

    // Only core saved columns and the declared action log belong in the save.
    let (columns, resources, capabilities) = save_header_table(&bytes)?;
    let mut core_columns: Vec<_> = exact_game_core::list()
        .columns
        .iter()
        .filter(|c| c.class == Class::Saved)
        .map(|c| c.id)
        .collect();
    core_columns.sort();
    ensure!(
        columns == core_columns,
        "unexpected saved columns in header: {columns:x?}"
    );
    ensure!(
        resources == [ActionLog::ID],
        "unexpected saved resource in header (device state leaked): {resources:x?}"
    );
    ensure!(
        capabilities.is_empty(),
        "unexpected saved capability in header: {capabilities:?}"
    );

    // 2. Search the raw save bytes for markers placed in connection, device and binding.
    for (label, marker) in [
        ("connection", b"CONNMARK".as_slice()),
        ("connection-kb", b"KBDCONN!".as_slice()),
        ("device", device_marker.as_bytes()),
        ("device-kb", b"KBDMARKER".as_slice()),
        ("binding-pad", binding_marker_pad.as_bytes()),
        ("binding-key", binding_marker_key.as_bytes()),
    ] {
        ensure!(
            !contains_bytes(&bytes, marker),
            "save bytes contain {label} marker {:?}",
            String::from_utf8_lossy(marker)
        );
    }

    Ok(())
}

#[test]
fn nothing_of_a_device_connection_or_binding_is_saved() {
    check_nothing_of_device_is_saved(None, false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_device_marker_in_emitted_action_is_refused() {
    refused(
        check_nothing_of_device_is_saved(Some(HubFault::TagActionWithDevice), false),
        "save bytes contain device marker",
    );
}

#[test]
fn seeded_device_resource_in_save_header_is_refused() {
    refused(
        check_nothing_of_device_is_saved(None, true),
        "unexpected saved resource in header",
    );
}
