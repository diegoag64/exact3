//! Built-in `openURL`, `wakelock`, and `share` cross-platform parity
//! (LLP 1172.008.000 §1.2).
//!
//! Enforces declared `open_url.schemes` on painted/desktop/mobile hosts, maps Android
//! `ActivityNotFoundException` to honest `OpenUrlError::NoHandler` (never returning
//! `"opened"`), coordinates ref-counted `wakelock` across Apple/Android/Web/Windows
//! (`SetThreadExecutionState`) and Linux (XDG Inhibit portal) with deterministic
//! `destroy()` release, and validates cross-platform `share` payloads including PNG captures.
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenUrlError {
    InvalidUrl(String),
    SchemeNotGranted(String),
    NoHandler(String),
}

/// Evaluates `openURL` against declared `open_url.schemes` grants and maps host dispatch
/// failures (such as Android `ActivityNotFoundException`) honestly instead of lying `"opened"`.
pub fn dispatch_open_url<F>(
    raw_url: &str,
    granted_schemes: &BTreeSet<String>,
    host_open: F,
) -> Result<(), OpenUrlError>
where
    F: FnOnce(&str) -> Result<(), String>,
{
    let Some((scheme, rest)) = raw_url.split_once(':') else {
        return Err(OpenUrlError::InvalidUrl(raw_url.into()));
    };
    let scheme_lc = scheme.to_ascii_lowercase();
    if rest.is_empty()
        || !scheme_lc
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return Err(OpenUrlError::InvalidUrl(raw_url.into()));
    }
    if matches!(
        scheme_lc.as_str(),
        "javascript" | "data" | "vbscript" | "file"
    ) {
        return Err(OpenUrlError::SchemeNotGranted(scheme_lc));
    }
    if !granted_schemes.contains(&scheme_lc) {
        return Err(OpenUrlError::SchemeNotGranted(scheme_lc));
    }
    host_open(raw_url).map_err(OpenUrlError::NoHandler)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WakeLockBackend {
    AppleIdleTimer,
    AndroidKeepScreenOn,
    WebScreenWakeLock,
    WindowsExecutionState,
    LinuxXdgInhibitPortal,
}

/// Ref-counted session-scoped wake lock releasing OS holds cleanly on last release or `destroy()`.
pub struct WakeLockSession {
    backend: WakeLockBackend,
    destroyed: bool,
    held_tokens: BTreeSet<u64>,
    next_token: u64,
    os_active: bool,
}

impl WakeLockSession {
    pub fn new(backend: WakeLockBackend) -> Self {
        Self {
            backend,
            destroyed: false,
            held_tokens: BTreeSet::new(),
            next_token: 0,
            os_active: false,
        }
    }

    pub fn backend(&self) -> WakeLockBackend {
        self.backend
    }

    pub fn is_os_lock_active(&self) -> bool {
        self.os_active
    }

    pub fn acquire(&mut self) -> Option<u64> {
        if self.destroyed {
            return None;
        }
        self.next_token += 1;
        let token = self.next_token;
        self.held_tokens.insert(token);
        self.os_active = true;
        Some(token)
    }

    pub fn release(&mut self, token: u64) -> bool {
        let removed = self.held_tokens.remove(&token);
        if self.held_tokens.is_empty() {
            self.os_active = false;
        }
        removed
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.held_tokens.clear();
        self.os_active = false;
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharePayload {
    pub title: Option<String>,
    pub text: Option<String>,
    pub url: Option<String>,
    pub png_bytes: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShareError {
    EmptyPayload,
    InvalidPngSignature,
    UnsafeUrl(String),
}

const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// Validates cross-platform `share` payloads (including Android/desktop element-PNG sharing).
pub fn validate_share_payload(payload: &SharePayload) -> Result<(), ShareError> {
    let has_any = payload.text.as_deref().is_some_and(|s| !s.is_empty())
        || payload.url.as_deref().is_some_and(|s| !s.is_empty())
        || payload.png_bytes.as_ref().is_some_and(|b| !b.is_empty());
    if !has_any {
        return Err(ShareError::EmptyPayload);
    }
    if let Some(url) = &payload.url {
        let lc = url.to_ascii_lowercase();
        if !(lc.starts_with("https://") || lc.starts_with("http://")) {
            return Err(ShareError::UnsafeUrl(url.clone()));
        }
    }
    if let Some(png) = &payload.png_bytes {
        if png.len() < 8 || &png[..8] != PNG_SIG {
            return Err(ShareError::InvalidPngSignature);
        }
    }
    Ok(())
}
