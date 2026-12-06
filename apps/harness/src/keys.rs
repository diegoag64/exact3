//! Provider API keys: environment first, then `<dir>/keys` (`KEY=VALUE` lines,
//! mode 0600, other lines preserved). Keys never enter transcripts or `Debug` output.
//!
//! Adapted from `exact2` (`apps/harness/data/src/keys.rs`, commit
//! `c789d844475fdefb1223ad495f445928167cf934`, oracle: mode-0600 key round-trip tests).

use std::collections::BTreeMap;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Environment variable names managed by the harness.
pub const NAMES: [&str; 4] = [
    "OPENROUTER_API_KEY",
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "OLLAMA_HOST",
];

/// Map provider slug to its environment variable name.
pub fn var_for(provider: &str) -> Option<&'static str> {
    match provider {
        "openrouter" => Some("OPENROUTER_API_KEY"),
        "anthropic" => Some("ANTHROPIC_API_KEY"),
        "openai" => Some("OPENAI_API_KEY"),
        _ => None,
    }
}

/// Default config directory: `$HOME/.config/exact-harness`.
pub fn default_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty())?;
    Some(Path::new(&home).join(".config").join("exact-harness"))
}

/// In-memory and optional disk-backed provider keys.
#[derive(Clone, Default)]
pub struct Keys {
    values: BTreeMap<String, String>,
    dir: Option<PathBuf>,
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keys")
            .field("names", &self.values.keys().collect::<Vec<_>>())
            .finish()
    }
}

fn parse(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            if l.starts_with('#') {
                return None;
            }
            let (k, v) = l.strip_prefix("export ").unwrap_or(l).split_once('=')?;
            let v = v.trim().trim_matches(['"', '\'']).trim();
            (!v.is_empty()).then(|| (k.trim().to_string(), v.to_string()))
        })
        .collect()
}

impl Keys {
    pub fn load(dir: Option<PathBuf>) -> Self {
        let file = dir
            .as_ref()
            .and_then(|d| std::fs::read_to_string(d.join("keys")).ok())
            .map(|t| parse(&t))
            .unwrap_or_default();
        let mut values = BTreeMap::new();
        for name in NAMES {
            let env = std::env::var(name).ok().filter(|v| !v.trim().is_empty());
            if let Some(v) = env.or_else(|| file.get(name).cloned()) {
                values.insert(name.to_string(), v.trim().to_string());
            }
        }
        Self { values, dir }
    }

    pub fn has(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }

    pub fn secrets(&self) -> Vec<String> {
        self.values
            .iter()
            .filter(|(k, v)| *k != "OLLAMA_HOST" && v.len() >= 6)
            .map(|(_, v)| v.clone())
            .collect()
    }

    pub fn set(&mut self, name: &str, value: &str) -> Result<(), String> {
        let value = value.trim();
        if value.is_empty() {
            self.values.remove(name);
        } else {
            self.values.insert(name.to_string(), value.to_string());
        }
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        write_line(dir, name, value)
    }
}

/// Rewrite `dir/keys` with `name=value` (or remove when empty), preserving all other
/// lines and enforcing mode `0600` on Unix.
pub fn write_line(dir: &Path, name: &str, value: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    #[cfg(unix)]
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    let path = dir.join("keys");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = Vec::new();
    let mut placed = false;
    for line in old.lines() {
        let t = line.trim_start();
        let key = t.strip_prefix("export ").unwrap_or(t);
        let mine =
            key.split_once('=').is_some_and(|(k, _)| k.trim() == name) && !t.starts_with('#');
        if !mine {
            lines.push(line.to_string());
        } else if !placed && !value.is_empty() {
            lines.push(format!("{name}={value}"));
            placed = true;
        }
    }
    if !placed && !value.is_empty() {
        lines.push(format!("{name}={value}"));
    }
    let mut text = lines.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    let fail = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let mut file = opts.open(&path).map_err(fail)?;
    #[cfg(unix)]
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(fail)?;
    file.write_all(text.as_bytes()).map_err(fail)
}

/// Replace any secret substring in `text` with `"[redacted]"`.
pub fn scrub(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_string();
    for s in secrets {
        if !s.is_empty() && out.contains(s.as_str()) {
            out = out.replace(s.as_str(), "[redacted]");
        }
    }
    out
}
