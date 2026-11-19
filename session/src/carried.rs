//! The session's carrier (LLP 1172.005 E20) starts on the first call and restarts on the
//! first call after the session hears its end. Replies go back through the delivery door.
use exact_engine_api::{Call, CallFailure, CallFailureKind, CapabilityInfo, Reply, Ticket};
use exact_engine_carrier::{Carrier, Heard};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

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

/// Development observation of successful starts by a session's carrier launcher.
#[derive(Clone, Default)]
pub struct CarrierStarts {
    #[cfg(debug_assertions)]
    count: Option<Arc<std::sync::atomic::AtomicUsize>>,
}

#[cfg(debug_assertions)]
impl CarrierStarts {
    pub fn counting() -> Self {
        Self {
            count: Some(Arc::default()),
        }
    }

    pub fn count(&self) -> usize {
        self.count
            .as_ref()
            .expect("observe starts with CarrierStarts::counting")
            .load(std::sync::atomic::Ordering::Relaxed)
    }
}

pub(crate) type Notice = (u64, Heard);
pub(crate) type Delivery<C> = (C, Reply);

pub(crate) struct Carried<C> {
    starts: Result<Starts, String>,
    running: Option<Carrier>,
    #[cfg(debug_assertions)]
    starts_seen: CarrierStarts,
    generation: u64,
    sent: BTreeMap<u64, (C, String)>,
    write_failure: Option<String>,
    tell: Arc<dyn Fn(Notice) + Send + Sync>,
    #[cfg(test)]
    work: tests::Work,
}

pub(crate) fn failed(source: &str, why: &str) -> Reply {
    let kind = CallFailureKind::Unavailable;
    let message = format!("{source}: {why}");
    Reply::Called(Err(CallFailure { kind, message }))
}

impl<C> Carried<C> {
    pub fn new(
        starts: Result<Starts, String>,
        starts_seen: CarrierStarts,
        tell: impl Fn(Notice) + Send + Sync + 'static,
    ) -> Self {
        #[cfg(not(debug_assertions))]
        let _ = starts_seen;
        Self {
            starts,
            running: None,
            #[cfg(debug_assertions)]
            starts_seen,
            generation: 0,
            sent: BTreeMap::new(),
            write_failure: None,
            tell: Arc::new(tell),
            #[cfg(test)]
            work: tests::Work::default(),
        }
    }

    pub fn ask(
        &mut self,
        key: u64,
        capability: C,
        source: String,
        args: Vec<u8>,
    ) -> Vec<Delivery<C>> {
        #[cfg(test)]
        self.work.lookup(&self.sent);
        if self.sent.contains_key(&key) {
            return vec![];
        }
        if let Err(why) = self.started() {
            return vec![(capability, failed(&source, &why))];
        }
        self.sent.insert(key, (capability, source.clone()));
        #[cfg(test)]
        self.work.change_and_send();
        let asked = exact_engine_carrier::Asked { key, source, args };
        // The writer reports its failure even if its queue has already closed.
        let _ = self.running.as_mut().expect("started").ask(&asked);
        vec![]
    }

    pub fn heard(&mut self, (generation, heard): Notice) -> Vec<Delivery<C>> {
        let Some(running) = self
            .running
            .as_mut()
            .filter(|_| generation == self.generation)
        else {
            return vec![];
        };
        match heard {
            Heard::Answered(a) => self
                .remove(a.key)
                .map_or_else(Vec::new, |(capability, _)| vec![(capability, a.reply)]),
            Heard::WriteFailed(why) => {
                self.write_failure = Some(why);
                running.interrupt();
                vec![]
            }
            Heard::Ended(why) => {
                let why = self.write_failure.take().unwrap_or(why);
                self.ended(&why)
            }
        }
    }

    fn remove(&mut self, key: u64) -> Option<(C, String)> {
        #[cfg(test)]
        self.work.remove();
        self.sent.remove(&key)
    }

    fn started(&mut self) -> Result<(), String> {
        if self.running.is_some() {
            return Ok(());
        }
        let starts = self.starts.as_ref().map_err(String::clone)?;
        self.generation += 1;
        let generation = self.generation;
        let tell = self.tell.clone();
        self.running = Some(Carrier::start(starts(), move |heard| {
            tell((generation, heard))
        })?);
        #[cfg(debug_assertions)]
        if let Some(count) = &self.starts_seen.count {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        #[cfg(test)]
        self.work.start();
        Ok(())
    }

    fn ended(&mut self, why: &str) -> Vec<Delivery<C>> {
        let status = self.running.take().map(Carrier::end).unwrap_or_default();
        let why = format!("the carrier ended ({why}; {status}); the next call starts another");
        #[cfg(test)]
        self.work.visit(self.sent.len());
        std::mem::take(&mut self.sent)
            .into_values()
            .map(|(capability, source)| (capability, failed(&source, &why)))
            .collect()
    }
}

/// A resident host's carrier channel. Each call uses its engine ticket within one open
/// generation. Replies retain their own capability and enter only through the host's door.
pub struct CarrierChannel {
    carried: Carried<CapabilityInfo>,
    inbox: mpsc::Receiver<Notice>,
}

impl CarrierChannel {
    /// The starter runs on the first ask and on the first ask after observed process loss.
    pub fn new(starts: Starts) -> Self {
        Self::with_starts(starts, CarrierStarts::default())
    }

    /// Prepare a channel whose launcher reports starts to the owning session.
    pub fn with_starts(starts: Starts, starts_seen: CarrierStarts) -> Self {
        let (tell, inbox) = mpsc::channel();
        let carried = Carried::new(Ok(starts), starts_seen, move |v| drop(tell.send(v)));
        Self { carried, inbox }
    }

    /// Send one typed call and return any immediate failures for separate delivery.
    pub fn ask(&mut self, call: Call<CapabilityInfo>) -> Vec<(CapabilityInfo, Reply)> {
        self.carried.ask(
            call.capability.ticket,
            call.capability,
            call.source,
            call.args,
        )
    }

    /// Forget a cancelled ticket. Any subsequent answer for it is discarded.
    pub fn cancel(&mut self, ticket: Ticket) {
        self.carried.remove(ticket);
    }

    /// Whether a call is waiting for the carrier to answer it.
    pub fn is_pending(&self) -> bool {
        !self.carried.sent.is_empty()
    }

    /// Wait up to `within` for typed replies or the process's failures. An empty result
    /// means the wait elapsed. Each notice examines only its own ticket, except process
    /// loss, which fails each pending ticket once.
    pub fn receive(&mut self, within: Duration) -> Vec<(CapabilityInfo, Reply)> {
        let started = Instant::now();
        while let Ok(notice) = self
            .inbox
            .recv_timeout(within.saturating_sub(started.elapsed()))
        {
            let replies = self.carried.heard(notice);
            if !replies.is_empty() || started.elapsed() >= within {
                return replies;
            }
        }
        vec![]
    }

    /// Retire the carrier and discard pending work. The next start advances the generation.
    pub fn retire(&mut self) {
        self.carried.running = None;
        self.carried.write_failure = None;
        #[cfg(test)]
        self.carried.work.visit(self.carried.sent.len());
        self.carried.sent.clear();
    }
}

pub(crate) type Hostless = Carried<(u64, Ticket)>;

#[cfg(test)]
#[path = "carried_tests.rs"]
mod tests;
