//! One session's newest contiguous opacity request (LLP 1172.020 E4).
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
    test_id: String,
    permit: Weak<Permit>,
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
                if let Ok(paint @ Record::SetStyle { .. }) =
                    serde_json::from_value::<Record>(record.clone())
                {
                    let Record::SetStyle {
                        test_id,
                        property,
                        value,
                    } = &paint
                    else {
                        unreachable!()
                    };
                    if property == "opacity" && value.parse::<f64>().is_ok_and(f64::is_finite) {
                        if let Some(prior) = previous.as_ref() {
                            if prior.host == *host && prior.test_id == *test_id {
                                if let Some(permit) = prior.permit.upgrade() {
                                    permit.change(SUPERSEDED);
                                }
                            }
                        }
                        let permit = Arc::new(Permit::default());
                        *previous = Some(Request {
                            host: host.clone(),
                            test_id: test_id.clone(),
                            permit: Arc::downgrade(&permit),
                        });
                        return actor.send(Msg::Paint(
                            *sequence,
                            host.clone(),
                            paint,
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

    fn paint(test_id: &str, value: &str) -> Op {
        Op::Host {
            host: "web".into(),
            record: serde_json::json!({"set_style":{"test_id":test_id,"property":"opacity","value":value}}),
        }
    }

    fn check(seed: bool) -> Result<(), &'static str> {
        for count in [8, 64, 512] {
            let queue = Ingress::default();
            let (actor, received) = std::sync::mpsc::channel();
            let (reply, _) = std::sync::mpsc::channel::<Reply>();
            let send = |op| {
                if seed {
                    queue.barrier();
                }
                assert!(queue
                    .send(&actor, Msg::Call(1, Ok(op), reply.clone()))
                    .is_ok());
                match received.recv().unwrap() {
                    Msg::Paint(_, _, _, _, permit) => permit,
                    _ => panic!("opacity enters the paint queue"),
                }
            };
            let first = send(paint("one", "0.1"));
            assert!(first.publish());
            let queued: Vec<_> = (0..count).map(|_| send(paint("one", "0.2"))).collect();
            let last = queued.last().unwrap();
            if queued.iter().filter(|permit| !permit.superseded()).count() != 1 {
                return Err("more than one queued opacity value was admitted to compilation");
            }
            assert!(!queued[0].publish());
            assert!(last.publish());
            assert!(!first.superseded());
            let before_read = send(paint("one", "0.3"));
            assert!(queue
                .send(&actor, Msg::Call(2, Ok(Op::Url), reply.clone()))
                .is_ok());
            assert!(matches!(received.recv().unwrap(), Msg::Call(..)));
            let after_read = send(paint("one", "0.4"));
            let different_target = send(paint("two", "0.5"));
            assert!(
                !before_read.superseded()
                    && !after_read.superseded()
                    && !different_target.superseded()
            );
        }
        Ok(())
    }

    #[test]
    fn seeded_opacity_queue_keeps_only_latest_between_barriers() {
        assert_eq!(check(false), Ok(()));
        assert_eq!(
            check(true),
            Err("more than one queued opacity value was admitted to compilation")
        );
    }
}
