//! `ModuleDoor` host adapter for `@exact/local-server`
//! (LLP 1172.008 E2/E3/E7/E12, LLP 1209.003 D1).
//!
//! An operation runs only once the door grants its lease. A call the door queues behind
//! a held `listeners` lease is kept here, unexecuted, and run by `resume` when the
//! completion that releases the lease wakes it. A refused or failed call keeps nothing.
#![forbid(unsafe_code)]

pub use crate::callback::{
    LoopbackOAuthServer, OAuthCallbackHit, CONNECTION_DEADLINE, MAX_HTTP_REQUEST_BYTES,
    MAX_REDIRECT_URI_BYTES,
};

use crate::{loopback_origin, LocalServerError, LocalServerSession, PACKAGE_ID};
use exact_module_door::lease::{Admission, HostCoordinatorRegistry, LeaseId};
use exact_module_door::{CallOrigin, DoorError, ModuleDoor};
use serde_json::{json, Value as Json};
use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

/// OAuth callback listener ids start above this, apart from `bindLoopback`'s.
const OAUTH_LISTENER_BASE: u64 = 1_000_000;

/// A host call's outcome: its reply, or the request still pending in the door
/// (queued behind a held resource, or awaiting a host event).
#[derive(Clone, Debug, PartialEq)]
pub enum HostReply {
    Done(Json),
    Pending { request_id: u64 },
}

/// An admitted operation with its arguments, run once its lease is held.
enum Operation {
    BindLoopback {
        host: String,
        port: u16,
    },
    CloseListener {
        listener_id: u64,
    },
    BindOAuth {
        host: String,
        callback_path: String,
        expected_state: String,
    },
}

impl Operation {
    fn name(&self) -> &'static str {
        match self {
            Self::BindLoopback { .. } | Self::BindOAuth { .. } => "bindLoopback",
            Self::CloseListener { .. } => "closeListener",
        }
    }

    fn args(&self) -> BTreeMap<String, Json> {
        match self {
            Self::BindLoopback { host, port } => {
                BTreeMap::from([("host".into(), json!(host)), ("port".into(), json!(port))])
            }
            Self::CloseListener { listener_id } => {
                BTreeMap::from([("listenerId".into(), json!(listener_id))])
            }
            Self::BindOAuth { host, .. } => {
                BTreeMap::from([("host".into(), json!(host)), ("port".into(), json!(0))])
            }
        }
    }
}

/// Session-scoped native host for `@exact/local-server` executing behind `ModuleDoor` (`Binding::Real`).
#[derive(Default)]
pub struct LocalServerNativeHost {
    session: LocalServerSession,
    oauth_servers: BTreeMap<u64, LoopbackOAuthServer>,
    next_oauth_id: u64,
    /// Calls the door queued, by request id; none has run.
    queued: BTreeMap<u64, Operation>,
    /// Replies of queued calls run when a completion inside this host woke them.
    resumed: BTreeMap<u64, Result<Json, DoorError>>,
    destroyed: bool,
    /// Where OAuth servers listened that were shut down because the door refused their
    /// reply, so the unit tests can check each port is released.
    #[cfg(test)]
    pub(crate) refused_oauth: Vec<std::net::SocketAddr>,
}

impl LocalServerNativeHost {
    pub fn new_real() -> Self {
        Self::default()
    }

    pub fn is_destroyed(&self) -> bool {
        self.destroyed
    }

    pub fn active_listener_count(&self) -> usize {
        self.session.active_listener_count() + self.oauth_servers.len()
    }

    pub fn queued_call_count(&self) -> usize {
        self.queued.len()
    }

    /// The reply of a queued call that a completion inside this host ran.
    pub fn take_resumed(&mut self, request_id: u64) -> Option<Result<Json, DoorError>> {
        self.resumed.remove(&request_id)
    }

    /// Executes `bindLoopback` through `ModuleDoor` (enforces `net.listen.loopback` + Web refusal).
    pub fn bind_loopback(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
        owner: u64,
        host: &str,
        port: u16,
    ) -> Result<HostReply, DoorError> {
        let op = Operation::BindLoopback {
            host: host.into(),
            port,
        };
        self.call(door, coords, owner, op)
    }

    /// Executes `closeListener` through `ModuleDoor` and shuts down any matching socket/server.
    pub fn close_listener(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
        owner: u64,
        listener_id: u64,
    ) -> Result<HostReply, DoorError> {
        self.call(
            door,
            coords,
            owner,
            Operation::CloseListener { listener_id },
        )
    }

    /// Starts a session-owned loopback OAuth callback server behind `ModuleDoor`, admitted
    /// as `bindLoopback`. The path and the redirect URI's length are checked before the door
    /// sees the call, so a refused path binds nothing and leaves no record.
    pub fn bind_oauth_callback(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
        owner: u64,
        host: &str,
        callback_path: &str,
        expected_state: &str,
    ) -> Result<HostReply, DoorError> {
        let ip = crate::validate_loopback_ip(host).map_err(|_| DoorError::Custom {
            code: "NON_LOOPBACK_REFUSED".into(),
            message: format!("refused non-loopback bind host {host:?}"),
        })?;
        let path = crate::callback::validate_redirect(ip, callback_path)
            .map_err(|e| invalid("callbackPath", e))?;
        if expected_state.is_empty() {
            return Err(DoorError::InvalidArgument {
                field: "expectedState".into(),
                reason: "OAuth state nonce must not be empty".into(),
            });
        }
        let op = Operation::BindOAuth {
            host: host.into(),
            callback_path: path,
            expected_state: expected_state.into(),
        };
        self.call(door, coords, owner, op)
    }

    pub fn await_oauth_callback(
        &self,
        listener_id: u64,
        timeout: Duration,
    ) -> Result<OAuthCallbackHit, LocalServerError> {
        if self.destroyed {
            return Err(LocalServerError::Destroyed);
        }
        let srv = self
            .oauth_servers
            .get(&listener_id)
            .ok_or_else(|| LocalServerError::Io("unknown OAuth listener id".into()))?;
        srv.await_callback(timeout)
    }

    /// Runs the queued calls `woken` names, in order, with every call their completions
    /// wake in turn. A woken id this host did not queue is skipped: the `listeners` key is
    /// this package's, so only this package's calls wait on it.
    pub fn resume(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
        woken: Vec<(u64, LeaseId)>,
    ) -> Vec<(u64, Result<Json, DoorError>)> {
        let mut ready: VecDeque<u64> = woken.into_iter().map(|(id, _)| id).collect();
        let mut replies = Vec::new();
        while let Some(request_id) = ready.pop_front() {
            let Some(op) = self.queued.remove(&request_id) else {
                continue;
            };
            let (reply, more) = self.execute(door, coords, request_id, op);
            ready.extend(more.into_iter().map(|(id, _)| id));
            replies.push((request_id, reply));
        }
        replies
    }

    /// Deterministically shuts down all listeners, joins all worker threads, and destroys the door.
    pub fn destroy(&mut self, door: &mut ModuleDoor, coords: &mut HostCoordinatorRegistry) {
        self.destroyed = true;
        self.queued.clear();
        self.session.destroy();
        for (_, mut srv) in std::mem::take(&mut self.oauth_servers) {
            srv.shutdown();
        }
        door.destroy(coords);
    }

    /// Runs the canonical `@exact/local-server` scenario for L0/L1/Real door trace parity (E12).
    pub fn run_canonical_scenario(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
    ) -> Result<(Json, Json), DoorError> {
        let bound = done(self.bind_loopback(door, coords, 1, "127.0.0.1", 0)?)?;
        let id = bound["listenerId"].as_u64().unwrap_or(1);
        let closed = done(self.close_listener(door, coords, 1, id)?)?;
        self.destroy(door, coords);
        Ok((bound, closed))
    }

    /// Admits `op`; runs it only when the door grants its lease, else keeps it queued.
    fn call(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
        owner: u64,
        op: Operation,
    ) -> Result<HostReply, DoorError> {
        let (ctx, admission) = door.admit_call(
            coords,
            PACKAGE_ID,
            op.name(),
            &op.args(),
            owner,
            CallOrigin::App,
            false,
            true,
            false,
            None,
            None,
        )?;
        match admission {
            Admission::Acquired(_) | Admission::Inherited(_) => {
                let (reply, woken) = self.execute(door, coords, ctx.request_id, op);
                for (id, result) in self.resume(door, coords, woken) {
                    self.resumed.insert(id, result);
                }
                reply.map(HostReply::Done)
            }
            Admission::Queued(_) => {
                self.queued.insert(ctx.request_id, op);
                Ok(HostReply::Pending {
                    request_id: ctx.request_id,
                })
            }
        }
    }

    /// Runs one admitted operation and delivers its reply. State it creates is kept only
    /// after the door accepts the reply; the woken calls are returned to the caller.
    fn execute(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
        request_id: u64,
        op: Operation,
    ) -> (Result<Json, DoorError>, Vec<(u64, LeaseId)>) {
        match op {
            Operation::BindLoopback { host, port } => match self.session.bind_loopback(&host, port)
            {
                Ok((id, addr)) => {
                    let value = json!({ "listenerId": id, "address": loopback_origin(addr) });
                    match door.deliver_reply_waking(coords, request_id, &Ok(value.clone())) {
                        (Ok(()), woken) => (Ok(value), woken),
                        (Err(err), woken) => {
                            self.session.close_listener(id);
                            (Err(err), woken)
                        }
                    }
                }
                Err(err) => refuse(door, coords, request_id, &host, err),
            },
            Operation::CloseListener { listener_id } => {
                let closed_tcp = self.session.close_listener(listener_id);
                let closed_oauth = match self.oauth_servers.remove(&listener_id) {
                    Some(mut srv) => {
                        srv.shutdown();
                        true
                    }
                    None => false,
                };
                let value = json!(closed_tcp || closed_oauth);
                let (accepted, woken) =
                    door.deliver_reply_waking(coords, request_id, &Ok(value.clone()));
                (accepted.map(|()| value), woken)
            }
            Operation::BindOAuth {
                host,
                callback_path,
                expected_state,
            } => match LoopbackOAuthServer::bind(&host, 0, &callback_path, &expected_state) {
                Ok(mut srv) => {
                    let id = OAUTH_LISTENER_BASE + self.next_oauth_id + 1;
                    let value = json!({ "listenerId": id, "address": srv.redirect_uri() });
                    match door.deliver_reply_waking(coords, request_id, &Ok(value.clone())) {
                        (Ok(()), woken) => {
                            self.next_oauth_id += 1;
                            self.oauth_servers.insert(id, srv);
                            (Ok(value), woken)
                        }
                        (Err(err), woken) => {
                            srv.shutdown();
                            #[cfg(test)]
                            self.refused_oauth.push(srv.local_addr());
                            (Err(err), woken)
                        }
                    }
                }
                Err(err) => refuse(door, coords, request_id, &host, err),
            },
        }
    }
}

/// Delivers a refusal for `request_id` and returns it as the call's error.
fn refuse(
    door: &mut ModuleDoor,
    coords: &mut HostCoordinatorRegistry,
    request_id: u64,
    host: &str,
    err: LocalServerError,
) -> (Result<Json, DoorError>, Vec<(u64, LeaseId)>) {
    let (code, message) = match err {
        LocalServerError::NonLoopbackRefused(h) => (
            "NON_LOOPBACK_REFUSED",
            format!("refused non-loopback bind host {h:?}"),
        ),
        other => ("BIND_FAILED", format!("binding {host:?} failed: {other:?}")),
    };
    match door.deliver_reply_waking(coords, request_id, &Err(code.into())) {
        (Ok(()), woken) => (
            Err(DoorError::Custom {
                code: code.into(),
                message,
            }),
            woken,
        ),
        (Err(err), woken) => (Err(err), woken),
    }
}

fn invalid(field: &str, err: LocalServerError) -> DoorError {
    DoorError::InvalidArgument {
        field: field.into(),
        reason: match err {
            LocalServerError::InvalidArgument(reason) => reason,
            other => format!("{other:?}"),
        },
    }
}

/// The reply of a call that must not wait (the canonical scenario holds no other lease).
fn done(reply: HostReply) -> Result<Json, DoorError> {
    match reply {
        HostReply::Done(value) => Ok(value),
        HostReply::Pending { request_id } => Err(DoorError::Custom {
            code: "UNEXPECTED_PENDING".into(),
            message: format!("request {request_id} is queued behind a held lease"),
        }),
    }
}
