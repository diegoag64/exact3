//! The resident retains work after its starting client exits; a missed wait cancels nothing.
mod support;
use exact_session::{
    api::{Answer, Code, Op, Refused},
    client::Client,
    Hosts, Started,
};
use exact_session_host::{About, Answer as HostAnswer, Answered, Host, Record, Revisions};
use serde_json::json;
use std::{
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

struct Page {
    about: About,
    url: String,
}
impl Host for Page {
    fn about(&self) -> &About {
        &self.about
    }
    fn send(&mut self, r: Record) -> HostAnswer {
        let result = match r {
            Record::Open(url) => {
                self.url = url.clone();
                Answered::Opened(Ok(url))
            }
            Record::Url => Answered::Url(self.url.clone()),
            Record::Requests => Answered::Requests(vec![]),
            Record::Cancelled => Answered::Cancelled(vec![]),
            Record::Close => Answered::Closed,
            _ => Answered::Texts(vec![]),
        };
        HostAnswer {
            at: Revisions::default(),
            result: Ok(result),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Seed {
    Early,
    Lost,
    Different,
    Cancels,
}

fn acceptance(seed: Option<Seed>) -> Vec<&'static str> {
    let mut failures = vec![];
    let scratch = support::Scratch::new(&format!("handles-{}", seed.map_or(0, |s| s as u8 + 1)));
    let app = scratch.0.join("app");
    support::copy_app(&app);
    let dir = exact_session::default_dir(&app).unwrap();
    let (release, held) = mpsc::channel();
    let held = Arc::new(Mutex::new(held));
    let hosts = Hosts::default().carrier(
        "web",
        Arc::new(move |_, _| {
            held.lock().unwrap().recv().unwrap();
            Ok(Box::new(Page {
                about: About {
                    host: "web".into(),
                    platform: Some("web".into()),
                    refuses: vec![],
                    design: "fixed".into(),
                },
                url: "/".into(),
            }))
        }),
    );
    let served = app.clone();
    let running =
        exact_session::start_with(&dir, move || exact_session::interim(&served), hosts).unwrap();
    assert!(matches!(running, Started::New(_)));
    let start = Instant::now();
    let c = Client::connect(&dir).unwrap();
    let Answer::Handle(info) = c
        .call(Op::StartOpen {
            host: "web".into(),
            url: "/".into(),
        })
        .unwrap()
    else {
        panic!("no handle")
    };
    assert!(start.elapsed() < Duration::from_millis(200));
    drop(c);
    let c = Client::connect(&dir).unwrap();
    let mut short = c.call(Op::WaitHandle {
        handle: info.handle.clone(),
        within_ms: 1,
    });
    if seed == Some(Seed::Early) {
        short = Ok(Answer::OpenDone(exact_session::api::OpenVerdict {
            result: json!({"url":"/"}),
            text: String::new(),
            findings: vec![],
        }));
    }
    if !matches!(short, Err(ref r) if r.code == Code::Missed && r.message.contains(&info.handle) && r.message.contains("launch"))
    {
        failures.push("wait stays until verdict");
    }
    let busy = c
        .call(Op::Host {
            host: "web".into(),
            record: json!("url"),
        })
        .unwrap_err();
    assert!(busy.message.contains(&info.handle));
    let Answer::Handles(list) = c.call(Op::Handles).unwrap() else {
        panic!("no handles")
    };
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].state, "running");
    release.send(()).unwrap();
    let mut answer = c.call(Op::WaitHandle {
        handle: info.handle.clone(),
        within_ms: 5000,
    });
    match seed {
        Some(Seed::Lost) => {
            answer = Err(Refused::new(Code::Busy, "starting client lost the handle"))
        }
        Some(Seed::Cancels) => answer = Err(Refused::new(Code::Busy, "missed wait cancelled work")),
        Some(Seed::Different) => {
            if let Ok(Answer::OpenDone(done)) = &mut answer {
                done.text.push_str("different");
            }
        }
        _ => {}
    }
    let done = match answer {
        Ok(Answer::OpenDone(done)) => done,
        _ => {
            failures.push(if seed == Some(Seed::Lost) {
                "handle survives starting command"
            } else {
                "missed wait keeps work"
            });
            exact_session::close(&dir).unwrap();
            return failures;
        }
    };
    assert_eq!(done.result["url"], "/");
    assert_eq!(
        done.result["checkpoint"]
            .as_str()
            .unwrap()
            .split('.')
            .next(),
        Some("1")
    );
    assert!(done.findings.is_empty());
    let before = done.result["checkpoint"].clone();
    let Answer::Handles(finished) = c.call(Op::Handles).unwrap() else {
        panic!("no list")
    };
    assert_eq!(finished[0].state, "passed");
    let Answer::OpenDone(again) = c
        .call(Op::WaitHandle {
            handle: info.handle,
            within_ms: 0,
        })
        .unwrap()
    else {
        panic!("lost verdict")
    };
    assert_eq!(
        again.result, done.result,
        "waiting again retains the result"
    );
    let blocking_app = scratch.0.join("blocking");
    support::copy_app(&blocking_app);
    let blocking_dir = exact_session::default_dir(&blocking_app).unwrap();
    let registry = Hosts::default().carrier(
        "web",
        Arc::new(|_, _| {
            Ok(Box::new(Page {
                about: About {
                    host: "web".into(),
                    platform: Some("web".into()),
                    refuses: vec![],
                    design: "fixed".into(),
                },
                url: "/".into(),
            }))
        }),
    );
    let served = blocking_app.clone();
    exact_session::start_with(
        &blocking_dir,
        move || exact_session::interim(&served),
        registry,
    )
    .unwrap();
    let blocking = exact_session::cli::open(&exact_op::Request {
        verb: "open",
        host: Some("web"),
        target: Some("/".into()),
        flags: [("handle", false)].into_iter().collect(),
        args: Default::default(),
        argv: vec![],
        cwd: blocking_app,
    });
    let baseline = exact_session::api::OpenVerdict {
        result: blocking.result,
        text: blocking.text,
        findings: blocking.findings,
    };
    if serde_json::to_vec(&done).unwrap() != serde_json::to_vec(&baseline).unwrap() {
        failures.push("forms return equal answers");
    }
    exact_session::close(&blocking_dir).unwrap();
    c.call(Op::Host {
        host: "web".into(),
        record: json!("url"),
    })
    .unwrap();
    assert_eq!(
        c.checkpoint(),
        before.as_str().unwrap(),
        "listing and waits move no host checkpoint"
    );
    c.call(Op::Url).unwrap();
    assert!(
        c.checkpoint().starts_with("0."),
        "open moves no engine checkpoint"
    );
    exact_session::close(&dir).unwrap();
    failures
}

#[test]
fn handles_survive_clients_and_missed_waits() {
    assert_eq!(acceptance(None), Vec::<&str>::new());
}
#[test]
fn seeded_handle_failures_are_refused() {
    for (seed, wanted) in [
        (Seed::Early, "wait stays until verdict"),
        (Seed::Lost, "handle survives starting command"),
        (Seed::Different, "forms return equal answers"),
        (Seed::Cancels, "missed wait keeps work"),
    ] {
        assert_eq!(acceptance(Some(seed)), [wanted]);
    }
}
