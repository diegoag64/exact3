//! Included by the engine crates so the capability mutations stay private.
use exact_engine_api::*;

#[derive(Clone, Copy, Debug)]
pub enum Field {
    Session,
    Generation,
    Owner,
}

impl Field {
    pub const ALL: [Self; 3] = [Self::Session, Self::Generation, Self::Owner];

    pub fn alter(self, info: &mut CapabilityInfo) {
        match self {
            Self::Session => info.session += 1,
            Self::Generation => info.generation += 1,
            Self::Owner => info.owner += 1,
        }
    }

    fn refusal(self) -> Verdict {
        match self {
            Self::Session => Verdict::WrongSession,
            Self::Generation => Verdict::StaleGeneration,
            Self::Owner => Verdict::OwnerGone,
        }
    }
}

pub struct Fixed;
impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}

pub fn run<E: Engine>(
    rows: &[&str],
    make: impl Fn() -> E,
    take: impl Fn(&mut E) -> E::Capability,
    alter: impl Fn(Field, &mut E::Capability),
    answer: impl Fn() -> Reply,
) -> Vec<String> {
    let mut failures = vec![];
    for &row in rows {
        for field in Field::ALL {
            let mut e = make();
            e.open("/").unwrap();
            let original = take(&mut e);
            let mut seeded = original.clone();
            alter(field, &mut seeded);
            let mut expected = E::info(&original);
            field.alter(&mut expected);
            assert_eq!(E::info(&seeded), expected, "{row} {field:?}");

            let r = e.take_revision().unwrap().unwrap();
            assert_eq!(
                e.acknowledge(Acknowledgement::new(
                    r.header.session,
                    r.header.revision,
                    r.header.generation,
                )),
                Verdict::Accepted,
            );
            let node = match e
                .sync(Question::Find {
                    test_id: "state".into(),
                })
                .unwrap()
            {
                Answered::Node(Some(n)) => n,
                other => panic!("missing state node: {other:?}"),
            };
            let state = e.sync(Question::Text { node }).unwrap();
            let from = e.turns(0).len() as u64;
            let verdict = e.deliver(&seeded, answer());
            let changed = e.sync(Question::Text { node }).unwrap() != state;
            let published = e.take_revision().unwrap().is_some();
            let effects = e.turns(from).iter().any(|turn| {
                !turn.writes.is_empty() || !turn.released.is_empty() || !turn.cancelled.is_empty()
            });
            let observed = format!(
                "{row} {field:?}: {verdict:?}; state changed={changed}, scene published={published}, effects recorded={effects}"
            );
            println!("{observed}");
            if verdict != field.refusal() || changed || published || effects {
                failures.push(observed);
                continue;
            }
            assert_eq!(e.deliver(&original, answer()), Verdict::Accepted);
            assert_ne!(e.sync(Question::Text { node }).unwrap(), state);
            assert!(e.take_revision().unwrap().is_some());
        }
    }
    failures
}

pub fn http() -> Reply {
    Reply::Response {
        status: 200,
        headers: vec![],
        body: br#"{"value":9}"#.to_vec(),
    }
}

pub fn replaced<E: Engine>(
    mut engine: E,
    take: impl Fn(&mut E) -> E::Capability,
    reuse_ticket: impl Fn(&mut E::Capability, Ticket),
    answer: impl Fn() -> Reply,
) {
    engine.open("/").unwrap();
    let mut retired = take(&mut engine);
    let press = |e: &mut E, id: &str| {
        let Answered::Node(Some(node)) = e.sync(Question::Find { test_id: id.into() }).unwrap()
        else {
            panic!("missing {id}");
        };
        assert_eq!(e.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(e.run(), Verdict::Accepted);
    };
    press(&mut engine, "hide");
    assert_eq!(engine.deliver(&retired, answer()), Verdict::Cancelled);
    press(&mut engine, "show");
    let current = take(&mut engine);
    let expected = E::info(&current);
    assert_eq!(E::info(&retired).generation, expected.generation);
    reuse_ticket(&mut retired, expected.ticket);
    let verdict = engine.deliver(&retired, answer());
    println!("replaced owner, same key and ticket: {verdict:?}");
    assert_eq!(verdict, Verdict::OwnerGone);
    assert_ne!(E::info(&retired).owner, expected.owner);
    assert_eq!(engine.deliver(&current, answer()), Verdict::Accepted);
}

pub fn number() -> Reply {
    Reply::Response {
        status: 200,
        headers: vec![],
        body: b"9".to_vec(),
    }
}
