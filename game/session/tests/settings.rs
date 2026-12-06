#![cfg(not(target_arch = "wasm32"))]

use exact_game_core::{data, Identity, Player};
use exact_game_drift::{Args, Drift, SEED};
use exact_game_session::{Bindings, Origin, PlayerSettings, Session};

fn bindings(key: &str) -> Bindings {
    let mut bindings = Bindings::new();
    bindings.bind_action(Player(0), "right", key).unwrap();
    bindings
}

fn session() -> Session {
    let mut session = Session::new(1, 0);
    let args = data::encode(&Args::default());
    session
        .make(|| Ok(Origin::of::<Drift>(Identity::default(), args, SEED, |_| {})))
        .unwrap();
    session
}

#[test]
fn settings_round_trip_bindings_and_sorted_last_volumes() {
    let mut settings = PlayerSettings::new(Some(bindings("KeyD")));
    settings.set_volume(9, 250).unwrap();
    settings.set_volume(2, 700).unwrap();
    settings.set_volume(9, 600).unwrap();
    let decoded = PlayerSettings::decode(&settings.encode()).unwrap();
    assert_eq!(
        decoded.bindings().unwrap().to_text(),
        bindings("KeyD").to_text()
    );
    assert_eq!(
        decoded
            .volumes()
            .iter()
            .map(|v| (v.bus, v.level))
            .collect::<Vec<_>>(),
        [(2, 700), (9, 600)]
    );
}

#[test]
fn restored_settings_change_no_world_hash_or_save() {
    let mut plain = session();
    plain.devices(bindings("ArrowRight")).unwrap();
    let (hash, save) = (plain.hash().unwrap(), plain.save().unwrap());
    let mut restored = session();
    let mut settings = PlayerSettings::new(Some(bindings("KeyD")));
    settings.set_volume(0, 375).unwrap();
    restored.restore_settings(settings).unwrap();
    assert_eq!(restored.hash().unwrap(), hash);
    assert_eq!(restored.save().unwrap(), save);
}

#[test]
fn a_rebinding_is_in_the_settings_but_not_the_save() {
    let mut session = session();
    session.devices(bindings("ArrowRight")).unwrap();
    let before = session.save().unwrap();
    session.rebind(bindings("KeyD")).unwrap();
    assert_eq!(
        session.settings().bindings().unwrap().to_text(),
        bindings("KeyD").to_text()
    );
    assert_eq!(session.save().unwrap(), before);
}

#[test]
fn malformed_settings_and_an_out_of_range_volume_are_coded_refusals() {
    let error = PlayerSettings::decode(b"not settings").unwrap_err();
    assert_eq!(error.code(), "E0184");
    let mut settings = PlayerSettings::default();
    assert_eq!(settings.set_volume(7, 1001).unwrap_err().code(), "E0189");
}
