use crate::{
    files::{pool_files, visit, WorkerFiles},
    packet::{invalid, Packet},
    pool::{Pool, FILES, PIECE},
};
use exact_store_api::{Durability, Refusal, Store, StoreDirectory, Value};
use exact_store_files::FileRequests;
use exact_store_web::{Options, WebDirectory, WebStore};
use std::num::NonZeroU64;

type Files = Pool<WorkerFiles>;
type Directory = WebDirectory<Files>;
type Handle = WebStore<Files>;
const MAX_INPUT: usize = 64 * 1024 * 1024;

pub struct Session {
    pool: Files,
    dir: Directory,
    store: Option<Handle>,
    /// How serving the store's file requests went in the last call the store accepted.
    served: Result<u32, Refusal>,
    input: Vec<u8>,
    answers: Vec<Option<Value>>,
    fields: [u64; 3],
    reason: String,
}

impl Session {
    fn status(&mut self, result: Result<(), Refusal>) -> u32 {
        self.fields = [0; 3];
        result.err().map_or(0, |error| self.refuse(error))
    }

    fn refuse(&mut self, refusal: Refusal) -> u32 {
        match refusal {
            Refusal::KeyOutOfBounds { bytes } => {
                self.fields[0] = bytes as u64;
                1
            }
            Refusal::ReservedKey => 2,
            Refusal::BatchOutOfBounds => 3,
            Refusal::Superseded {
                requested,
                recorded,
            } => {
                self.fields[..2].copy_from_slice(&[requested, recorded]);
                4
            }
            Refusal::Busy => 5,
            Refusal::Full => 6,
            Refusal::HostFailure(reason) => self.explain(reason, 7),
            Refusal::NotAByteStore => 8,
            Refusal::UnsupportedFormat { version } => {
                self.fields[0] = version.into();
                9
            }
            Refusal::CannotRecover(reason) => self.explain(reason, 10),
        }
    }

    fn explain(&mut self, reason: String, tag: u32) -> u32 {
        self.reason = reason;
        self.fields[..2].copy_from_slice(&[self.reason.as_ptr() as u64, self.reason.len() as u64]);
        tag
    }

    fn report(&mut self, result: Result<[u64; 3], Refusal>) -> u32 {
        match result {
            Ok(fields) => {
                self.fields = fields;
                0
            }
            Err(error) => self.status(Err(error)),
        }
    }

    fn store(&self) -> Result<&Handle, Refusal> {
        self.store.as_ref().ok_or_else(closed)
    }

    fn serve<T>(&mut self, result: &Result<T, Refusal>) {
        if let Some(store) = &self.store {
            self.served = self.pool.after(result, store.finished(), store.needed());
        }
    }
}

fn closed() -> Refusal {
    Refusal::HostFailure("open the byte store first".into())
}

#[no_mangle]
pub extern "C" fn session_new() -> Box<Session> {
    let pool = Pool::new(WorkerFiles, PIECE);
    Box::new(Session {
        dir: Directory::new(pool.clone()),
        pool,
        store: None,
        served: Ok(0),
        input: Vec::new(),
        answers: Vec::new(),
        fields: [0; 3],
        reason: String::new(),
    })
}

#[no_mangle]
pub extern "C" fn session_drop(_: Box<Session>) {}

#[no_mangle]
pub extern "C" fn input(session: &mut Session, length: usize) -> *mut u8 {
    session.answers.clear();
    session.input.clear();
    if length > MAX_INPUT || session.input.try_reserve_exact(length).is_err() {
        return std::ptr::null_mut();
    }
    session.input.resize(length, 0);
    session.input.as_mut_ptr()
}

#[no_mangle]
pub extern "C" fn details(session: &Session) -> *const u64 {
    session.fields.as_ptr()
}

#[no_mangle]
pub extern "C" fn options(
    session: &mut Session,
    slice_bytes: usize,
    rewrite_floor: u64,
    rewrite_ratio: u64,
    backpressure_bytes: u64,
) -> u32 {
    let result = (|| {
        if session.store.is_some() {
            return Err(Refusal::Busy);
        }
        let rewrite_ratio = NonZeroU64::new(rewrite_ratio).ok_or_else(invalid)?;
        session.dir = Directory::with_options(
            session.pool.clone(),
            Options {
                slice_bytes,
                rewrite_floor,
                rewrite_ratio,
                backpressure_bytes,
            },
        )?;
        Ok(())
    })();
    session.status(result)
}

/// The pool files a worker makes at a first open.
#[no_mangle]
pub extern "C" fn pool() -> usize {
    FILES
}

/// Reads the pool file the worker made because the pool was too small.
#[no_mangle]
pub extern "C" fn grow(session: &mut Session) -> u32 {
    let result = session.pool.scan(pool_files());
    session.status(result)
}

/// Reports how serving the file requests went in the last accepted call, with the count of
/// pool files it lacked.
#[no_mangle]
pub extern "C" fn served(session: &mut Session) -> u32 {
    let result = std::mem::replace(&mut session.served, Ok(0));
    session.report(result.map(|short| [short.into(), 0, 0]))
}

#[no_mangle]
pub extern "C" fn open(session: &mut Session, epoch: u64) -> u32 {
    if session.store.is_some() {
        return session.status(Err(Refusal::Busy));
    }
    match session.pool.open(&session.dir, pool_files(), epoch) {
        Ok((store, served)) => {
            session.store = Some(store);
            session.served = served;
            session.status(Ok(()))
        }
        Err(failure) => {
            let tag = session.status(Err(failure.refusal));
            session.fields[2] = failure.during_repair.into();
            tag
        }
    }
}

fn emit(key: &[u8], value: Option<&[u8]>) -> bool {
    let (ptr, len) = value.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
    // The import consumes these borrowed views synchronously and never reenters Wasm.
    unsafe { visit(key.as_ptr(), key.len(), ptr, len) != 0 }
}

#[no_mangle]
pub extern "C" fn get(session: &mut Session) -> u32 {
    let result = session
        .store()
        .and_then(|store| store.get(&session.input))
        .map(|value| {
            emit(&[], value.as_deref());
        });
    session.status(result)
}

#[no_mangle]
pub extern "C" fn get_many(session: &mut Session) -> u32 {
    let result = (|| {
        let keys = Packet::new(&session.input).keys()?;
        let answers = session.store()?.get_many(&keys)?;
        session.input.clear();
        session
            .input
            .try_reserve_exact(answers.len() * 8)
            .map_err(|_| Refusal::Full)?;
        for value in &answers {
            let (ptr, len) = match value.as_deref() {
                None => (0, u32::MAX),
                Some([]) => (0, 0),
                Some(bytes) => (bytes.as_ptr() as u32, bytes.len() as u32),
            };
            session.input.extend(ptr.to_le_bytes());
            session.input.extend(len.to_le_bytes());
        }
        session.answers = answers;
        Ok([
            session.input.as_ptr() as u64,
            session.answers.len() as u64,
            0,
        ])
    })();
    session.report(result)
}

#[no_mangle]
pub extern "C" fn range(session: &mut Session, reverse: u32) -> u32 {
    let result = (|| {
        let range = Packet::new(&session.input).range(reverse != 0)?;
        session
            .store()?
            .range(range, &mut |key, value| emit(key, Some(value)))
    })();
    session.status(result)
}

#[no_mangle]
pub extern "C" fn commit(session: &mut Session, strict: u32) -> u32 {
    let result = (|| {
        let durability = if strict != 0 {
            Durability::Strict
        } else {
            Durability::Relaxed
        };
        let batch = Packet::new(&session.input).batch()?;
        session
            .store
            .as_mut()
            .ok_or_else(closed)?
            .commit(&batch, durability)
    })();
    session.serve(&result);
    session.status(result)
}

#[no_mangle]
pub extern "C" fn maintain(session: &mut Session) -> u32 {
    let result = session
        .store
        .as_mut()
        .ok_or_else(closed)
        .and_then(Store::maintain)
        .map(|more| [more.into(), 0, 0]);
    session.serve(&result);
    session.report(result)
}

#[no_mangle]
pub extern "C" fn space(session: &mut Session) -> u32 {
    let result = session.store().and_then(Store::space).map(|space| {
        [
            space.disk,
            space.reclaimable,
            space.allowance.unwrap_or(u64::MAX),
        ]
    });
    session.report(result)
}

fn descriptor(files: &[u32]) -> u64 {
    ((files.len() as u64) << 32) | files.as_ptr() as u64
}

#[no_mangle]
pub extern "C" fn needed(session: &Session) -> u64 {
    descriptor(session.store.as_ref().map_or(&[], FileRequests::needed))
}

#[no_mangle]
pub extern "C" fn finished(session: &Session) -> u64 {
    descriptor(session.store.as_ref().map_or(&[], FileRequests::finished))
}

#[no_mangle]
pub extern "C" fn backpressure_count(session: &mut Session) -> u32 {
    let result = session
        .store()
        .map(|store| [store.backpressure_count(), 0, 0]);
    session.report(result)
}

#[no_mangle]
pub extern "C" fn close(session: &mut Session) -> u32 {
    let result = session
        .store
        .take()
        .ok_or_else(closed)
        .and_then(|store| session.dir.close(store));
    session.status(result)
}

#[no_mangle]
pub extern "C" fn destroy(session: &mut Session) -> u32 {
    let result = if session.store.is_some() {
        Err(Refusal::Busy)
    } else {
        session
            .pool
            .destroy(&session.dir, pool_files())
            .map(|served| session.served = served)
    };
    session.status(result)
}
