use super::*;
use crate::crossing::{tests::facts, MainHandle, ShellCrossing, WaitOutcome, WindowId};
use crate::thermal::tests as thermal;
use crate::Lifecycle;
use std::cell::Cell;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek};
use std::os::fd::FromRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{mpsc::channel, Arc};
use std::thread;
use std::time::{Duration, Instant};

const CASE: &str = "EXACT_ANDROID_SHELL_DIAGNOSTIC_CASE";
const WORKER_STOPPED: &str = "diagnostic worker exited after the Activity producer dropped";
const WORKER_STALLED: &str = "diagnostic worker remained live after the Activity producer dropped";
const TIMEOUT: &[u8] = b"Android surfaceDestroyed timed out for window 1\n";
const STATUS_POST_READY: &str = "posting to a live target without onNativeStatus";
const CHILD_EXIT_BOUND: Duration = Duration::from_secs(3);
const STATUS_POST_BOUND: Duration = Duration::from_millis(500);

thread_local! {
    pub(super) static WORKER_STARTS: Cell<usize> = const { Cell::new(0) };
}

fn take_worker<W: Send + 'static>(main: &mut MainHandle<W>) -> Option<thread::JoinHandle<()>> {
    Arc::get_mut(&mut main.0)
        .unwrap()
        .diagnostics
        .as_mut()
        .and_then(|worker| worker.thread.take())
}

fn diagnostic_work(
    start: impl Fn(Box<dyn FnMut(Diagnostic) + Send>) -> Option<Worker>,
) -> [(usize, usize); 2] {
    [1, 8].map(|windows| {
        let started = Instant::now();
        let (mut main, mut frame) = ShellCrossing::with_bound(Duration::ZERO).split();
        let (entered, in_flight) = channel();
        let (release, blocked) = channel();
        let (written, delivered) = channel();
        let mut gate = Some((entered, blocked));
        Arc::get_mut(&mut main.0).unwrap().diagnostics = start(Box::new(move |message| {
            if let Some((entered, blocked)) = gate.take() {
                entered.send(()).unwrap();
                blocked.recv().unwrap();
            }
            written.send(message).unwrap();
        }));
        for at in 0..=windows {
            let id = main.open_window((), facts(), at, at).unwrap();
            let owner = frame.drain().window.unwrap();
            for attempt in 1..=2 {
                assert_eq!(
                    main.surface_destroyed(&id, at + attempt),
                    WaitOutcome::TimedOut
                );
            }
            drop(owner);
            if at == 0 {
                in_flight.recv_timeout(Duration::from_secs(3)).unwrap();
            }
        }
        let timeouts = main.window_timeouts();
        let worker = take_worker(&mut main).unwrap();
        drop(main);
        release.send(()).unwrap();
        worker.join().unwrap();
        let messages: Vec<_> = delivered.try_iter().collect();
        assert_eq!(
            messages,
            (1..=messages.len() as u64)
                .map(Diagnostic::WindowTimeout)
                .collect::<Vec<_>>(),
        );
        let counts = (timeouts, messages.len());
        println!(
            "{windows} windows behind one in-flight write: {counts:?} (counted, delivered) in {:?}",
            started.elapsed()
        );
        counts
    })
}

#[test]
fn a_stalled_writer_has_one_queued_diagnostic_at_either_workload() {
    assert_eq!(diagnostic_work(Worker::start), [(2, 2), (9, 2)]);
}

#[test]
fn seeded_larger_diagnostic_queue_retains_excess_work() {
    assert_eq!(
        diagnostic_work(|write| Worker::with_capacity(8, write)),
        [(2, 2), (9, 9)]
    );
}

fn regular_file() -> File {
    let fd = unsafe { libc::memfd_create(c"diagnostic".as_ptr(), libc::MFD_CLOEXEC) };
    assert!(fd >= 0);
    unsafe { File::from_raw_fd(fd) }
}

fn file_contents(mut sink: File) -> Vec<u8> {
    sink.rewind().unwrap();
    let mut contents = Vec::new();
    sink.read_to_end(&mut contents).unwrap();
    contents
}

fn redirect_stderr(sink: &impl AsRawFd) {
    assert_eq!(
        unsafe { libc::dup2(sink.as_raw_fd(), libc::STDERR_FILENO) },
        libc::STDERR_FILENO
    );
}

fn read_only_stderr(seed: bool) {
    let (mut reader, writer) = io::pipe().unwrap();
    drop(writer);
    let original = fcntl_dupfd_cloexec(io::stderr(), 0).unwrap();
    redirect_stderr(&reader);
    let message = Diagnostic::WindowTimeout(1);
    if seed {
        open_nonblocking(io::stderr().as_fd())
            .unwrap()
            .write_all(&message.line().into_bytes())
            .unwrap();
    } else {
        let mut worker = Worker::stderr().unwrap();
        let finished = worker.thread.take().unwrap();
        worker.send.send(message).unwrap();
        drop(worker);
        finished.join().unwrap();
    }
    redirect_stderr(&original);
    let mut contents = Vec::new();
    reader.read_to_end(&mut contents).unwrap();
    assert!(
        contents.is_empty(),
        "the read-only stderr pipe received {:?}",
        String::from_utf8_lossy(&contents)
    );
}

#[test]
fn read_only_stderr_does_not_receive_a_diagnostic() {
    completed_child("read-only-stderr", false);
}

#[test]
fn seeded_reopening_read_only_stderr_injects_a_diagnostic() {
    let (status, _, stderr) = run_child("read-only-reopen", false);
    assert!(!status.success());
    let diagnostic = std::str::from_utf8(TIMEOUT).unwrap();
    assert!(String::from_utf8_lossy(&stderr).contains(&format!(
        "the read-only stderr pipe received {diagnostic:?}"
    )));
}

fn forbid_metadata_syscalls() {
    let rule = |code: u32, jf, k| libc::sock_filter {
        code: code as u16,
        jt: 0,
        jf,
        k,
    };
    // Load the syscall number from the start of seccomp_data. This filter
    // applies only to the thread doing diagnostic I/O.
    let mut filter = vec![rule(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, 0, 0)];
    for syscall in [libc::SYS_fstat, libc::SYS_newfstatat, libc::SYS_statx] {
        filter.push(rule(
            libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K,
            1,
            syscall as u32,
        ));
        filter.push(rule(libc::BPF_RET | libc::BPF_K, 0, libc::SECCOMP_RET_TRAP));
    }
    filter.push(rule(
        libc::BPF_RET | libc::BPF_K,
        0,
        libc::SECCOMP_RET_ALLOW,
    ));
    let program = libc::sock_fprog {
        len: filter.len().try_into().unwrap(),
        filter: filter.as_mut_ptr(),
    };
    unsafe {
        assert_eq!(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0), 0);
        assert_eq!(
            libc::syscall(
                libc::SYS_seccomp,
                libc::SECCOMP_SET_MODE_FILTER,
                0,
                &program
            ),
            0,
            "install the diagnostic metadata filter: {}",
            io::Error::last_os_error()
        );
    }
}

fn regular_stderr_child(case: &'static str) {
    let mut sink = regular_file();
    sink.write_all(b"existing file contents").unwrap();
    let original = fcntl_dupfd_cloexec(io::stderr(), 0).unwrap();
    redirect_stderr(&sink);
    let worker = Worker::start(move |message| {
        forbid_metadata_syscalls();
        println!("checking the diagnostic sink");
        match case {
            "fstat" => {
                let mut status = std::mem::MaybeUninit::<libc::stat>::uninit();
                unsafe { libc::syscall(libc::SYS_fstat, libc::STDERR_FILENO, status.as_mut_ptr()) };
            }
            "unchecked-file" => io::stderr().write_all(message.line().as_bytes()).unwrap(),
            _ => write_diagnostic(io::stderr().as_fd(), message, open_nonblocking),
        }
    })
    .unwrap();
    finish_write(worker);
    redirect_stderr(&original);
    assert_eq!(
        file_contents(sink),
        b"existing file contents",
        "the diagnostic changed a regular stderr file"
    );
}

fn finish_write(mut worker: Worker) {
    worker.send.try_send(Diagnostic::WindowTimeout(1)).unwrap();
    let thread = worker.thread.take().unwrap();
    drop(worker);
    thread.join().unwrap();
}

fn stderr_redirected_during_duplicate() {
    let sink = regular_file();
    let original = fcntl_dupfd_cloexec(io::stderr(), 0).unwrap();
    let mut redirected = false;
    let result = pin_pipe(io::stderr().as_fd(), |fd| {
        redirected = true;
        redirect_stderr(&sink);
        fcntl_dupfd_cloexec(fd, 0)
    });
    redirect_stderr(&original);
    assert!(redirected, "the initial probe must accept the stderr pipe");
    assert!(
        result.is_err(),
        "the owned duplicate no longer names a pipe"
    );
}

fn stderr_redirected_before_reopen(seed_unpinned: bool) {
    let mut sink = regular_file();
    let existing = vec![b'x'; TIMEOUT.len() + 1];
    sink.write_all(&existing).unwrap();
    let redirected = sink.try_clone().unwrap();
    let original = fcntl_dupfd_cloexec(io::stderr(), 0).unwrap();
    finish_write(
        Worker::start(move |message| {
            write_diagnostic(io::stderr().as_fd(), message, |pipe| {
                redirect_stderr(&redirected);
                println!("reopening after redirecting stderr to a regular file");
                if seed_unpinned {
                    open_nonblocking(io::stderr().as_fd())
                } else {
                    open_nonblocking(pipe)
                }
            });
        })
        .unwrap(),
    );
    redirect_stderr(&original);
    assert_eq!(
        file_contents(sink),
        existing,
        "the diagnostic overwrote the redirected file"
    );
}

fn sigpipe_set() -> SigSet {
    let mut signals = SigSet::empty();
    signals.add(Signal::SIGPIPE);
    signals
}

fn reader_closed_after_open(seed_unblocked: bool) {
    assert_ne!(
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) },
        libc::SIG_ERR
    );
    assert!(!SigSet::thread_get_mask().unwrap().contains(Signal::SIGPIPE));
    let (reader, writer) = io::pipe().unwrap();
    let mut reader = Some(reader);
    let mut write = move |message| {
        write_diagnostic(writer.as_fd(), message, |pipe| {
            let output = open_nonblocking(pipe)?;
            drop(reader.take().unwrap());
            println!("closed the last pipe reader after opening the writer");
            Ok(output)
        });
    };
    if seed_unblocked {
        thread::spawn(move || write(Diagnostic::WindowTimeout(1)))
            .join()
            .unwrap();
    } else {
        finish_write(Worker::start(write).unwrap());
    }
}

#[test]
fn redirecting_stderr_during_duplicate_refuses_the_regular_file() {
    let (_, stderr) = completed_child("redirect-before-duplicate", false);
    assert!(stderr.is_empty());
}

#[test]
fn redirecting_stderr_before_reopen_keeps_writing_to_the_pinned_pipe() {
    let (stdout, stderr) = completed_child("redirect-before-reopen", false);
    assert!(
        stdout.contains("reopening after redirecting stderr"),
        "{stdout}"
    );
    assert_eq!(stderr, TIMEOUT);
}

#[test]
fn seeded_reopening_stderr_instead_of_the_duplicate_overwrites_the_file() {
    let (status, stdout, stderr) = run_child("unpinned-reopen", false);
    assert!(
        stdout.contains("reopening after redirecting stderr"),
        "{stdout}"
    );
    assert_eq!(status.code(), Some(101));
    assert!(
        String::from_utf8_lossy(&stderr).contains("the diagnostic overwrote the redirected file")
    );
}

#[test]
fn closing_the_last_reader_after_open_does_not_deliver_sigpipe() {
    let (stdout, stderr) = completed_child("closed-reader", false);
    assert!(
        stdout.contains("closed the last pipe reader after opening"),
        "{stdout}"
    );
    assert!(stderr.is_empty());
}

#[test]
fn seeded_unblocked_writer_dies_from_sigpipe() {
    let (status, stdout, _) = run_child("unblocked-writer", false);
    assert!(
        stdout.contains("closed the last pipe reader after opening"),
        "{stdout}"
    );
    assert_eq!(status.signal(), Some(libc::SIGPIPE));
}

#[test]
fn regular_stderr_is_skipped_without_a_metadata_syscall() {
    let (stdout, stderr) = completed_child("regular-file", false);
    assert!(stdout.contains("checking the diagnostic sink"), "{stdout}");
    assert!(stderr.is_empty());
}

#[test]
fn seeded_fstat_on_the_diagnostic_sink_is_rejected() {
    let (status, stdout, _) = run_child("fstat", false);
    assert!(stdout.contains("checking the diagnostic sink"), "{stdout}");
    assert_eq!(status.signal(), Some(libc::SIGSYS));
}

#[test]
fn seeded_unchecked_sink_writes_the_diagnostic_to_a_regular_file() {
    let (status, stdout, stderr) = run_child("unchecked-file", false);
    assert_eq!(status.code(), Some(101));
    assert!(stdout.contains("checking the diagnostic sink"), "{stdout}");
    let stderr = String::from_utf8_lossy(&stderr);
    assert!(
        stderr.contains("the diagnostic changed a regular stderr file"),
        "{stderr}"
    );
}

fn socket_stderr_output(write: impl FnOnce(&File, Diagnostic)) -> Vec<u8> {
    let (sink, mut peer) = UnixStream::pair().unwrap();
    let sink = File::from(std::os::fd::OwnedFd::from(sink));
    write(&sink, Diagnostic::WindowTimeout(1));
    drop(sink);
    let mut contents = Vec::new();
    peer.read_to_end(&mut contents).unwrap();
    contents
}

#[test]
fn connected_socket_receives_the_diagnostic() {
    let output = socket_stderr_output(|sink, message| {
        write_diagnostic(sink.as_fd(), message, open_nonblocking)
    });
    assert_eq!(output, TIMEOUT);
}

#[test]
fn seeded_reopening_a_connected_socket_loses_the_diagnostic() {
    assert!(socket_stderr_output(|sink, message| {
        if let Ok(mut output) = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(format!("/proc/self/fd/{}", sink.as_raw_fd()))
        {
            output.write_all(message.line().as_bytes()).unwrap();
        }
    })
    .is_empty());
}

fn starts_during_timeout(
    available: bool,
    timeout: impl FnOnce(&MainHandle<()>, &WindowId) -> WaitOutcome,
) -> usize {
    let (mut main, mut frame) = ShellCrossing::with_bound(Duration::ZERO).split();
    let worker = take_worker(&mut main).expect("start the worker before any holder callback");
    if !available {
        Arc::get_mut(&mut main.0).unwrap().diagnostics = None;
    }
    let id = main.open_window((), facts(), 100, 100).unwrap();
    let owner = frame.drain().window.unwrap();
    let before = WORKER_STARTS.with(Cell::get);
    assert_eq!(timeout(&main, &id), WaitOutcome::TimedOut);
    let started = WORKER_STARTS.with(Cell::get) - before;
    assert_eq!(main.window_timeouts(), 1);
    drop((main, owner));
    worker.join().unwrap();
    started
}

#[test]
fn holder_timeout_never_starts_a_diagnostic_thread() {
    for available in [true, false] {
        assert_eq!(
            starts_during_timeout(available, |main, id| main.surface_destroyed(id, 200)),
            0
        );
    }
}

#[test]
fn seeded_holder_timeout_starting_a_worker_exceeds_the_spawn_bound() {
    assert_eq!(
        starts_during_timeout(false, |main, id| {
            let _worker = Worker::stderr();
            main.surface_destroyed(id, 200)
        }),
        1
    );
}

fn fill(writer: &io::PipeWriter) -> usize {
    let mut pipe = std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(format!("/proc/self/fd/{}", writer.as_raw_fd()))
        .unwrap();
    let mut filled = 0;
    for bytes in [&[0; 4096][..], &[0][..]] {
        loop {
            match pipe.write(bytes) {
                Ok(written) => {
                    assert_ne!(written, 0);
                    filled += written;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => panic!("fill stderr pipe: {error}"),
            }
        }
    }
    filled
}

fn await_first_message(reader: &io::PipeReader, stderr: &mut Vec<u8>, wait: Duration) -> bool {
    let mut pipe = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(format!("/proc/self/fd/{}", reader.as_raw_fd()))
        .unwrap();
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        let mut bytes = [0; 128];
        match pipe.read(&mut bytes) {
            Ok(0) => return false,
            Ok(read) => {
                stderr.extend_from_slice(&bytes[..read]);
                if stderr.starts_with(TIMEOUT) {
                    return true;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("read the first timeout diagnostic: {error}"),
        }
    }
    false
}

fn wait_for_status_post(child: &mut Child) -> thread::JoinHandle<String> {
    let pipe = child.stdout.take().unwrap();
    let (ready, started) = channel();
    let output = thread::spawn(move || {
        let mut reader = BufReader::new(pipe);
        let mut stdout = String::new();
        loop {
            let start = stdout.len();
            if reader.read_line(&mut stdout).unwrap() == 0 {
                return stdout;
            }
            if stdout[start..].trim_end() == STATUS_POST_READY {
                let _ = ready.send(());
            }
        }
    });
    match started.recv_timeout(Duration::from_secs(30)) {
        Ok(()) => output,
        Err(error) => {
            let _ = child.kill();
            child.wait().unwrap();
            panic!(
                "JVM child did not reach the status post: {error}\n{}",
                output.join().unwrap()
            );
        }
    }
}

fn run_child(case: &str, saturated: bool) -> (ExitStatus, String, Vec<u8>) {
    let (mut reader, writer) = io::pipe().unwrap();
    let filled = if saturated { fill(&writer) } else { 0 };
    assert_eq!(filled > 0, saturated);
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--ignored",
            "--exact",
            concat!(module_path!(), "::piped_stderr").trim_start_matches("exact_android_shell::"),
            "--nocapture",
        ])
        .env(CASE, case)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(writer);
    if matches!(case, "closed-reader" | "unblocked-writer") {
        // Establish the mask on the child's main thread before libtest starts.
        unsafe {
            command.pre_exec(|| sigpipe_set().thread_unblock().map_err(io::Error::from));
        }
    }
    let mut child = command.spawn().unwrap();
    drop(command);
    let mut stderr = Vec::new();
    if matches!(case, "writable" | "silent" | "duplicate") {
        let silent = case == "silent";
        let wait = Duration::from_secs(if silent { 1 } else { 3 });
        if await_first_message(&reader, &mut stderr, wait) || silent {
            let _ = child.stdin.take().unwrap().write_all(b"!");
        } else {
            let _ = child.kill();
        }
    }
    let status_post = matches!(
        case,
        "status-post" | "inline-status-post" | "slow-status-post"
    )
    .then(|| wait_for_status_post(&mut child));
    let deadline = Instant::now() + CHILD_EXIT_BOUND;
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let output = child.wait_with_output().unwrap();
    reader.read_to_end(&mut stderr).unwrap();
    assert!(filled <= stderr.len());
    assert!(stderr[..filled].iter().all(|&byte| byte == 0));
    let stderr = stderr.split_off(filled);
    let stdout = match status_post {
        Some(reader) => reader.join().unwrap(),
        None => String::from_utf8(output.stdout).unwrap(),
    };
    (output.status, stdout, stderr)
}

fn completed_child(case: &str, saturated: bool) -> (String, Vec<u8>) {
    let (status, stdout, stderr) = run_child(case, saturated);
    assert!(
        status.success(),
        "{case} exited with {status}: {stdout}\n{}",
        String::from_utf8_lossy(&stderr)
    );
    (stdout, stderr)
}

#[test]
#[ignore = "run in a child with a dedicated stderr pipe"]
fn piped_stderr() {
    let case = std::env::var(CASE).unwrap();
    match case.as_str() {
        "status-post" | "inline-status-post" | "slow-status-post" => {
            crate::view_reports::tests::failed_status_post(
                || {
                    if case == "status-post" {
                        // Startup and the post have separate clocks.
                        thread::sleep(CHILD_EXIT_BOUND + Duration::from_millis(250));
                    }
                    println!("{STATUS_POST_READY}");
                },
                |report| {
                    let failure = "Restore the Android display surface.";
                    let started = Instant::now();
                    report(Err(failure.into()));
                    if case == "inline-status-post" {
                        eprintln!("{failure}");
                    } else if case == "slow-status-post" {
                        thread::sleep(STATUS_POST_BOUND * 2);
                    }
                    let elapsed = started.elapsed();
                    println!("failed JNI status post took {elapsed:?}");
                    assert!(
                        elapsed < STATUS_POST_BOUND,
                        "failed JNI status post exceeded its latency bound"
                    );
                },
            );
            return;
        }
        "regular-file" => return regular_stderr_child("regular-file"),
        "fstat" => return regular_stderr_child("fstat"),
        "unchecked-file" => return regular_stderr_child("unchecked-file"),
        "read-only-stderr" | "read-only-reopen" => {
            return read_only_stderr(case == "read-only-reopen");
        }
        "redirect-before-duplicate" => return stderr_redirected_during_duplicate(),
        "redirect-before-reopen" | "unpinned-reopen" => {
            return stderr_redirected_before_reopen(case == "unpinned-reopen");
        }
        "closed-reader" | "unblocked-writer" => {
            return reader_closed_after_open(case == "unblocked-writer");
        }
        _ => {}
    }
    if matches!(case.as_str(), "raw-thermal" | "collapsed-thermal") {
        let received = thermal::raw_statuses(|status| {
            if case == "collapsed-thermal" && status >= 3 {
                3
            } else {
                status
            }
        });
        assert_eq!(received, thermal::STATUSES.map(Lifecycle::Thermal));
        return;
    }

    let (mut main, frame) = if matches!(case.as_str(), "thermal" | "inline-thermal") {
        thermal::failed_removal(case == "inline-thermal")
    } else {
        let (mut main, mut frame) = ShellCrossing::with_bound(Duration::ZERO).split();
        if case == "blocking" {
            Arc::get_mut(&mut main.0).unwrap().diagnostics = Worker::start(|message| {
                io::stderr().write_all(message.line().as_bytes()).unwrap();
            });
        } else if case == "silent" {
            Arc::get_mut(&mut main.0).unwrap().diagnostics = Worker::start(|_| {});
        }
        let id = main
            .open_window(thermal::TestWindow::default(), facts(), 100, 100)
            .unwrap();
        let owner = frame.drain().window.unwrap();
        assert_eq!(main.surface_destroyed(&id, 200), WaitOutcome::TimedOut);
        if matches!(case.as_str(), "writable" | "silent" | "duplicate") {
            io::stdin().read_exact(&mut [0]).unwrap();
        }
        assert_eq!(main.surface_destroyed(&id, 300), WaitOutcome::TimedOut);
        if case == "duplicate" {
            main.diagnostic(Diagnostic::WindowTimeout(id.sequence));
        }
        assert_eq!(main.window_timeouts(), 1);
        drop(owner);
        (main, frame)
    };

    main.lifecycle(Lifecycle::Destroy, 800, 8);
    let worker = take_worker(&mut main);
    let retained_producer = (case == "retained-producer").then(|| main.0.clone());
    drop(main);
    let Some(worker) = worker else { return };
    let deadline = Instant::now() + Duration::from_millis(500);
    while !worker.is_finished() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    if worker.is_finished() {
        worker.join().unwrap();
        println!("{WORKER_STOPPED}");
    } else {
        println!("{WORKER_STALLED}");
    }
    drop((frame, retained_producer));
    let flags = unsafe { libc::fcntl(io::stderr().as_raw_fd(), libc::F_GETFL) };
    if flags >= 0 && flags & libc::O_NONBLOCK == 0 {
        println!("process stderr stayed blocking");
    }
}

#[test]
fn failed_jni_status_post_returns_with_a_saturated_pipe() {
    let (stdout, stderr) = completed_child("status-post", true);
    assert!(stdout.contains(STATUS_POST_READY), "{stdout}");
    let elapsed = stdout
        .lines()
        .find(|line| line.starts_with("failed JNI status post took "));
    println!("{}", elapsed.expect("child must time the failed JNI post"));
    assert!(
        stdout.contains("the failed status post returned"),
        "{stdout}"
    );
    assert!(stderr.is_empty());
}

#[test]
fn seeded_inline_diagnostic_blocks_the_failed_jni_status_post() {
    let (status, stdout, stderr) = run_child("inline-status-post", true);
    assert!(stdout.contains(STATUS_POST_READY), "{stdout}");
    assert!(
        !stdout.contains("the failed status post returned"),
        "{stdout}"
    );
    assert_eq!(status.signal(), Some(libc::SIGKILL));
    assert!(stderr.is_empty());
}

#[test]
fn seeded_slow_jni_post_fails_its_own_timer_before_the_watchdog() {
    let (status, stdout, stderr) = run_child("slow-status-post", false);
    assert_eq!(status.code(), Some(101));
    assert!(stdout.contains(STATUS_POST_READY), "{stdout}");
    assert!(stdout.contains("failed JNI status post took "), "{stdout}");
    assert!(
        !stdout.contains("the failed status post returned"),
        "{stdout}"
    );
    let failure = String::from_utf8_lossy(&stderr);
    assert!(
        failure.contains("failed JNI status post exceeded its latency bound"),
        "{failure}"
    );
}

#[test]
fn the_diagnostic_worker_exits_while_the_frame_and_full_stderr_remain() {
    let (stdout, stderr) = completed_child("timeout", true);
    assert!(stdout.contains(WORKER_STOPPED), "{stdout}");
    assert!(
        stdout.contains("process stderr stayed blocking"),
        "{stdout}"
    );
    assert!(stderr.is_empty());
}

#[test]
fn seeded_blocking_sink_keeps_the_worker_alive_after_crossing_drop() {
    let (stdout, stderr) = completed_child("blocking", true);
    assert!(stdout.contains(WORKER_STALLED), "{stdout}");
    assert!(stderr.is_empty());
}

#[test]
fn seeded_frame_retaining_the_producer_keeps_the_worker_alive() {
    let (stdout, stderr) = completed_child("retained-producer", true);
    assert!(stdout.contains(WORKER_STALLED), "{stdout}");
    assert!(stderr.is_empty());
}

fn timeout_output(case: &str) -> Result<(), Vec<u8>> {
    let (stdout, stderr) = completed_child(case, false);
    assert!(stdout.contains(WORKER_STOPPED), "{stdout}");
    (stderr == TIMEOUT).then_some(()).ok_or(stderr)
}

#[test]
fn two_timeouts_for_one_window_emit_one_named_diagnostic() {
    timeout_output("writable").unwrap();
}

#[test]
fn seeded_silent_writer_omits_the_named_diagnostic() {
    assert!(timeout_output("silent").unwrap_err().is_empty());
}

#[test]
fn seeded_duplicate_timeout_emits_the_same_line_twice() {
    assert_eq!(
        timeout_output("duplicate").unwrap_err(),
        [TIMEOUT, TIMEOUT].concat()
    );
}

#[test]
fn thermal_listener_removal_failure_returns_with_a_saturated_pipe() {
    let (stdout, stderr) = completed_child("thermal", true);
    assert!(stdout.contains("thermal teardown returned"), "{stdout}");
    assert!(stdout.contains(WORKER_STOPPED), "{stdout}");
    assert!(stderr.is_empty());
    let (stdout, stderr) = completed_child("thermal", false);
    assert!(stdout.contains(WORKER_STOPPED), "{stdout}");
    assert_eq!(
        stderr,
        format!("Unregister the Android thermal listener: {}\n", libc::EPIPE).as_bytes()
    );
}

#[test]
fn seeded_inline_diagnostic_blocks_thermal_teardown() {
    let (status, stdout, stderr) = run_child("inline-thermal", true);
    assert!(!status.success());
    assert!(
        stdout.contains("unregistering the thermal listener"),
        "{stdout}"
    );
    assert!(!stdout.contains("thermal teardown returned"), "{stdout}");
    assert!(stderr.is_empty());
}

#[test]
fn raw_ndk_statuses_reach_the_frame() {
    completed_child("raw-thermal", false);
}

#[test]
fn seeded_collapsed_status_is_refused_at_the_frame() {
    let (status, _, stderr) = run_child("collapsed-thermal", false);
    assert!(!status.success());
    let error = String::from_utf8_lossy(&stderr);
    assert!(error.contains("left: [Thermal(3), Thermal(0), Thermal(1), Thermal(2), Thermal(3), Thermal(3), Thermal(3), Thermal(3), Thermal(3), Thermal(-1)]"), "{error}");
}
