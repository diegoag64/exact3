//! Run a synced door on the partition worker. Each kind has a slot, so the door's
//! queue holds at most one item total. A post handed to the door is consumed by
//! its next step. A read may pass a retrying edit once. While a call is held,
//! other posts stay in the worker's slots.
//! The worker asks for request bytes and reports them to the host. The host
//! alone keeps one send in flight, sends off-thread and posts replies as installs.
//! Each due post the worker services asks the door for bytes, even without a reply.

use crate::{AppCollection, Door, Stepped};
use exact_collection_api::Descriptor;
use exact_collection_door::CollectionWork;
use exact_partition_writer::{
    replaced_read, Refused, Serve, ServedReport, ServedStep as Served, ServedWork, SlotKind, Worker,
};
use exact_store_api::{Epoch, StoreDirectory};
use exact_sync_api::{Availability, Handle, Installation, Limits};
use exact_sync_device::Binding;
use exact_sync_writer::Partition;
use std::num::NonZeroU32;
use std::path::PathBuf;

/// What the host can post to a synced partition.
#[derive(Debug)]
pub enum Work<C> {
    Collection(CollectionWork<C>),
    Install(Vec<u8>),
    Dismiss(Handle),
    Request,
}

/// The answer to a posted item.
#[derive(Debug)]
pub enum Answer<C> {
    Door(Stepped<C>),
    Request(Option<Vec<u8>>),
}

impl<C: Send + 'static> ServedWork for Work<C> {
    type Answer = Answer<C>;
    type LaunchError = exact_sync_writer::Refused;

    fn kind(&self) -> Result<SlotKind, Refused> {
        Ok(match self {
            Self::Collection(work) => return SlotKind::collection(&work.op),
            Self::Install(_) => SlotKind::Install,
            Self::Dismiss(_) => SlotKind::Dismiss,
            Self::Request => SlotKind::Request,
        })
    }

    fn replace_read(self) -> Self::Answer {
        let Self::Collection(work) = self else {
            unreachable!("only a read can be replaced");
        };
        Answer::Door(Stepped::Collection {
            capability: work.capability,
            reply: replaced_read(),
        })
    }

    fn answered(answer: &Self::Answer) -> SlotKind {
        match answer {
            Answer::Door(Stepped::Collection { reply, .. }) => reply.kind().into(),
            Answer::Door(Stepped::Installed(_)) => SlotKind::Install,
            Answer::Door(Stepped::Dismissed(_)) => SlotKind::Dismiss,
            Answer::Request(_) => SlotKind::Request,
        }
    }
}

pub type DoorWorker<C> = Worker<C, Work<C>>;
pub type Report<C> = ServedReport<Answer<C>, exact_sync_writer::Refused>;

/// The directory factory and declarations the door borrows on the worker's thread.
pub struct Start<F> {
    pub directory: F,
    pub path: PathBuf,
    pub catalog: Descriptor<'static>,
    pub binding: Binding,
    pub incarnation: u64,
    pub installation: Installation,
    pub limits: Limits,
    pub app_id: String,
    pub name: String,
    pub shape: u32,
    pub version: u32,
    /// Maximum consecutive recovery rounds before retirement, independent of elapsed time.
    /// A round is one step of the door's recovery, which can reopen, certify or settle
    /// the session, or pay one maintenance slice during a busy recovery.
    pub recovery_rounds: NonZeroU32,
}

/// Start the synced partition on its worker thread. Its launch is the first report.
pub fn start<C, D, F>(
    launch: Start<F>,
    reply: impl Fn(Report<C>) -> Result<(), Report<C>> + Send + Sync + 'static,
    wake: impl Fn() + Send + Sync + 'static,
) -> Result<DoorWorker<C>, Refused>
where
    C: Send + 'static,
    D: StoreDirectory,
    F: FnOnce() -> D + Send + 'static,
{
    let Start {
        directory,
        path,
        catalog,
        binding,
        incarnation,
        installation,
        limits,
        app_id,
        name,
        shape,
        version,
        recovery_rounds,
    } = launch;
    Worker::start_serving(
        path,
        move |path, run| {
            let partition = Partition {
                catalog: &catalog,
                notes_name: &name,
                binding,
                incarnation,
                installation,
                limits,
            };
            let app = AppCollection {
                app_id: &app_id,
                name: &name,
                shape,
                version,
            };
            let launched = Door::launch(directory(), path, partition, app);
            run.serve(launched.map(|door| Adapter::new(door, recovery_rounds)));
        },
        reply,
        wake,
    )
}

struct Adapter<'a, D: StoreDirectory, C> {
    door: Door<'a, D, C>,
    pending: Option<SlotKind>,
    recovery_budget: NonZeroU32,
    rounds_left: u32,
}

impl<'a, D: StoreDirectory, C> Adapter<'a, D, C> {
    fn new(door: Door<'a, D, C>, recovery_budget: NonZeroU32) -> Self {
        Self {
            door,
            pending: None,
            recovery_budget,
            rounds_left: recovery_budget.get(),
        }
    }

    fn reset_recovery_budget_if_ready(&mut self) {
        if self.rounds_left != self.recovery_budget.get()
            && self.door.availability() == Availability::Ready
        {
            self.rounds_left = self.recovery_budget.get();
        }
    }

    fn answered(answer: Stepped<C>) -> Served<Answer<C>> {
        Served::Answered(Answer::Door(answer))
    }

    fn recover(&mut self) -> Served<Answer<C>> {
        self.rounds_left -= 1;
        let answer = self.door.recover();
        self.reset_recovery_budget_if_ready();
        if let Some(answer) = answer {
            return Self::answered(answer);
        }
        if self.rounds_left == 0 {
            self.door.retire();
            if let Some(answer) = self.door.step() {
                return Self::answered(answer);
            }
            return Served::Ran;
        }
        if self.door.recovery_owed() {
            Served::Owed
        } else {
            Served::Ran
        }
    }
}

impl<D: StoreDirectory, C: Send + 'static> Serve for Adapter<'_, D, C> {
    type Work = Work<C>;

    fn epoch(&self) -> Epoch {
        self.door.epoch()
    }

    fn accepts(&self, kind: SlotKind) -> bool {
        self.pending.is_none()
            && !self.door.recovery_owed()
            && match kind {
                SlotKind::Read => self.door.would_run_read(),
                _ => !self.door.call_in_flight(),
            }
    }

    fn post(&mut self, work: Work<C>) -> Option<Answer<C>> {
        let kind = work
            .kind()
            .expect("the work was validated before admission");
        assert!(self.accepts(kind), "the door takes one input per step");
        self.pending = Some(kind);
        match work {
            Work::Collection(work) => {
                assert!(self.door.post(work).is_ok(), "the door's edit is free");
            }
            Work::Install(bytes) => self.door.install(bytes),
            Work::Dismiss(handle) => self.door.dismiss(handle),
            Work::Request => {}
        }
        None
    }

    fn step(&mut self) -> Served<Answer<C>> {
        if self.door.recovery_owed() {
            return self.recover();
        }
        let pending = self.pending.take();
        if pending == Some(SlotKind::Request) {
            return Served::Answered(Answer::Request(self.door.request()));
        }
        // Only a posted or active call can enter a busy retry or hold its answer.
        // An idle step calls the store only when it starts with maintenance owed.
        let idle_slice = pending.is_none() && !self.door.call_in_flight() && self.door.owed();
        let answer = self.door.step();
        self.reset_recovery_budget_if_ready();
        match answer {
            Some(answer) => Self::answered(answer),
            None if self.door.active() || self.door.recovery_owed() => Served::Ran,
            None if idle_slice && self.door.owed() && self.door.tending().is_none() => Served::Owed,
            None => Served::Idle,
        }
    }

    fn unanswered(&self) -> usize {
        self.door.queue.len()
            + usize::from(self.door.call_in_flight())
            + usize::from(self.pending == Some(SlotKind::Request))
    }

    fn close(self) -> Result<(), Refused> {
        self.door
            .writer
            .close()
            .ok_or(Refused::Origin(
                exact_collection_door::OriginRefusal::RecoveryRequired,
            ))?
            .map_err(Refused::Store)
    }
}

#[cfg(all(test, unix))]
#[path = "../tests/support/served_contract.rs"]
mod contract;
