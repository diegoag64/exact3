//! The interim host, the session's own engine behind the host interface, passes the check,
//! and each seeded host, the interim host with one behaviour mutated, is refused at the step
//! that shows it.
use exact_session_host::{About, Answer, Answered, CapabilityInfo, Host, Record, Through};
use exact_session_host_conformance::{conform, conform_with, Refusal, Report, Unreached};
use exact_session_host_interim::Interim;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn app() -> PathBuf {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../apps/notes");
    app.canonicalize().expect("the notes app")
}

/// A directory under /tmp, short enough for a socket's path, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = PathBuf::from(format!("/tmp/exh-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_interim_host_conforms() {
    let scratch = Scratch::new("interim");
    let mut host = Interim::launch(&app(), &scratch.0.join("host")).expect("the host launches");
    let failures = conform(&mut host, &app(), &scratch.0).expect("the check runs");
    assert_eq!(failures, []);
}

/// A mutation of one behaviour a host claims, made on the interim host's answers.
#[derive(Clone, Copy, PartialEq)]
enum Seed {
    /// No mutation.
    None,
    /// Says an input took the platform's path; this host has none.
    ClaimsThePlatform,
    /// Answers no cancellation.
    DropsACancellation,
    /// Answers the texts it read before the last applied revision, claiming that revision.
    AnswersStaleTexts,
    /// States it refuses `inspect`, and answers it.
    AcceptsARefusedVerb,
    /// Answers a relaunch and keeps the running app.
    KeepsStateOnRelaunch,
    /// Delivers a completion released by another session as if it were its own.
    AcceptsAnotherSessionsCompletion,
    /// Reports twice every applied and presented revision.
    DoublesRevisions,
    /// Reports presented revision zero on every read of texts.
    PresentedGoesBack,
    /// Declares a platform and says every input took its path, while calling the engine.
    ClaimsADeclaredPlatform,
    /// Reports every released request with another target.
    AltersRequestTargets,
    /// Reports every released request with a header added.
    AltersRequestHeaders,
    /// States it refuses `press`, and refuses each press by name.
    RefusesPress,
    /// Refuses each press by name without stating it refuses `press`.
    RefusesPressUnstated,
}

struct Seeded {
    host: Interim,
    seed: Seed,
    about: About,
    /// Each test id's texts as last read, and the revision they were read at.
    read: BTreeMap<String, (u64, Vec<String>)>,
    /// Every capability it released.
    own: Vec<CapabilityInfo>,
}

impl Host for Seeded {
    fn about(&self) -> &About {
        &self.about
    }

    fn send(&mut self, record: Record) -> Answer {
        if self.seed == Seed::KeepsStateOnRelaunch && record == Record::Relaunch {
            let at = self.host.send(Record::Revisions).at;
            return Answer {
                at,
                result: Ok(Answered::Relaunched),
            };
        }
        let refuse = matches!(self.seed, Seed::RefusesPress | Seed::RefusesPressUnstated);
        if refuse && matches!(record, Record::Press(_)) {
            let at = self.host.send(Record::Revisions).at;
            let mut about = self.about.clone();
            about.refuses = vec!["press".into()];
            let result = Err(Box::new(about.refusal("press")));
            return Answer { at, result };
        }
        let record = match (self.seed, record) {
            (Seed::AcceptsAnotherSessionsCompletion, Record::Reply { capability, reply }) => {
                let own = self.own.iter().find(|c| c.ticket == capability.ticket);
                let capability = own.cloned().unwrap_or(capability);
                Record::Reply { capability, reply }
            }
            (_, record) => record,
        };
        let mut answer = self.host.send(record.clone());
        if let Ok(Answered::Requests(work)) = &answer.result {
            self.own.extend(work.iter().map(|w| w.capability.clone()));
        }
        match self.seed {
            Seed::DoublesRevisions => {
                answer.at.applied *= 2;
                answer.at.presented *= 2;
            }
            Seed::PresentedGoesBack if matches!(record, Record::Texts(_)) => {
                answer.at.presented = 0
            }
            _ => {}
        }
        match (self.seed, &record, &mut answer.result) {
            (
                Seed::ClaimsThePlatform | Seed::ClaimsADeclaredPlatform,
                _,
                Ok(Answered::Input { through, .. }),
            ) => *through = Through::Platform,
            (Seed::AltersRequestTargets, _, Ok(Answered::Requests(work))) => {
                work.iter_mut().for_each(|w| w.target = "elsewhere".into())
            }
            (Seed::AltersRequestHeaders, _, Ok(Answered::Requests(work))) => {
                (work.iter_mut()).for_each(|w| w.headers.push(("x-seeded".into(), "1".into())))
            }
            (Seed::DropsACancellation, _, Ok(Answered::Cancelled(tickets))) => tickets.clear(),
            (Seed::AnswersStaleTexts, Record::Texts(id), Ok(Answered::Texts(texts))) => {
                let now = (answer.at.applied, texts.clone());
                match self.read.insert(id.clone(), now) {
                    Some((then, old)) if then < answer.at.applied => *texts = old,
                    _ => {}
                }
            }
            _ => {}
        }
        answer
    }
}

/// The step and the observation where the check first refuses the seeded host.
fn refused(seed: Seed, name: &str) -> Option<(String, &'static str)> {
    let failures = report(seed, name, None).failures;
    failures.into_iter().next().map(|f| (f.step, f.what))
}

/// The check's report on the seeded host, with the platform's witness when one is given.
fn report(seed: Seed, name: &str, witness: Option<&mut dyn FnMut() -> u64>) -> Report {
    let scratch = Scratch::new(name);
    let host = Interim::launch(&app(), &scratch.0.join("host")).expect("the host launches");
    let mut about = host.about().clone();
    match seed {
        Seed::AcceptsARefusedVerb => about.refuses.push("inspect".into()),
        Seed::RefusesPress => about.refuses.push("press".into()),
        Seed::ClaimsADeclaredPlatform => about.platform = Some("seeded".into()),
        _ => {}
    }
    let read = BTreeMap::new();
    let mut seeded = Seeded {
        host,
        seed,
        about,
        read,
        own: vec![],
    };
    conform_with(&mut seeded, &app(), &scratch.0, witness).expect("the check runs")
}

fn at(step: &str, what: &'static str) -> Option<(String, &'static str)> {
    Some((step.into(), what))
}

#[test]
fn seeded_a_host_that_claims_the_platform_path_it_did_not_take() {
    let first = refused(Seed::ClaimsThePlatform, "platform");
    assert_eq!(first, at("press a row", "through"));
}

#[test]
fn seeded_a_host_that_drops_a_cancellation() {
    let first = refused(Seed::DropsACancellation, "dropped");
    assert_eq!(first, at("Back cancels the detail request", "cancelled"));
}

#[test]
fn seeded_a_host_that_answers_texts_from_before_the_last_applied_revision() {
    let first = refused(Seed::AnswersStaleTexts, "stale");
    assert_eq!(first, at("reply with the list", "texts"));
}

#[test]
fn seeded_a_host_that_accepts_a_record_it_states_it_refuses() {
    let first = refused(Seed::AcceptsARefusedVerb, "accepts");
    let step = "inspect a title: its declaration and its colour's token";
    assert_eq!(first, at(step, "refuses"));
}

#[test]
fn seeded_a_host_whose_relaunch_keeps_state() {
    let first = refused(Seed::KeepsStateOnRelaunch, "keeps");
    assert_eq!(first, at("relaunch", "relaunch"));
}

#[test]
fn seeded_a_host_that_accepts_another_sessions_completion() {
    let first = refused(Seed::AcceptsAnotherSessionsCompletion, "cross");
    assert_eq!(
        first,
        at("reply with the list", "another session's completion")
    );
}

#[test]
fn seeded_a_host_that_doubles_its_revisions() {
    let first = refused(Seed::DoublesRevisions, "double");
    assert_eq!(first, at("open / cold", "revisions"));
}

#[test]
fn seeded_a_host_whose_presented_revision_goes_backwards() {
    let first = refused(Seed::PresentedGoesBack, "back");
    assert_eq!(first, at("open / cold", "revisions"));
}

/// No platform delivered an input to the interim host, whatever it declares.
fn nothing_delivered() -> u64 {
    0
}

#[test]
fn seeded_a_host_that_claims_its_declared_platform_against_the_witness() {
    let mut witness = nothing_delivered;
    let failures = report(
        Seed::ClaimsADeclaredPlatform,
        "declared",
        Some(&mut witness),
    )
    .failures;
    let first = failures.into_iter().next().map(|f| (f.step, f.what));
    assert_eq!(first, at("press a row", "witness"));
}

/// Without a witness the claim is unchecked: this is why each host with a platform
/// supplies one.
#[test]
fn a_declared_platform_claim_is_unchecked_without_a_witness() {
    assert_eq!(refused(Seed::ClaimsADeclaredPlatform, "unwitnessed"), None);
}

#[test]
fn the_interim_host_conforms_against_a_witness_of_no_platform_input() {
    let mut witness = nothing_delivered;
    let checked = report(Seed::None, "witnessed", Some(&mut witness));
    assert_eq!(checked, Report::default());
}

#[test]
fn seeded_a_host_that_changes_released_request_targets() {
    let first = refused(Seed::AltersRequestTargets, "target");
    assert_eq!(first, at("open / cold", "requests"));
}

#[test]
fn seeded_a_host_that_changes_released_request_headers() {
    let first = refused(Seed::AltersRequestHeaders, "headers");
    assert_eq!(first, at("open / cold", "requests"));
}

/// A refusal the host stated and answered by name is not a failure; what depends on the
/// refused press is reported once, as not reached.
#[test]
fn a_host_that_refuses_press_by_name_is_refused_there_and_not_failed() {
    let checked = report(Seed::RefusesPress, "press", None);
    assert_eq!(checked.failures, []);
    let step = "press a row".to_string();
    assert_eq!(
        checked.refused,
        [Refusal {
            step,
            verb: "press"
        }]
    );
    let [Unreached { verb, steps }] = &checked.unreached[..] else {
        panic!(
            "one report of what was not reached: {:?}",
            checked.unreached
        );
    };
    assert_eq!(
        (*verb, steps[0].as_str()),
        ("press", "Back cancels the detail request")
    );
}

#[test]
fn seeded_a_host_that_refuses_a_verb_it_did_not_state() {
    let first = refused(Seed::RefusesPressUnstated, "unstated");
    assert_eq!(first, at("press a row", "refuses"));
}
