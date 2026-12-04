use exact_game_core::{
    components, CueKey, Data, Game, Identity, Input, InputEvent, InputKind, Player, Registration,
    Sim, Tick, World,
};
use exact_game_drift::{Args as DriftArgs, Drift};
use exact_game_net::{
    CueAction, CueReconciler, NetConfig, NetError, NetEvent, RelayConfig, RollbackNetSession,
    SimulatedRelay, WireMessage,
};

const DRIFT_ID: Identity = Identity {
    logic: 0xD81F_0001,
    content: 1,
};

fn gust_event(player: Player, tick: Tick) -> InputEvent {
    InputEvent {
        player,
        at: tick,
        kind: InputKind::Pressed("gust".into()),
    }
}

#[test]
fn quiet_late_ticks_resimulate_zero_and_late_input_rolls_back() {
    let sim_a = Sim::new::<Drift>(DriftArgs::default(), 7, DRIFT_ID).unwrap();
    let sim_b = Sim::new::<Drift>(DriftArgs::default(), 7, DRIFT_ID).unwrap();
    let mut a = RollbackNetSession::new(sim_a, NetConfig::for_players(Some(Player(0)), 2, 8));
    let mut b = RollbackNetSession::new(sim_b, NetConfig::for_players(Some(Player(1)), 2, 8));

    // A advances 4 ticks ahead with quiet inputs; B sends 4 quiet ticks late.
    let mut b_quiet_pkts = Vec::new();
    for _ in 0..4 {
        let _ = a.step_local(Vec::new()).unwrap();
        b_quiet_pkts.extend(b.step_local(Vec::new()).unwrap());
    }
    for pkt in b_quiet_pkts {
        a.receive_packet(&pkt).unwrap();
    }
    assert_eq!(a.confirmed_tick(), Some(Tick(3)));
    assert_eq!(
        a.total_resimulated_ticks, 0,
        "quiet late ticks must cause zero re-simulations"
    );

    // Now A advances 3 more ticks (4, 5, 6), then receives a 3-tick-late non-empty gust from B at tick 4.
    for _ in 0..3 {
        let _ = a.step_local(Vec::new()).unwrap();
    }
    let late_b = b.step_local(vec![gust_event(Player(1), Tick(4))]).unwrap();
    for pkt in late_b {
        a.receive_packet(&pkt).unwrap();
    }
    assert_eq!(
        a.total_resimulated_ticks, 3,
        "3-tick-late input must re-simulate exactly 3 ticks"
    );
}

#[test]
fn four_peers_converge_under_delay_disconnect_and_watcher() {
    let mut relay = SimulatedRelay::new(RelayConfig {
        base_delay: 2,
        jitter: 1,
        seed: 42,
    });
    let mut peers: Vec<Option<RollbackNetSession>> = (0..4)
        .map(|_| {
            let slot = relay.room.join_player().unwrap();
            let sim = Sim::new::<Drift>(DriftArgs::default(), 13, DRIFT_ID).unwrap();
            let mut cfg = NetConfig::for_players(Some(slot), 4, 16);
            cfg.hash_interval = 20;
            Some(RollbackNetSession::new(sim, cfg))
        })
        .collect();
    let watcher_id = relay.room.join_watcher();
    let mut watcher = RollbackNetSession::new(
        Sim::new::<Drift>(DriftArgs::default(), 13, DRIFT_ID).unwrap(),
        NetConfig::for_players(None, 4, 16),
    );

    // Run 120 ticks with periodic inputs, a stall on player 2, and an in-band disconnect of player 3 at tick 50.
    for step in 0..120u64 {
        if step == 25 {
            relay.stall_player(Player(2), 3);
        }
        if step == 50 {
            relay.disconnect_player(Player(3));
            peers[3] = None;
        }
        for (i, peer_opt) in peers.iter_mut().enumerate() {
            let Some(peer) = peer_opt else { continue };
            for pkt in relay.drain_for(i as u32) {
                let extra = peer.receive_packet(&pkt).unwrap();
                for ep in extra {
                    relay.broadcast_from(Player(i as u8), ep);
                }
            }
            if peer.can_advance() && peer.frame_advantage() < 6 {
                let f = peer.frontier();
                let evs = if step % 17 == (i as u64) * 3 {
                    vec![gust_event(Player(i as u8), f)]
                } else {
                    Vec::new()
                };
                for pkt in peer.step_local(evs).unwrap() {
                    relay.broadcast_from(Player(i as u8), pkt);
                }
            }
        }
        for pkt in relay.drain_for(watcher_id) {
            watcher.receive_packet(&pkt).unwrap();
        }
        watcher.step_watcher().unwrap();
        relay.tick();
    }

    // Drain remaining in-flight packets.
    for _ in 0..20 {
        relay.tick();
        for (i, peer_opt) in peers.iter_mut().enumerate() {
            let Some(peer) = peer_opt else { continue };
            for pkt in relay.drain_for(i as u32) {
                peer.receive_packet(&pkt).unwrap();
            }
            for ev in peer.drain_events() {
                assert!(
                    !matches!(ev, NetEvent::Desync { .. }),
                    "unexpected desync on peer {i}: {ev:?}"
                );
            }
        }
        for pkt in relay.drain_for(watcher_id) {
            watcher.receive_packet(&pkt).unwrap();
        }
        watcher.step_watcher().unwrap();
    }

    let p0 = peers[0].as_ref().unwrap();
    let p1 = peers[1].as_ref().unwrap();
    let p2 = peers[2].as_ref().unwrap();
    let check_tick = p0
        .confirmed_tick()
        .unwrap()
        .min(p1.confirmed_tick().unwrap())
        .min(p2.confirmed_tick().unwrap())
        .min(watcher.confirmed_tick().unwrap());
    assert!(
        check_tick.0 >= 40,
        "expected >= 40 confirmed ticks, got {}",
        check_tick.0
    );
    let h0 = p0.confirmed_hash(check_tick).unwrap();
    assert_eq!(h0, p1.confirmed_hash(check_tick).unwrap());
    assert_eq!(h0, p2.confirmed_hash(check_tick).unwrap());
    assert_eq!(h0, watcher.confirmed_hash(check_tick).unwrap());

    // Late joiner snapshot round-trip.
    let snap = p0.export_join_snapshot(Some(Player(3))).unwrap();
    let WireMessage::JoinSnapshot {
        confirmed_tick,
        save_bytes,
        ..
    } = WireMessage::decode_bytes(&snap).unwrap()
    else {
        panic!("expected JoinSnapshot");
    };
    let loaded = Sim::load::<Drift>(&save_bytes).unwrap();
    assert_eq!(loaded.hash(), p0.confirmed_hash(confirmed_tick).unwrap());
}

#[test]
fn seeded_gap_confirmed_and_desync_and_key_only_cue_are_refused() {
    // 1. Seed GapConfirmed: receiving tick 5 without tick 0 must NOT confirm tick 5 under normal config.
    let mut clean = RollbackNetSession::new(
        Sim::new::<Drift>(DriftArgs::default(), 1, DRIFT_ID).unwrap(),
        NetConfig::for_players(Some(Player(0)), 2, 8),
    );
    for _ in 0..6 {
        clean.step_local(Vec::new()).unwrap();
    }
    let gap_pkt = WireMessage::Input {
        player: Player(1),
        tick: Tick(5),
        events: Vec::new(),
    }
    .encode_bytes()
    .unwrap();
    clean.receive_packet(&gap_pkt).unwrap();
    assert_eq!(clean.confirmed_tick(), None, "gap must not confirm");

    let mut bad_cfg = NetConfig::for_players(Some(Player(0)), 2, 8);
    bad_cfg.fault_gap_confirmed = true;
    let mut buggy = RollbackNetSession::new(
        Sim::new::<Drift>(DriftArgs::default(), 1, DRIFT_ID).unwrap(),
        bad_cfg,
    );
    for _ in 0..6 {
        buggy.step_local(Vec::new()).unwrap();
    }
    buggy.receive_packet(&gap_pkt).unwrap();
    assert!(
        buggy.confirmed_tick().is_some(),
        "seeded GapConfirmed fault must visibly violate the invariant"
    );

    // 2. Seed DesyncSilent: mismatched HashCheck must emit NetEvent::Desync.
    let mut a = RollbackNetSession::new(
        Sim::new::<Drift>(DriftArgs::default(), 1, DRIFT_ID).unwrap(),
        NetConfig::for_players(Some(Player(0)), 2, 8),
    );
    a.step_local(Vec::new()).unwrap();
    let b0 = WireMessage::Input {
        player: Player(1),
        tick: Tick(0),
        events: Vec::new(),
    }
    .encode_bytes()
    .unwrap();
    a.receive_packet(&b0).unwrap();
    let wrong_hash = WireMessage::HashCheck {
        player: Player(1),
        tick: Tick(0),
        hash: a.confirmed_hash(Tick(0)).unwrap() ^ 0xDEAD,
    }
    .encode_bytes()
    .unwrap();
    a.receive_packet(&wrong_hash).unwrap();
    assert!(a
        .drain_events()
        .iter()
        .any(|e| matches!(e, NetEvent::Desync { .. })));

    // 3. Seed KeyOnlyCueMatch: CueReconciler must cancel & replay when payload changes under same key.
    let key = CueKey {
        tick: Tick(2),
        kind: 99,
        source: None,
        n: 0,
    };
    let cue_a = exact_game_core::Cue {
        key,
        payload: vec![1, 2, 3],
    };
    let cue_b = exact_game_core::Cue {
        key,
        payload: vec![4, 5, 6],
    };
    let mut rec = CueReconciler::new();
    let a1 = rec.reconcile(std::slice::from_ref(&cue_a), Tick(0), Tick(5));
    assert_eq!(a1, vec![CueAction::Play(cue_a.clone())]);
    let a2 = rec.reconcile(std::slice::from_ref(&cue_b), Tick(0), Tick(5));
    assert_eq!(
        a2,
        vec![CueAction::Cancel(key), CueAction::Play(cue_b.clone())]
    );
    let mut buggy_rec = CueReconciler::new().with_key_only_fault();
    buggy_rec.reconcile(&[cue_a], Tick(0), Tick(5));
    assert!(
        buggy_rec.reconcile(&[cue_b], Tick(0), Tick(5)).is_empty(),
        "seeded KeyOnlyCueMatch fault omits cancel/replay"
    );

    // 4. Hard window cap & spoofed player validation.
    let spoofed = WireMessage::Input {
        player: Player(1),
        tick: Tick(0),
        events: vec![gust_event(Player(0), Tick(0))],
    }
    .encode_bytes()
    .unwrap();
    assert!(matches!(
        a.receive_packet(&spoofed),
        Err(NetError::InvalidWire(_))
    ));
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
struct Dummy;
components! { saved: [Dummy] }
struct DummyGame;
impl Game for DummyGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn(Dummy);
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

#[test]
fn hard_window_cap_prevents_silent_checkpoint_eviction() {
    let sim = Sim::new::<DummyGame>((), 1, DRIFT_ID).unwrap();
    let mut s = RollbackNetSession::new(sim, NetConfig::for_players(Some(Player(0)), 2, 4));
    for _ in 0..4 {
        assert!(s.step_local(Vec::new()).is_ok());
    }
    assert!(matches!(
        s.step_local(Vec::new()),
        Err(NetError::WindowFull { .. })
    ));
}
