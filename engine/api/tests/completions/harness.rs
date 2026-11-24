use exact_engine_api::*;
use exact_engine_calls::AppSources;
use exact_engine_interim::{Answering, Calling, CapturedInputs, Interim, Links, DEFAULT_VIEWPORT};
use exact_engine_shell::Shell;
use exact_scene::Snapshot;
use std::fmt::Debug;

pub const SOURCE: &str = include_str!("app.contract");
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
pub trait Inspect: Engine {
    fn state(&self) -> String;
}
fn interim_state<S: exact_engine_interim::Answering>(engine: &Interim<S>) -> String {
    format!(
        "{:?}",
        Interim::state(
            engine,
            &[
                "identity".into(),
                "count".into(),
                "draft".into(),
                "visible".into()
            ]
        )
        .unwrap()
    )
}
impl<S: Answering> Inspect for Interim<S>
where
    Interim<S>: Engine,
{
    fn state(&self) -> String {
        interim_state(self)
    }
}
impl Inspect for Calling<AppSources> {
    fn state(&self) -> String {
        interim_state(self)
    }
}
impl Inspect for Shell {
    fn state(&self) -> String {
        format!("{:?}", self.observed_values())
    }
}
pub fn interim(source: &str, session: u64) -> Interim {
    let plan = contract::compile(source).unwrap().encode();
    Interim::from_plan(
        &plan,
        session,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap()
}
pub fn captured<const CLOCK: bool, const SHOWN: bool>(
    source: &str,
    session: u64,
) -> Interim<CapturedInputs<CLOCK, SHOWN>>
where
    CapturedInputs<CLOCK, SHOWN>: Answering,
{
    let plan = contract::compile(source).unwrap().encode();
    Interim::from_captured_plan::<false>(
        &plan,
        session,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap()
}
pub fn shell(source: &str, session: u64) -> Shell {
    let plan = contract::compile(source).unwrap().encode();
    Shell::from_plan(
        &plan,
        session,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        exact_engine_shell::Links::ALL,
    )
    .unwrap()
}
pub fn calling(source: &str, session: u64) -> Calling<AppSources> {
    let mut plan = contract::compile(source).unwrap();
    // The same typed source, answered by the app carrier instead of declared HTTP.
    plan.fetches.clear();
    Calling::new(
        &plan.encode(),
        session,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap()
}
pub fn node<E: Engine>(e: &mut E, id: &str) -> Node {
    match e.sync(Question::Find { test_id: id.into() }).unwrap() {
        Answered::Node(Some(n)) => n,
        other => panic!("{id}: {other:?}"),
    }
}
pub fn event<E: Engine>(e: &mut E, event: Event) -> Verdict {
    assert_eq!(e.post(event), Verdict::Queued);
    e.run()
}
pub fn press<E: Engine>(e: &mut E, id: &str) -> Verdict {
    let node = node(e, id);
    event(e, Event::Press { node })
}
pub fn response(value: u8) -> Reply {
    Reply::Response {
        status: 200,
        headers: vec![],
        body: format!("{{\"value\":{value}}}").into_bytes(),
    }
}
#[derive(Clone, Debug)]
pub struct Kept {
    pub state: String,
    pub scene: Snapshot,
}
pub struct Drive<E> {
    pub e: E,
    pub shown: Snapshot,
}
impl<E: Inspect> Drive<E> {
    pub fn new(mut e: E) -> Self {
        e.open("/").unwrap();
        let mut drive = Self {
            e,
            shown: Snapshot::default(),
        };
        drive.capture();
        drive
    }
    pub fn capture(&mut self) -> Kept {
        while let Some(r) = self.e.take_revision().unwrap() {
            self.shown.apply(&r).unwrap();
            assert_eq!(
                self.e.acknowledge(Acknowledgement::new(
                    r.header.session,
                    r.header.revision,
                    r.header.generation
                )),
                Verdict::Accepted
            );
        }
        Kept {
            state: self.e.state(),
            scene: self.shown.clone(),
        }
    }
    pub fn usable(&mut self) {
        let before = self.capture();
        assert_eq!(press(&mut self.e, "add"), Verdict::Accepted);
        let after = self.capture();
        assert_ne!(
            before.state, after.state,
            "the next accepted event writes state"
        );
        assert!(
            after.scene.header.revision > before.scene.header.revision,
            "the next accepted event publishes a revision"
        );
    }
}
pub fn unchanged(before: &Kept, after: &Kept, verdict: Verdict) -> Result<(), String> {
    if verdict == Verdict::Accepted {
        return Err("delivery was accepted".into());
    }
    if before.state != after.state {
        return Err("refusal changed committed state".into());
    }
    if format!("{:?}", before.scene) != format!("{:?}", after.scene) {
        return Err("refusal changed scene or revision".into());
    }
    Ok(())
}
