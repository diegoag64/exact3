//! Child process spawning, process-group signalling, and RAII teardown for desktop hosts
//! (LLP 1198 D2; extracted from exact2 `9c0431fd5:vendor/ibex/crates/ibex2/src/process/`).
//!
//! Spawns through the platform (`posix_spawn` on Apple platforms; `fork` + `execve` with
//! `PR_SET_PDEATHSIG` on Linux) so each child gets its own process group (or session),
//! inherits only descriptors 0/1/2, starts with default signal dispositions and an empty
//! signal mask, and never uses process-wide `atexit` registries (`ProcessGroupGuard` owns
//! teardown on `Drop`, LLP 1172 P12).

#[cfg(unix)]
use std::ffi::{CString, OsStr};
#[cfg(unix)]
use std::io;
#[cfg(unix)]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::time::{Duration, Instant};

#[cfg(all(unix, target_os = "android"))]
const AT_EACCESS: libc::c_int = 0;
#[cfg(all(unix, not(target_os = "android")))]
const AT_EACCESS: libc::c_int = libc::AT_EACCESS;

#[cfg(all(unix, target_vendor = "apple"))]
#[path = "darwin.rs"]
mod platform;
#[cfg(all(unix, not(target_vendor = "apple")))]
#[path = "fork.rs"]
mod platform;
#[cfg(all(unix, any(not(target_vendor = "apple"), test)))]
mod scan;

#[cfg(all(unix, test))]
mod tests;

#[cfg(unix)]
mod unix_impl {
    use super::*;

    /// What one of a child's three descriptors is.
    pub enum Stdio {
        /// A pipe whose other end the caller keeps.
        Pipe,
        /// `/dev/null`.
        Null,
        /// An open file (stdin from a file).
        File(std::fs::File),
    }

    /// A program to start.
    pub struct Command<'a> {
        /// The executable, a native path (no `PATH` lookup here: [`find_on_path`]).
        pub program: &'a Path,
        /// `argv[0]`: the program as the caller named it (`None`: the native path).
        pub arg0: Option<&'a str>,
        /// Its arguments, after `argv[0]`.
        pub args: &'a [String],
        /// Its whole environment.
        pub env: &'a [(String, String)],
        /// Its working directory.
        pub cwd: &'a Path,
        pub stdin: Stdio,
        pub stdout: Stdio,
        pub stderr: Stdio,
        /// A session of its own, with no controlling terminal (a login shell),
        /// in place of a process group of its own.
        pub session: bool,
    }

    /// A started child: its pid, which is its process group's id, and the
    /// parent's ends of its pipes.
    pub struct Child {
        pub pid: i32,
        pub stdin: Option<OwnedFd>,
        pub stdout: Option<OwnedFd>,
        pub stderr: Option<OwnedFd>,
    }

    /// RAII supervisor guard owning a child process group's termination and reaping on `Drop`
    /// (replacing process-wide `atexit` registration; LLP 1198 D2, LLP 1172 P12).
    pub struct ProcessGroupGuard {
        pid: Option<i32>,
        grace: Duration,
    }

    impl ProcessGroupGuard {
        /// Supervise a spawned child process group with a `SIGTERM` -> `SIGKILL` grace window.
        pub fn new(pid: i32, grace: Duration) -> Self {
            Self {
                pid: Some(pid),
                grace,
            }
        }

        pub fn pid(&self) -> Option<i32> {
            self.pid
        }

        /// Wait for the child to exit naturally and disarm the drop guard.
        pub fn wait(mut self) -> io::Result<Exit> {
            let pid = self
                .pid
                .take()
                .ok_or_else(|| invalid("process already reaped"))?;
            wait(pid)
        }

        /// Terminate the process group (`SIGTERM`, wait up to `grace`, escalate to `SIGKILL`)
        /// and reap the leader.
        pub fn terminate(mut self) -> io::Result<Exit> {
            let pid = self
                .pid
                .take()
                .ok_or_else(|| invalid("process already reaped"))?;
            terminate_and_reap(pid, self.grace)
        }
    }

    impl Drop for ProcessGroupGuard {
        fn drop(&mut self) {
            if let Some(pid) = self.pid.take() {
                let _ = terminate_and_reap(pid, self.grace);
            }
        }
    }

    fn terminate_and_reap(pid: i32, grace: Duration) -> io::Result<Exit> {
        let _ = signal_group(pid, SIGTERM);
        let deadline = Instant::now() + grace;
        while Instant::now() < deadline {
            if let Ok(Some(_)) = try_observe_exit(pid) {
                if !group_alive(pid) {
                    return wait(pid);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = signal_group(pid, SIGKILL);
        wait(pid)
    }

    /// How a child ended.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Exit {
        Code(i32),
        Signal(i32),
    }

    /// Start `command`. `ENOENT` reads as [`io::ErrorKind::NotFound`].
    pub fn spawn(command: Command<'_>) -> io::Result<Child> {
        let c = |s: &OsStr| CString::new(s.as_bytes()).map_err(|_| invalid("a NUL in an argument"));
        let program = c(command.program.as_os_str())?;
        let arg0 = match command.arg0 {
            Some(name) => c(OsStr::new(name))?,
            None => program.clone(),
        };
        let mut argv = vec![arg0];
        for arg in command.args {
            argv.push(c(OsStr::new(arg))?);
        }
        let mut envp = Vec::with_capacity(command.env.len());
        for (k, v) in command.env {
            if k.is_empty() || k.contains('=') {
                return Err(invalid("an environment name that is empty or has `=`"));
            }
            envp.push(c(OsStr::new(&format!("{k}={v}")))?);
        }
        let cwd = c(command.cwd.as_os_str())?;
        let mut kept: [Option<OwnedFd>; 3] = [None, None, None];
        let mut given: Vec<Given> = Vec::with_capacity(3);
        for (fd, stdio) in [command.stdin, command.stdout, command.stderr]
            .into_iter()
            .enumerate()
        {
            given.push(match stdio {
                Stdio::Pipe => {
                    let (read, write) = pipe()?;
                    let (mine, theirs) = if fd == 0 {
                        (write, read)
                    } else {
                        (read, write)
                    };
                    no_sigpipe(&mine);
                    kept[fd] = Some(mine);
                    Given::Fd(above_stdio(theirs)?)
                }
                Stdio::Null => Given::Null,
                Stdio::File(file) => Given::Fd(above_stdio(file.into())?),
            });
        }
        let pid = platform::spawn(&program, &argv, &envp, &cwd, &given, command.session)?;
        drop(given);
        let [stdin, stdout, stderr] = kept;
        Ok(Child {
            pid,
            stdin,
            stdout,
            stderr,
        })
    }

    /// `fd` moved above 2, close-on-exec, so placing child descriptors 0/1/2 cannot overwrite
    /// another pipe end before it is dup2'd.
    fn above_stdio(fd: OwnedFd) -> io::Result<OwnedFd> {
        if fd.as_raw_fd() > 2 {
            return Ok(fd);
        }
        // SAFETY: plain fcntl on a descriptor the caller owns.
        let moved = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 3) };
        if moved < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `moved` was just opened and is owned here alone.
        Ok(unsafe { OwnedFd::from_raw_fd(moved) })
    }

    pub(crate) enum Given {
        Fd(OwnedFd),
        Null,
    }

    pub(crate) fn invalid(why: &str) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidInput, why.to_string())
    }

    pub(crate) fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
        let mut fds = [0 as RawFd; 2];
        #[cfg(target_os = "linux")]
        // SAFETY: `fds` has room for the two descriptors pipe2 writes.
        let r = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
        #[cfg(not(target_os = "linux"))]
        // SAFETY: `fds` has room for the two descriptors pipe writes.
        let r = unsafe { libc::pipe(fds.as_mut_ptr()) };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both were just opened and are owned here alone.
        let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        #[cfg(not(target_os = "linux"))]
        for fd in [&read, &write] {
            // SAFETY: a valid descriptor.
            unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        }
        Ok((read, write))
    }

    #[cfg(target_vendor = "apple")]
    const F_SETNOSIGPIPE: libc::c_int = 73;
    #[cfg(all(test, target_vendor = "apple"))]
    const F_GETNOSIGPIPE: libc::c_int = 74;

    fn no_sigpipe(fd: &OwnedFd) {
        #[cfg(target_vendor = "apple")]
        // SAFETY: a valid descriptor; the flag affects it alone.
        unsafe {
            libc::fcntl(fd.as_raw_fd(), F_SETNOSIGPIPE, 1);
        }
        #[cfg(not(target_vendor = "apple"))]
        let _ = fd;
    }

    #[cfg(all(test, target_vendor = "apple"))]
    pub(crate) fn sigpipe_off(fd: RawFd) -> bool {
        // SAFETY: plain fcntl.
        unsafe { libc::fcntl(fd, F_GETNOSIGPIPE) == 1 }
    }

    /// Wait for child `pid` to end without reaping it, reserving its pid until [`wait`].
    pub fn observe_exit(pid: i32) -> io::Result<Exit> {
        observe(pid, 0).map(|exit| exit.expect("a blocking wait observes an exit"))
    }

    /// Observe an already exited child without reaping it or waiting for a running child.
    pub fn try_observe_exit(pid: i32) -> io::Result<Option<Exit>> {
        observe(pid, libc::WNOHANG)
    }

    fn observe(pid: i32, flags: libc::c_int) -> io::Result<Option<Exit>> {
        loop {
            // SAFETY: zeroed siginfo_t is valid; waitid fills it for this child.
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            let r = unsafe {
                libc::waitid(
                    libc::P_PID,
                    pid as libc::id_t,
                    &mut info,
                    libc::WEXITED | libc::WNOWAIT | flags,
                )
            };
            if r == 0 {
                // SAFETY: waitid leaves si_pid zero when WNOHANG finds no exit.
                if unsafe { info.si_pid() } == 0 {
                    return Ok(None);
                }
                // SAFETY: WEXITED filled the child-exit variant of siginfo_t.
                let status = unsafe { info.si_status() };
                return Ok(Some(if info.si_code == libc::CLD_EXITED {
                    Exit::Code(status)
                } else {
                    Exit::Signal(status)
                }));
            }
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
    }

    /// Wait for child `pid` to end, reaping it.
    pub fn wait(pid: i32) -> io::Result<Exit> {
        let mut status = 0;
        loop {
            // SAFETY: `status` is a valid out pointer.
            let r = unsafe { libc::waitpid(pid, &mut status, 0) };
            if r == pid {
                return Ok(if libc::WIFSIGNALED(status) {
                    Exit::Signal(libc::WTERMSIG(status))
                } else {
                    Exit::Code(libc::WEXITSTATUS(status))
                });
            }
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
    }

    pub const SIGKILL: i32 = libc::SIGKILL;
    pub const SIGTERM: i32 = libc::SIGTERM;

    /// One signal to process `pid` alone, if `same(pid)` holds for the process the signal reaches.
    pub fn signal_process_if(
        pid: i32,
        signal: i32,
        same: impl FnOnce(i32) -> bool,
    ) -> io::Result<bool> {
        if pid <= 1 {
            return Err(invalid("not a child's pid"));
        }
        #[cfg(target_os = "linux")]
        {
            // SAFETY: plain syscall; a new descriptor or -1.
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
            if fd >= 0 {
                // SAFETY: pidfd_open returned a descriptor this call now owns.
                let fd = unsafe { OwnedFd::from_raw_fd(fd as RawFd) };
                if !same(pid) {
                    return Ok(false);
                }
                // SAFETY: a pidfd, no siginfo, no flags.
                let r = unsafe {
                    libc::syscall(
                        libc::SYS_pidfd_send_signal,
                        fd.as_raw_fd(),
                        signal,
                        std::ptr::null::<libc::siginfo_t>(),
                        0,
                    )
                };
                return if r == 0 {
                    Ok(true)
                } else {
                    Err(io::Error::last_os_error())
                };
            }
            let e = io::Error::last_os_error();
            if !matches!(e.raw_os_error(), Some(libc::ENOSYS | libc::EPERM)) {
                return Err(e);
            }
        }
        if !same(pid) {
            return Ok(false);
        }
        // SAFETY: plain syscall.
        if unsafe { libc::kill(pid, signal) } == 0 {
            Ok(true)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub fn group_of(pid: i32) -> Option<i32> {
        getpgid(pid).ok()
    }

    pub(crate) fn getpgid(pid: i32) -> io::Result<i32> {
        // SAFETY: plain syscall.
        match unsafe { libc::getpgid(pid) } {
            -1 => Err(io::Error::last_os_error()),
            pgid => Ok(pgid),
        }
    }

    pub fn readable(fd: RawFd, timeout_ms: i32) -> bool {
        let mut poll = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd.
        unsafe { libc::poll(&mut poll, 1, timeout_ms) > 0 }
    }

    pub fn signal_group(pgid: i32, signal: i32) -> io::Result<()> {
        if pgid <= 1 {
            return Err(invalid("not a child's process group"));
        }
        // SAFETY: plain syscall; a negative pid names the group.
        if unsafe { libc::kill(-pgid, signal) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub fn group_alive(pgid: i32) -> bool {
        pgid > 1
            // SAFETY: signal 0 only checks whether the group exists.
            && (unsafe { libc::kill(-pgid, 0) } == 0
                || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
            && platform::group_members(pgid).map_or(true, |members| !members.is_empty())
    }

    const SIGNALS: [(&str, i32); 9] = [
        ("SIGTERM", libc::SIGTERM),
        ("SIGINT", libc::SIGINT),
        ("SIGHUP", libc::SIGHUP),
        ("SIGQUIT", libc::SIGQUIT),
        ("SIGUSR1", libc::SIGUSR1),
        ("SIGUSR2", libc::SIGUSR2),
        ("SIGSTOP", libc::SIGSTOP),
        ("SIGCONT", libc::SIGCONT),
        ("SIGKILL", libc::SIGKILL),
    ];

    pub fn signal_number(name: &str) -> Option<i32> {
        SIGNALS.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
    }

    pub fn signal_name(signal: i32) -> String {
        let more = [
            ("SIGABRT", libc::SIGABRT),
            ("SIGSEGV", libc::SIGSEGV),
            ("SIGBUS", libc::SIGBUS),
            ("SIGPIPE", libc::SIGPIPE),
            ("SIGALRM", libc::SIGALRM),
            ("SIGILL", libc::SIGILL),
            ("SIGFPE", libc::SIGFPE),
            ("SIGTRAP", libc::SIGTRAP),
        ];
        (SIGNALS.iter().chain(more.iter()))
            .find(|(_, s)| *s == signal)
            .map_or_else(|| format!("SIG{signal}"), |(n, _)| n.to_string())
    }

    pub fn start_time(pid: i32) -> Option<u64> {
        platform::start_time(pid)
    }

    pub fn boot_id() -> Option<String> {
        platform::boot_id()
    }

    pub fn group_members(pgid: i32) -> Vec<i32> {
        platform::group_members(pgid).unwrap_or_default()
    }

    pub fn session_of(pid: i32) -> Option<i32> {
        // SAFETY: plain syscall.
        let sid = unsafe { libc::getsid(pid) };
        (pid > 0 && sid > 0).then_some(sid)
    }

    fn passwd() -> Option<(PathBuf, PathBuf)> {
        let mut buf = vec![0u8; 16 << 10];
        // SAFETY: zeroed is a valid passwd to be filled.
        let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
        let mut found: *mut libc::passwd = std::ptr::null_mut();
        // SAFETY: valid pointers and buffer length.
        let r = unsafe {
            libc::getpwuid_r(
                libc::getuid(),
                &mut entry,
                buf.as_mut_ptr().cast(),
                buf.len(),
                &mut found,
            )
        };
        if r != 0 || found.is_null() || entry.pw_dir.is_null() {
            return None;
        }
        // SAFETY: getpwuid_r filled NUL-terminated strings in `buf`.
        let text =
            |p: *const libc::c_char| unsafe { std::ffi::CStr::from_ptr(p) }.to_bytes().to_vec();
        let dir = PathBuf::from(OsStr::from_bytes(&text(entry.pw_dir)));
        let shell = if entry.pw_shell.is_null() {
            PathBuf::new()
        } else {
            PathBuf::from(OsStr::from_bytes(&text(entry.pw_shell)))
        };
        Some((dir, shell))
    }

    pub fn home_dir() -> Option<PathBuf> {
        passwd().map(|(dir, _)| dir)
    }

    pub fn login_shell() -> Option<PathBuf> {
        std::env::var_os("SHELL")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                passwd()
                    .map(|(_, shell)| shell)
                    .filter(|s| !s.as_os_str().is_empty())
            })
    }

    pub fn executable(path: &Path) -> bool {
        let Ok(c) = CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        path.metadata().is_ok_and(|m| m.is_file())
            // SAFETY: a NUL-terminated path.
            && unsafe { libc::faccessat(libc::AT_FDCWD, c.as_ptr(), libc::X_OK, AT_EACCESS) } == 0
    }

    pub fn find_on_path(name: &str, path: &str) -> Option<PathBuf> {
        if name.is_empty() || name.contains('/') {
            return None;
        }
        (path.split(':'))
            .filter(|dir| Path::new(dir).is_absolute())
            .map(|dir| Path::new(dir).join(name))
            .find(|candidate| executable(candidate))
    }

    pub fn set_nonblocking(fd: RawFd) -> io::Result<()> {
        // SAFETY: plain fcntl on a descriptor the caller owns.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(all(unix, test, target_vendor = "apple"))]
pub(crate) use unix_impl::sigpipe_off;
#[cfg(unix)]
pub use unix_impl::*;
#[cfg(unix)]
#[allow(unused_imports)]
pub(crate) use unix_impl::{getpgid, invalid, pipe, Given};
