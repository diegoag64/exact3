use exact_gpu_device::*;
fn attach() -> Event {
    Event::Attach(
        Size {
            width: 8,
            height: 8,
        },
        Scalar::new(1.),
    )
}
fn state(bits: u8) -> Lifecycle {
    let mut life = Lifecycle::new(7);
    if bits & 1 != 0 {
        life.apply(attach()).unwrap();
    }
    for (bit, event) in [
        (2, Event::Rest),
        (4, Event::Hide),
        (8, Event::Interrupt),
        (16, Event::Lose),
    ] {
        if bits & bit != 0 {
            life.apply(event).unwrap();
        }
    }
    life
}
#[test]
fn every_state_event_pair_is_legal_or_refused_by_name() {
    let events = [
        attach(),
        Event::Resize(
            Size {
                width: 16,
                height: 32,
            },
            Scalar::new(2.),
        ),
        Event::Rest,
        Event::Wake,
        Event::Hide,
        Event::Show,
        Event::Interrupt,
        Event::Restore,
        Event::Lose,
        Event::Recover,
        Event::Capture,
        Event::Detach,
    ];
    for bits in 0..32 {
        let original = state(bits);
        assert_eq!(original.may_submit(), bits == 1);
        let legal = [
            bits & 1 == 0,
            bits & 1 != 0,
            bits & 2 == 0,
            bits & 2 != 0,
            bits & 4 == 0,
            bits & 4 != 0,
            bits & 8 == 0,
            bits & 8 != 0,
            bits & 16 == 0,
            bits & 16 != 0,
            bits == 1,
            bits & 1 != 0,
        ];
        for (event, legal) in events.iter().zip(legal) {
            let mut life = original.clone();
            let result = life.apply(*event);
            assert_eq!(result.is_ok(), legal, "{bits} + {event:?}");
            if let Err(reason) = result {
                assert!(reason.contains(&format!("{event:?}")), "{reason}");
                assert_eq!(life, original);
            }
        }
    }
}
#[test]
fn overlapping_idle_reasons_resize_loss_and_detach() {
    let mut life = state(1);
    for event in [Event::Hide, Event::Interrupt, Event::Restore] {
        life.apply(event).unwrap();
    }
    assert!(!life.may_submit());
    life.apply(Event::Show).unwrap();
    assert!(life.may_submit());
    for event in [Event::Rest, Event::Hide, Event::Wake] {
        life.apply(event).unwrap();
    }
    assert!(!life.may_submit());
    life.apply(Event::Resize(
        Size {
            width: 16,
            height: 32,
        },
        Scalar::new(2.),
    ))
    .unwrap();
    life.apply(Event::Lose).unwrap();
    life.apply(Event::Recover).unwrap();
    assert_eq!(life.generation(), 8);
    assert!(!life.may_submit());
    assert_eq!(
        life.apply(Event::Show).unwrap(),
        Action::Configure {
            size: Size {
                width: 16,
                height: 32
            },
            scale: Scalar::new(2.)
        }
    );
    life.apply(Event::Detach).unwrap();
    life.apply(attach()).unwrap();
    assert_eq!(life.generation(), 8);
    assert!(life.may_submit());
}
