//! The world the walk runs in. HTTP requests stay outstanding. Each app call (LLP 1172.005
//! E20) is answered by the app's carrier the first time its source and arguments are asked,
//! and that answer is reused for every later ask: one fixed world.
use crate::key;
use exact_engine_api::{CallFailure, CallFailureKind, Engine, Reply, Work};
use exact_engine_carrier::{Asked, Carrier, Heard};
use exact_session::Carries;
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

/// What answers an app call.
pub trait Answers {
    fn answer(&mut self, source: &str, args: &[u8]) -> Reply;
}

impl<F: FnMut(&str, &[u8]) -> Reply> Answers for F {
    fn answer(&mut self, source: &str, args: &[u8]) -> Reply {
        self(source, args)
    }
}

/// The app's carrier process, asked one call at a time.
pub struct Process {
    carrier: Carrier,
    heard: mpsc::Receiver<Heard>,
    key: u64,
}

/// The longest a call is waited for.
const CALL: Duration = Duration::from_secs(30);

impl Process {
    pub fn start(command: Command) -> Result<Process, String> {
        let (tell, heard) = mpsc::channel();
        let carrier = Carrier::start(command, move |h| drop(tell.send(h)))?;
        Ok(Process { carrier, heard, key: 0 })
    }
}

impl Answers for Process {
    fn answer(&mut self, source: &str, args: &[u8]) -> Reply {
        self.key += 1;
        let (key, source, args) = (self.key, source.to_string(), args.to_vec());
        let failed = |why: String| {
            let (kind, message) = (CallFailureKind::Unavailable, format!("{source}: {why}"));
            Reply::Called(Err(CallFailure { kind, message }))
        };
        let asked = Asked { key, source: source.clone(), args };
        if let Err(why) = self.carrier.ask(&asked) {
            return failed(why);
        }
        loop {
            match self.heard.recv_timeout(CALL) {
                Ok(Heard::Answered(a)) if a.key == key => return a.reply,
                Ok(Heard::Answered(_)) => continue,
                Ok(Heard::Ended(e) | Heard::WriteFailed(e)) => return failed(e),
                Err(_) => return failed(format!("no answer within {} s", CALL.as_secs())),
            }
        }
    }
}

#[derive(Default)]
pub struct World {
    answers: Option<Box<dyn Answers>>,
    kept: BTreeMap<(String, Vec<u8>), Reply>,
}

/// Released work carried in one fork. Tickets of the last input are in release order.
pub struct Released<C> {
    pub pending: BTreeMap<u64, Work<C>>,
    pub latest: Vec<u64>,
    pub retired: BTreeMap<u64, Work<C>>,
    pub earlier: BTreeMap<u64, u64>,
    last_by_target: BTreeMap<String, u64>,
    last: Option<u64>,
}

impl<C> Default for Released<C> {
    fn default() -> Self {
        Self {
            pending: BTreeMap::new(),
            latest: vec![],
            retired: BTreeMap::new(),
            earlier: BTreeMap::new(),
            last_by_target: BTreeMap::new(),
            last: None,
        }
    }
}

impl<C> Released<C> {
    fn release(&mut self, ticket: u64, work: Work<C>) {
        if let Some(earlier) = self.last_by_target.insert(work.target.clone(), ticket).or(self.last)
        {
            self.earlier.insert(ticket, earlier);
        }
        self.last = Some(ticket);
        self.latest.push(ticket);
        self.pending.insert(ticket, work);
    }

    fn cancel(&mut self, ticket: u64) {
        if let Some(work) = self.pending.remove(&ticket) {
            self.retired.insert(ticket, work);
        }
    }

    pub fn get(&self, ticket: u64) -> Option<&Work<C>> {
        self.pending.get(&ticket).or_else(|| self.retired.get(&ticket))
    }

    pub fn key(&self) -> key::Work {
        self.pending
            .iter()
            .map(|(&ticket, w)| {
                (ticket, (w.method.clone(), w.url.clone(), w.target.clone(), w.body.clone()))
            })
            .collect()
    }
}

/// Rounds of calls one input may cause before the walk calls them unsettled.
const ROUNDS: usize = 64;

impl World {
    /// A world whose calls `answers` answers; with none, a call is an error.
    pub fn new(answers: Option<Box<dyn Answers>>) -> World {
        World { answers, kept: BTreeMap::new() }
    }

    /// Answer every call the engine released, and the calls those answers release, then
    /// take its HTTP work and cancellations.
    pub fn settle<E: Engine + Carries>(
        &mut self,
        engine: &mut E,
        work: &mut Released<E::Capability>,
    ) -> Result<(), String> {
        for _ in 0..ROUNDS {
            for w in engine.take_work() {
                let info = E::info(&w.capability);
                work.release(info.ticket, w);
            }
            for ticket in engine.take_cancelled() {
                work.cancel(ticket);
            }
            let calls = engine.take_calls();
            if calls.is_empty() {
                return Ok(());
            }
            for call in calls {
                let asked = (call.source.clone(), call.args.clone());
                let reply = match (self.kept.get(&asked), self.answers.as_mut()) {
                    (Some(kept), _) => kept.clone(),
                    (None, Some(answers)) => answers.answer(&call.source, &call.args),
                    (None, None) => {
                        return Err(format!(
                            "the app called `{}`, and this world answers no call",
                            call.source
                        ))
                    }
                };
                self.kept.insert(asked, reply.clone());
                engine.deliver(&call.capability, reply);
            }
        }
        Err(format!("the app's calls did not settle within {ROUNDS} rounds"))
    }

    /// What the walk does not vary, as its evidence names it.
    pub fn fixed(&self) -> Vec<String> {
        let mut fixed = vec![
            "typed text".to_string(),
            "scroll positions short of an end".into(),
            "time".into(),
            "HTTP answers (none arrives)".into(),
        ];
        if self.answers.is_some() {
            fixed.push(format!(
                "app call answers ({} asked once of the carrier and reused)",
                self.kept.len()
            ));
        }
        fixed
    }
}
