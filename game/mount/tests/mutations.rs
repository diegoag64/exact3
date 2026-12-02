//! Each mutation compiles a private copy of the mount and runs its ordinary acceptance test.
#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
#[test]
#[ignore = "production source mutations compile apart and run hourly"]
fn production_mutations_are_refused() {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mutations.py");
    assert!(std::process::Command::new("python3")
        .arg(script)
        .status()
        .unwrap()
        .success());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "the one-second holder wait runs hourly"]
fn the_holder_returns_with_its_end_still_pending() {
    use exact_game_host::WallTime;
    use exact_game_mount::{channel, WindowEnd, WindowId};
    use std::{
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };
    let (handle, notices) = channel::<(), ()>();
    let wait = handle.end_window(WindowId::INITIAL, WallTime(1)).unwrap();
    let (send, received) = mpsc::channel();
    let holder = thread::spawn(move || {
        let started = Instant::now();
        let result = wait.wait(Duration::from_secs(600));
        send.send((result, started.elapsed())).unwrap();
        wait
    });
    let (result, elapsed) = received
        .recv_timeout(Duration::from_secs(60))
        .expect("holder did not return");
    assert_eq!(result, WindowEnd::TimedOut { first: true });
    eprintln!("holder returned after {elapsed:?}");
    let wait = holder.join().unwrap();
    drop(notices);
    assert_eq!(wait.wait(Duration::ZERO), WindowEnd::Completed);
}
