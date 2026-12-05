//! Owns a pacing worker across a refused start or stop.
use crate::UpdateSink;
use crate::thread_join::ThreadJoin;
use std::{
    sync::mpsc,
    thread::{self, JoinHandle},
    time::Instant,
};

pub(crate) const ALOOPER_POLL_ERROR: i32 = -4;

pub(crate) fn poll_continues(result: i32, sink: &UpdateSink) -> bool {
    if result == ALOOPER_POLL_ERROR {
        sink.exited("ALooper_pollOnce failed; fix: recover the Android pacing thread".into());
        return false;
    }
    true
}

pub(crate) trait Control {
    fn stop(&self);
}

pub(crate) struct Worker<T: Control> {
    pub control: T,
    opened: mpsc::Receiver<Result<(), String>>,
    stopping: bool,
    joining: ThreadJoin,
}

impl<T: Control> Worker<T> {
    pub fn new(
        control: T,
        handle: JoinHandle<()>,
        opened: mpsc::Receiver<Result<(), String>>,
    ) -> Self {
        Self {
            control,
            opened,
            stopping: false,
            joining: ThreadJoin::new(handle),
        }
    }

    pub fn ready(&mut self) -> Result<bool, String> {
        match self.opened.try_recv() {
            Ok(result) => result.map(|()| true),
            Err(mpsc::TryRecvError::Empty) => Ok(false),
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Android pacing thread ended at startup; fix: retry updates".into())
            }
        }
    }

    pub fn close(slot: &mut Option<Self>, until: Instant) -> Result<bool, String> {
        let Some(worker) = slot else {
            return Ok(true);
        };
        worker.stop();
        let result = worker
            .joining
            .collect(Some(until), Some(thread::current()))
            .map_err(|error| {
                format!("Android pacing join failed ({error}); fix: retry source shutdown")
            })?;
        let Some(result) = result else {
            return Ok(false);
        };
        *slot = None;
        result.map(|()| true).map_err(|_| {
            "Android pacing thread did not close normally; fix: open a new executor".into()
        })
    }
    pub fn stop(&mut self) {
        if !self.stopping {
            self.control.stop();
            self.stopping = true;
        }
    }
}

impl<T: Control> Drop for Worker<T> {
    fn drop(&mut self) {
        // The worker retains its own control, sink and looper. Final teardown can
        // signal it here without waiting past the executor's shutdown deadline.
        self.stop();
    }
}
