//! A client that detaches leaves no descriptor open in the session. Alone in its binary, so
//! that no other test opens descriptors while it counts.
mod support;

use exact_session::api::Op;
use exact_session::client::Client;
use support::Scratch;

fn open_descriptors() -> usize {
    std::fs::read_dir("/dev/fd").unwrap().count()
}

#[test]
fn a_detached_client_leaves_no_descriptor_behind() {
    let scratch = Scratch::new("fds");
    let dir = scratch.start("s");
    let probe = Client::connect(&dir).unwrap();
    probe.call(Op::Url).unwrap();
    let before = open_descriptors();
    for _ in 0..64 {
        Client::connect(&dir).unwrap().call(Op::Url).unwrap();
    }
    let settled = (0..200).any(|_| {
        probe.call(Op::Url).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(10));
        open_descriptors() < before + 8
    });
    let now = open_descriptors();
    assert!(
        settled,
        "{now} descriptors open after 64 clients, {before} before"
    );
}
