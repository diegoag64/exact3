use super::*;
use exact_session_host::{InPlaceStyle, ReplayHost, SourceSplice, Through, Verdict};
use std::{io::Read, os::unix::net::UnixStream, time::Instant};

#[derive(Clone, Copy, Debug)]
enum AfterSecure {
    Succeed,
    SettlementFails,
    ObservationFails,
    RecoveryPending,
    ReplaySecure,
}

struct Typing {
    about: About,
    display: String,
    relaunches: Arc<AtomicUsize>,
    ready_calls: Arc<AtomicUsize>,
    discard_secure_disposition: bool,
    after_secure: AfterSecure,
    observation_fails: bool,
}

impl Typing {
    fn is_secure(&self, test_id: &str) -> bool {
        test_id == "secure"
            || (test_id == "plain"
                && matches!(self.after_secure, AfterSecure::ReplaySecure)
                && self.relaunches.load(Relaxed) != 0)
    }

    fn answer(&mut self, record: Record) -> Answer {
        let result = match record {
            Record::Open(url) => Answered::Opened(Ok(url)),
            Record::Url if std::mem::take(&mut self.observation_fails) => {
                return Answer {
                    at: Revisions::default(),
                    result: Err(Box::new(Diagnostic::new(
                        ids::SESSION_REFUSED,
                        OBSERVATION_ERROR,
                    ))),
                };
            }
            Record::Url => Answered::Url("/".into()),
            Record::Requests => Answered::Requests(vec![]),
            Record::Cancelled => Answered::Cancelled(vec![]),
            Record::Relaunch => {
                self.relaunches.fetch_add(1, Relaxed);
                self.display.clear();
                Answered::Relaunched
            }
            Record::Type { test_id, .. } if test_id == "abort" => {
                let (mut carrier, peer) = UnixStream::pair().unwrap();
                drop(peer);
                let error = carrier.read_exact(&mut [0]).unwrap_err();
                assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof);
                return Answer {
                    at: Revisions::default(),
                    result: Err(Box::new(Diagnostic::new(
                        ids::SESSION_REFUSED,
                        "the carrier transport ended before accepting the input",
                    ))),
                };
            }
            Record::Type { test_id, .. } if test_id == "refuse" => input(Verdict::CommitRefused),
            Record::Type { test_id, .. } if test_id == "drop" => input(Verdict::Dropped),
            Record::Type { test_id, text } => {
                self.display = if self.is_secure(&test_id) {
                    "Masked".into()
                } else {
                    text
                };
                input(Verdict::Accepted)
            }
            Record::Press(_) => {
                self.display.push('!');
                input(Verdict::Accepted)
            }
            Record::SetStyle { .. } => {
                self.display.push_str(" styled");
                self.observation_fails = true;
                Answered::StyleSet(exact_session_host::Applied::Kept)
            }
            Record::Texts(_) => Answered::Texts(vec![self.display.clone()]),
            Record::Close => Answered::Closed,
            _ => panic!("unexpected carrier record"),
        };
        Answer {
            at: Revisions::default(),
            result: Ok(result),
        }
    }
}

impl Host for Typing {
    fn about(&self) -> &About {
        &self.about
    }

    fn send(&mut self, record: Record) -> Answer {
        self.send_journaled(record).answer
    }

    fn send_journaled(&mut self, record: Record) -> JournalReceipt {
        let disposition = match &record {
            Record::Type { test_id, .. } => match test_id.as_str() {
                id if self.is_secure(id) && !self.discard_secure_disposition => {
                    JournalDisposition::SecureType
                }
                "refuse" | "drop" | "abort" => JournalDisposition::Omit,
                _ => JournalDisposition::Keep,
            },
            _ => JournalDisposition::Keep,
        };
        let mut answer = self.answer(record);
        let accepted = matches!(
            answer.result,
            Ok(Answered::Input {
                verdict: Verdict::Accepted,
                ..
            })
        );
        if accepted && disposition == JournalDisposition::SecureType {
            match self.after_secure {
                AfterSecure::Succeed | AfterSecure::RecoveryPending | AfterSecure::ReplaySecure => {
                }
                AfterSecure::SettlementFails => {
                    answer.result = Err(Box::new(Diagnostic::new(
                        ids::SESSION_REFUSED,
                        "the carrier could not settle a call after accepting the input",
                    )));
                }
                AfterSecure::ObservationFails => self.observation_fails = true,
            }
        }
        JournalReceipt {
            answer,
            disposition,
        }
    }
}

impl StagedStyle for Typing {
    fn staged_style(
        &mut self,
        _: Record,
        _: &str,
        _: Box<dyn FnOnce() -> Result<(), String> + '_>,
    ) -> Result<StyleAccepted, (Revisions, Box<Diagnostic>)> {
        panic!("the typing fixture stages no edits")
    }
}

impl InPlaceStyle for Typing {
    fn edit_holder(&self) -> &exact_session_host::lease::Holder {
        unreachable!()
    }

    fn send_style(&mut self, _: Record, _: CheckedStyle<'_>) -> Answer {
        unreachable!()
    }

    fn send_token(&mut self, _: Record, _: CheckedToken<'_>) -> Answer {
        unreachable!()
    }

    fn send_inverse(&mut self, _: Record, _: &SourceSplice) -> Answer {
        unreachable!()
    }

    fn ready(&mut self) -> Result<(), String> {
        self.ready_calls.fetch_add(1, Relaxed);
        if matches!(self.after_secure, AfterSecure::RecoveryPending) && self.display == "Masked" {
            self.display = "Reloading".into();
            return Err("the carrier has recovery pending".into());
        }
        Ok(())
    }

    fn decide_edit(&mut self, _: bool) -> Result<Option<Revisions>, String> {
        unreachable!()
    }

    fn position(&mut self, _: bool) -> Result<Reopened, String> {
        unreachable!()
    }

    fn replay_checkpoint(&mut self, replay: &mut ReplayHost<'_>) -> Result<(), String> {
        assert!(matches!(
            self.send(Record::Relaunch).result,
            Ok(Answered::Relaunched)
        ));
        replay(self)
    }

    fn replay_style_at(&mut self, _: Record, _: &Place) -> Answer {
        unreachable!()
    }
}

impl ScopedStyle for Typing {
    fn calls(&mut self) -> &mut dyn HostedCalls {
        self
    }
}

impl HostedCalls for Typing {
    fn replay_point(&self) -> ReplayPoint {
        ReplayPoint {
            events: 0,
            edits: 0,
            answer: 0,
            pending_calls: false,
        }
    }

    fn observe(&mut self) -> Result<Reopened, String> {
        if std::mem::take(&mut self.observation_fails) {
            return Err(OBSERVATION_ERROR.into());
        }
        Ok(Reopened {
            at: Revisions::default(),
            url: "/".into(),
            work: vec![],
        })
    }

    fn reopen(&mut self, _: ReplayPoint, _: ReplayCheck<'_>) -> Result<Reopened, String> {
        panic!("a checkpoint crossing the secure marker entered the scoped candidate")
    }

    fn set_wake(&mut self, _: Option<HostWake>) {}

    fn wake(&mut self) -> Result<(), String> {
        Ok(())
    }
}

fn input(verdict: Verdict) -> Answered {
    Answered::Input {
        verdict,
        through: Through::Engine("typing fixture".into()),
    }
}

const OBSERVATION_ERROR: &str = "the observation transport ended after acceptance";

const SAMPLE: &str = "sample-outer-journal-8642";

fn typing(id: &str, text: &str) -> Record {
    Record::Type {
        test_id: id.into(),
        text: text.into(),
    }
}

#[derive(Clone, Copy, Debug)]
enum Form {
    Plain,
    InPlace,
    Staged,
    Scoped,
}

fn typing_session(
    relaunches: Arc<AtomicUsize>,
    discard_secure_disposition: bool,
    form: Form,
    after_secure: AfterSecure,
) -> Running {
    typing_session_with_ready(
        relaunches,
        Arc::default(),
        discard_secure_disposition,
        form,
        after_secure,
    )
}

fn typing_session_with_ready(
    relaunches: Arc<AtomicUsize>,
    ready_calls: Arc<AtomicUsize>,
    discard_secure_disposition: bool,
    form: Form,
    after_secure: AfterSecure,
) -> Running {
    let launch = move || {
        Box::new(Typing {
            about: Staged::new().about,
            display: String::new(),
            relaunches: relaunches.clone(),
            ready_calls: ready_calls.clone(),
            discard_secure_disposition,
            after_secure,
            observation_fails: false,
        })
    };
    let hosts = Hosts::default();
    let hosts = match form {
        Form::Plain => hosts.carrier("staged", Arc::new(move |_, _| Ok(launch()))),
        Form::InPlace => {
            hosts.carrier_with_in_place_style("staged", Arc::new(move |_, _| Ok(launch())))
        }
        Form::Staged | Form::Scoped => hosts.carrier_with_staged_style(
            "staged",
            Arc::new(move |_, _| {
                let host = launch();
                Ok(match form {
                    Form::Scoped => Launched::Scoped(host),
                    _ => host.into(),
                })
            }),
        ),
    };
    let dir = std::env::temp_dir().join(format!("ex3-secure-journal-{}", std::process::id()));
    Running::new(hosts, &dir, None, None)
}

fn check_secure_journal(
    prefix_types: usize,
    discard_secure_disposition: bool,
    form: Form,
) -> Result<(), &'static str> {
    let relaunches = Arc::new(AtomicUsize::new(0));
    let mut running = typing_session(
        relaunches.clone(),
        discard_secure_disposition,
        form,
        AfterSecure::Succeed,
    );
    let verdict_is = |answer: Answer, expected: Verdict| {
        assert!(
            matches!(answer.result, Ok(Answered::Input { verdict, .. }) if verdict == expected)
        );
    };
    let visible = |running: &mut Running, expected: &str| {
        assert!(
            matches!(record(running, Record::Texts("status".into())).result,
            Ok(Answered::Texts(texts)) if texts == [expected])
        );
    };
    assert!(matches!(
        record(&mut running, Record::Open("/".into())).result,
        Ok(Answered::Opened(Ok(_)))
    ));
    for _ in 0..prefix_types {
        verdict_is(
            record(&mut running, typing("plain", "Ordinary")),
            Verdict::Accepted,
        );
    }
    let plain = running.checkpoint("staged");
    assert!(matches!(running.held["staged"].journal.last(),
        Some(Sent::Record(Record::Type { text, .. })) if text == "Ordinary"));
    running.reopen("staged", &plain).unwrap();
    visible(&mut running, "Ordinary");

    verdict_is(
        record(&mut running, typing("secure", SAMPLE)),
        Verdict::Accepted,
    );
    let secure = running.checkpoint("staged");
    let (index, digest) = api::parse_checkpoint(&plain).unwrap();
    let journal = &running.held["staged"].journal;
    let snapshot = format!("{journal:?}");
    let stored = running.check_host_journal("staged", index as usize, SAMPLE);
    let same_journal = |running: &Running| {
        assert_eq!(format!("{:?}", running.held["staged"].journal), snapshot);
    };
    let input = journal.last().unwrap().digest_input();
    let started = Instant::now();
    let reopened = running.reopen("staged", &secure);
    let attempts = relaunches.load(Relaxed) - 1;
    println!(
        "prefix {index}, digest input {} bytes: secure reopen dispatched {attempts} relaunches in {:?}",
        input.len(),
        started.elapsed()
    );
    if stored == Err("the outer journal retained the typed sample") {
        assert!(reopened.is_ok());
        assert_eq!(attempts, 1);
    }
    stored?;
    assert_eq!(input.as_bytes(), b"SecureType");
    assert_eq!(
        secure,
        api::checkpoint(index + 1, crate::digest(digest, b"SecureType"))
    );
    let refuse = reopened.unwrap_err();
    assert_eq!(refuse.code, Code::NotReproduced);
    assert!(refuse.message.contains(&format!("event {index}")));
    assert_eq!(attempts, 0);
    assert_eq!(running.checkpoint("staged"), secure);
    same_journal(&running);
    visible(&mut running, "Masked");

    for (id, verdict) in [
        ("refuse", Verdict::CommitRefused),
        ("drop", Verdict::Dropped),
    ] {
        verdict_is(record(&mut running, typing(id, SAMPLE)), verdict);
        assert_eq!(running.checkpoint("staged"), secure);
        same_journal(&running);
        visible(&mut running, "Masked");
    }
    assert!(record(&mut running, typing("abort", SAMPLE))
        .result
        .is_err());
    assert_eq!(running.checkpoint("staged"), secure);
    same_journal(&running);
    visible(&mut running, "Masked");
    verdict_is(
        record(&mut running, Record::Press("continue".into())),
        Verdict::Accepted,
    );
    visible(&mut running, "Masked!");
    verdict_is(
        record(&mut running, typing("secure", SAMPLE)),
        Verdict::Accepted,
    );
    let later = running.checkpoint("staged");
    let refusal = running.reopen("staged", &later).unwrap_err();
    assert_eq!(refusal.code, Code::NotReproduced);
    assert!(refusal.message.contains(&format!("event {index}")));
    assert_eq!(running.checkpoint("staged"), later);
    assert_eq!(relaunches.load(Relaxed), 1);

    running.reopen("staged", &plain).unwrap();
    visible(&mut running, "Ordinary");
    record(&mut running, Record::Press("continue".into()))
        .result
        .unwrap();
    let after_press = running.checkpoint("staged");
    running.reopen("staged", &after_press).unwrap();
    visible(&mut running, "Ordinary!");
    Ok(())
}

#[test]
fn outer_journal_omits_a_secure_type_record() {
    for prefix_types in [1, 15] {
        assert_eq!(
            check_secure_journal(prefix_types, false, Form::Staged),
            Ok(())
        );
    }
}

#[test]
fn seeded_lost_disposition_exposes_a_secure_journal_record() {
    for form in [Form::Staged, Form::Plain, Form::InPlace] {
        for prefix_types in [1, 15] {
            assert_eq!(
                check_secure_journal(prefix_types, true, form),
                Err("the outer journal retained the typed sample"),
                "{form:?}"
            );
        }
    }
}

#[test]
fn plain_carrier_keeps_the_secure_disposition() {
    for prefix_types in [1, 15] {
        assert_eq!(
            check_secure_journal(prefix_types, false, Form::Plain),
            Ok(())
        );
    }
}

#[test]
fn in_place_carrier_keeps_the_secure_disposition() {
    for prefix_types in [1, 15] {
        assert_eq!(
            check_secure_journal(prefix_types, false, Form::InPlace),
            Ok(())
        );
    }
}

#[test]
fn scoped_reopen_refuses_before_the_candidate() {
    for prefix in [2, 16] {
        let relaunches = Arc::new(AtomicUsize::new(0));
        let mut running = typing_session(
            relaunches.clone(),
            false,
            Form::Scoped,
            AfterSecure::Succeed,
        );
        assert!(matches!(
            record(&mut running, Record::Open("/".into())).result,
            Ok(Answered::Opened(Ok(_)))
        ));
        for _ in 1..prefix {
            assert!(matches!(
                record(&mut running, typing("plain", "Ordinary")).result,
                Ok(Answered::Input {
                    verdict: Verdict::Accepted,
                    ..
                })
            ));
        }
        assert!(matches!(
            record(&mut running, typing("secure", SAMPLE)).result,
            Ok(Answered::Input {
                verdict: Verdict::Accepted,
                ..
            })
        ));
        let checkpoint = running.checkpoint("staged");
        let started = Instant::now();
        let refusal = running.reopen("staged", &checkpoint).unwrap_err();
        assert_eq!(refusal.code, Code::NotReproduced);
        assert!(refusal.message.contains(&format!("event {prefix}")));
        assert_eq!(running.checkpoint("staged"), checkpoint);
        assert_eq!(relaunches.load(Relaxed), 0);
        println!(
            "scoped prefix {prefix}: secure reopen dispatched 0 candidates in {:?}",
            started.elapsed()
        );
    }
}

fn check_failed_after_acceptance(form: Form, window: AfterSecure, prefix: usize) {
    let relaunches = Arc::new(AtomicUsize::new(0));
    let mut running = typing_session(relaunches.clone(), false, form, window);
    assert!(matches!(
        record(&mut running, Record::Open("/".into())).result,
        Ok(Answered::Opened(Ok(_)))
    ));
    for _ in 1..prefix {
        let answer = record(&mut running, typing("plain", "Ordinary"));
        assert!(matches!(
            answer.result,
            Ok(Answered::Input {
                verdict: Verdict::Accepted,
                ..
            })
        ));
    }
    let before = running.checkpoint("staged");
    let (index, digest) = api::parse_checkpoint(&before).unwrap();
    assert_eq!(index as usize, prefix);
    let result = running.record(
        "staged",
        serde_json::to_value(typing("secure", SAMPLE)).unwrap(),
    );
    match window {
        AfterSecure::SettlementFails => {
            let Ok(Said::Host(answer)) = result else {
                panic!("expected the carrier's settlement diagnostic");
            };
            let error = serde_json::from_value::<Answer>(answer)
                .unwrap()
                .result
                .unwrap_err();
            assert_eq!(
                error.message,
                "the carrier could not settle a call after accepting the input"
            );
        }
        AfterSecure::ObservationFails => assert_eq!(
            result.unwrap_err().message,
            match form {
                Form::Scoped => OBSERVATION_ERROR,
                _ => "the host did not answer its URL and requests",
            }
        ),
        AfterSecure::Succeed | AfterSecure::RecoveryPending | AfterSecure::ReplaySecure => {
            unreachable!()
        }
    }
    assert!(matches!(
        record(&mut running, Record::Texts("status".into())).result,
        Ok(Answered::Texts(texts)) if texts == ["Masked"]
    ));
    let checkpoint = running.checkpoint("staged");
    assert_eq!(
        checkpoint,
        api::checkpoint(index + 1, crate::digest(digest, b"SecureType")),
        "the accepted secure type must advance the checkpoint even when its call fails"
    );
    running
        .check_host_journal("staged", prefix, SAMPLE)
        .unwrap();
    let digest_bytes = running.held["staged"].journal[prefix].digest_input().len();
    assert_eq!(digest_bytes, 10);
    let start = Instant::now();
    let refusal = running.reopen("staged", &checkpoint).unwrap_err();
    assert_eq!(refusal.code, Code::NotReproduced);
    assert!(refusal.message.contains(&format!("event {index}")));
    assert_eq!(relaunches.load(Relaxed), 0);
    assert_eq!(running.checkpoint("staged"), checkpoint);
    println!("{form:?} {window:?}, prefix {prefix}: {digest_bytes} digest bytes and no replay dispatch in {:?}", start.elapsed());
}

#[test]
fn secure_type_keeps_its_barrier_after_settlement_fails() {
    for form in [Form::Plain, Form::InPlace, Form::Staged, Form::Scoped] {
        for prefix in [2, 16] {
            check_failed_after_acceptance(form, AfterSecure::SettlementFails, prefix);
        }
    }
}

#[test]
fn secure_type_keeps_its_barrier_after_observation_fails() {
    for form in [Form::Plain, Form::InPlace, Form::Staged, Form::Scoped] {
        for prefix in [2, 16] {
            check_failed_after_acceptance(form, AfterSecure::ObservationFails, prefix);
        }
    }
}

#[test]
fn seeded_secure_marker_retains_typed_sample() {
    let relaunches = Arc::new(AtomicUsize::new(0));
    for (prefix, clears_at_reopen) in [2, 16]
        .into_iter()
        .flat_map(|prefix| [false, true].map(|clears_at_reopen| (prefix, clears_at_reopen)))
    {
        let mut running = typing_session(
            relaunches.clone(),
            false,
            Form::Staged,
            AfterSecure::Succeed,
        );
        record(&mut running, Record::Open("/".into()));
        for _ in 1..prefix {
            record(&mut running, typing("plain", "Ordinary"));
        }
        let plain = running.checkpoint("staged");
        let (index, digest) = api::parse_checkpoint(&plain).unwrap();
        record(&mut running, typing("secure", SAMPLE));
        let retained =
            |running: &Running| running.check_host_journal("staged", index as usize, SAMPLE);
        assert_eq!(retained(&running), Ok(()));

        let entry = running
            .held
            .get_mut("staged")
            .unwrap()
            .journal
            .last_mut()
            .unwrap();
        *entry = Sent::SeededSecureType(typing("secure", SAMPLE));
        assert!(
            matches!(entry, Sent::SeededSecureType(Record::Type { text, .. }) if text == SAMPLE)
        );
        assert_eq!(entry.digest_input().as_bytes(), b"SecureType");
        let leaked = Err("the outer journal retained the typed sample");
        assert_eq!(retained(&running), leaked);

        let secure = running.checkpoint("staged");
        assert_eq!(
            secure,
            api::checkpoint(index + 1, crate::digest(digest, b"SecureType"))
        );
        if clears_at_reopen {
            running.held.get_mut("staged").unwrap().journal[index as usize] = Sent::SecureType;
        }
        let attempts = relaunches.load(Relaxed);
        let refusal = running.reopen("staged", &secure).unwrap_err();
        assert_eq!(refusal.code, Code::NotReproduced);
        assert!(refusal.message.contains(&format!("event {index}")));
        assert_eq!(relaunches.load(Relaxed), attempts);
        assert_eq!(
            retained(&running),
            if clears_at_reopen { Ok(()) } else { leaked }
        );
        running.reopen("staged", &plain).unwrap();
    }
}

fn hold_secure_checkpoint(running: &mut Running, prefix: usize) -> String {
    assert!(matches!(
        record(running, Record::Open("/".into())).result,
        Ok(Answered::Opened(Ok(_)))
    ));
    for _ in 1..prefix {
        assert!(matches!(
            record(running, typing("plain", "Ordinary")).result,
            Ok(Answered::Input {
                verdict: Verdict::Accepted,
                ..
            })
        ));
    }
    assert!(matches!(
        record(running, typing("secure", SAMPLE)).result,
        Ok(Answered::Input {
            verdict: Verdict::Accepted,
            ..
        })
    ));
    running
        .check_host_journal("staged", prefix, SAMPLE)
        .unwrap();
    running.checkpoint("staged")
}

fn assert_secure_checkpoint_preserved(running: &mut Running, checkpoint: &str) {
    let answer = running
        .held
        .get_mut("staged")
        .unwrap()
        .host
        .send(Record::Texts("status".into()));
    assert!(matches!(answer.result, Ok(Answered::Texts(texts)) if texts == ["Masked"]));
    assert_eq!(running.checkpoint("staged"), checkpoint);
}

#[test]
fn plain_style_refuses_before_dispatch_when_rollback_crosses_a_secure_marker() {
    let dir = std::env::temp_dir().join(format!("ex-style-secure-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("app.contract");
    let source = "component App\n  view\n    column padding=12 testId=\"sample\"\n";
    std::fs::write(&path, source).unwrap();
    for prefix in [2, 16] {
        let relaunches = Arc::new(AtomicUsize::new(0));
        let ready_calls = Arc::new(AtomicUsize::new(0));
        let mut running = typing_session_with_ready(
            relaunches.clone(),
            ready_calls.clone(),
            false,
            Form::Plain,
            AfterSecure::Succeed,
        );
        running.app = Some(path.clone());
        let checkpoint = hold_secure_checkpoint(&mut running, prefix);
        let start = Instant::now();
        let result = running.edit_style(
            "staged",
            Some("sample".into()),
            "padding".into(),
            "16".into(),
            None,
            None,
        );
        assert_eq!(
            (relaunches.load(Relaxed), ready_calls.load(Relaxed)),
            (0, 0),
            "{result:?}"
        );
        let refusal = result.unwrap_err();
        assert_eq!(refusal.code, Code::EditRefused);
        assert!(
            refusal.message.contains("rollback")
                && refusal.message.contains(&format!("event {prefix}")),
            "{refusal:?}"
        );
        assert_secure_checkpoint_preserved(&mut running, &checkpoint);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

        let held = running.held.get_mut("staged").unwrap();
        let refusal = held.reopen_by_records(prefix + 1).unwrap_err();
        assert!(refusal.contains(&format!("event {prefix}")), "{refusal}");
        assert_eq!(relaunches.load(Relaxed), 0);
        assert_secure_checkpoint_preserved(&mut running, &checkpoint);
        println!("plain prefix {prefix}: style and direct replay dispatched 0 relaunches and 0 ready calls in {:?}", start.elapsed());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn in_place_reopen_refuses_a_secure_checkpoint_before_ready() {
    for prefix in [2, 16] {
        let relaunches = Arc::new(AtomicUsize::new(0));
        let ready_calls = Arc::new(AtomicUsize::new(0));
        let mut running = typing_session_with_ready(
            relaunches.clone(),
            ready_calls.clone(),
            false,
            Form::InPlace,
            AfterSecure::RecoveryPending,
        );
        let checkpoint = hold_secure_checkpoint(&mut running, prefix);
        let before = ready_calls.load(Relaxed);
        let start = Instant::now();
        let refusal = running.reopen("staged", &checkpoint).unwrap_err();
        assert_eq!(
            (relaunches.load(Relaxed), ready_calls.load(Relaxed) - before),
            (0, 0),
            "{refusal:?}"
        );
        assert_eq!(refusal.code, Code::NotReproduced);
        assert!(refusal.message.contains(&format!("event {prefix}")));
        assert_secure_checkpoint_preserved(&mut running, &checkpoint);
        println!(
            "in-place prefix {prefix}: reopen dispatched 0 relaunches and 0 ready calls in {:?}",
            start.elapsed()
        );
    }
}

#[test]
#[ignore = "replay must define which checkpoints to invalidate when capture changes"]
fn successful_replay_cannot_keep_clear_input_reclassified_as_secure() {
    let mut failures = Vec::new();
    for form in [Form::Plain, Form::InPlace] {
        let relaunches = Arc::new(AtomicUsize::new(0));
        let mut running =
            typing_session(relaunches.clone(), false, form, AfterSecure::ReplaySecure);
        record(&mut running, Record::Open("/".into()))
            .result
            .unwrap();
        record(&mut running, typing("plain", SAMPLE))
            .result
            .unwrap();
        let plain = running.checkpoint("staged");
        assert_eq!(
            running.check_host_journal("staged", 1, SAMPLE),
            Err("the outer journal retained the typed sample")
        );
        match running.reopen("staged", &plain) {
            Err(refusal) => assert_eq!(refusal.code, Code::NotReproduced),
            Ok(_) => {
                assert_eq!(relaunches.load(Relaxed), 1);
                let held = running.held.get_mut("staged").unwrap();
                assert!(matches!(
                    held.host.send(Record::Texts("status".into())).result,
                    Ok(Answered::Texts(texts)) if texts == ["Masked"]
                ));
                let retained = running.check_host_journal("staged", 1, SAMPLE);
                let digest_unchanged = running.checkpoint("staged") == plain;
                if retained.is_err() || digest_unchanged {
                    failures.push((form, retained, digest_unchanged));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "successful replay kept the old entry or digest: {failures:?}"
    );
}
