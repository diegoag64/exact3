//! Opt-in runtime-only `ibex3` app carrier for Android sessions (`LLP 1208` S1, P9, P12).
//!
//! Runs precompiled `app.ibc` calls off the Android UI thread with zero compiler / Oxc crates
//! and zero process-wide mutable state.

use crate::App;
use exact_engine_api::{CallFailure, CallFailureKind, Reply};
use exact_js_api::EngineConfig;
pub use exact_js_ibex::IbexAppCarrier;
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};

impl App {
    /// Open a session-owned [`IbexAppCarrier`] from this app's baked plan and precompiled `.ibc`.
    pub fn open_ibex_carrier(
        &self,
        ibc_bytes: Vec<u8>,
        config: EngineConfig,
    ) -> Result<IbexAppCarrier, String> {
        IbexAppCarrier::from_bytes(&self.bytes, ibc_bytes, config)
    }
}

type Request = (String, Vec<u8>, mpsc::SyncSender<Reply>);

/// Off-UI-thread `ibex3` carrier worker owned by one Android session.
pub struct AndroidIbexWorker {
    send: Option<mpsc::Sender<Request>>,
    thread: Option<JoinHandle<()>>,
}

impl AndroidIbexWorker {
    /// Start a dedicated worker thread running precompiled `ibc_bytes` for `app`.
    pub fn start(app: &Arc<App>, ibc_bytes: Vec<u8>, config: EngineConfig) -> Result<Self, String> {
        let app = Arc::clone(app);
        let (send, recv) = mpsc::channel::<Request>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let thread = thread::Builder::new()
            .name("exact-android-ibex".into())
            .spawn(move || {
                let res = app.open_ibex_carrier(ibc_bytes, config);
                let _ = ready_tx.send(res.as_ref().map(|_| ()).map_err(Clone::clone));
                if let Ok(mut carrier) = res {
                    for (source, args, reply_tx) in recv {
                        let _ = reply_tx.send(carrier.call_reply(&source, &args));
                    }
                }
            })
            .map_err(|e| format!("start Android ibex worker: {e}"))?;
        let started = ready_rx
            .recv()
            .map_err(|_| "Android ibex worker exited during startup".to_string())
            .and_then(|r| r);
        if let Err(err) = started {
            let _ = thread.join();
            return Err(err);
        }
        Ok(Self {
            send: Some(send),
            thread: Some(thread),
        })
    }

    /// Execute one app call on the carrier worker thread.
    pub fn call(&self, source: String, args: Vec<u8>) -> Reply {
        let closed = || {
            Reply::Called(Err(CallFailure {
                kind: CallFailureKind::Unavailable,
                message: "Android ibex carrier worker closed".into(),
            }))
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        match self.send.as_ref() {
            Some(tx) if tx.send((source, args, reply_tx)).is_ok() => {
                reply_rx.recv().unwrap_or_else(|_| closed())
            }
            _ => closed(),
        }
    }
}

impl Drop for AndroidIbexWorker {
    fn drop(&mut self) {
        drop(self.send.take());
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}
