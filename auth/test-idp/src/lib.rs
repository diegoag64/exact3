#![forbid(unsafe_code)]

//! Loopback development identity provider for native OAuth tests.

mod protocol;
mod wire;

use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Clone, Copy, Default)]
pub struct FaultConfig {
    pub wrong_state: bool,
    pub wrong_iss: bool,
    pub access_denied: bool,
    pub http_500_token: bool,
    pub malformed_token_json: bool,
    pub expired_token: bool,
    pub token_in_subject: bool,
}

#[derive(Default)]
pub struct IdpConfig {
    /// Additional accounts selectable through the authorization query.
    pub accounts: Vec<String>,
    pub default_account: Option<String>,
    pub faults: FaultConfig,
    /// Native callback schemes. An empty list selects the Notes scheme.
    pub allowed_callback_schemes: Vec<String>,
    /// Authorization code lifetime. The default is 60 seconds.
    pub code_ttl: Option<Duration>,
}

pub struct TestIdp {
    addr: SocketAddr,
    issuer: String,
    faults: Arc<Mutex<Option<FaultConfig>>>,
    worker: Option<JoinHandle<()>>,
}

impl TestIdp {
    pub fn spawn(config: IdpConfig) -> io::Result<Self> {
        Self::listen(0, config)
    }

    pub fn listen(port: u16, config: IdpConfig) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let addr = listener.local_addr()?;
        let issuer = format!("http://{addr}");
        let faults = Arc::new(Mutex::new(Some(config.faults)));
        let mut provider = protocol::Provider::new(config, issuer.clone())?;
        let worker_faults = Arc::clone(&faults);
        let worker = thread::Builder::new().spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                let Some(current_faults) = *worker_faults.lock().expect("fixture faults") else {
                    break;
                };
                wire::serve(stream, |request| provider.respond(request, current_faults));
            }
        })?;
        Ok(Self {
            addr,
            issuer,
            faults,
            worker: Some(worker),
        })
    }

    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    pub fn set_faults(&self, faults: FaultConfig) {
        *self.faults.lock().expect("fixture faults") = Some(faults);
    }
}

impl Drop for TestIdp {
    fn drop(&mut self) {
        *self.faults.lock().expect("fixture faults") = None;
        let _ = TcpStream::connect(self.addr);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
