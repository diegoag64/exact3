//! Process list sources (`DemoSource`, `PsSource`) and `ps` output parsing.

/// Maximum number of `ps` output lines parsed in a single read.
const MAX_PS_LINES: usize = 50_000;

/// One sampled process row.
#[derive(Clone, Debug)]
pub struct ProcInfo {
    pub pid: u32,
    pub user: String,
    pub cpu: f32,
    pub mem: f32,
    pub state: String,
    pub command: String,
    pub full: String,
    /// Thread count when available from the OS (`None` renders as `"n/a"`).
    pub threads: Option<u32>,
    pub rss_kb: u64,
}

/// One full machine readout backing a `snapshot(...)` resource call.
#[derive(Clone, Debug)]
pub struct Readout {
    pub procs: Vec<ProcInfo>,
    pub host: String,
    pub uptime: String,
    pub error: Option<String>,
}

/// Injectable process-list provider; the seam deterministic tests use.
pub trait ProcSource {
    fn read(&mut self) -> Readout;

    /// On-demand thread count lookup for a single inspected PID (used on platforms
    /// where the bulk `ps` scan does not include thread counts).
    fn threads_for(&mut self, _pid: u32) -> Option<u32> {
        None
    }
}

/// Fixed offline rows whose CPU values jitter deterministically per tick.
pub struct DemoSource {
    tick: u64,
}

impl DemoSource {
    pub fn new() -> Self {
        Self { tick: 0 }
    }

    fn rows(tick: u64) -> Vec<ProcInfo> {
        let base = [
            (
                412,
                "root",
                48.2,
                3.1,
                "R",
                "renderd",
                "/sbin/renderd --gpu",
                6,
                81200,
            ),
            (
                7,
                "root",
                2.1,
                31.4,
                "S",
                "cacheman",
                "/usr/sbin/cacheman --warm",
                3,
                512000,
            ),
            (1, "root", 0.0, 0.4, "S", "init", "/sbin/init", 1, 2400),
            (
                2204,
                "ops",
                12.6,
                5.9,
                "R",
                "tui-monitor",
                "/bin/tui-monitor --demo",
                4,
                96400,
            ),
            (
                334,
                "ops",
                8.4,
                9.2,
                "S",
                "editor",
                "/bin/editor --wait",
                5,
                132000,
            ),
            (
                98,
                "svc",
                0.3,
                1.1,
                "S",
                "agent",
                "/bin/agent run",
                2,
                14800,
            ),
            (
                1501,
                "ops",
                22.9,
                4.5,
                "R",
                "builder",
                "/bin/builder --jobs 8",
                9,
                72400,
            ),
            (
                76,
                "svc",
                0.1,
                0.6,
                "S",
                "cron",
                "/usr/sbin/cron -f",
                1,
                3200,
            ),
            (
                903,
                "ops",
                5.7,
                14.8,
                "S",
                "browser",
                "/bin/browser --headless",
                11,
                402000,
            ),
            (
                45,
                "root",
                1.2,
                2.4,
                "S",
                "diskd",
                "/usr/sbin/diskd",
                2,
                18700,
            ),
            (
                610,
                "svc",
                15.3,
                3.4,
                "R",
                "syncd",
                "/bin/syncd --loop",
                3,
                44800,
            ),
            (
                201,
                "ops",
                0.8,
                6.9,
                "S",
                "noted",
                "/bin/noted --index",
                2,
                88300,
            ),
        ];
        base.into_iter()
            .map(
                |(pid, user, cpu, mem, state, command, full, threads, rss_kb)| {
                    let jitter = ((tick * 13 + pid as u64 * 7) % 11) as f32 * 0.3;
                    ProcInfo {
                        pid,
                        user: user.into(),
                        cpu: cpu + jitter,
                        mem,
                        state: state.into(),
                        command: command.into(),
                        full: full.into(),
                        threads: Some(threads),
                        rss_kb,
                    }
                },
            )
            .collect()
    }
}

impl Default for DemoSource {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcSource for DemoSource {
    fn read(&mut self) -> Readout {
        let rows = Self::rows(self.tick);
        self.tick += 1;
        Readout {
            procs: rows,
            host: "demo-host".into(),
            uptime: "up 3d 4h".into(),
            error: None,
        }
    }
}

/// Live Unix reader over `ps`; surfaces read errors explicitly instead of
/// falling back to synthetic demo rows.
pub struct PsSource {
    host: String,
}

impl PsSource {
    pub fn new() -> Self {
        Self { host: host_name() }
    }

    fn read_live(&self) -> Readout {
        #[cfg(target_os = "linux")]
        let (args, has_nlwp) = (
            ["-eo", "pid=,pcpu=,pmem=,rss=,stat=,nlwp=,user=,args="],
            true,
        );
        #[cfg(not(target_os = "linux"))]
        let (args, has_nlwp) = (["-axo", "pid=,pcpu=,pmem=,rss=,stat=,user=,args="], false);

        let output = match std::process::Command::new("ps").args(args).output() {
            Ok(out) => out,
            Err(err) => {
                return Readout {
                    procs: Vec::new(),
                    host: self.host.clone(),
                    uptime: up_time(),
                    error: Some(format!("failed to execute `ps`: {err}")),
                };
            }
        };
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = stderr.trim();
            let msg = if detail.is_empty() {
                format!("`ps` exited with status {}", output.status)
            } else {
                format!("`ps` failed: {detail}")
            };
            return Readout {
                procs: Vec::new(),
                host: self.host.clone(),
                uptime: up_time(),
                error: Some(msg),
            };
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let procs = if has_nlwp {
            parse_ps_output_nlwp(&text)
        } else {
            parse_ps_output(&text)
        };
        if procs.is_empty() {
            return Readout {
                procs,
                host: self.host.clone(),
                uptime: up_time(),
                error: Some("`ps` returned no parseable process rows".into()),
            };
        }
        Readout {
            procs,
            host: self.host.clone(),
            uptime: up_time(),
            error: None,
        }
    }
}

impl Default for PsSource {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcSource for PsSource {
    fn read(&mut self) -> Readout {
        self.read_live()
    }

    fn threads_for(&mut self, pid: u32) -> Option<u32> {
        query_threads_of(pid)
    }
}

/// Parse `ps` output formatted as `pid=,pcpu=,pmem=,rss=,stat=,user=,args=`.
///
/// Individual malformed lines are skipped rather than aborting the entire list.
/// Comma decimal separators (e.g. `"12,3"`) are accepted, and executable names
/// are extracted cleanly from spaced paths and bracketed kernel threads.
pub fn parse_ps_output(text: &str) -> Vec<ProcInfo> {
    parse_ps_lines(text, false)
}

/// Parse `ps` output formatted as `pid=,pcpu=,pmem=,rss=,stat=,nlwp=,user=,args=`.
pub fn parse_ps_output_nlwp(text: &str) -> Vec<ProcInfo> {
    parse_ps_lines(text, true)
}

fn parse_ps_lines(text: &str, has_nlwp: bool) -> Vec<ProcInfo> {
    let mut procs = Vec::new();
    for line in text.lines().take(MAX_PS_LINES) {
        let Some(info) = parse_ps_line(line, has_nlwp) else {
            continue;
        };
        procs.push(info);
    }
    procs
}

fn next_token(s: &str) -> Option<(&str, &str)> {
    let trimmed = s.trim_start();
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.find(char::is_whitespace) {
        Some(idx) => Some((&trimmed[..idx], &trimmed[idx..])),
        None => Some((trimmed, "")),
    }
}

fn parse_f32_locale(s: &str) -> Option<f32> {
    let v = if s.contains(',') {
        s.replace(',', ".").parse::<f32>().ok()?
    } else {
        s.parse::<f32>().ok()?
    };
    if v.is_finite() && v >= 0.0 {
        Some(v)
    } else {
        None
    }
}

fn parse_ps_line(line: &str, has_nlwp: bool) -> Option<ProcInfo> {
    let (pid_s, rest) = next_token(line)?;
    let pid: u32 = pid_s.parse().ok()?;
    let (cpu_s, rest) = next_token(rest)?;
    let (mem_s, rest) = next_token(rest)?;
    let (rss_s, rest) = next_token(rest)?;
    let (stat_s, rest) = next_token(rest)?;
    let (threads, rest) = if has_nlwp {
        let (nlwp_s, r) = next_token(rest)?;
        let n = nlwp_s.parse::<u32>().ok().filter(|&v| v > 0);
        (n, r)
    } else {
        (None, rest)
    };
    let (user_s, rest) = next_token(rest)?;
    let args = rest.trim();
    if args.is_empty() {
        return None;
    }
    let cpu = parse_f32_locale(cpu_s)?;
    let mem = parse_f32_locale(mem_s)?;
    let rss_kb: u64 = rss_s.parse().ok()?;
    let state = stat_s.chars().next().unwrap_or('?').to_string();
    let command = extract_command_name(args);
    Some(ProcInfo {
        pid,
        user: user_s.into(),
        cpu,
        mem,
        state,
        command,
        full: args.chars().take(240).collect(),
        threads,
        rss_kb,
    })
}

/// Extract the display executable name from a `ps` `args=` or `comm=` string.
///
/// Preserves bracketed kernel thread names (`[kworker/0:0]`), strips login-shell
/// leading dashes (`-zsh` -> `zsh`), and handles macOS bundle paths containing
/// spaces (`/Applications/QA Sample.app/Contents/MacOS/QA Sample --flag` ->
/// `QA Sample`).
pub fn extract_command_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "?".into();
    }
    if trimmed.starts_with('[') {
        if let Some(end) = trimmed.find(']') {
            return trimmed[..=end].into();
        }
        return trimmed.split_whitespace().next().unwrap_or(trimmed).into();
    }
    // Truncate at flag or path-argument boundary (` -` or ` /`) to isolate the
    // executable path when the path itself contains spaces.
    let mut cut = trimmed.len();
    for sep in [" -", " /"] {
        if let Some(pos) = trimmed.find(sep) {
            if pos > 0 && pos < cut {
                cut = pos;
            }
        }
    }
    let head = trimmed[..cut].trim_end();
    let spaced_path = head.contains("/Contents/MacOS/")
        || head
            .find(char::is_whitespace)
            .is_some_and(|sp| head[sp..].contains('/'));
    if spaced_path {
        let base = head.rsplit('/').next().unwrap_or(head).trim();
        if !base.is_empty() {
            return base.into();
        }
    }
    let first = trimmed.split_whitespace().next().unwrap_or("?");
    let stripped = first.trim_start_matches('-');
    let base = stripped.rsplit('/').next().unwrap_or(stripped);
    if base.is_empty() {
        first.into()
    } else {
        base.into()
    }
}

fn query_threads_of(pid: u32) -> Option<u32> {
    #[cfg(target_os = "linux")]
    {
        let path = format!("/proc/{pid}/status");
        if let Ok(text) = std::fs::read_to_string(path) {
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("Threads:") {
                    if let Ok(n) = rest.trim().parse::<u32>() {
                        if n > 0 {
                            return Some(n);
                        }
                    }
                }
            }
        }
        None
    }
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("ps")
            .args(["-M", "-p", &pid.to_string()])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let count = text
            .lines()
            .skip(1)
            .filter(|l| !l.trim().is_empty())
            .count();
        if count > 0 {
            Some(count as u32)
        } else {
            None
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

fn host_name() -> String {
    for key in ["HOSTNAME", "HOST"] {
        if let Ok(v) = std::env::var(key) {
            let v = v.trim();
            if !v.is_empty() {
                return v.into();
            }
        }
    }
    if let Ok(v) = std::fs::read_to_string("/etc/hostname") {
        let v = v.trim();
        if !v.is_empty() {
            return v.into();
        }
    }
    if let Ok(out) = std::process::Command::new("hostname").output() {
        if out.status.success() {
            let v = String::from_utf8_lossy(&out.stdout);
            let v = v.trim();
            if !v.is_empty() {
                return v.into();
            }
        }
    }
    #[cfg(target_os = "macos")]
    if let Ok(out) = std::process::Command::new("scutil")
        .args(["--get", "LocalHostName"])
        .output()
    {
        if out.status.success() {
            let v = String::from_utf8_lossy(&out.stdout);
            let v = v.trim();
            if !v.is_empty() {
                return v.into();
            }
        }
    }
    "unknown".into()
}

fn up_time() -> String {
    #[cfg(target_os = "linux")]
    if let Ok(text) = std::fs::read_to_string("/proc/uptime") {
        if let Some(secs) = text
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<f64>().ok())
        {
            return format_duration(secs as u64);
        }
    }
    #[cfg(target_os = "macos")]
    if let Ok(out) = std::process::Command::new("sysctl")
        .args(["-n", "kern.boottime"])
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        if let Some(start) = parse_boot_sec(&text) {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(start);
            return format_duration(now.saturating_sub(start));
        }
    }
    "up --".into()
}

#[cfg(target_os = "macos")]
fn parse_boot_sec(text: &str) -> Option<u64> {
    let key = "sec = ";
    let at = text.find(key)? + key.len();
    let rest = text[at..].trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse::<u64>().ok()
}

fn format_duration(total_secs: u64) -> String {
    let days = total_secs / 86_400;
    let hours = total_secs % 86_400 / 3_600;
    let mins = total_secs % 3_600 / 60;
    if days > 0 {
        format!("up {days}d {hours}h")
    } else if hours > 0 {
        format!("up {hours}h {mins}m")
    } else {
        format!("up {mins}m")
    }
}
