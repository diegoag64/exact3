use super::*;
use exact_engine_api::{CapabilityInfo, Platform, Reply};
use exact_engine_interim::{Compiled, Links};
use exact_scene::Metrics;
use std::path::Path;

const SESSION: u64 = 7;

struct Measure;

impl Platform for Measure {
    fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: text.len() as f32 * size / 2.,
            height: size,
            baseline: size * 0.8,
        }
    }
}

fn boot() -> Session {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("replies.contract");
    let plan = Compiled::new(&fixture).unwrap().plan().encode();
    Session::boot::<false>(
        &plan,
        SESSION,
        390.,
        844.,
        17.,
        Box::new(Measure),
        Links::ALL,
    )
    .unwrap()
}

#[derive(Default)]
struct Resident {
    listener: Listener,
}

impl Resident {
    fn start(&mut self, session: &mut Session, record: Record) {
        let record = serde_json::to_vec(&record).unwrap();
        let mut count = 0;
        unsafe {
            let bytes = exact_host_begin(
                (&mut self.listener as *mut Listener).cast(),
                (session as *mut Session).cast(),
                record.as_ptr(),
                record.len(),
                &mut count,
            );
            assert_eq!(
                serde_json::from_slice::<Value>(slice::from_raw_parts(bytes, count)).unwrap(),
                json!({})
            );
        }
    }

    fn request(&mut self, session: &mut Session, record: Record) -> Answered {
        self.start(session, record);
        self.end(session).unwrap()
    }

    fn end(&mut self, session: &mut Session) -> Result<Answered, String> {
        let mut count = 0;
        unsafe {
            let bytes = exact_host_end(
                (&mut self.listener as *mut Listener).cast(),
                (session as *mut Session).cast(),
                b"null".as_ptr(),
                4,
                true,
                &mut count,
            );
            let wire =
                serde_json::from_slice::<Value>(slice::from_raw_parts(bytes, count)).unwrap();
            serde_json::from_value(wire["result"].clone()).unwrap_or_else(|e| panic!("{e}: {wire}"))
        }
    }

    fn requests(&mut self, session: &mut Session) -> Vec<CapabilityInfo> {
        let Answered::Requests(work) = self.request(session, Record::Requests) else {
            panic!("the listener must publish its requests");
        };
        work.into_iter().map(|work| work.capability).collect()
    }

    fn issue(&mut self, session: &mut Session) -> CapabilityInfo {
        assert!(matches!(
            self.request(session, Record::Open("/".into())),
            Answered::Opened(Ok(_))
        ));
        let requests = self.requests(session);
        assert_eq!(requests.len(), 1);
        let issued = requests.into_iter().next().unwrap();
        assert!(((1 << 52)..(1 << 53)).contains(&issued.generation));
        assert_ne!(issued.owner, 0);
        issued
    }

    fn reply(&mut self, session: &mut Session, capability: &CapabilityInfo, text: &str) -> Verdict {
        let Answered::Replied(verdict) = self.request(session, delivery(capability, text)) else {
            panic!("the listener must report the reply verdict");
        };
        verdict
    }
}

fn delivery(capability: &CapabilityInfo, text: &str) -> Record {
    Record::Reply {
        capability: capability.clone(),
        reply: Reply::Response {
            status: 200,
            headers: vec![],
            body: serde_json::to_vec(&json!({"text": text})).unwrap(),
        },
    }
}

fn shown(session: &mut Session, expected: &str) {
    let engine = session.engine().unwrap();
    let Asked::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: "message".into(),
        })
        .unwrap()
    else {
        panic!("the message must be mounted");
    };
    assert!(matches!(
        engine.sync(Question::Text { node }),
        Ok(Asked::Texts(texts)) if texts == [expected]
    ));
}

fn turns(session: &mut Session) -> usize {
    session.engine().unwrap().engine.turns(0).len()
}

fn refusal_preserves_work(
    resident: &mut Resident,
    session: &mut Session,
    refused: &CapabilityInfo,
    expected: Verdict,
    fresh: &CapabilityInfo,
) {
    let count = turns(session);
    assert_eq!(resident.reply(session, refused, "Wrong answer"), expected);
    assert_eq!(turns(session), count);
    assert_eq!(resident.requests(session), [fresh.clone()]);
    shown(session, "Waiting");
}

fn land(resident: &mut Resident, session: &mut Session, fresh: &CapabilityInfo) {
    let count = turns(session);
    assert_eq!(
        resident.reply(session, fresh, "Fresh answer"),
        Verdict::Accepted
    );
    assert_eq!(turns(session), count + 1);
    assert!(resident.requests(session).is_empty());
    shown(session, "Fresh answer");
}

#[test]
fn old_construction_does_not_answer_the_reused_ticket() {
    let old = Resident::default().issue(&mut boot());
    let mut session = boot();
    let mut resident = Resident::default();
    assert_eq!(
        resident.reply(&mut session, &old, "No work"),
        Verdict::UnknownCapability
    );

    let fresh = resident.issue(&mut session);
    assert_eq!(
        (old.session, old.ticket, old.owner, old.kind),
        (fresh.session, fresh.ticket, fresh.owner, fresh.kind)
    );
    assert_ne!(old.generation, fresh.generation);
    refusal_preserves_work(
        &mut resident,
        &mut session,
        &old,
        Verdict::UnknownCapability,
        &fresh,
    );
    land(&mut resident, &mut session, &fresh);
}

#[test]
fn legacy_owner_can_retry_with_the_outstanding_record() {
    let mut session = boot();
    let mut resident = Resident::default();
    let fresh = resident.issue(&mut session);
    let legacy = CapabilityInfo {
        owner: 0,
        generation: 1,
        ..fresh.clone()
    };
    refusal_preserves_work(
        &mut resident,
        &mut session,
        &legacy,
        Verdict::OwnerGone,
        &fresh,
    );
    land(&mut resident, &mut session, &fresh);
}

#[test]
fn legacy_owner_cannot_answer_ended_work() {
    let mut session = boot();
    let mut resident = Resident::default();
    let fresh = resident.issue(&mut session);
    land(&mut resident, &mut session, &fresh);
    let legacy = CapabilityInfo {
        owner: 0,
        generation: 1,
        ..fresh
    };
    let count = turns(&mut session);
    assert_eq!(
        resident.reply(&mut session, &legacy, "Ended answer"),
        Verdict::UnknownCapability
    );
    assert_eq!(turns(&mut session), count);
    assert!(resident.requests(&mut session).is_empty());
    shown(&mut session, "Fresh answer");
}

#[test]
fn duplicate_has_the_door_verdict_without_a_second_engine_turn() {
    let mut session = boot();
    let mut resident = Resident::default();
    let fresh = resident.issue(&mut session);
    land(&mut resident, &mut session, &fresh);
    let count = turns(&mut session);
    assert_eq!(
        resident.reply(&mut session, &fresh, "Duplicate answer"),
        Verdict::Consumed
    );
    assert_eq!(turns(&mut session), count);
    assert!(resident.requests(&mut session).is_empty());
    shown(&mut session, "Fresh answer");
}

#[test]
fn the_wire_record_must_match_session_and_owner() {
    let mut session = boot();
    let mut resident = Resident::default();
    let fresh = resident.issue(&mut session);
    for wrong in [
        CapabilityInfo {
            session: fresh.session + 1,
            ..fresh.clone()
        },
        CapabilityInfo {
            owner: fresh.owner + 1,
            ..fresh.clone()
        },
        CapabilityInfo {
            session: fresh.session + 1,
            owner: 0,
            ..fresh.clone()
        },
        CapabilityInfo {
            kind: serde_json::from_value(json!("Subscription")).unwrap(),
            owner: 0,
            ..fresh.clone()
        },
    ] {
        refusal_preserves_work(
            &mut resident,
            &mut session,
            &wrong,
            Verdict::UnknownCapability,
            &fresh,
        );
    }
    land(&mut resident, &mut session, &fresh);
}

#[test]
fn abort_preserves_the_reply_for_retry() {
    let mut session = boot();
    let mut resident = Resident::default();
    let fresh = resident.issue(&mut session);
    let count = turns(&mut session);
    resident.start(&mut session, delivery(&fresh, "Aborted answer"));
    unsafe { exact_host_abort((&mut resident.listener as *mut Listener).cast()) };
    assert!(
        matches!(resident.end(&mut session), Err(error) if error == "no record; begin one first")
    );
    assert_eq!(turns(&mut session), count);
    assert_eq!(resident.requests(&mut session), [fresh.clone()]);
    shown(&mut session, "Waiting");
    land(&mut resident, &mut session, &fresh);
}

#[test]
fn legacy_lookup_visits_each_catalogue_row_at_most_once() {
    for size in [8, 64] {
        let mut session = boot();
        let mut resident = Resident::default();
        let mut issued = resident.issue(&mut session);
        for _ in 1..size {
            land(&mut resident, &mut session, &issued);
            let node = Listener::node(&mut session, "advance".into())
                .unwrap()
                .unwrap();
            let engine = session.engine().unwrap();
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            let requests = resident.requests(&mut session);
            let [next] = requests.as_slice() else {
                panic!("advance must issue exactly one request");
            };
            assert!(next.ticket > issued.ticket);
            issued = next.clone();
        }
        let legacy = CapabilityInfo {
            owner: 0,
            generation: 1,
            ..issued.clone()
        };
        let limit = 2 * size - 1;
        assert_eq!(resident.listener.work.len(), size);
        assert_eq!(resident.listener.ended.len(), size - 1);
        let turns_before = turns(&mut session);
        let mut within_bound = |seed| {
            resident.listener.seed_rescan = seed;
            resident.listener.lookup_visits = 0;
            let start = std::time::Instant::now();
            assert_eq!(
                resident.reply(&mut session, &legacy, "Legacy answer"),
                Verdict::OwnerGone
            );
            let visits = resident.listener.lookup_visits;
            println!(
                "{size} work rows: {visits} visits, bound {limit}, {:?}",
                start.elapsed()
            );
            visits <= limit
        };
        assert!(within_bound(false));
        assert!(!within_bound(true));
        assert_eq!(turns(&mut session), turns_before);

        resident.listener.seed_rescan = false;
        resident.listener.lookup_visits = 0;
        let stale = CapabilityInfo {
            generation: issued.generation ^ 1,
            ..issued.clone()
        };
        let start = std::time::Instant::now();
        assert_eq!(
            resident.reply(&mut session, &stale, "Stale answer"),
            Verdict::UnknownCapability
        );
        let visits = resident.listener.lookup_visits;
        println!(
            "{size} work rows, stale: {visits} visits, {:?}",
            start.elapsed()
        );
        assert_eq!(visits, size);
        assert_eq!(turns(&mut session), turns_before);

        resident.listener.lookup_visits = 0;
        let start = std::time::Instant::now();
        land(&mut resident, &mut session, &issued);
        let visits = resident.listener.lookup_visits;
        println!(
            "{size} work rows, accepted: {visits} visits, {:?}",
            start.elapsed()
        );
        assert_eq!(visits, size);
    }
}
