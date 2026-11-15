//! The slice's acceptance over the interim engine, and the seeded mutations it refuses.
use exact_engine_api::*;
use exact_engine_interim::{Capability, Interim};
use std::path::{Path, PathBuf};

fn app() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes")
}

fn report<E: Engine>(engine: &mut E) -> exact_engine_slice::Report {
    let report = exact_engine_slice::run(engine, &app()).expect("slice.toml reads");
    for (i, o) in report.0.iter().enumerate() {
        println!("{:>2} {:<5} {} {:?}", i + 1, o.holds, o.name, o.failed);
    }
    report
}

fn interim() -> Interim {
    Interim::new(&app().join("app.contract"), 1).expect("the notes app compiles")
}

#[test]
fn notes_slice() {
    let failures = report(&mut interim()).failures();
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The interim with one behaviour mutated.
struct Seeded(Interim, Seed);
#[derive(PartialEq)]
enum Seed {
    AcceptsLateReplies,
    RunsNewestFirst,
    OpensAnyUrl,
    ForgetsCancellations,
    LosesWrites,
}

impl Engine for Seeded {
    type Capability = Capability;
    fn info(c: &Capability) -> CapabilityInfo {
        Interim::info(c)
    }
    fn post(&mut self, event: Event) -> Verdict {
        let verdict = self.0.post(event);
        if self.1 == Seed::RunsNewestFirst {
            self.0.posted().rotate_right(1);
        }
        verdict
    }
    fn run(&mut self) -> Verdict {
        self.0.run()
    }
    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        self.0.sync(question)
    }
    fn deliver(&mut self, c: &Capability, reply: Reply) -> Verdict {
        match self.0.deliver(c, reply) {
            _ if self.1 == Seed::AcceptsLateReplies => Verdict::Accepted,
            v => v,
        }
    }
    fn take_work(&mut self) -> Vec<Work<Capability>> {
        self.0.take_work()
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        match self.0.take_cancelled() {
            _ if self.1 == Seed::ForgetsCancellations => vec![],
            t => t,
        }
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        self.0.take_revision()
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        match self.0.open(url) {
            Err(_) if self.1 == Seed::OpensAnyUrl => Ok(url.into()),
            r => r,
        }
    }
    fn url(&self) -> String {
        self.0.url()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        let mut turns = self.0.turns(from);
        if self.1 == Seed::LosesWrites {
            turns.iter_mut().for_each(|t| t.writes.clear());
        }
        turns
    }
}

/// The steps a seed's run gets wrong, each with the observations that refused it.
fn refused(seed: Seed) -> Vec<(String, Vec<String>)> {
    let report = report(&mut Seeded(interim(), seed));
    let wrong = report.0.iter().filter(|o| o.wrong().is_some());
    wrong
        .map(|o| {
            (
                o.name.clone(),
                o.failed.iter().map(|f| f.0.clone()).collect(),
            )
        })
        .collect()
}

fn at(name: &str, observations: &[&str]) -> (String, Vec<String>) {
    (
        name.into(),
        observations.iter().map(|s| s.to_string()).collect(),
    )
}

#[test]
fn seeded_a_late_or_repeated_reply_reported_accepted() {
    assert_eq!(
        refused(Seed::AcceptsLateReplies),
        [
            at("reply to the cancelled request", &["verdict"]),
            at("reply again", &["verdict"]),
        ]
    );
}

#[test]
fn seeded_the_posted_queue_run_newest_first() {
    assert_eq!(
        refused(Seed::RunsNewestFirst),
        [
            at("type and save, posted together, run in order", &["work"]),
            at(
                "a Back with nowhere to go waits its turn: the question after it sees the press",
                &["shows", "url", "cancelled"],
            ),
            at("open / again: the detail request cancelled", &["cancelled"]),
        ]
    );
}

#[test]
fn seeded_open_accepting_a_url_no_route_matches() {
    assert_eq!(
        refused(Seed::OpensAnyUrl),
        [at("open a URL no route matches", &["verdict"])]
    );
}

#[test]
fn seeded_a_cancellation_never_reported() {
    assert_eq!(
        refused(Seed::ForgetsCancellations),
        [
            at("Back cancels the detail request", &["cancelled"]),
            at(
                "the save lands: the list asked again, forced, in the reply's turn, superseding the last",
                &["cancelled"],
            ),
            at("open / again: the detail request cancelled", &["cancelled"]),
        ]
    );
}

/// An awaited step that fails for another reason than the one it names is a failure.
#[test]
fn seeded_an_accepted_input_that_writes_nothing() {
    assert_eq!(
        refused(Seed::LosesWrites),
        [
            at("type into the field", &["writes", "source"]),
            at(
                "a write carries its assignment's range",
                &["writes", "source"]
            ),
        ]
    );
}
