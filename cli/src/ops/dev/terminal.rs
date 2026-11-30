//! Signal-safe terminal mode guard for `exact dev` (LLP 1199 D1).
//! Uses `stty` with explicit inherited stdin and `-isig` so Ctrl+C arrives as byte 0x03
//! and exits through orderly cleanup rather than terminating without restoring the TTY.

use std::io::IsTerminal;

#[cfg(unix)]
use std::process::{Command, Stdio};

pub struct TerminalGuard {
    #[cfg(unix)]
    saved: Option<String>,
}

impl TerminalGuard {
    pub fn enter() -> Result<Self, String> {
        #[cfg(unix)]
        {
            if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
                return Ok(Self { saved: None });
            }
            let out = Command::new("stty")
                .arg("-g")
                .stdin(Stdio::inherit())
                .output()
                .map_err(|e| format!("cannot read terminal state with stty: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "stty -g failed: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
            let saved = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let mut guard = Self {
                saved: Some(saved.clone()),
            };
            if let Err(err) = guard.apply_raw() {
                guard.restore();
                return Err(err);
            }
            // Restore the terminal before `cli::main`'s panic hook calls `process::exit`
            // (and under `panic = "abort"` in release builds).
            let prev_hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                restore_mode(&saved);
                prev_hook(info);
            }));
            Ok(guard)
        }
        #[cfg(not(unix))]
        {
            Ok(Self {})
        }
    }

    pub fn is_raw(&self) -> bool {
        #[cfg(unix)]
        {
            self.saved.is_some()
        }
        #[cfg(not(unix))]
        {
            false
        }
    }

    #[cfg(unix)]
    fn apply_raw(&self) -> Result<(), String> {
        let status = Command::new("stty")
            .args(["-icanon", "-echo", "-isig", "min", "0", "time", "1"])
            .stdin(Stdio::inherit())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("cannot enter raw terminal mode: {e}"))?;
        if !status.success() {
            return Err("stty failed to configure interactive mode".into());
        }
        Ok(())
    }

    /// Temporarily restore canonical terminal mode while running a blocking prompt (e.g. picker).
    pub fn suspend<T>(&mut self, f: impl FnOnce() -> T) -> T {
        #[cfg(unix)]
        {
            if let Some(ref saved) = self.saved {
                restore_mode(saved);
            }
            let result = f();
            if self.saved.is_some() {
                let _ = self.apply_raw();
            }
            result
        }
        #[cfg(not(unix))]
        {
            f()
        }
    }

    pub fn restore(&mut self) {
        #[cfg(unix)]
        if let Some(saved) = self.saved.take() {
            restore_mode(&saved);
        }
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

#[cfg(unix)]
fn restore_mode(saved: &str) {
    let _ = Command::new("stty")
        .arg(saved)
        .stdin(Stdio::inherit())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn interactive_tty() -> bool {
    std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal()
        && std::env::var_os("CI").is_none()
        && std::env::var_os("EXACT_NON_INTERACTIVE").is_none()
}
