use crate::{hex, io, local, refuse, release, Result, LIMIT};
use release::{blob_path, observe, HEAD_FILE, HEAD_LIMIT, RECORD_LIMIT};
use rustix::fs::CWD;
use std::{
    fs::File,
    io::Read,
    net::SocketAddr,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(crate) enum Origin<'a> {
    Directory(File),
    Url(Download<'a>),
}

impl<'a> Origin<'a> {
    pub(crate) fn open(path: &'a Path, directory_code: &'static str) -> Result<Self> {
        if let Some(url) = path.to_str().filter(|url| local::located(url)) {
            return Download::new(url).map(Self::Url);
        }
        local::directory(CWD, path)
            .map(Self::Directory)
            .map_err(|error| refuse(directory_code, error.reason))
    }

    pub(crate) fn head(&self) -> Result<Vec<u8>> {
        let path = Path::new(HEAD_FILE);
        let unavailable = "toolchain.offline";
        match self {
            Self::Directory(root) => release::read_at(root, path, HEAD_LIMIT, "head", unavailable),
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
            Self::Directory(root) => release::read_record(root, path),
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
        match self {
            Self::Directory(root) => release::read_blob(root, hash, size),
            Self::Url(url) => {
                if !hex(hash, 64) {
                    return Err(refuse(
                        "toolchain.hash-mismatch",
                        "expected a lowercase SHA-256 hash",
                    ));
                }
                let bounds = if size.is_some() {
                    "toolchain.archive-size"
                } else {
                    "toolchain.archive-truncated"
                };
                let path = blob_path(hash);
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

pub(crate) struct Download<'a> {
    base: &'a str,
    protocol: &'static str,
    deadline: Instant,
}

const MAX_TIME_MS: u64 = 60_000;

impl<'a> Download<'a> {
    fn new(base: &'a str) -> Result<Self> {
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
            "http"
                if (cfg!(debug_assertions)
                    || std::env::var_os("EXACT_TOOLCHAIN_TEST_LOOPBACK_HTTP")
                        .is_some_and(|v| v == "1"))
                    && authority
                        .parse::<SocketAddr>()
                        .is_ok_and(|addr| addr.ip().is_loopback()) =>
            {
                "=http"
            }
            _ => return Err(invalid()),
        };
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
        Ok(Self {
            base: base.trim_end_matches('/'),
            protocol,
            deadline: Instant::now() + Duration::from_millis(millis),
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
        let timeout = || {
            named(
                "toolchain.origin-timeout",
                "retry with an origin that can serve the update within the fetch deadline",
            )
        };
        let too_big = || {
            refuse(
                bounds,
                format!("{}: serve at most {limit} bytes", path.display()),
            )
        };
        let left = self
            .deadline
            .saturating_duration_since(Instant::now())
            .as_millis();
        if left == 0 {
            return Err(timeout());
        }
        let seconds = format!("{}.{:03}", left / 1000, left % 1000);
        let url = format!("{}/{}", self.base, path.display());
        // Disable curlrc, redirects, URL globs and proxy routing. Curl owns TLS and network
        // timeouts. The pipe has its own bound even with curl versions that trust length headers.
        let mut child = Command::new("curl")
            .args([
                "-q",
                "--silent",
                "--fail",
                "--globoff",
                "--noproxy",
                "*",
                "--proto",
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
        let mut bytes = Vec::new();
        let read = stdout.take(limit + 1).read_to_end(&mut bytes);
        if read.is_err() || bytes.len() as u64 > limit {
            let _ = child.kill();
        }
        let output = child.wait_with_output().map_err(io)?;
        read.map_err(|_| {
            named(
                "toolchain.origin-truncated",
                "retry with an origin serving the complete object",
            )
        })?;
        if output.stderr.len() == 3 && output.stderr[0] == b'3' {
            return Err(named(
                "toolchain.origin-redirect",
                "configure the final origin URL directly",
            ));
        }
        if bytes.len() as u64 > limit || output.status.code() == Some(63) {
            return Err(too_big());
        }
        match output.status.code() {
            Some(0) if output.stderr == b"200" => {
                observe("read", kind, bytes.len());
                Ok(bytes)
            }
            Some(3) => Err(named(
                "toolchain.origin-invalid",
                "configure a valid HTTPS origin URL",
            )),
            Some(28) => Err(timeout()),
            Some(5..=7) => Err(named(
                "toolchain.origin-connection",
                "make the configured origin reachable and retry",
            )),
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
