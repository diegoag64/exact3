//! The interim host, the session's own engine behind the host interface, passes the check,
//! and each seeded host, the interim host with one behaviour mutated, is refused at the step
//! that shows it.
use exact_session_host::{About, Answer, Answered, Host, Record, Through};
use exact_session_host_conformance::conform;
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
}

struct Seeded {
    host: Interim,
    seed: Seed,
    about: About,
    /// Each test id's texts as last read, and the revision they were read at.
    read: BTreeMap<String, (u64, Vec<String>)>,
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
        let mut answer = self.host.send(record.clone());
        match (self.seed, &record, &mut answer.result) {
            (Seed::ClaimsThePlatform, _, Ok(Answered::Input { through, .. })) => {
                *through = Through::Platform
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
    let scratch = Scratch::new(name);
    let host = Interim::launch(&app(), &scratch.0.join("host")).expect("the host launches");
    let mut about = host.about().clone();
    if seed == Seed::AcceptsARefusedVerb {
        about.refuses.push("inspect".into());
    }
    let read = BTreeMap::new();
    let mut seeded = Seeded {
        host,
        seed,
        about,
        read,
    };
    let failures = conform(&mut seeded, &app(), &scratch.0).expect("the check runs");
    failures.into_iter().next().map(|f| (f.step, f.what))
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
