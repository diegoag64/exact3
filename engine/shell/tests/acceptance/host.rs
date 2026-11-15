use super::notes_fixture as notes;
use super::*;
use exact_scene::{Producer, Snapshot};
struct Wide;
impl Platform for Wide {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        Metrics {
            width: (text.chars().count() as f32 * size).min(width),
            height: size * 2.,
            baseline: size,
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    Whole,
    Refuse,
    Unpublished,
    AcceptUnpublished,
}
struct Mutated {
    shell: Shell,
    fault: Fault,
    held: Snapshot,
}
impl Engine for Mutated {
    type Capability = Capability;
    fn info(c: &Capability) -> CapabilityInfo {
        Shell::info(c)
    }
    fn post(&mut self, e: Event) -> Verdict {
        let e = match e {
            Event::Shown {
                input, generation, ..
            } if self.fault == Fault::Unpublished => Event::Shown {
                revision: u64::MAX,
                generation,
                input,
            },
            Event::Shown { input, .. } if self.fault == Fault::AcceptUnpublished => *input,
            e => e,
        };
        self.shell.post(e)
    }
    fn run(&mut self) -> Verdict {
        self.shell.run()
    }
    fn sync(&mut self, q: Question) -> Result<Answered, Verdict> {
        self.shell.sync(q)
    }
    fn deliver(&mut self, c: &Capability, r: Reply) -> Verdict {
        self.shell.deliver(c, r)
    }
    fn take_work(&mut self) -> Vec<Work<Capability>> {
        self.shell.take_work()
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        self.shell.take_cancelled()
    }
    fn resize(&mut self, v: Viewport) -> Verdict {
        self.shell.resize(v)
    }
    fn acknowledge(&mut self, a: Acknowledgement) -> Verdict {
        self.shell.acknowledge(a)
    }
    fn refuse(&mut self, a: Acknowledgement) -> Verdict {
        if self.fault == Fault::Refuse {
            self.shell.acknowledge(a)
        } else {
            self.shell.refuse(a)
        }
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        let Some(r) = self.shell.take_revision()? else {
            return Ok(None);
        };
        self.held.apply(&r)?;
        if self.fault == Fault::Whole && r.header.whole == 0 {
            let mut full = Producer::new(r.header.session, r.header.generation)?
                .next(self.held.tables())?
                .unwrap();
            full.header.revision = r.header.revision;
            return Ok(Some(full));
        }
        Ok(Some(r))
    }
    fn open(&mut self, u: &str) -> Result<String, Refusal> {
        self.shell.open(u)
    }
    fn url(&self) -> String {
        self.shell.url()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        self.shell.turns(from)
    }
}
fn shell(app: &Path) -> Shell {
    let plan = contract::compile_path(&app.join("app.contract")).unwrap();
    Shell::from_plan(
        &plan.encode(),
        7,
        Box::new(Wide),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap()
}
fn refused(fault: Fault, name: &str) {
    let app = notes::Notes::new(name);
    let mut good = shell(&app.0);
    let mut bad = Mutated {
        shell: shell(&app.0),
        fault,
        held: Snapshot::default(),
    };
    let control = exact_engine_slice::run_both(&mut good, &mut shell(&app.0), &app.0).unwrap();
    assert!(control.differences.is_empty(), "{:?}", control.differences);
    let report = exact_engine_slice::run_both(&mut shell(&app.0), &mut bad, &app.0).unwrap();
    assert!(!report.differences.is_empty(), "seed escaped the slice");
    println!(
        "{name}: refused {} differing steps; first: {}",
        report.differences.len(),
        report.differences[0]
    );
}
#[test]
fn seeded_whole_when_delta_is_due() {
    refused(Fault::Whole, "whole-seed");
}
#[test]
fn seeded_refusal_keeps_sending_deltas() {
    refused(Fault::Refuse, "refusal-seed");
}
#[test]
fn seeded_kernel_measurer_replaces_platform() {
    let app = notes::Notes::new("measure-seed");
    let mut bad = shell(&app.0);
    bad.platform = None;
    bad.kernel = Kernel::with_monospace();
    let report = exact_engine_slice::run_both(&mut shell(&app.0), &mut bad, &app.0).unwrap();
    assert!(!report.differences.is_empty());
    assert!(
        report.differences.iter().any(|d| d.contains("Node row")),
        "{:?}",
        report.differences
    );
    println!("measurement seed: {}", report.differences[0]);
}
#[test]
fn seeded_shown_for_an_unpublished_revision_is_accepted() {
    let app = notes::Notes::new("shown-seed");
    std::fs::write(
        app.0.join("slice.toml"),
        r#"
[[step]]
name = "open"
holds = true
open = "/notes/1"
work = [{ label = "detail", method = "GET", url = "https://notes.example/notes/1", forced = true }]
revision = true
[[step]]
name = "reply"
holds = true
reply = { to = "detail", body = "data/note-1.json" }
revision = true
[[step]]
name = "never published"
holds = true
shown = 0
events = [{ text = ["title", "Wrong"] }]
verdict = "Dropped"
writes = []
revision = false
"#,
    )
    .unwrap();
    let wrap = |fault| Mutated {
        shell: shell(&app.0),
        fault,
        held: Snapshot::default(),
    };
    let control = exact_engine_slice::run_both(
        &mut wrap(Fault::Unpublished),
        &mut wrap(Fault::Unpublished),
        &app.0,
    )
    .unwrap();
    assert!(control.differences.is_empty());
    assert!(control.left.0[2].failed.is_empty());
    let report = exact_engine_slice::run_both(
        &mut wrap(Fault::Unpublished),
        &mut wrap(Fault::AcceptUnpublished),
        &app.0,
    )
    .unwrap();
    assert!(report
        .differences
        .iter()
        .any(|d| d.contains("never published")));
    println!("unpublished seed: {}", report.differences[0]);
}
