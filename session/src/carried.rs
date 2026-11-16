//! The session's carrier (LLP 1172.005 E20): the process that runs the app's data crate,
//! started when the first call is asked and again after it dies, and ended with the
//! session. The session's thread only writes calls to it; its answers come back as
//! messages, and are delivered through the door like any completion.
use crate::state::Asked;
use crate::Msg;
use exact_engine_api::{CallFailure, CallFailureKind, Reply, Ticket};
use exact_engine_carrier::{Carrier, Heard};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::{mpsc, Arc};

/// What starts an app's carrier: given the app's directory, a command for each start, or why
/// none can start (no data crate, or one that does not build). Called once per session, and
/// only for an app whose plan has an app source; building is long work, done then.
pub type Carrying = Arc<dyn Fn(&Path) -> Result<Starts, String> + Send + Sync>;
/// A fresh command for each start of a carrier.
pub type Starts = Box<dyn Fn() -> Command + Send>;

/// The carrier `exact-session` runs: the app's data crate, built by
/// [`exact_engine_carrier::built`].
pub fn built() -> Carrying {
    Arc::new(|app| {
        let exe = exact_engine_carrier::built(app)?;
        Ok(Box::new(move || Command::new(&exe)))
    })
}

/// A delivery to make: the engine, the call and its reply.
pub(crate) type Delivery = (u64, Ticket, Reply);

pub(crate) struct Carried {
    starts: Result<Starts, String>,
    running: Option<Carrier>,
    /// Counts starts, so that what a carrier that ended still says is not heard.
    generation: u64,
    key: u64,
    /// Asked of the running carrier and not answered, by key: engine, ticket and source.
    sent: BTreeMap<u64, (u64, Ticket, String)>,
    tell: mpsc::Sender<Msg>,
}

fn failed(source: &str, why: &str) -> Reply {
    let kind = CallFailureKind::Unavailable;
    let message = format!("{source}: {why}");
    Reply::Called(Err(CallFailure { kind, message }))
}

impl Carried {
    pub fn new(starts: Result<Starts, String>, tell: mpsc::Sender<Msg>) -> Self {
        let (running, generation, key, sent) = (None, 0, 0, BTreeMap::new());
        Self {
            starts,
            running,
            generation,
            key,
            sent,
            tell,
        }
    }

    /// Ask each call, starting the carrier if none runs; what cannot be asked fails now.
    pub fn ask(&mut self, asked: Vec<Asked>) -> Vec<Delivery> {
        let mut now = vec![];
        for call in asked {
            if let Err(why) = self.started() {
                now.push((call.epoch, call.ticket, failed(&call.source, &why)));
                continue;
            }
            self.key += 1;
            let entry = (call.epoch, call.ticket, call.source.clone());
            self.sent.insert(self.key, entry);
            let (key, source, args) = (self.key, call.source, call.args);
            let asked = exact_engine_carrier::Asked { key, source, args };
            let running = self.running.as_mut().expect("started");
            if let Err(why) = running.ask(&asked) {
                now.extend(self.ended(&why));
            }
        }
        now
    }

    /// What the carrier of `generation` said: an answer to deliver, or its end, which fails
    /// every call it was asked and did not answer.
    pub fn heard(&mut self, generation: u64, heard: Heard) -> Vec<Delivery> {
        if generation != self.generation || self.running.is_none() {
            return vec![];
        }
        match heard {
            Heard::Answered(a) => (self.sent.remove(&a.key).into_iter())
                .map(|(epoch, ticket, _)| (epoch, ticket, a.reply.clone()))
                .collect(),
            Heard::Ended(why) => self.ended(&why),
        }
    }

    fn started(&mut self) -> Result<(), String> {
        if self.running.is_some() {
            return Ok(());
        }
        let starts = self.starts.as_ref().map_err(String::clone)?;
        self.generation += 1;
        let (tell, generation) = (self.tell.clone(), self.generation);
        let heard = move |h| drop(tell.send(Msg::Carried(generation, h)));
        self.running = Some(Carrier::start(starts(), heard)?);
        Ok(())
    }

    fn ended(&mut self, why: &str) -> Vec<Delivery> {
        let status = self.running.take().map(Carrier::end).unwrap_or_default();
        let why = format!("the carrier ended ({why}; {status}); the next call starts another");
        let sent = std::mem::take(&mut self.sent).into_values();
        sent.map(|(epoch, ticket, source)| (epoch, ticket, failed(&source, &why)))
            .collect()
    }
}
