//! The linked request protocol and its data-source-specific settlement entry.
use super::*;
use crate::Reply;
use exact_plan::TypesId;
use std::sync::{Arc, Mutex};

pub(super) type AppendRequest<D> = fn(&mut Runner<D>, Target, String, Vec<Value>, Request, bool);

/// The settlement entry selected by the requests row for this data source, with the
/// reply inputs a refused publication traces: only a product that selects requests links
/// either.
#[doc(hidden)]
pub struct RequestEntry<D: DataSource> {
    pub(super) append: AppendRequest<D>,
    pub(super) replies: super::origin::ReplyInputs<D>,
}

impl<D: DataSource> Copy for RequestEntry<D> {}
impl<D: DataSource> Clone for RequestEntry<D> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<D: DataSource> RequestEntry<D> {
    pub const LINKED: Self = Self {
        append: Runner::append_request,
        replies: super::origin::ReplyInputs::LINKED,
    };
}

pub(super) trait PendingReply: Send + Sync {
    fn complete(&self, outcome: Outcome);
    fn attach(&self, reply: Reply);
}

/// A held data-code call's two halves, whichever comes first: the host's
/// reply, or the answer to send through it.
#[derive(Default)]
struct Pending {
    reply: Option<Reply>,
    outcome: Option<Outcome>,
}

impl PendingReply for Mutex<Pending> {
    fn complete(&self, outcome: Outcome) {
        let mut s = self.lock().unwrap_or_else(|e| e.into_inner());
        match s.reply.take() {
            Some(reply) => reply.send(outcome),
            None => s.outcome = Some(outcome),
        }
    }
    fn attach(&self, reply: Reply) {
        let mut s = self.lock().unwrap_or_else(|e| e.into_inner());
        match s.outcome.take() {
            Some(outcome) => reply.send(outcome),
            None => s.reply = Some(reply),
        }
    }
}

pub(super) struct RequestFacts {
    pub effects: bool,
    pub plain_http: bool,
    pub held: bool,
    pub native: bool,
}
/// The protocol operations selected by a plan with sources, requests or mutations.
pub struct RequestLinks {
    /// Resolves the declaration with the secrets supplied by the host.
    pub(super) declared: DeclareRequest,
    pub(super) decode: fn(&Plan, TypesId, &str, Outcome) -> Result<Value, DataError>,
    pub(super) clone: fn(&Request) -> Request,
    pub(super) native: fn(Vec<u8>) -> Request,
    pub(super) continuation: fn(u64) -> Request,
    pub(super) post_json: fn(&str, &str) -> Request,
    pub(super) reply: fn(Box<dyn FnOnce(Outcome) + Send>) -> Reply,
    pub(super) pending: fn() -> Arc<dyn PendingReply>,
    pub(super) facts: fn(&Request) -> RequestFacts,
}
impl RequestLinks {
    /// The copied request implementation, linked only through this record.
    pub const LINKED: Self = Self {
        declared: |plan, source, args, secret| {
            super::fetches::declared_request(plan, source, args, secret)
        },
        decode: super::fetches::decode_source_reply,
        clone: Request::clone,
        native: Request::native,
        continuation: Request::continuation,
        post_json: Request::post_json,
        reply: Reply::boxed,
        pending: || Arc::new(Mutex::new(Pending::default())),
        facts: |request| RequestFacts {
            effects: request.has_effects(),
            plain_http: request.is_plain_http(),
            held: request.is_held(),
            native: request.is_native(),
        },
    };
}
impl<D: DataSource> Runner<D> {
    pub(super) fn request_parts(&self) -> &'static RequestLinks {
        #[cfg(debug_assertions)]
        if !self.ids.work.sites.is_empty() {
            let reads = &self.ids.work.request_entries;
            reads.set(reads.get() + 1);
        }
        self.links
            .requests
            .expect("request link admitted before loading the plan")
    }
}

type DeclareRequest =
    fn(&Plan, &str, &[Value], &dyn Fn(&str) -> Option<String>) -> Result<Request, DataError>;
