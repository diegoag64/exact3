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

struct Group(Child, bool);
impl Drop for Group {
    fn drop(&mut self) {
        if !self.1 {
            return;
        }
        // Before reaping, the group id cannot have been reused.
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.0.id() as i32), libc::SIGKILL);
        }
        #[cfg(not(unix))]
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn run_until(
    mut command: Command,
    mut expired: impl FnMut() -> bool,
    merged: bool,
) -> Result<Output, String> {
    #[cfg(test)]
    crate::test_environment::prepare(&mut command);
    #[cfg(unix)]
    let mut signals = signal_hook::iterator::Signals::new([libc::SIGINT, libc::SIGTERM])
        .map_err(|e| e.to_string())?;
    let mut log = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut errors = tempfile::tempfile().map_err(|e| e.to_string())?;
    command.stdin(Stdio::null()).stdout(log.try_clone().map_err(|e| e.to_string())?).stderr(
        if merged { log.try_clone() } else { errors.try_clone() }.map_err(|e| e.to_string())?,
    );
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let start = Instant::now();
    if expired() {
        return Err("budget-exceeded: no time to start a command".into());
    }
    let mut child = Group(command.spawn().map_err(|e| format!("{command:?}: {e}"))?, true);
    let timed_out = loop {
        #[cfg(unix)]
        if signals.pending().next().is_some() {
            return Err(
                "interrupted: the recorded process group was stopped and reaped; retry the command"
                    .into(),
            );
        }
        if exited(&mut child.0)? {
            break false;
        }
        if expired() {
            break true;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.0.id() as i32), libc::SIGKILL);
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
    if !status.success() || timed_out {
        errors.rewind().map_err(|e| e.to_string())?;
        errors.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    }
    #[cfg(unix)]
    if signals.pending().next().is_some() {
        return Err("interrupted: retry the command".into());
    }
    let text = if merged {
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        String::from_utf8(bytes).map_err(|_| "helper output is not UTF-8")?
    };
    Ok(Output {
        success: !timed_out && status.success(),
        timed_out,
        code: status.code(),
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
    let mut process = Command::new("sh");
    process.args(["-c", command]).current_dir(root);
    run_until(process, expired, true)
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
    let mut command = Command::new(args[0]);
    command.args(&args[1..]).current_dir(root).envs(envs.iter().map(|(k, v)| (k, v)));
    let output = run_until(command, || deadline.is_some_and(|d| Instant::now() >= d), false)?;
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
    let count = log.chars().count();
    log.chars().skip(count.saturating_sub(limit)).collect()
}

/// Direct artifact execution retains process-tree accounting and cleanup.
pub(crate) fn program(command: Command, deadline: Instant) -> Result<Output, String> {
    run_until(command, || Instant::now() >= deadline, true)
}
