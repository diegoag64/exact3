//! Test-only selectors and the typed replies they deliver to the session.
use contract_syntax::{CallFailure as CallWord, FetchFailure as FetchWord, Step};
use exact_engine_api::{CallFailure, CallFailureKind, CapabilityInfo, FailureKind, Reply, Work};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
pub enum Failure {
    Fetch(FailureKind),
    Call(CallFailureKind),
}

impl Failure {
    pub fn reply(self, name: &str) -> Reply {
        match self {
            Self::Fetch(kind) => {
                let message = match kind {
                    FailureKind::Network => format!("fetch failed (driver fault): {name}"),
                    _ => format!("the verification world returned {kind:?} for {name}"),
                };
                Reply::Failed { kind, message }
            }
            Self::Call(kind) => Reply::Called(Err(CallFailure {
                kind,
                message: format!("{name}: the verification world returned {kind:?}"),
            })),
        }
    }

    pub fn step(self, name: String) -> Step {
        let span = Default::default();
        match self {
            Self::Fetch(kind) => Step::FailFetch {
                prefix: name,
                kind: match kind {
                    FailureKind::Network => None,
                    FailureKind::Timeout => Some(FetchWord::Timeout),
                    FailureKind::Refused => Some(FetchWord::Refused),
                    FailureKind::Status => Some(FetchWord::Status),
                    FailureKind::Decode => Some(FetchWord::Decode),
                },
                times: Some(1),
                span,
            },
            Self::Call(kind) => Step::FailCall {
                source: name,
                kind: match kind {
                    CallFailureKind::UnknownSource => CallWord::UnknownSource,
                    CallFailureKind::BadArguments => CallWord::BadArguments,
                    CallFailureKind::Unavailable => CallWord::Unavailable,
                },
                times: 1,
                span,
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct Hit {
    pub work: Work<CapabilityInfo>,
    pub reply: Reply,
}

struct Armed {
    word: String,
    line: u32,
    kind: Failure,
    // None means every release; Some(0) means exhausted.
    left: Option<u32>,
    met: bool,
}

impl Armed {
    fn live(&self) -> bool {
        self.left != Some(0)
    }

    fn unmet(&self) -> Option<String> {
        (self.left.is_some() && !self.met)
            .then(|| format!("line {}: `{}` matched no release", self.line, self.word))
    }

    fn met(&mut self) {
        self.left = self.left.map(|n| n - 1);
        self.met = true;
    }
}

/// One entry per armed prefix, plus byte edges for a single longest-prefix lookup.
#[derive(Default)]
struct Prefixes {
    edges: HashMap<(usize, u8), usize>,
    entries: Vec<Option<Armed>>,
}

impl Prefixes {
    fn node(&mut self, prefix: &str) -> usize {
        if self.entries.is_empty() {
            self.entries.push(None);
        }
        let mut node = 0;
        for byte in prefix.bytes() {
            node = *self.edges.entry((node, byte)).or_insert_with(|| {
                self.entries.push(None);
                self.entries.len() - 1
            });
        }
        node
    }

    fn at(&self, text: &str, live: bool) -> Option<usize> {
        let mut node = 0;
        let mut found = None;
        for byte in text.bytes() {
            let Some(&next) = self.edges.get(&(node, byte)) else {
                return live.then_some(found).flatten();
            };
            node = next;
            if live && self.entries[node].as_ref().is_some_and(Armed::live) {
                found = Some(node);
            }
        }
        if live {
            found
        } else {
            Some(node)
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Faults(Arc<Mutex<Table>>);

#[derive(Default)]
pub(crate) struct Table {
    fetch: Prefixes,
    calls: HashMap<String, Armed>,
    pub hits: Vec<Hit>,
    pub carrier_asks: usize,
    pub errors: Vec<String>,
    #[cfg(test)]
    counts: tests::Counts,
}

impl Faults {
    pub fn lock(&self) -> std::sync::MutexGuard<'_, Table> {
        self.0.lock().expect("test driver fault table")
    }
}

impl Table {
    pub fn arm(&mut self, step: &Step) -> bool {
        let armed = |kind, left| Armed {
            word: step.failure_line().expect("a failure step"),
            line: step.span().line,
            kind,
            left,
            met: false,
        };
        match step {
            Step::FailFetch {
                prefix,
                kind,
                times,
                ..
            } => {
                let kind = match kind {
                    None => FailureKind::Network,
                    Some(FetchWord::Timeout) => FailureKind::Timeout,
                    Some(FetchWord::Refused) => FailureKind::Refused,
                    Some(FetchWord::Status) => FailureKind::Status,
                    Some(FetchWord::Decode) => FailureKind::Decode,
                };
                let at = self.fetch.node(prefix);
                let prior = self.fetch.entries[at].replace(armed(Failure::Fetch(kind), *times));
                self.errors.extend(prior.and_then(|prior| prior.unmet()));
            }
            Step::FailCall {
                source,
                kind,
                times,
                ..
            } => {
                let kind = match kind {
                    CallWord::UnknownSource => CallFailureKind::UnknownSource,
                    CallWord::BadArguments => CallFailureKind::BadArguments,
                    CallWord::Unavailable => CallFailureKind::Unavailable,
                };
                let prior = self
                    .calls
                    .insert(source.clone(), armed(Failure::Call(kind), Some(*times)));
                self.errors.extend(prior.and_then(|prior| prior.unmet()));
            }
            Step::PassFetch { prefix, .. } => {
                if let Some(at) = self.fetch.at(prefix, false) {
                    if let Some(armed) = self.fetch.entries[at].take() {
                        self.errors.extend(armed.unmet());
                    }
                }
                return true;
            }
            _ => return false,
        }
        #[cfg(test)]
        self.counts.arm();
        true
    }

    /// Deliver once through the supplied door. A refusal at admission leaves the fault armed.
    pub fn deliver(
        &mut self,
        name: &str,
        is_call: bool,
        door: impl FnOnce(Reply) -> Result<Work<CapabilityInfo>, String>,
    ) -> bool {
        #[cfg(test)]
        if self.counts.seed {
            let _ = self.lookup(name, is_call);
        }
        let selected = self.lookup(name, is_call);
        let Some(armed) = selected else { return false };
        let reply = armed.kind.reply(name);
        match door(reply.clone()) {
            Ok(work) => {
                armed.met();
                self.hits.push(Hit { work, reply });
            }
            Err(why) => {
                let refusal = format!("{}: {why}", armed.word);
                self.errors.push(refusal);
            }
        }
        true
    }

    fn lookup(&mut self, name: &str, is_call: bool) -> Option<&mut Armed> {
        #[cfg(test)]
        self.counts.lookup();
        if is_call {
            self.calls.get_mut(name).filter(|a| a.live())
        } else {
            self.fetch
                .at(name, true)
                .and_then(|at| self.fetch.entries[at].as_mut())
        }
    }

    pub fn unmet(&self) -> Vec<String> {
        let mut out: Vec<_> = self
            .fetch
            .entries
            .iter()
            .flatten()
            .chain(self.calls.values())
            .filter_map(Armed::unmet)
            .collect();
        out.sort();
        out
    }
}

#[cfg(test)]
#[path = "test_faults_tests.rs"]
mod tests;
