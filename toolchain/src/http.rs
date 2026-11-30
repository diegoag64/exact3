//! Embedded Rust HTTP/TLS client replacing external `curl` subprocesses (LLP 1193 D2.1).
use crate::{refuse, Result};
use std::{
    io::{BufReader, Read},
    net::SocketAddr,
    path::Path,
    sync::Arc,
    time::Duration,
};

fn build_tls_config(ca_bundle: Option<&Path>) -> Result<ureq::tls::TlsConfig> {
    let roots = if let Some(path) = ca_bundle {
        let file = std::fs::File::open(path).map_err(|e| {
            refuse(
                "toolchain.origin-tls",
                format!("cannot read custom CA bundle {}: {e}", path.display()),
            )
        })?;
        let mut reader = BufReader::new(file);
        let mut certs = Vec::new();
        for item in rustls_pemfile::certs(&mut reader) {
            let der = item.map_err(|e| {
                refuse(
                    "toolchain.origin-tls",
                    format!("invalid PEM certificate in {}: {e}", path.display()),
                )
            })?;
            certs.push(ureq::tls::Certificate::from_der(der.as_ref()).to_owned());
        }
        if certs.is_empty() {
            return Err(refuse(
                "toolchain.origin-tls",
                format!("no certificates found in {}", path.display()),
            ));
        }
        ureq::tls::RootCerts::Specific(Arc::new(certs))
    } else {
        ureq::tls::RootCerts::PlatformVerifier
    };
    Ok(ureq::tls::TlsConfig::builder().root_certs(roots).build())
}

/// Validates an origin URL: HTTPS-only by default, with plaintext `http://`
/// permitted ONLY on literal loopback IP addresses (`127.0.0.1` / `[::1]`) when
/// `allow_loopback_http` is true (never DNS-resolved `localhost`, LLP 1193 D2.1).
pub fn validate_origin_url(base: &str, allow_loopback_http: bool) -> Result<()> {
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
    match scheme {
        "https" => Ok(()),
        "http"
            if allow_loopback_http
                && authority
                    .parse::<SocketAddr>()
                    .is_ok_and(|addr| addr.ip().is_loopback()) =>
        {
            Ok(())
        }
        _ => Err(invalid()),
    }
}

/// Fetches an optional resource at `url`, returning `Ok(None)` ONLY on confirmed
/// HTTP 404 Not Found. Every other non-200 status (403, 500, 502, 503, ...),
/// redirect, timeout, TLS failure, or transport error returns `Err(...)`.
#[allow(clippy::too_many_arguments)]
pub fn get_bounded_optional(
    url: &str,
    path_label: &str,
    limit: u64,
    timeout: Duration,
    unavailable: &'static str,
    bounds: &'static str,
    allow_loopback_http: bool,
    dev_ca_bundle: Option<&Path>,
) -> Result<Option<Vec<u8>>> {
    validate_origin_url(url, allow_loopback_http)?;
    let named = |code, message: &str| refuse(code, format!("{path_label}: {message}"));
    let too_big = || refuse(bounds, format!("{path_label}: serve at most {limit} bytes"));

    let tls = build_tls_config(dev_ca_bundle)?;
    let config = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .timeout_connect(Some(timeout))
        .timeout_recv_response(Some(timeout))
        .timeout_recv_body(Some(timeout))
        .tls_config(tls)
        .build();
    let agent = config.new_agent();

    let mut response = agent
        .get(url)
        .call()
        .map_err(|err| map_error(err, path_label, unavailable))?;
    let status = response.status().as_u16();
    if (300..400).contains(&status) {
        return Err(named(
            "toolchain.origin-redirect",
            "configure the final origin URL directly",
        ));
    }
    if status == 404 {
        return Ok(None);
    }
    if status != 200 {
        return Err(named(
            unavailable,
            "serve this object from the configured origin and retry",
        ));
    }
    let mut expected_len: Option<u64> = None;
    for v in response.headers().get_all("content-length") {
        let raw = v.to_str().map_err(|_| {
            named(
                "toolchain.origin-truncated",
                "serve a valid decimal Content-Length header",
            )
        })?;
        let trimmed = raw.trim_matches(|c| matches!(c, ' ' | '\t'));
        if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
            return Err(named(
                "toolchain.origin-truncated",
                "serve a valid decimal Content-Length header",
            ));
        }
        let parsed = trimmed.parse::<u64>().map_err(|_| {
            named(
                "toolchain.origin-truncated",
                "serve a valid decimal Content-Length header",
            )
        })?;
        if let Some(prev) = expected_len {
            if prev != parsed {
                return Err(named(
                    "toolchain.origin-truncated",
                    "serve a single consistent Content-Length header",
                ));
            }
        } else {
            expected_len = Some(parsed);
        }
        if parsed > limit {
            return Err(too_big());
        }
    }

    let mut body = Vec::new();
    let read_res = response
        .body_mut()
        .as_reader()
        .take(limit.saturating_add(1))
        .read_to_end(&mut body);
    if let Err(err) = read_res {
        if let Some(ureq_err) = err.get_ref().and_then(|e| e.downcast_ref::<ureq::Error>()) {
            return Err(map_error_ref(ureq_err, path_label, unavailable));
        }
        if matches!(
            err.kind(),
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
        ) {
            return Err(refuse(
                "toolchain.origin-timeout",
                format!(
                    "{path_label}: retry with an origin that can serve the requested object within the fetch deadline"
                ),
            ));
        }
        if err.kind() == std::io::ErrorKind::InvalidData {
            return Err(named(
                "toolchain.origin-tls",
                "use an origin with a TLS certificate trusted by this machine",
            ));
        }
        return Err(named(
            "toolchain.origin-truncated",
            "retry with an origin serving the complete object",
        ));
    }
    if body.len() as u64 > limit {
        return Err(too_big());
    }
    if expected_len.is_some_and(|exp| body.len() as u64 != exp) {
        return Err(named(
            "toolchain.origin-truncated",
            "retry with an origin serving the complete object",
        ));
    }
    Ok(Some(body))
}

/// Fetches `url` with URL policy enforcement at the single public entry,
/// strict redirect refusal, explicit socket/global timeout, zero proxy/PATH
/// dependence, and streaming byte bound `limit` enforced prior to full buffering.
#[allow(clippy::too_many_arguments)]
pub fn get_bounded(
    url: &str,
    path_label: &str,
    limit: u64,
    timeout: Duration,
    unavailable: &'static str,
    bounds: &'static str,
    allow_loopback_http: bool,
    dev_ca_bundle: Option<&Path>,
) -> Result<Vec<u8>> {
    get_bounded_optional(
        url,
        path_label,
        limit,
        timeout,
        unavailable,
        bounds,
        allow_loopback_http,
        dev_ca_bundle,
    )?
    .ok_or_else(|| {
        refuse(
            unavailable,
            format!("{path_label}: serve this object from the configured origin and retry"),
        )
    })
}

fn map_error(err: ureq::Error, path_label: &str, unavailable: &'static str) -> crate::Refusal {
    map_error_ref(&err, path_label, unavailable)
}

fn map_error_ref(err: &ureq::Error, path_label: &str, unavailable: &'static str) -> crate::Refusal {
    let named = |code, message: &str| refuse(code, format!("{path_label}: {message}"));
    match err {
        ureq::Error::Timeout(_) => refuse(
            "toolchain.origin-timeout",
            format!(
                "{path_label}: retry with an origin that can serve the requested object within the fetch deadline"
            ),
        ),
        ureq::Error::Tls(_) => named(
            "toolchain.origin-tls",
            "use an origin with a TLS certificate trusted by this machine",
        ),
        ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::ConnectProxyFailed(_) => named(
            "toolchain.origin-connection",
            "make the configured origin reachable and retry",
        ),
        ureq::Error::Io(io_err)
            if matches!(
                io_err.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) =>
        {
            refuse(
                "toolchain.origin-timeout",
                format!(
                    "{path_label}: retry with an origin that can serve the requested object within the fetch deadline"
                ),
            )
        }
        ureq::Error::Io(io_err)
            if matches!(
                io_err.kind(),
                std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::HostUnreachable
                    | std::io::ErrorKind::NetworkUnreachable
                    | std::io::ErrorKind::AddrNotAvailable
            ) =>
        {
            named(
                "toolchain.origin-connection",
                "make the configured origin reachable and retry",
            )
        }
        ureq::Error::Io(io_err) if io_err.kind() == std::io::ErrorKind::InvalidData => named(
            "toolchain.origin-tls",
            "use an origin with a TLS certificate trusted by this machine",
        ),
        ureq::Error::Io(_) | ureq::Error::BodyStalled | ureq::Error::Protocol(_) => named(
            "toolchain.origin-truncated",
            "retry with an origin serving the complete object",
        ),
        ureq::Error::BadUri(_) => named(
            "toolchain.origin-invalid",
            "configure a valid HTTPS origin URL",
        ),
        _ => named(
            unavailable,
            "serve this object from the configured origin and retry",
        ),
    }
}
