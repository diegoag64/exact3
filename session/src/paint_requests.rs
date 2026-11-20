//! One session's newest contiguous edit of a declaration (LLP 1172.020 E4).
use crate::{api::Op, Msg};
use exact_session_host::Record;
use std::sync::{
    atomic::{AtomicU8, Ordering},
    mpsc::{SendError, Sender},
    Arc, Mutex, Weak,
};

const PREPARING: u8 = 0;
const SUPERSEDED: u8 = 1;
const PUBLISHING: u8 = 2;

#[derive(Default)]
pub(crate) struct Permit(AtomicU8);

impl Permit {
    fn change(&self, next: u8) -> bool {
        self.0
            .compare_exchange(PREPARING, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    }

    pub fn superseded(&self) -> bool {
        self.0.load(Ordering::Relaxed) == SUPERSEDED
    }

    pub fn publish(&self) -> bool {
        self.change(PUBLISHING)
    }
}

struct Request {
    host: String,
    target: Target,
    permit: Weak<Permit>,
}

#[derive(PartialEq, Eq)]
enum Target {
    Style(String, String),
    Design(String),
}

impl Target {
    fn offered(record: &Record) -> Option<Self> {
        match record {
            Record::SetStyle {
                test_id,
                property,
                value,
            } if crate::edit::valid_offer(property, value) => {
                Some(Self::Style(test_id.clone(), property.clone()))
            }
            Record::SetToken { name, value }
                if !value.trim().is_empty() && !value.contains(['\n', '\r']) =>
            {
                Some(Self::Design(name.clone()))
            }
            _ => None,
        }
    }
}

/// Ingress orders matching calls before it posts them to the actor. Another
/// operation ends the run, so an intervening observation keeps its meaning.
#[derive(Default)]
pub(crate) struct Ingress(Mutex<Option<Request>>);

impl Ingress {
    pub fn send(&self, actor: &Sender<Msg>, call: Msg) -> Result<(), SendError<Msg>> {
        let mut previous = self.0.lock().expect("paint request ingress");
        if let Msg::Call(sequence, Ok(Op::Host { host, record }), reply) = &call {
            if host.split('#').next() == Some("web") {
                if let Ok(record) = serde_json::from_value::<Record>(record.clone()) {
                    if let Some(target) = Target::offered(&record) {
                        if let Some(prior) = previous
                            .as_ref()
                            .filter(|prior| prior.host == *host && prior.target == target)
                            .and_then(|prior| prior.permit.upgrade())
                        {
                            prior.change(SUPERSEDED);
                        }
                        let permit = Arc::new(Permit::default());
                        *previous = Some(Request {
                            host: host.clone(),
                            target,
                            permit: Arc::downgrade(&permit),
                        });
                        return actor.send(Msg::Edit(
                            *sequence,
                            host.clone(),
                            record,
                            reply.clone(),
                            permit,
                        ));
                    }
                }
            }
        }
        *previous = None;
        actor.send(call)
    }

    pub fn barrier(&self) {
        *self.0.lock().expect("paint request ingress") = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Reply;

    fn offer(target: &str, property: Option<&str>, value: &str) -> Op {
        let record = match property {
            Some(property) => {
                serde_json::json!({"set_style":{"test_id":target,"property":property,"value":value}})
            }
            None => serde_json::json!({"set_token":{"name":target,"value":value}}),
        };
        Op::Host {
            host: "web".into(),
            record,
        }
    }

    fn check(seed: bool, property: Option<&str>, value: &str) -> Result<(), &'static str> {
        for count in [8, 64, 512] {
            let start = std::time::Instant::now();
            let queue = Ingress::default();
            let (actor, received) = std::sync::mpsc::channel();
            let (reply, _) = std::sync::mpsc::channel::<Reply>();
            let send = |target, property| {
                if seed {
                    queue.barrier();
                }
                let op = offer(target, property, value);
                assert!(queue
                    .send(&actor, Msg::Call(1, Ok(op), reply.clone()))
                    .is_ok());
                match received.recv().unwrap() {
                    Msg::Edit(_, _, _, _, permit) => permit,
                    _ => panic!("valid edit enters the queue"),
                }
            };
            let first = send("one", property);
            assert!(first.publish());
            let queued: Vec<_> = (0..count).map(|_| send("one", property)).collect();
            let last = queued.last().unwrap();
            let preparing = queued.iter().filter(|permit| !permit.superseded()).count();
            if preparing != 1 {
                return Err("more than one queued value was admitted to compilation");
            }
            assert!(!queued[0].publish());
            assert!(last.publish());
            assert!(!first.superseded());
            eprintln!(
                "{property:?} {value}: {count} queued, {preparing} eligible, 2 publication claims, {} µs",
                start.elapsed().as_micros(),
            );
            let before_read = send("one", property);
            assert!(queue
                .send(&actor, Msg::Call(2, Ok(Op::Url), reply.clone()))
                .is_ok());
            assert!(matches!(received.recv().unwrap(), Msg::Call(..)));
            let after_read = send("one", property);
            let different_target = send("two", property);
            assert!(
                !before_read.superseded()
                    && !after_read.superseded()
                    && !different_target.superseded()
            );
        }
        Ok(())
    }

    #[test]
    fn seeded_edit_queue_keeps_only_latest_between_barriers() {
        for (property, value) in [
            (Some("opacity"), "0.2"),
            (Some("font-size"), "20px"),
            (Some("color"), "#245f93"),
            (Some("box-shadow"), "0 2px 4px #555555"),
            (None, "light-dark(#245f93, #8ec8fa)"),
            (None, "12px"),
        ] {
            assert_eq!(check(false, property, value), Ok(()));
            assert_eq!(
                check(true, property, value),
                Err("more than one queued value was admitted to compilation")
            );
        }
    }
}
