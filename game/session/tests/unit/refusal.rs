use super::*;
use exact_game_core::{Entity, Player, Tick};

fn check_sentence(label: &str, actual: &str, expected: &str) -> Result<(), String> {
    if actual != expected {
        return Err(format!("{label}: got {actual:?}, expected {expected:?}"));
    }
    Ok(())
}

#[test]
fn a_static_shape_refusal_borrows_its_explanation() {
    let what = "bad tick rate";
    let refusal = sim_error(SimError::Shape { what });
    assert_eq!(refusal.code(), "E0134");
    assert_eq!(refusal.data.arguments, [Argument::Text(what)]);
    let owned = registration(what.to_owned());
    assert_eq!(owned.data.arguments, [Argument::Owned(what.to_owned())]);
    let encode = |refusal: Refusal| {
        let mut bytes = vec![];
        refusal
            .data
            .write::<()>(|chunk| {
                bytes.extend_from_slice(chunk);
                Ok(())
            })
            .unwrap();
        bytes
    };
    assert_eq!(encode(refusal), encode(owned));
}

#[test]
fn every_core_error_variant_matches_its_display_verbatim() {
    let e = Entity {
        index: 7,
        generation: 3,
    };
    let decode_cases = [
        DecodeError::End { at: 12 },
        DecodeError::Invalid {
            at: 4,
            what: "a bool",
        },
        DecodeError::UnknownField { ty: 0x1234, tag: 9 },
        DecodeError::MissingField { ty: 0x5678, tag: 2 },
        DecodeError::UnknownVariant { ty: 0x9abc, tag: 5 },
        DecodeError::TooLong {
            capacity: 8,
            len: 12,
        },
        DecodeError::Reshaped { ty: 0xdef0 },
    ];
    for case in decode_cases {
        let expected = case.to_string();
        let mapped = decode_error(case);
        check_sentence("decode", &mapped.sentence, &expected).unwrap();
        assert!(mapped.data.write::<()>(|_| Ok(())).is_ok());
    }

    let sim_cases = [
        SimError::DuplicateId {
            name: "a",
            other: "b",
        },
        SimError::DuplicateList { name: "list" },
        SimError::DerivedReadsNothing { name: "cache" },
        SimError::DerivedReadsUnknown {
            name: "cache",
            id: 0x42,
        },
        SimError::Shape {
            what: "bad tick rate",
        },
        SimError::Pause {
            field: "paused",
            why: "not a bool",
        },
        SimError::DuplicateCapability {
            name: "cap",
            first: 0,
            second: 2,
        },
    ];
    for case in sim_cases {
        let expected = case.to_string();
        let mapped = sim_error(case);
        check_sentence("sim", &mapped.sentence, &expected).unwrap();
        assert!(mapped.data.write::<()>(|_| Ok(())).is_ok());
    }

    let link_cases = [
        LinkRule::Dead(e),
        LinkRule::NotReciprocal,
        LinkRule::NotAnEnd,
        LinkRule::NotInItsParentsList,
        LinkRule::Cycle,
    ];
    for case in link_cases {
        let expected = case.to_string();
        let mapped = link_rule(case);
        check_sentence("link", &mapped.sentence, &expected).unwrap();
        assert!(mapped.data.write::<()>(|_| Ok(())).is_ok());
    }

    let load_cases = [
        LoadError::NotASave,
        LoadError::Version { saved: 99 },
        LoadError::Chance {
            saved: 0x11,
            current: 0x22,
        },
        LoadError::UnknownComponent { id: 0x33 },
        LoadError::UnknownResource { id: 0x44 },
        LoadError::DuplicateResource { id: 0x44 },
        LoadError::ContentSection { id: 0x44 },
        LoadError::UnknownCapability {
            name: "audio".into(),
        },
        LoadError::UnknownStorage {
            id: 0x55,
            storage: 7,
        },
        LoadError::ResourceClass {
            id: 0x44,
            name: "library",
            saved_content: true,
        },
        LoadError::ResourceClass {
            id: 0x44,
            name: "library",
            saved_content: false,
        },
        LoadError::ContentMismatch {
            id: 0x44,
            name: "library",
            saved: 0x11,
            current: 0x22,
        },
        LoadError::Mismatch {
            what: "tick rate",
            saved: 30,
            current: 60,
        },
        LoadError::Registration(SimError::DuplicateList { name: "dup" }),
        LoadError::Decode(DecodeError::End { at: 3 }),
        LoadError::Links {
            entity: e,
            rule: LinkRule::Dead(Entity {
                index: 1,
                generation: 2,
            }),
        },
    ];
    for case in load_cases {
        let expected = case.to_string();
        let mapped = load_error(case);
        check_sentence("load", &mapped.sentence, &expected).unwrap();
        let wrapped = load_failed(mapped);
        check_sentence(
            "load_failed",
            &wrapped.sentence,
            &format!("{expected}; fix: load a compatible save"),
        )
        .unwrap();
        let mut wire = Vec::new();
        wrapped
            .data
            .write::<()>(|b| {
                wire.extend_from_slice(b);
                Ok(())
            })
            .unwrap();
        assert_eq!(&wire[..6], b"\0E0114");
    }

    let refused_cases = [
        Refused::PressLimit {
            player: Player(2),
            action: "jump".into(),
        },
        Refused::InputBeforeNow {
            at: Tick(0),
            now: Tick(60),
        },
        Refused::RestoreConfirmed {
            checkpoint: Tick(5),
            confirmed: Tick(10),
        },
        Refused::RestoreOtherHistory,
        Refused::RestoreOtherRecording,
        Refused::ConfirmAhead {
            through: Tick(9),
            now: Tick(3),
        },
        Refused::DeliveryOtherHistory,
        Refused::Arguments(DecodeError::Invalid {
            at: 4,
            what: "a bool",
        }),
    ];
    for case in refused_cases {
        let expected = case.to_string();
        let mapped = refused_error(case);
        check_sentence("refused", &mapped.sentence, &expected).unwrap();
        assert!(mapped.data.write::<()>(|_| Ok(())).is_ok());
    }
}

#[test]
fn seeded_collapsed_save_version_refusal_is_refused() {
    let real = load_failed(load_error(LoadError::Version { saved: 99 }));
    let collapsed = "the bytes are not a save of this engine; fix: load a compatible save";
    let refusal = check_sentence("save version", collapsed, &real.sentence).unwrap_err();
    assert!(refusal.contains("version 99"));
}
