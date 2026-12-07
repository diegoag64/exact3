//! What keeps the pumping thread from waiting while the origin starts (P2): the origin's own
//! start thread, which reads the envelope, the record and the credential store's handle from
//! disk and makes the door's first read of the store ([`prime`]), and the store as the origin
//! opens it, whose lease the pumping thread only tries while the door loads the kept login or
//! reads it again after an unlock. A lease another holder has then reads as a busy store, and
//! the door reads the record again at its next pump.
//!
//! The door's first read, and its read after protected data becomes available, are made on a
//! thread of the origin's own over the same store, through a throwaway session controller
//! that reads what the door's will. The pumping thread's load is then answered from what that
//! read heard, the lease included, with no Security call: the door opens as of that read,
//! exactly as if it had loaded then. A read the throwaway did not make, or a write, finds the
//! store busy. The answers serve that load alone: the pump after it reads the store itself,
//! so a request's hand-off is checked against the login as it stands, and a login another
//! handle commits meanwhile is followed then, as any other is.
use exact_auth_oauth::TokenTransport;
use exact_auth_oauth::{AuthConfig, AuthError, AuthSessionController, TokenResponse};
use exact_secrets::{wait_for_lease, CredentialLease, Flight, LeasedBackend, SecretError};
use exact_secrets::{TypedBackend, LEASE_WAIT};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, ThreadId};
use std::time::Instant;

/// What one read of the store heard, as it stood once that read was done: whether it had the
/// store's lease, and each credential by name. A write made after it is answered as written.
#[derive(Clone, Debug, Default)]
pub struct Answers {
    /// Why the read could not have the store's lease, when it could not.
    pub refused: Option<SecretError>,
    pub reads: HashMap<String, Result<Option<String>, SecretError>>,
}

/// What one origin's start thread prepares, for the pumping thread to take once it landed.
pub(crate) struct Start<P>(Arc<Mutex<Option<Result<P, String>>>>);

impl<P: Send + 'static> Start<P> {
    /// Run `prepare` on a thread this origin owns, and `wake` the host once it is done.
    pub(crate) fn spawn(
        prepare: impl FnOnce() -> Result<P, String> + Send + 'static,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let slot = Arc::new(Mutex::new(None));
        let landed = slot.clone();
        let started = thread::Builder::new()
            .name("exact-account-start".into())
            .spawn(move || {
                let prepared = prepare();
                *lock(&landed) = Some(prepared);
                wake();
            });
        if let Err(error) = started {
            *lock(&slot) = Some(Err(format!("{error}; the start thread did not run")));
        }
        Self(slot)
    }

    /// What the start thread prepared, once: `None` until it is done.
    pub(crate) fn take(&self) -> Option<Result<P, String>> {
        lock(&self.0).take()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The credential store as an origin opens it. On the thread inside [`Trying::trying`] a
/// lease is tried, never waited for; while answers are primed for that scope the store is not
/// asked at all, and the lease and its reads are answered as the primed read heard them.
/// Every other thread, a token request's, a refresh's or a partition writer's, waits for the
/// lease as the store bounds it and reads the store itself.
pub struct Trying<B> {
    inner: Arc<B>,
    trying: Mutex<Option<ThreadId>>,
    primed: Mutex<Option<Answers>>,
}

impl<B: LeasedBackend> Trying<B> {
    pub fn new(inner: B) -> Self {
        Self::primed(Arc::new(inner), None)
    }

    /// The store over `inner`, whose next tried scope is answered from `answers`.
    pub fn primed(inner: Arc<B>, answers: Option<Answers>) -> Self {
        Self {
            inner,
            trying: Mutex::new(None),
            primed: Mutex::new(answers),
        }
    }

    /// The store this one opens, for a thread that reads it again.
    pub fn inner(&self) -> Arc<B> {
        self.inner.clone()
    }

    /// Answer the next tried scope's reads from `answers`.
    pub fn prime(&self, answers: Answers) {
        *lock(&self.primed) = Some(answers);
    }

    /// Run `f` with every lease this thread takes tried, never waited for, and its reads
    /// answered from the primed answers, which go with the scope.
    pub fn trying<T>(&self, f: impl FnOnce() -> T) -> T {
        *lock(&self.trying) = Some(thread::current().id());
        let done = f();
        *lock(&self.trying) = None;
        *lock(&self.primed) = None;
        done
    }

    fn waits(&self) -> bool {
        *lock(&self.trying) != Some(thread::current().id())
    }

    /// In the tried scope, while answers are primed, how the primed read had the lease.
    fn served(&self) -> Option<Result<(), SecretError>> {
        if self.waits() {
            return None;
        }
        let primed = lock(&self.primed);
        primed
            .as_ref()
            .map(|answers| answers.refused.clone().map_or(Ok(()), Err))
    }

    fn held<L>(&self, inner: Option<L>) -> Held<'_, L> {
        let mode = match self.waits() {
            true => Mode::Through,
            false => Mode::Serve,
        };
        Held {
            inner,
            answers: &self.primed,
            mode,
        }
    }
}

impl<B: LeasedBackend> TypedBackend for Trying<B> {
    fn read_typed(&self, name: &str) -> Result<Option<String>, SecretError> {
        self.inner.read_typed(name)
    }

    fn write_typed(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        self.inner.write_typed(name, value)
    }
}

impl<B: LeasedBackend> LeasedBackend for Trying<B> {
    fn lease(&self) -> Result<impl CredentialLease + '_, SecretError> {
        let deadline = match self.waits() {
            true => Instant::now() + LEASE_WAIT,
            false => Instant::now(),
        };
        let lease = match self.served() {
            Some(had) => had.map(|()| None)?,
            None => Some(wait_for_lease(deadline, || match self.inner.try_lease() {
                Ok(lease) => Ok(Some(lease)),
                Err(SecretError::Busy) => Ok(None),
                Err(error) => Err(error),
            })?),
        };
        Ok(self.held(lease))
    }

    fn try_lease(&self) -> Result<impl CredentialLease + '_, SecretError> {
        let lease = match self.served() {
            Some(had) => had.map(|()| None)?,
            None => Some(self.inner.try_lease()?),
        };
        Ok(self.held(lease))
    }

    fn try_flight(&self, name: &str) -> Result<Flight, SecretError> {
        self.inner.try_flight(name)
    }
}

/// How a held lease reads: from the primed answers, into them, or from the store alone.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Serve,
    Record,
    Through,
}

/// A lease of the store, held for real, or served from primed answers alone; a write is the
/// store's, and is answered as written.
struct Held<'a, L> {
    /// None for a lease served from primed answers: the store is not asked.
    inner: Option<L>,
    answers: &'a Mutex<Option<Answers>>,
    mode: Mode,
}

impl<L: CredentialLease> Held<'_, L> {
    fn wrote(&self, name: &str, value: Option<&str>, done: &Result<bool, SecretError>) {
        if let Some(answers) = lock(self.answers).as_mut() {
            let reads = &mut answers.reads;
            match done {
                Ok(true) => drop(reads.insert(name.into(), Ok(value.map(Into::into)))),
                Ok(false) => {}
                Err(_) => drop(reads.remove(name)),
            }
        }
    }

    /// The store's lease, or a busy store for a lease served from primed answers.
    fn inner(&self) -> Result<&L, SecretError> {
        self.inner.as_ref().ok_or(SecretError::Busy)
    }
}

impl<L: CredentialLease> CredentialLease for Held<'_, L> {
    fn read_credential(&self, name: &str) -> Result<Option<String>, SecretError> {
        if self.mode == Mode::Serve {
            if let Some(answer) = lock(self.answers).as_ref().and_then(|a| a.reads.get(name)) {
                return answer.clone();
            }
        }
        let read = self.inner()?.read_credential(name);
        if self.mode == Mode::Record {
            if let Some(answers) = lock(self.answers).as_mut() {
                answers.reads.insert(name.into(), read.clone());
            }
        }
        read
    }

    fn write_credential(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        let done = self.inner()?.write_credential(name, value).map(|()| true);
        self.wrote(name, value, &done);
        done.map(drop)
    }

    fn write_credential_if(
        &self,
        name: &str,
        value: Option<&str>,
        permit: &mut dyn FnMut() -> bool,
    ) -> Result<bool, SecretError> {
        let done = self.inner()?.write_credential_if(name, value, permit);
        self.wrote(name, value, &done);
        done
    }

    fn confirm_durability(&self) -> Result<(), SecretError> {
        self.inner.as_ref().map_or(Ok(()), L::confirm_durability)
    }
}

/// The store as the origin's own thread reads it for the door: the lease's refusal and every
/// read are kept.
struct Priming<B> {
    inner: Arc<B>,
    answers: Mutex<Option<Answers>>,
}

impl<B: LeasedBackend> TypedBackend for Priming<B> {
    fn read_typed(&self, name: &str) -> Result<Option<String>, SecretError> {
        self.inner.read_typed(name)
    }

    fn write_typed(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        self.inner.write_typed(name, value)
    }
}

impl<B> Priming<B> {
    fn recorded<L>(&self, lease: Result<L, SecretError>) -> Result<Held<'_, L>, SecretError> {
        if let (Err(error), Some(answers)) = (&lease, lock(&self.answers).as_mut()) {
            answers.refused = Some(error.clone());
        }
        Ok(Held {
            inner: Some(lease?),
            answers: &self.answers,
            mode: Mode::Record,
        })
    }
}

impl<B: LeasedBackend> LeasedBackend for Priming<B> {
    fn lease(&self) -> Result<impl CredentialLease + '_, SecretError> {
        self.recorded(self.inner.lease())
    }

    fn try_lease(&self) -> Result<impl CredentialLease + '_, SecretError> {
        self.recorded(self.inner.try_lease())
    }

    fn try_flight(&self, name: &str) -> Result<Flight, SecretError> {
        self.inner.try_flight(name)
    }
}

/// The token endpoint of a load, which sends nothing.
struct Unsent;

impl TokenTransport for Unsent {
    fn exchange(&self, _: &url::Url, _: &str) -> Result<TokenResponse, AuthError> {
        Err(AuthError::TokenTransport)
    }
}

/// The door's first read of `inner` for a login configured by `auth`, made on the calling
/// thread, which may wait for the lease: what a session controller's load reads, and what it
/// wrote, as it stood when the load was done.
pub fn prime<B: LeasedBackend>(inner: &Arc<B>, auth: AuthConfig) -> Answers {
    let priming = Priming {
        inner: inner.clone(),
        answers: Mutex::new(Some(Answers::default())),
    };
    if let Ok(mut controller) = AuthSessionController::new(auth, &priming, Unsent) {
        let _ = controller.load_initial();
    }
    let answers = priming.answers.into_inner();
    answers
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn the_start_runs_off_the_pumping_thread_and_wakes_once_done() {
        let (go, wait) = mpsc::channel::<()>();
        let (woke, heard) = mpsc::channel();
        let pumping = thread::current().id();
        let start = Start::spawn(
            move || {
                wait.recv().unwrap();
                Ok(thread::current().id())
            },
            Arc::new(move || woke.send(()).unwrap()),
        );
        // The pumping thread finds nothing yet, and does not wait for it.
        assert!(start.take().is_none());
        go.send(()).unwrap();
        heard.recv_timeout(Duration::from_secs(10)).unwrap();
        let ran = start.take().expect("the start landed").unwrap();
        assert_ne!(ran, pumping);
        assert!(start.take().is_none(), "a start is taken once");
    }
}
