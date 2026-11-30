use super::*;

#[test]
fn bare_f_keys_punctuation_vk_push_to_talk_and_foreground_refresh_work() {
    schema().validate().unwrap();
    assert_eq!(windows_vk_for_key("F18"), Some(0x81));
    assert_eq!(windows_vk_for_key(";"), Some(0xBA));
    assert_eq!(windows_vk_for_key("["), Some(0xDB));

    let mut gs = GlobalShortcutsSession::default();
    gs.on_foreground_refresh(true, true);
    assert_eq!(gs.permissions(), (true, true));

    gs.register(ShortcutSpec {
        id: "ptt".into(),
        key: "F19".into(),
        modifiers: vec![],
        push_to_talk: true,
    })
    .unwrap();
    assert_eq!(
        gs.synthesize_event("ptt", ShortcutPhase::Pressed),
        Some((CallOrigin::App, ShortcutPhase::Pressed))
    );
    assert_eq!(
        gs.synthesize_event("ptt", ShortcutPhase::Released),
        Some((CallOrigin::App, ShortcutPhase::Released))
    );
    gs.destroy();
    assert_eq!(gs.count(), 0);
}

#[test]
fn seeded_refuses_unmodified_letter_key_and_unknown_key() {
    let mut gs = GlobalShortcutsSession::default();
    assert_eq!(
        gs.register(ShortcutSpec {
            id: "bad".into(),
            key: "A".into(),
            modifiers: vec![],
            push_to_talk: false,
        }),
        Err(GlobalShortcutError::ModifierRequiredForKey("A".into()))
    );
    assert_eq!(
        gs.register(ShortcutSpec {
            id: "unknown".into(),
            key: "HyperBanana".into(),
            modifiers: vec!["Cmd".into()],
            push_to_talk: false,
        }),
        Err(GlobalShortcutError::UnknownKey("HyperBanana".into()))
    );
}
