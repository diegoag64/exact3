use crate::{hex, io, local, refuse, release, Result, LIMIT};
use release::{blob_path, observe, HEAD_FILE, HEAD_LIMIT, RECORD_LIMIT};
use rustix::fs::CWD;
#[cfg(debug_assertions)]
use std::net::SocketAddr;
use std::{
    fs::File,
    io::Read,
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{mpsc, Arc},
    thread,
    time::{Duration, Instant},
};

pub(crate) enum Origin<'a> {
    Directory(Directory),
    Url(Download<'a>),
}

impl<'a> Origin<'a> {
    pub(crate) fn open(
        path: &'a Path,
        directory_code: &'static str,
        deadline: Deadline,
    ) -> Result<Self> {
        if let Some(url) = path.to_str().filter(|url| local::located(url)) {
            return Download::new(url, deadline).map(Self::Url);
        }
        let path = path.to_owned();
        let root = deadline.run("origin directory", move || {
            local::directory(CWD, &path).map_err(|error| refuse(directory_code, error.reason))
        })?;
        Ok(Self::Directory(Directory {
            root: Arc::new(root),
            deadline,
        }))
    }

    pub(crate) fn head(&self) -> Result<Vec<u8>> {
        let path = Path::new(HEAD_FILE);
        let unavailable = "toolchain.offline";
        match self {
            Self::Directory(directory) => directory.read(HEAD_FILE, move |root| {
                release::read_at(root, path, HEAD_LIMIT, "head", unavailable)
            }),
            Self::Url(url) => url.get(
                path,
                HEAD_LIMIT,
                "head",
                unavailable,
                "toolchain.head-invalid",
            ),
        }
    }

    pub(crate) fn record(&self, path: &Path) -> Result<Vec<u8>> {
        match self {
            Self::Directory(directory) => {
                let object = format!("commits/{}", path.display());
                let path = path.to_owned();
                directory.read(&object, move |root| release::read_record(root, &path))
            }
            Self::Url(url) => url.get(
                &Path::new("commits").join(path),
                RECORD_LIMIT,
                "record",
                "toolchain.record-invalid",
                "toolchain.record-invalid",
            ),
        }
    }

    pub(crate) fn archive(&self, hash: &str, size: Option<u64>) -> Result<Vec<u8>> {
        if !hex(hash, 64) {
            return Err(refuse(
                "toolchain.hash-mismatch",
                "expected a lowercase SHA-256 hash",
            ));
        }
        let path = blob_path(hash);
        match self {
            Self::Directory(directory) => {
                let hash = hash.to_owned();
                directory.read(&path.to_string_lossy(), move |root| {
                    release::read_blob(root, &hash, size)
                })
            }
            Self::Url(url) => {
                let bounds = if size.is_some() {
                    "toolchain.archive-size"
                } else {
                    "toolchain.archive-truncated"
                };
                let bytes = url.get(
                    &path,
                    size.unwrap_or(LIMIT),
                    "archive",
                    "toolchain.archive-unavailable",
                    bounds,
                )?;
                if size.is_some_and(|size| size != bytes.len() as u64) {
                    return Err(refuse(bounds, "restore the archive with its recorded size"));
                }
                Ok(bytes)
            }
        }
    }
}

pub(crate) struct Directory {
    root: Arc<File>,
    deadline: Deadline,
}

impl Directory {
    fn read(
        &self,
        object: &str,
        read: impl FnOnce(&File) -> Result<Vec<u8>> + Send + 'static,
    ) -> Result<Vec<u8>> {
        let root = self.root.clone();
        self.deadline.run(object, move || read(&root))
    }
}

pub(crate) struct Download<'a> {
    base: &'a str,
    protocol: &'static str,
    deadline: Deadline,
}

const MAX_TIME_MS: u64 = 60_000;

#[derive(Clone, Copy)]
pub(crate) struct Deadline(Instant);

impl Deadline {
    pub(crate) fn new() -> Result<Self> {
        let timeout = std::env::var_os("EXACT_TOOLCHAIN_FETCH_TIMEOUT_MS");
        let millis = match timeout {
            None => MAX_TIME_MS,
            Some(value) => value
                .to_str()
                .and_then(|v| v.parse().ok())
                .filter(|n| (1..=MAX_TIME_MS).contains(n))
                .ok_or_else(|| {
                    refuse(
                        "toolchain.origin-timeout-config",
                        "set EXACT_TOOLCHAIN_FETCH_TIMEOUT_MS to 1 through 60000, or unset it",
                    )
                })?,
        };
        Ok(Self(Instant::now() + Duration::from_millis(millis)))
    }

    fn expired(object: &str) -> crate::Refusal {
        refuse("toolchain.origin-timeout", format!(
            "{object}: retry with an origin that can serve the requested object within the fetch deadline"
        ))
    }

    fn remaining(self, object: &str) -> Result<Duration> {
        self.0
            .checked_duration_since(Instant::now())
            .ok_or_else(|| Self::expired(object))
    }

    // A filesystem syscall can wait even on a regular file opened with O_NONBLOCK.
    // A timed-out reader owns only read handles and can finish without the operation.
    pub(crate) fn run<T: Send + 'static>(
        self,
        object: &str,
        read: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.remaining(object)?;
        let (send, receive) = mpsc::sync_channel(1);
        thread::Builder::new()
            .spawn(move || {
                let _ = send.send(read());
            })
            .map_err(io)?;
        let read = receive
            .recv_timeout(self.remaining(object)?)
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => Self::expired(object),
                mpsc::RecvTimeoutError::Disconnected => {
                    io("the origin reader stopped before returning a result")
                }
            })?;
        self.remaining(object)?;
        read
    }

    fn wait(self, object: &str, child: &mut Child) -> Result<ExitStatus> {
        loop {
            let left = self.remaining(object)?;
            if let Some(status) = child.try_wait().map_err(io)? {
                return Ok(status);
            }
            thread::sleep(left.min(Duration::from_millis(5)));
        }
    }
}

fn cancel(mut child: Child) {
    let _ = child.kill();
    // Reap an interrupted child without waiting on a kernel call past the deadline.
    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = thread::Builder::new().spawn(move || child.wait());
    }
}

impl<'a> Download<'a> {
    fn new(base: &'a str, deadline: Deadline) -> Result<Self> {
        let invalid = || {
            refuse(
                "toolchain.origin-invalid",
                "configure an HTTPS origin URL without credentials, query or fragment",
            )
        };
        let (scheme, rest) = base.split_once("://").ok_or_else(invalid)?;
        let authority = rest.split('/').next().unwrap_or_default();
        if authority.is_empty()
            || authority.contains('@')
            || base.contains(['?', '#', '\\'])
            || base.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(invalid());
        }
        let protocol = match scheme {
            "https" => "=https",
            #[cfg(debug_assertions)]
            "http"
                if authority
                    .parse::<SocketAddr>()
                    .is_ok_and(|addr| addr.ip().is_loopback()) =>
            {
                "=http"
            }
            _ => return Err(invalid()),
        };
        Ok(Self {
            base: base.trim_end_matches('/'),
            protocol,
            deadline,
        })
    }

    fn get(
        &self,
        path: &Path,
        limit: u64,
        kind: &str,
        unavailable: &'static str,
        bounds: &'static str,
    ) -> Result<Vec<u8>> {
        let named = |code, message| refuse(code, format!("{}: {message}", path.display()));
        let object = path.to_string_lossy();
        let timeout = || Deadline::expired(&object);
        let connection_failed = |code| matches!(code, Some(5..=7));
        let connection = || {
            named(
                "toolchain.origin-connection",
                "make the configured origin reachable and retry",
            )
        };
        let too_big = || {
            refuse(
                bounds,
                format!("{}: serve at most {limit} bytes", path.display()),
            )
        };
        let left = self.deadline.remaining(&object)?.as_millis().max(1);
        let seconds = format!("{}.{:03}", left / 1000, left % 1000);
        let url = format!("{}/{}", self.base, path.display());
        // Disable curlrc, redirects, URL globs and proxy routing. The pipe has its own
        // bound even with curl versions that trust length headers.
        let mut child = Command::new("curl")
            .args([
                "-q",
                "--silent",
                "--fail",
                "--http1.1",
                "--globoff",
                "--noproxy",
                "*",
                "--proto",
                self.protocol,
                "--proto-redir",
                self.protocol,
            ])
            .args(["--max-time", &seconds, "--max-filesize", &limit.to_string()])
            .args(["--write-out", "%{stderr}%{http_code}", "--url", &url])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| {
                named(
                    "toolchain.origin-downloader",
                    "install a TLS-enabled curl and make it available on PATH",
                )
            })?;
        let stdout = child.stdout.take().expect("curl stdout is piped");
        let stderr = child.stderr.take().expect("curl stderr is piped");
        let captured = self.deadline.run(&object, move || {
            let mut body = Vec::new();
            let mut code = Vec::new();
            stdout.take(limit + 1).read_to_end(&mut body).map_err(io)?;
            if body.len() as u64 <= limit {
                stderr.take(4).read_to_end(&mut code).map_err(io)?;
            }
            Ok((body, code))
        });
        let captured = captured.map_err(|error| {
            if error.code == "toolchain.io" {
                named(
                    "toolchain.origin-truncated",
                    "retry with an origin serving the complete object",
                )
            } else {
                error
            }
        });
        let completed = captured.and_then(|(bytes, code)| {
            if bytes.len() as u64 > limit {
                return Err(too_big());
            }
            let status = self.deadline.wait(&object, &mut child)?;
            Ok((bytes, code, status))
        });
        let (bytes, code, status) = match completed {
            Ok(result) => result,
            Err(error) => {
                // A descheduled caller can miss curl's exit before its own deadline.
                let error = if error.code == "toolchain.origin-timeout"
                    && matches!(child.try_wait(), Ok(Some(status)) if connection_failed(status.code()))
                {
                    connection()
                } else {
                    error
                };
                cancel(child);
                return Err(error);
            }
        };
        if code.len() == 3 && code[0] == b'3' {
            return Err(named(
                "toolchain.origin-redirect",
                "configure the final origin URL directly",
            ));
        }
        if status.code() == Some(63) {
            return Err(too_big());
        }
        match status.code() {
            Some(0) if code == b"200" => {
                observe("read", kind, bytes.len());
                Ok(bytes)
            }
            Some(3) => Err(named(
                "toolchain.origin-invalid",
                "configure a valid HTTPS origin URL",
            )),
            Some(28) => Err(timeout()),
            code if connection_failed(code) => Err(connection()),
            Some(18 | 52 | 55 | 56) => Err(named(
                "toolchain.origin-truncated",
                "retry with an origin serving the complete object",
            )),
            Some(35 | 51 | 58..=60 | 77 | 83) => Err(named(
                "toolchain.origin-tls",
                "use an origin with a TLS certificate trusted by this machine",
            )),
            _ => Err(named(
                unavailable,
                "serve this object from the configured origin and retry",
            )),
        }
    }
}
