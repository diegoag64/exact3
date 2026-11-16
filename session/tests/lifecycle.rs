//! How a session starts and ends: of concurrent starts one serves, a wait over its bound
//! is refused without stopping it, and a session that fails gives up its socket.
mod support;

use exact_session::api::{Answer, Code, Op, Until};
use exact_session::client::Client;
use exact_session::Started;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::Duration;
use support::{app, Scratch, Stub};

/// Eight starts at once, in each of twenty directories: each directory gets one engine.
#[test]
fn of_concurrent_starts_one_serves_and_the_rest_attach() {
    let scratch = Scratch::new("race");
    let rounds: Vec<(usize, usize)> = (0..20)
        .map(|round| starts(&scratch.0.join(format!("s{round}"))))
        .collect();
    assert_eq!(rounds, vec![(1, 1); 20]);
}

/// How many of eight concurrent starts in `dir` started a session, and how many engines
/// they built.
fn starts(dir: &std::path::Path) -> (usize, usize) {
    let (built, gate) = (Arc::new(AtomicUsize::new(0)), Arc::new(Barrier::new(8)));
    let starts: Vec<_> = (0..8)
        .map(|_| {
            let (dir, built, gate) = (dir.to_path_buf(), built.clone(), gate.clone());
            std::thread::spawn(move || {
                gate.wait();
                let started = exact_session::start(&dir, move || {
                    built.fetch_add(1, Ordering::SeqCst);
                    exact_session::interim(&app())
                });
                matches!(started, Ok(Started::New(_)))
            })
        })
        .collect();
    let new = starts.into_iter().map(|t| t.join().unwrap());
    (new.filter(|&n| n).count(), built.load(Ordering::SeqCst))
}

#[test]
fn a_wait_over_the_longest_bound_is_refused_and_the_session_runs_on() {
    let scratch = Scratch::new("bound");
    // Read with a timeout, so a wait the session accepts fails here instead of hanging.
    let stream = UnixStream::connect(exact_session::socket(&scratch.start("s"))).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let client = Client::over(stream).unwrap();
    for within_ms in [exact_session::api::LONGEST_WAIT_MS + 1, u64::MAX] {
        let until = Until::Settled(1);
        let waited = client.call(Op::Wait {
            until,
            within_ms,
            host: None,
        });
        assert_eq!(waited.map(drop).map_err(|r| r.code), Err(Code::Malformed));
    }
    assert!(matches!(client.call(Op::Url), Ok(Answer::Url(_))));
}

#[test]
fn a_session_whose_engine_fails_gives_up_its_socket_and_the_next_start_is_new() {
    let scratch = Scratch::new("fails");
    let dir = scratch.start_with("s", || Stub::new(None));
    let client = Client::connect(&dir).unwrap();
    let fail = exact_engine_api::Question::Find {
        test_id: "fail".into(),
    };
    let failed = client.call(Op::Sync(fail)).map(drop).map_err(|r| r.code);
    assert_eq!(failed, Err(Code::Closed));
    let gone = (0..200).any(|_| {
        std::thread::sleep(Duration::from_millis(10));
        Client::connect(&dir).is_err()
    });
    assert!(gone, "the socket still answers");
    let again = exact_session::start(&dir, || exact_session::interim(&app()));
    assert!(matches!(again, Ok(Started::New(_))));
}
