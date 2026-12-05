//! A thread is finished only after its thread-local destructors return.
use std::{
    io,
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle, Thread},
    time::Instant,
};

pub(super) enum ThreadJoin {
    Running {
        handle: Option<JoinHandle<()>>,
        #[cfg(test)]
        refuse_spawn: bool,
    },
    Joining(mpsc::Receiver<thread::Result<()>>),
}

impl ThreadJoin {
    pub fn new(thread: JoinHandle<()>) -> Self {
        Self::Running {
            handle: Some(thread),
            #[cfg(test)]
            refuse_spawn: false,
        }
    }

    #[cfg(all(test, feature = "surface-tests"))]
    pub fn refuse_spawn(&mut self) {
        let Self::Running { refuse_spawn, .. } = self else {
            panic!("join helper has already started");
        };
        *refuse_spawn = true;
    }

    /// Starts a join once. When there is a deadline the calling thread only waits
    /// on the result, so it can retain the join in progress for a later attempt.
    pub fn collect(
        &mut self,
        until: Option<Instant>,
        notify: Option<Thread>,
    ) -> io::Result<Option<thread::Result<()>>> {
        if let Self::Running {
            handle,
            #[cfg(test)]
            refuse_spawn,
        } = self
        {
            if until.is_none() {
                return Ok(Some(handle.take().unwrap().join()));
            }
            let owned = Arc::new(Mutex::new(handle.take()));
            let joining = owned.clone();
            let (send, receive) = mpsc::channel();
            let join = move || {
                let handle = joining.lock().unwrap().take().unwrap();
                let _ = send.send(handle.join());
                if let Some(thread) = notify {
                    thread.unpark();
                }
            };
            let spawn = || {
                thread::Builder::new()
                    .name("Vulkan worker join".into())
                    .spawn(join)
            };
            #[cfg(test)]
            let spawn = || {
                if std::mem::take(refuse_spawn) {
                    Err(io::Error::other("join helper spawn refused"))
                } else {
                    spawn()
                }
            };
            if let Err(error) = spawn() {
                *handle = owned.lock().unwrap().take();
                return Err(error);
            }
            *self = Self::Joining(receive);
        }
        let Self::Joining(joined) = self else {
            unreachable!();
        };
        match until {
            Some(until) => {
                match joined.recv_timeout(until.saturating_duration_since(Instant::now())) {
                    Ok(result) => Ok(Some(result)),
                    Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        Err(io::Error::other("join helper ended without a result"))
                    }
                }
            }
            None => joined.recv().map(Some).map_err(io::Error::other),
        }
    }
}
