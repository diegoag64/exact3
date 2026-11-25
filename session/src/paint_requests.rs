//! One session's newest contiguous edit of a declaration (LLP 1172.020 E4).
use crate::{api::Op, Msg};
use exact_session_host::{Record, StyleChange};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc::{SendError, Sender},
        Arc, Mutex, Weak,
    },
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

pub(crate) enum Edit {
    Style(Option<String>, String, StyleChange),
    Token(Record),
}

#[derive(PartialEq, Eq)]
enum Target {
    Style(Option<String>, String),
    Design(PathBuf, contract_syntax::Span),
}

#[derive(Default)]
struct Queue {
    previous: Option<Request>,
    design: Option<(PathBuf, exact_forma::EditNames)>,
    #[cfg(test)]
    reads: usize,
    #[cfg(test)]
    resolutions: usize,
    #[cfg(test)]
    supersessions: usize,
}

impl Queue {
    fn offered(&mut self, app: Option<&Path>, op: &Op) -> Option<(String, Target, Edit)> {
        let (host, edit) = match op {
            Op::Host { host, record } if host.split('#').next() == Some("web") => {
                let edit = match serde_json::from_value(record.clone()).ok()? {
                    Record::SetStyle {
                        test_id,
                        property,
                        value,
                    } => Edit::Style(Some(test_id), property, value),
                    token @ Record::SetToken { .. } => Edit::Token(token),
                    _ => return None,
                };
                (host, edit)
            }
            Op::EditStyle {
                host: Some(host),
                test_id,
                property,
                value,
                expect: None,
            } => (
                host,
                Edit::Style(test_id.clone(), property.clone(), value.clone()),
            ),
            Op::EditHostToken {
                host,
                name,
                value,
                range,
            } => (
                host,
                Edit::Token(Record::SetToken {
                    name: name.clone(),
                    value: value.clone(),
                    range: range.clone(),
                }),
            ),
            _ => return None,
        };
        if host.split('#').next() != Some("web") {
            return None;
        }
        let target = match &edit {
            Edit::Style(test_id, property, value) if crate::edit::valid_offer(property, value) => {
                self.design = None;
                Target::Style(test_id.clone(), property.clone())
            }
            Edit::Token(Record::SetToken { name, value, .. })
                if !value.trim().is_empty() && !value.contains(['\n', '\r']) =>
            {
                if self
                    .previous
                    .as_ref()
                    .is_none_or(|prior| prior.host != *host || prior.permit.strong_count() == 0)
                {
                    self.design = None;
                }
                self.declaration(app?, name)?
            }
            _ => return None,
        };
        Some((host.clone(), target, edit))
    }

    fn declaration(&mut self, app: &Path, name: &str) -> Option<Target> {
        if self.design.is_none() {
            let path = contract::design_path(&app.join("app.contract"))?;
            #[cfg(test)]
            {
                self.reads += 1;
            }
            let text = std::fs::read_to_string(&path).ok()?;
            let names =
                exact_forma::EditNames::parse(&text, &contract_lower::forma_vocab()).ok()?;
            self.design = Some((path, names));
        }
        let (path, names) = self.design.as_ref()?;
        #[cfg(test)]
        {
            self.resolutions += 1;
        }
        let name = &names.resolve(name).ok()?.name;
        let span = contract_syntax::Span {
            line: name.line,
            col: name.col,
            end_col: name.col + name.value.len() as u32,
            source_id: 0,
        };
        Some(Target::Design(path.clone(), span))
    }

    fn barrier(&mut self) {
        self.previous = None;
        self.design = None;
    }
}

/// Ingress orders matching calls before it posts them to the actor. Another
/// operation ends the run, so an intervening observation keeps its meaning.
pub(crate) struct Ingress {
    app: Option<PathBuf>,
    queue: Mutex<Queue>,
}

impl Ingress {
    pub fn new(app: Option<&Path>) -> Self {
        Self {
            app: app.map(Path::to_path_buf),
            queue: Mutex::new(Queue::default()),
        }
    }

    pub fn send(&self, actor: &Sender<Msg>, call: Msg) -> Result<(), SendError<Msg>> {
        let mut queue = self.queue.lock().expect("paint request ingress");
        if let Msg::Call(sequence, Ok(op), reply) = &call {
            if let Some((host, target, edit)) = queue.offered(self.app.as_deref(), op) {
                if let Some(prior) = queue
                    .previous
                    .as_ref()
                    .filter(|prior| prior.host == host && prior.target == target)
                    .and_then(|prior| prior.permit.upgrade())
                {
                    #[cfg(test)]
                    {
                        queue.supersessions += 1;
                    }
                    prior.change(SUPERSEDED);
                }
                let permit = Arc::new(Permit::default());
                queue.previous = Some(Request {
                    host: host.clone(),
                    target,
                    permit: Arc::downgrade(&permit),
                });
                return actor.send(Msg::Edit(*sequence, host, edit, reply.clone(), permit));
            }
        }
        queue.barrier();
        actor.send(call)
    }

    pub fn barrier(&self) {
        self.queue.lock().expect("paint request ingress").barrier();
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

    #[derive(Clone, Copy)]
    enum Seed {
        None,
        Barrier,
        ReadEveryOffer,
    }

    struct Design(PathBuf);
    impl Drop for Design {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn check(
        seed: Seed,
        property: Option<&str>,
        value: &str,
        names: [&str; 2],
    ) -> Result<(), &'static str> {
        for count in [8, 64, 512] {
            let dir = std::env::temp_dir().join(format!(
                "exact-scrub-{}-{}-{count}",
                std::process::id(),
                std::thread::current().name().unwrap()
            ));
            std::fs::create_dir(&dir).unwrap();
            let app = Design(dir);
            let mut design = "forma scrub\n\ndials\n  roundness: length = inherit\n\ntheme\n  one = #223344\n  two = #334455\n  -exact-secondary-label = #445566 scheme=fixed\n  control.radius = roundness\n".to_owned();
            for i in 0..count {
                design.push_str(&format!("  retained.token{i} = #111111\n"));
            }
            std::fs::write(app.0.join("app.forma"), design).unwrap();
            let start = std::time::Instant::now();
            let queue = Ingress::new(Some(&app.0));
            let (actor, received) = std::sync::mpsc::channel();
            let (reply, _) = std::sync::mpsc::channel::<Reply>();
            let send = |target, property| {
                match seed {
                    Seed::None => {}
                    Seed::Barrier => queue.barrier(),
                    Seed::ReadEveryOffer => queue.queue.lock().unwrap().design = None,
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
            let first = send(names[0], property);
            assert!(first.publish());
            let queued: Vec<_> = (0..count)
                .map(|i| send(names[i % names.len()], property))
                .collect();
            let last = queued.last().unwrap();
            let preparing = queued.iter().filter(|permit| !permit.superseded()).count();
            if preparing != 1 {
                return Err("more than one queued value was admitted to compilation");
            }
            let (reads, resolutions, supersessions) = {
                let queue = queue.queue.lock().unwrap();
                (queue.reads, queue.resolutions, queue.supersessions)
            };
            if reads > usize::from(property.is_none()) {
                return Err("more than one design snapshot was read");
            }
            assert_eq!(reads, usize::from(property.is_none()));
            assert_eq!(resolutions, usize::from(property.is_none()) * (count + 1));
            assert_eq!(supersessions, count);
            assert!(!queued[0].publish());
            assert!(last.publish());
            assert!(!first.superseded());
            eprintln!(
                "{property:?} {value}: {count} queued, {preparing} eligible, {reads} design reads, {resolutions} resolutions, {supersessions} supersession attempts, 2 publication claims, {} µs",
                start.elapsed().as_micros(),
            );
            let before_read = send(names[0], property);
            assert!(queue
                .send(&actor, Msg::Call(2, Ok(Op::Url), reply.clone()))
                .is_ok());
            assert!(matches!(received.recv().unwrap(), Msg::Call(..)));
            let after_read = send(names[0], property);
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
            assert_eq!(check(Seed::None, property, value, ["one"; 2]), Ok(()));
            assert_eq!(
                check(Seed::Barrier, property, value, ["one"; 2]),
                Err("more than one queued value was admitted to compilation")
            );
        }
    }
    #[test]
    fn seeded_token_spellings_coalesce_by_declaration() {
        for (value, spellings) in [
            ("#335577", ["secondary-label", "-exact-secondary-label"]),
            ("12px", ["roundness", "dial:roundness"]),
        ] {
            assert_eq!(check(Seed::None, None, value, spellings), Ok(()));
            assert_eq!(
                check(Seed::Barrier, None, value, spellings),
                Err("more than one queued value was admitted to compilation")
            );
            assert_eq!(
                check(Seed::ReadEveryOffer, None, value, spellings),
                Err("more than one design snapshot was read")
            );
        }
    }
}
