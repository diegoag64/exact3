//! Commands run as written, in a recorded process group that is always reaped.
use std::io::{Read, Seek};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
pub(crate) struct Output {
    pub(crate) success: bool,
    pub(crate) timed_out: bool,
    pub(crate) code: Option<i32>,
    pub(crate) log: String,
    pub(crate) elapsed_ms: u64,
    pub(crate) cpu_ms: u64,
}

pub(crate) fn command_output(result: Result<Output, String>) -> Result<Output, String> {
    match result {
        Err(log) if log.starts_with("budget-exceeded") => Ok(Output {
            success: false,
            timed_out: true,
            code: None,
            log,
            elapsed_ms: 0,
            cpu_ms: 0,
        }),
        result => result,
    }
}

struct Group(Child, bool, Option<Watch>, #[cfg(test)] Option<std::path::PathBuf>);
impl Group {
    #[cfg(unix)]
    fn pgid(&self) -> i32 {
        self.2.as_ref().map_or(self.0.id() as i32, Watch::pgid)
    }
}
impl Drop for Group {
    fn drop(&mut self) {
        if self.1 {
            // Before reaping, the group id cannot have been reused.
            #[cfg(unix)]
            unsafe {
                libc::kill(-self.pgid(), libc::SIGKILL);
            }
            #[cfg(not(unix))]
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
        drop(self.2.take());
        #[cfg(test)]
        if let Some(path) = &self.3 {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub(crate) struct Interrupts(
    #[cfg(unix)] std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(unix)] Vec<signal_hook::SigId>,
);

impl Interrupts {
    pub(crate) fn new() -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            let mut interrupts = Self(std::sync::Arc::default(), Vec::with_capacity(2));
            for signal in [libc::SIGINT, libc::SIGTERM] {
                interrupts.1.push(signal_hook::flag::register(signal, interrupts.0.clone())?);
            }
            Ok(interrupts)
        }
        #[cfg(not(unix))]
        Ok(Self())
    }

    #[cfg(unix)]
    fn pending(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        #[cfg(unix)]
        if self.pending() {
            return Err("interrupted: retry the command".into());
        }
        Ok(())
    }
}

#[cfg(unix)]
impl Drop for Interrupts {
    fn drop(&mut self) {
        for id in self.1.drain(..) {
            signal_hook::low_level::unregister(id);
        }
    }
}

/// Set in every hourly row's environment. Hourly stops a row by killing the row's process
/// group, and a group this process starts is outside it.
pub(crate) const HOURLY_ROW: &str = "EXACT_HOURLY_GUARD_ROOT";

/// Per-row directory where nested exact-loop runners record each supervised process group
/// before spawning a candidate into it, so hourly reaps them before releasing reservations.
pub(crate) const HOURLY_CHILD_GROUPS: &str = "EXACT_HOURLY_CHILD_GROUPS";

/// A process-group leader that kills its group when the pipe it reads closes. Started before
/// the candidate so the candidate joins an already-supervised group before exec.
struct Watch {
    #[cfg(unix)]
    watcher: Child,
    #[cfg(unix)]
    writer: Option<std::io::PipeWriter>,
    #[cfg(unix)]
    record: Option<std::path::PathBuf>,
}

#[cfg(unix)]
fn spawn_lock() -> std::sync::MutexGuard<'static, ()> {
    // Darwin lacks atomic pipe2(O_CLOEXEC): serializing pipe+spawn prevents a concurrent fork
    // from inheriting another thread's exec-error or readiness pipe write end before FD_CLOEXEC.
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Watch {
    #[cfg(unix)]
    fn start() -> Result<Option<Self>, String> {
        let groups_dir = std::env::var_os(HOURLY_CHILD_GROUPS).map(std::path::PathBuf::from);
        let supervised = std::env::var_os(HOURLY_ROW).is_some() || groups_dir.is_some();
        Self::start_with(groups_dir.as_deref(), supervised)
    }

    #[cfg(unix)]
    fn start_with(groups_dir: Option<&Path>, supervised: bool) -> Result<Option<Self>, String> {
        use std::os::unix::process::CommandExt;
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(1);
        if !supervised {
            return Ok(None);
        }
        let nonce =
            format!("exact-watch-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed));
        let (mut ready_read, mut watch) = {
            let _spawn = spawn_lock();
            let (watch_read, watch_write) =
                std::io::pipe().map_err(|e| process_error(e, || "open the group watch".into()))?;
            let (ready_read, ready_write) = std::io::pipe()
                .map_err(|e| process_error(e, || "open the group watch gate".into()))?;
            let mut watcher = Command::new("sh");
            watcher
                .args(["-c", "exec >&-; read -r _ || :; kill -KILL 0", &nonce])
                .stdin(watch_read)
                .stdout(ready_write)
                .stderr(Stdio::null())
                .process_group(0);
            let child =
                watcher.spawn().map_err(|e| process_error(e, || "start the group watch".into()))?;
            drop(watcher);
            (ready_read, Self { watcher: child, writer: Some(watch_write), record: None })
        };
        let mut byte = [0u8; 1];
        while let Err(error) = ready_read.read(&mut byte) {
            if error.kind() != std::io::ErrorKind::Interrupted {
                break;
            }
        }
        if exited(&mut watch.watcher)? {
            return Err("the group watch exited before supervising its group".into());
        }
        if let Some(dir) = groups_dir {
            let _ = std::fs::create_dir_all(dir);
            let path = dir.join(watch.pgid().to_string());
            let started = process_lstart(watch.pgid()).unwrap_or_default();
            std::fs::write(&path, format!("{nonce}\t{started}\n"))
                .map_err(|e| process_error(e, || "record supervised group".into()))?;
            watch.record = Some(path);
        }
        Ok(Some(watch))
    }

    #[cfg(not(unix))]
    fn start() -> Result<Option<Self>, String> {
        Ok(None)
    }

    #[cfg(unix)]
    fn pgid(&self) -> i32 {
        self.watcher.id() as i32
    }
}

#[cfg(unix)]
fn run_ps(args: &[&str]) -> Option<std::process::Output> {
    let child = {
        let _spawn = spawn_lock();
        Command::new("ps")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?
    };
    child.wait_with_output().ok()
}

#[cfg(unix)]
fn process_lstart(pid: i32) -> Option<String> {
    let out = run_ps(&["-o", "lstart=", "-p", &pid.to_string()])?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(unix)]
fn leader_matches(pgid: i32, token: &str, lstart: &str) -> Option<bool> {
    let out = run_ps(&["-o", "lstart=,args=", "-p", &pgid.to_string()])?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.trim();
    if line.is_empty() {
        return None;
    }
    let start_ok = lstart.is_empty() || line.starts_with(lstart);
    let token_ok = token.is_empty() || line.contains(token);
    Some(start_ok && token_ok)
}

#[cfg(unix)]
impl Drop for Watch {
    fn drop(&mut self) {
        let pgid = self.pgid();
        drop(self.writer.take());
        unsafe {
            libc::kill(-pgid, libc::SIGKILL);
        }
        let _ = self.watcher.wait();
        let until = Instant::now() + Duration::from_secs(5);
        while unsafe { libc::kill(-pgid, 0) == 0 } && Instant::now() < until {
            unsafe {
                libc::kill(-pgid, libc::SIGKILL);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // Retain the record if any group member survived so outer cleanup observes it.
        if unsafe { libc::kill(-pgid, 0) } != 0 {
            if let Some(path) = self.record.take() {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// Synchronously kills and waits for every nested process group recorded by a row before its
/// reservation can be reused.
pub fn reap_child_groups(directory: &Path) -> Result<(), String> {
    reap_child_groups_for(directory, Duration::from_secs(10))
}

fn reap_child_groups_for(directory: &Path, limit: Duration) -> Result<(), String> {
    #[cfg(unix)]
    {
        let Ok(entries) = std::fs::read_dir(directory) else { return Ok(()) };
        let mut pending: Vec<(i32, std::path::PathBuf, String, String)> = entries
            .flatten()
            .filter_map(|entry| {
                let pgid = entry.file_name().to_str()?.parse::<i32>().ok()?;
                if pgid <= 0 {
                    return None;
                }
                let path = entry.path();
                let meta = std::fs::read_to_string(&path).unwrap_or_default();
                let line = meta.lines().next().unwrap_or("");
                let (token, lstart) =
                    line.split_once('\t').map_or(("", line.trim()), |(t, s)| (t.trim(), s.trim()));
                Some((pgid, path, token.to_owned(), lstart.to_owned()))
            })
            .collect();
        if pending.is_empty() {
            return Ok(());
        }
        let until = Instant::now() + limit;
        loop {
            pending.retain(|(pgid, path, token, lstart)| {
                if unsafe { libc::kill(-*pgid, 0) } != 0 {
                    let _ = std::fs::remove_file(path);
                    return false;
                }
                match leader_matches(*pgid, token, lstart) {
                    Some(false) => {
                        // Leader PID was reused by an unrelated process; do not signal it.
                        let _ = std::fs::remove_file(path);
                        return false;
                    }
                    Some(true) | None => {
                        if Instant::now() < until {
                            unsafe {
                                libc::kill(-*pgid, libc::SIGKILL);
                            }
                        }
                    }
                }
                true
            });
            if pending.is_empty() {
                return Ok(());
            }
            if Instant::now() >= until {
                let live: Vec<i32> = pending.iter().map(|(pgid, ..)| *pgid).collect();
                return Err(format!(
                    "cleanup-failed: process groups {live:?} remained alive after {}s; reservation cannot be reused",
                    limit.as_secs()
                ));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (directory, limit);
        Ok(())
    }
}

pub(crate) const MACHINE_LIMIT: &str = "machine-limit:";

pub(crate) fn stopped(reason: &str) -> bool {
    ["budget-exceeded", "interrupted", MACHINE_LIMIT]
        .iter()
        .any(|prefix| reason.starts_with(prefix))
}

fn process_error(error: std::io::Error, context: impl FnOnce() -> String) -> String {
    #[cfg(unix)]
    if error.raw_os_error() == Some(libc::EMFILE) {
        let mut limits: libc::rlimit = unsafe { std::mem::zeroed() };
        let limit = if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limits) } == 0 {
            format!(" at {}", limits.rlim_cur)
        } else {
            String::new()
        };
        return format!("{MACHINE_LIMIT} open-file limit reached{limit}; raise the limit");
    }
    format!("{}: {error}", context())
}

pub(crate) fn run_until(
    command: Command,
    expired: impl FnMut() -> bool,
    merged: bool,
) -> Result<Output, String> {
    run_unless(command, expired, || None, merged)
}

/// `run_until`, where a reason `stop` gives while the command runs ends it as a signal does: its
/// process group is reaped and the reason returned.
pub(crate) fn run_unless(
    command: Command,
    expired: impl FnMut() -> bool,
    stop: impl Fn() -> Option<String>,
    merged: bool,
) -> Result<Output, String> {
    run_observed(command, expired, stop, merged, |_| {})
}

fn run_observed(
    command: Command,
    expired: impl FnMut() -> bool,
    stop: impl Fn() -> Option<String>,
    merged: bool,
    observe: impl FnOnce(&[u8]),
) -> Result<Output, String> {
    run_observed_with(command, expired, stop, merged, observe, Watch::start)
}

fn run_observed_with(
    mut command: Command,
    mut expired: impl FnMut() -> bool,
    stop: impl Fn() -> Option<String>,
    merged: bool,
    observe: impl FnOnce(&[u8]),
    start_watch: impl FnOnce() -> Result<Option<Watch>, String>,
) -> Result<Output, String> {
    #[cfg(test)]
    crate::test_environment::prepare(&mut command);
    #[cfg(unix)]
    let signals = Interrupts::new().map_err(|e| process_error(e, || "monitor signals".into()))?;
    let log_error = |e| process_error(e, || "open command log".into());
    let mut log = tempfile::tempfile().map_err(log_error)?;
    let mut errors = (!merged).then(tempfile::tempfile).transpose().map_err(log_error)?;
    command
        .stdin(Stdio::null())
        .stdout(log.try_clone().map_err(log_error)?)
        .stderr(errors.as_ref().unwrap_or(&log).try_clone().map_err(log_error)?);
    let start = Instant::now();
    if expired() {
        return Err("budget-exceeded: no time to start a command".into());
    }
    #[cfg(unix)]
    if signals.pending() {
        return Err("interrupted: retry the command".into());
    }
    if let Some(reason) = stop() {
        return Err(reason);
    }
    let watch = start_watch()?;
    // Recheck deadline and stop flags after watcher readiness, immediately before spawning.
    if expired() {
        return Err("budget-exceeded: no time to start a command".into());
    }
    #[cfg(unix)]
    if signals.pending() {
        return Err("interrupted: retry the command".into());
    }
    if let Some(reason) = stop() {
        return Err(reason);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(watch.as_ref().map_or(0, Watch::pgid));
    }
    let spawned = {
        #[cfg(unix)]
        let _spawn = spawn_lock();
        command.spawn()
    };
    let mut child = Group(
        spawned.map_err(|e| process_error(e, || format!("{command:?}")))?,
        true,
        watch,
        #[cfg(test)]
        None,
    );
    #[cfg(test)]
    if let Some(directory) = std::env::var_os("EXACT_LOOP_FIXTURE_GROUPS") {
        #[cfg(unix)]
        let pgid = child.pgid();
        #[cfg(not(unix))]
        let pgid = child.0.id();
        let path = std::path::PathBuf::from(directory).join(pgid.to_string());
        std::fs::File::create(&path).map_err(log_error)?;
        child.3 = Some(path);
    }
    drop(command);
    let timed_out = loop {
        // Read first, so a signal or an expiry that made the reason is this command's own,
        // and a pending stop takes precedence over successful completion.
        let reason = stop();
        #[cfg(unix)]
        if signals.pending() {
            return Err(
                "interrupted: the recorded process group was stopped and reaped; retry the command"
                    .into(),
            );
        }
        if expired() {
            break true;
        }
        if let Some(reason) = reason {
            return Err(reason);
        }
        if exited(&mut child.0)? {
            break false;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    #[cfg(unix)]
    unsafe {
        libc::kill(-child.pgid(), libc::SIGKILL);
    }
    #[cfg(not(unix))]
    if timed_out {
        let _ = child.0.kill();
    }
    #[cfg(unix)]
    let (status, cpu_ms) = {
        use std::os::unix::process::ExitStatusExt;
        let mut status = 0;
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        if unsafe { libc::wait4(child.0.id() as i32, &mut status, 0, &mut usage) } < 0 {
            return Err(format!("wait4: {}", std::io::Error::last_os_error()));
        }
        let micros = |t: libc::timeval| t.tv_sec as u64 * 1_000_000 + t.tv_usec as u64;
        (
            std::process::ExitStatus::from_raw(status),
            (micros(usage.ru_utime) + micros(usage.ru_stime)).div_ceil(1000),
        )
    };
    #[cfg(not(unix))]
    let (status, cpu_ms): (std::process::ExitStatus, u64) =
        Err("processor accounting needs wait4; run the gate on Unix".to_string())?;
    // The guard has reaped its child; do not signal a possibly reused id on drop.
    child.1 = false;
    let mut bytes = Vec::new();
    log.rewind().map_err(|e| e.to_string())?;
    log.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if let Some(errors) = errors.as_mut().filter(|_| !status.success() || timed_out) {
        errors.rewind().map_err(|e| e.to_string())?;
        errors.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    }
    #[cfg(unix)]
    if signals.pending() {
        return Err("interrupted: retry the command".into());
    }
    if !timed_out {
        if let Some(reason) = stop() {
            return Err(reason);
        }
        observe(&bytes);
    }
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) if merged => String::from_utf8_lossy(error.as_bytes()).into_owned(),
        Err(_) => return Err("helper output is not UTF-8".into()),
    };
    Ok(Output {
        success: !timed_out && status.success(),
        timed_out,
        code: (!timed_out).then(|| status.code()).flatten(),
        log: text,
        elapsed_ms: start.elapsed().as_millis() as u64,
        cpu_ms,
    })
}

/// Runs a shell command as written, with the inherited environment.
pub(crate) fn shell(root: &Path, command: &str, deadline: Instant) -> Result<Output, String> {
    shell_until(root, command, || Instant::now() >= deadline)
}

pub(crate) fn shell_until(
    root: &Path,
    command: &str,
    expired: impl FnMut() -> bool,
) -> Result<Output, String> {
    run_until(shell_command(root, command), expired, true)
}

/// `run_unless` with merged output, which also hands the captured bytes to `observe`.
pub(crate) fn observed(
    command: Command,
    deadline: Instant,
    stop: impl Fn() -> Option<String>,
    observe: impl FnOnce(&[u8]),
) -> Result<Output, String> {
    run_observed(command, || Instant::now() >= deadline, stop, true, observe)
}

pub(crate) fn shell_command(root: &Path, command: &str) -> Command {
    let mut process = Command::new("sh");
    process.args(["-c", command]).current_dir(root);
    process
}

/// Whether the child has exited, without reaping it.
#[cfg(unix)]
fn exited(child: &mut std::process::Child) -> Result<bool, String> {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let result = unsafe {
        libc::waitid(
            libc::P_PID,
            child.id() as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    if result != 0 {
        return Err(format!("waitid: {}", std::io::Error::last_os_error()));
    }
    #[cfg(target_os = "linux")]
    let pid = unsafe { info.si_pid() };
    #[cfg(not(target_os = "linux"))]
    let pid = info.si_pid;
    Ok(pid != 0)
}

#[cfg(not(unix))]
fn exited(child: &mut std::process::Child) -> Result<bool, String> {
    Ok(child.try_wait().map_err(|e| e.to_string())?.is_some())
}

/// Captures a helper's stdout within the run's deadline; failures include both streams.
pub(crate) fn capture(
    root: &Path,
    args: &[&str],
    envs: &[(&str, &Path)],
    deadline: Option<Instant>,
) -> Result<String, String> {
    capture_unless(root, args, envs, deadline, || None)
}

/// `capture`, ended with its process group by a reason `stop` gives while the helper runs.
pub(crate) fn capture_unless(
    root: &Path,
    args: &[&str],
    envs: &[(&str, &Path)],
    deadline: Option<Instant>,
    stop: impl Fn() -> Option<String>,
) -> Result<String, String> {
    let mut command = Command::new(args[0]);
    command.args(&args[1..]).current_dir(root).envs(envs.iter().map(|(k, v)| (k, v)));
    let expired = || deadline.is_some_and(|d| Instant::now() >= d);
    let output = run_unless(command, expired, stop, false)?;
    if output.timed_out {
        return Err(format!(
            "budget-exceeded: {} was stopped with its process group",
            args.join(" ")
        ));
    }
    if !output.success {
        return Err(format!("{}: {}", args.join(" "), output.log.trim()));
    }
    Ok(output.log)
}

/// The last `limit` characters of a log, where failures are reported.
pub(crate) fn tail(log: &str, limit: usize) -> String {
    let start = log.char_indices().rev().nth(limit).map_or(0, |(i, c)| i + c.len_utf8());
    log[start..].to_string()
}

/// Direct artifact execution retains process-tree accounting and cleanup.
pub(crate) fn program(command: Command, deadline: Instant) -> Result<Output, String> {
    run_until(command, || Instant::now() >= deadline, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn pending_stop_prevents_spawn_and_takes_precedence_over_fast_completion() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("ran");
        let cmd = shell_command(dir.path(), &format!("touch '{}'; echo witness", marker.display()));
        let mut saw_output = false;
        let err = observed(
            cmd,
            Instant::now() + Duration::from_secs(10),
            || Some("interrupted: pending".into()),
            |_| saw_output = true,
        )
        .err()
        .unwrap();
        assert_eq!(err, "interrupted: pending");
        assert!(!marker.exists(), "command spawned despite pending stop");
        assert!(!saw_output, "observe ran despite pending stop");

        // Second case: stop becomes pending after watcher readiness, immediately before spawn.
        let groups = tempfile::tempdir().unwrap();
        let calls = AtomicUsize::new(0);
        let marker = dir.path().join("after-watch");
        let cmd = shell_command(dir.path(), &format!("touch '{}'; echo witness", marker.display()));
        let mut saw_output = false;
        let err = run_observed_with(
            cmd,
            || false,
            || {
                (calls.fetch_add(1, Ordering::Relaxed) >= 1)
                    .then(|| "interrupted: during watcher startup".into())
            },
            true,
            |_| saw_output = true,
            || {
                #[cfg(unix)]
                {
                    Watch::start_with(Some(groups.path()), true)
                }
                #[cfg(not(unix))]
                {
                    Ok(None)
                }
            },
        )
        .err()
        .unwrap();
        assert_eq!(err, "interrupted: during watcher startup");
        assert!(!marker.exists(), "command spawned despite interrupt during watcher startup");
        assert!(!saw_output, "observe ran after pending stop");

        // Third case: deadline expires during watcher startup, immediately before spawn.
        let exp_calls = AtomicUsize::new(0);
        let marker = dir.path().join("after-watch-expired");
        let cmd = shell_command(dir.path(), &format!("touch '{}'; echo witness", marker.display()));
        let err = run_observed_with(
            cmd,
            || exp_calls.fetch_add(1, Ordering::Relaxed) >= 1,
            || None,
            true,
            |_| {},
            || {
                #[cfg(unix)]
                {
                    Watch::start_with(Some(groups.path()), true)
                }
                #[cfg(not(unix))]
                {
                    Ok(None)
                }
            },
        )
        .err()
        .unwrap();
        assert!(err.starts_with("budget-exceeded:"), "{err}");
        assert!(!marker.exists(), "command spawned despite expiry during watcher startup");

        // Fourth case: stop becomes pending after spawn while a fast command exits 0.
        let calls = AtomicUsize::new(0);
        let cmd = shell_command(dir.path(), "echo witness");
        let mut saw_output = false;
        let err = observed(
            cmd,
            Instant::now() + Duration::from_secs(10),
            || (calls.fetch_add(1, Ordering::Relaxed) >= 2).then(|| "interrupted: late".into()),
            |_| saw_output = true,
        )
        .err()
        .unwrap();
        assert_eq!(err, "interrupted: late");
        assert!(!saw_output, "observe ran after pending stop");
    }

    #[cfg(unix)]
    #[test]
    fn reap_child_groups_verifies_identity_and_propagates_timeout() {
        use std::os::unix::process::CommandExt;

        let groups = tempfile::tempdir().unwrap();
        let mut unrelated = Command::new("sleep");
        unrelated.arg("300").process_group(0);
        let mut unrelated = unrelated.spawn().unwrap();
        let pid = unrelated.id() as i32;
        let record = groups.path().join(pid.to_string());
        // Stale record whose token and start time do not match the live unrelated process.
        std::fs::write(&record, "exact-watch-stale-999\tThu Jan  1 00:00:00 1970\n").unwrap();
        reap_child_groups_for(groups.path(), Duration::from_secs(2)).unwrap();
        assert!(!record.exists(), "stale record should be cleared");
        assert_eq!(
            unsafe { libc::kill(pid, 0) },
            0,
            "reaper signaled an unrelated process whose PID matched a stale record"
        );

        // With a matching identity and a zero cleanup deadline, reaper fails and retains the record.
        let started = process_lstart(pid).unwrap();
        std::fs::write(&record, format!("sleep 300\t{started}\n")).unwrap();
        let err = reap_child_groups_for(groups.path(), Duration::ZERO).unwrap_err();
        assert!(err.starts_with("cleanup-failed:"), "{err}");
        assert!(record.exists(), "live group record must be kept when cleanup times out");

        // With a normal deadline, reaper kills the verified group and removes the record.
        reap_child_groups_for(groups.path(), Duration::from_secs(5)).unwrap();
        let _ = unrelated.wait();
        assert!(!record.exists(), "reaped group record should be removed");
        assert_ne!(unsafe { libc::kill(-pid, 0) }, 0, "verified group should be dead");
    }
}
