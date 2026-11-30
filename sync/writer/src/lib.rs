//! A partition's one writer for Notes (LLP 1203.000 §3.3, §3.6 and §6.1).
//!
//! Give a path to one store directory implementation for its lifetime. A host
//! reaches the directory at this writer's epoch only through this writer. If a
//! second handle commits at the same epoch while a call is kept, it can change
//! that call's answer because the store treats both handles as the same writer.
//! Launch with a fresh candidate installation, read the loaded window and post
//! certification before posting writes or exchanging bytes. Call [Writer::step]
//! on the owning thread and deliver each returned reply with its capability. Read
//! the session between steps.
//! Dropping the writer drops every posted or held capability. Work still queued is
//! discarded without running.
//!
//! The host carries [Writer::request] bytes to the server and posts its reply as
//! [Work::Install]. The host paces [Writer::recover] after a failed or unsettled call
//! and stops recovering this launch when [Writer::retired] is true. An unsettled
//! write, dismissal, edit or install keeps its capability until recovery can deliver
//! a definite reply. A certification whose commit loses its answer reports that
//! failure at once, keeps no capability, and leaves certification to a later round.
//! The outcome of a call kept by a retired writer is unknown to a later launch.

#![forbid(unsafe_code)]

mod grant;
mod handle;

use exact_collection::Engine;
use exact_collection_api::{Collection, Descriptor, DescriptorError, Holding, Scalar};
use exact_store_api::{Epoch, Refusal, StoreDirectory};
use exact_sync_api::{
    Availability, CallError, Dismissed, Edit, Edited, Failure, Handle, Installation, Installed,
    Intent, Limits, Poll, Session, Settlement, Stopped, ViewRow, Write, Written,
};
use exact_sync_client::{notes, ReferenceClient};
use exact_sync_device::{Binding, Error, Table};
use std::{collections::VecDeque, fmt, path::Path};

use grant::{Grant, SessionPort};

/// The Notes source and its resident notes and device-only drafts tables.
#[derive(Clone, Copy)]
pub struct Partition<'a> {
    /// The catalog for this binding, kept for reopening.
    pub catalog: &'a Descriptor<'a>,
    /// The source and the two tables in the catalog.
    pub binding: Binding,
    /// The server incarnation this store belongs to once certified.
    pub incarnation: u64,
    /// The host's fresh candidate. A stored installation takes precedence.
    pub installation: Installation,
    /// The session's limits, identical across launches of an existing store.
    pub limits: Limits,
}

/// Why launch could not take the directory or build its engine.
///
/// ```compile_fail,E0004
/// use exact_sync_writer::Refused;
/// fn classify(refused: Refused) {
///     match refused {
///         Refused::Store(_) | Refused::Catalog(_) | Refused::Binding => (),
///     }
/// }
/// ```
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The directory refused the exclusive open.
    Store(Refusal),
    /// The catalog could not open as a collection engine.
    Catalog(DescriptorError),
    /// The catalog and binding do not describe one Notes source and its drafts.
    Binding,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(error) => error.fmt(f),
            Self::Catalog(error) => error.fmt(f),
            Self::Binding => f.write_str("bind one Notes source and its device-only drafts table"),
        }
    }
}

impl std::error::Error for Refused {}

/// One call for the session, with all inputs owned by the queue.
///
/// ```compile_fail,E0004
/// use exact_sync_writer::Work;
/// fn classify(work: Work) {
///     match work {
///         Work::Certify | Work::Write { .. } | Work::Dismiss { .. }
///         | Work::Edit(_) | Work::Install(_) => (),
///     }
/// }
/// ```
#[non_exhaustive]
#[derive(Debug)]
pub enum Work {
    /// Certify the image loaded at launch before serving writes or exchanging replies.
    Certify,
    /// Save the intent and its device-only edits in one batch.
    Write { intent: Intent, edits: Vec<Edit> },
    /// Dismiss a kept refusal in the same batch as the supplied edits.
    Dismiss { handle: Handle, edits: Vec<Edit> },
    /// Apply unconditional device-only edits in one batch.
    Edit(Vec<Edit>),
    /// Install the reply bytes carried back by the host.
    Install(Vec<u8>),
}

/// A call queued with the host's capability for delivering its answer.
#[derive(Debug)]
pub struct Posted<C> {
    pub capability: C,
    pub work: Work,
}

/// The session's answer to the corresponding call.
///
/// ```compile_fail,E0004
/// use exact_sync_writer::Reply;
/// fn classify(reply: Reply) {
///     match reply {
///         Reply::Certified(_) | Reply::Written(_) | Reply::Dismissed(_)
///         | Reply::Edited(_) | Reply::Installed(_) => (),
///     }
/// }
/// ```
#[non_exhaustive]
#[derive(Debug)]
pub enum Reply {
    Certified(Availability<Error>),
    Written(Written<Error>),
    Dismissed(Dismissed<Error>),
    Edited(Edited<Error>),
    Installed(Installed<Error>),
}

/// One answer, with the capability from the post that produced it.
///
/// ```compile_fail,E0638
/// use exact_sync_writer::Answer;
/// fn split(answer: Answer<()>) {
///     let Answer { capability, reply } = answer;
/// }
/// ```
#[non_exhaustive]
#[derive(Debug)]
pub struct Answer<C> {
    pub capability: C,
    pub reply: Reply,
}

/// The call whose outcome this writer is still holding.
///
/// ```compile_fail,E0004
/// use exact_sync_writer::Held;
/// fn classify(held: Held) {
///     match held {
///         Held::Write { .. } | Held::Dismiss | Held::Edit | Held::Install => (),
///     }
/// }
/// ```
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
    /// The issued handle includes the installation and write number. The key is
    /// present when the operation makes a row.
    Write {
        handle: Handle,
        key: Option<Vec<u8>>,
    },
    Dismiss,
    Edit,
    Install,
}

/// Holds one directory lease and drives a Notes session. Both directory opens must
/// grant exclusive handles. Use the same path for the lifetime of the writer.
pub struct Writer<'a, D: StoreDirectory, C> {
    epoch: Epoch,
    session: Session<ReferenceClient, SessionPort<'a, D>>,
    grant: Grant<'a, D>,
    posted: VecDeque<Posted<C>>,
    held: Option<(C, Held)>,
}

impl<'a, D: StoreDirectory, C> Writer<'a, D, C> {
    /// Take the directory at its next epoch and load the session. A refused
    /// directory open preserves every row and may have raised the recorded epoch.
    /// An earlier writer that finds the raised epoch at its next reopen retires.
    /// An open may leave a lease file or fold a stopped writer's log. After a
    /// successful open, the engine may initialize the layout. The session load
    /// commits nothing.
    /// Read [Self::availability] for the session load's outcome.
    pub fn launch(directory: D, path: &Path, partition: Partition<'a>) -> Result<Self, Refused> {
        partition.validate()?;
        let (handle, epoch) = directory.open_next(path).map_err(Refused::Store)?;
        let engine =
            Engine::new_with_local_collections(partition.catalog, handle::Handle::new(handle))
                .map_err(Refused::Catalog)?;
        let grant = Grant::new(directory, path, epoch, partition, engine);
        let port = grant.port(partition);
        let session = Session::open(
            port,
            partition.incarnation,
            partition.installation,
            partition.limits,
        );
        Ok(Self {
            epoch,
            session,
            grant,
            posted: VecDeque::new(),
            held: None,
        })
    }

    /// Queue one call behind all waiting calls, with its original capability.
    pub fn post(&mut self, work: Posted<C>) {
        self.posted.push_back(work);
    }

    /// Run the oldest post once and return its definite answer. An unsettled
    /// write, dismissal, edit or install keeps its capability and returns `None`.
    /// While a call is kept, steps leave queued work waiting and run no slice.
    /// A recovery round may run slices if replaying the kept call meets a busy commit.
    /// A certification whose commit loses its answer returns that failure at once,
    /// keeps no capability, and leaves certification to a later recovery round.
    /// With an empty queue, run at most one owed maintenance slice and return
    /// `None`. A slice that fences the engine runs one recovery round in that step.
    pub fn step(&mut self) -> Option<Answer<C>> {
        if self.held.is_some() {
            return None;
        }
        let Some(Posted { capability, work }) = self.posted.pop_front() else {
            if self.grant.maintain() {
                self.session.recover();
            }
            return None;
        };
        let reply = match work {
            Work::Certify => Reply::Certified(self.session.certify()),
            Work::Write { intent, edits } => {
                let written = self.session.write(&intent, &edits);
                let unknown = self.grant.take_unknown_write();
                if let Written::Unsettled { number } = written {
                    let handle = unknown.expect("an unsettled write issued a handle");
                    debug_assert_eq!(number, handle.number);
                    let (_, key) = notes::encode_saved(&intent, handle.installation, number)
                        .expect("an unsettled write passed the codec");
                    self.held = Some((capability, Held::Write { handle, key }));
                    return None;
                }
                Reply::Written(written)
            }
            Work::Dismiss { handle, edits } => {
                Reply::Dismissed(self.session.dismiss(handle, &edits))
            }
            Work::Edit(edits) => Reply::Edited(self.session.edit(&edits)),
            Work::Install(bytes) => Reply::Installed(self.session.install(&bytes)),
        };
        let held = match reply {
            Reply::Dismissed(Dismissed::Unsettled) => Held::Dismiss,
            Reply::Edited(Edited::Unsettled) => Held::Edit,
            Reply::Installed(Installed::Unsettled) => Held::Install,
            _ => return Some(Answer { capability, reply }),
        };
        self.held = Some((capability, held));
        None
    }

    /// Run one recovery round at this launch's epoch. Return a settled call with
    /// its original capability. Read [Self::availability] and [Self::failure]
    /// for the round's state. A busy reopen can be retried. A superseded writer
    /// stays retired and keeps any unsettled call until it is dropped.
    pub fn recover(&mut self) -> Option<Answer<C>> {
        if self.retired() || self.session.recover() != Availability::Ready {
            return None;
        }
        let (capability, held) = self.held.take()?;
        let reply = match (held, self.session.settled()) {
            (Held::Write { handle, .. }, Some(Settlement::Write(answer))) => {
                if let Written::Saved { handle: saved, .. } = answer {
                    debug_assert_eq!(handle, *saved);
                }
                Reply::Written(answer.clone())
            }
            (Held::Dismiss, Some(Settlement::Dismiss(answer))) => Reply::Dismissed(answer.clone()),
            (Held::Edit, Some(Settlement::Edit(answer))) => Reply::Edited(answer.clone()),
            (Held::Install, None) => Reply::Installed(Installed::Reopened),
            _ => unreachable!("a ready session settled the held call"),
        };
        Some(Answer { capability, reply })
    }

    /// The call still awaiting a definite answer, including after retirement.
    pub fn held(&self) -> Option<Held> {
        self.held.as_ref().map(|(_, call)| call.clone())
    }

    /// Whether a step with an empty queue would run a maintenance slice.
    pub fn owed(&self) -> bool {
        self.held.is_none() && self.grant.owed()
    }

    /// The latest idle slice's refusal, cleared by a successful slice or when
    /// the engine drops. While present, wait at the host's pace before the
    /// next [Self::step]. If the refusal is full, free space.
    pub fn tending(&self) -> Option<Refusal> {
        self.grant.tending()
    }

    /// The loaded or certified session's folded view.
    pub fn window(&self) -> Option<Vec<ViewRow>> {
        self.session.window()
    }

    /// The certified session's pending writes and kept refusals in number order.
    pub fn writes(&self) -> Option<Vec<Write>> {
        self.session.writes()
    }

    /// The certified session's count of saved writes awaiting an installed verdict.
    pub fn waiting(&self) -> Option<u64> {
        self.session.waiting()
    }

    /// The session's status for a write handle, if the session has an owner.
    pub fn poll(&self, handle: Handle) -> Option<Result<Poll, CallError<Error>>> {
        self.session.poll(handle)
    }

    /// The session's next request bytes, if certified and still exchanging.
    pub fn request(&self) -> Option<Vec<u8>> {
        self.session.request()
    }

    /// The session's availability. Failure and unsettled work prevent app calls.
    pub fn availability(&self) -> Availability<Error> {
        self.session.availability()
    }

    /// The session's cause of failure or paused recovery, even when availability
    /// reports an unsettled call.
    pub fn failure(&self) -> Option<Failure<Error>> {
        self.session.failure().cloned()
    }

    /// Whether the grant has permanently lost this launch's epoch. Once true,
    /// it stays true. Stop scheduling recovery for this writer.
    pub fn retired(&self) -> bool {
        self.grant.retired()
    }

    /// The session's reason for stopping exchanges.
    pub fn stopped(&self) -> Stopped {
        self.session.stopped()
    }

    /// The session's revision for this launch.
    pub fn revision(&self) -> u64 {
        self.session.revision()
    }

    /// The directory epoch held by this launch, including while fenced.
    pub fn epoch(&self) -> Epoch {
        self.epoch
    }
}

impl Partition<'_> {
    fn validate(self) -> Result<(), Refused> {
        let Binding {
            source,
            notes,
            drafts,
        } = self.binding;
        let [owner] = self.catalog.sources else {
            return Err(Refused::Binding);
        };
        if owner.id != source
            || owner.collections != [notes.collection]
            || notes.collection == drafts.collection
            || self.catalog.collections.len() != 2
        {
            return Err(Refused::Binding);
        }
        let note_table = self
            .catalog
            .collection(notes.collection)
            .map_err(|_| Refused::Binding)?;
        let draft_table = self
            .catalog
            .collection(drafts.collection)
            .map_err(|_| Refused::Binding)?;
        if !fits_table(note_table, notes, &[Scalar::Text; 3])
            || !fits_table(draft_table, drafts, &[Scalar::Bytes; 2])
            || note_table.prefix_len != 0
        {
            return Err(Refused::Binding);
        }
        self.catalog
            .validate_with_local_collections()
            .map_err(Refused::Catalog)
    }
}

fn fits_table(collection: &Collection<'_>, table: Table, scalars: &[Scalar]) -> bool {
    collection.shape == table.shape
        && collection.version == table.version
        && collection.holding == Holding::Resident
        && collection.fields.len() == scalars.len()
        && collection
            .fields
            .first()
            .is_some_and(|key| collection.primary == [key.number])
        && collection
            .fields
            .iter()
            .zip(scalars)
            .all(|(field, scalar)| field.scalar == *scalar && !field.nullable)
}
