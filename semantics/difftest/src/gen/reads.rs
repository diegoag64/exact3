//! Reads after writes (LLP 1172.013 Q9). Reads in an action see the state
//! before it, so a read after an assignment is refused, directly, through a
//! derive or through a called action. A body records the slots each path
//! assigns; a read of one of them, or of a derive over one, reads a
//! binding taken at the top of the body (`let s0Was = s0`), which is the
//! value the read saw before the rule. A call whose callee reads what the
//! path has assigned is not written.

use super::Gen;

impl Gen<'_> {
    /// `path` (a name and its fields) as the body being written may read it:
    /// through the snapshot binding of its first name when that is stale.
    pub(crate) fn readable(&mut self, path: &str) -> String {
        let root = path.split('.').next().unwrap_or(path);
        #[cfg(test)]
        if self.size.stale_reads {
            return path.to_string();
        }
        if !self.stale(root) {
            return path.to_string();
        }
        if !self.snapshots.iter().any(|n| n == root) {
            self.snapshots.push(root.to_string());
        }
        format!("{root}Was{}", &path[root.len()..])
    }

    /// Whether reading `name` (or calling it, an action) here is a read
    /// after an assignment.
    pub(crate) fn stale(&self, name: &str) -> bool {
        self.written.iter().any(|w| w == name)
            || self
                .reads
                .get(name)
                .is_some_and(|r| r.iter().any(|n| self.written.contains(n)))
    }

    /// Record that the path assigns `slot`.
    pub(crate) fn wrote(&mut self, slot: &str) {
        if !self.written.iter().any(|w| w == slot) {
            self.written.push(slot.to_string());
        }
    }

    /// After a branch: what either arm assigned (the other arm's is in
    /// `written`).
    pub(crate) fn join_written(&mut self, arm: Vec<String>) {
        for s in arm {
            self.wrote(&s);
        }
    }

    /// The snapshot bindings the body read, as its first lines.
    pub(crate) fn snapshot_lets(&mut self, pad: &str) -> String {
        std::mem::take(&mut self.snapshots)
            .iter()
            .map(|n| format!("{pad}let {n}Was = {n}\n"))
            .collect()
    }

    /// Record what the derive or action `name`, written as `text`, reads.
    pub(crate) fn note_reads(&mut self, name: &str, text: &str) {
        let mut out: Vec<String> = Vec::new();
        for t in names(text) {
            let more = self.reads.get(&t).cloned().unwrap_or_default();
            for n in std::iter::once(t).chain(more) {
                if !out.contains(&n) {
                    out.push(n);
                }
            }
        }
        self.reads.insert(name.to_string(), out);
    }
}

/// The names `text` reads: every identifier but a field after `.` and the
/// target of an assignment that starts a line. More than the reads (a
/// binding's or a function's name) only narrows what is called.
fn names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_start();
        let start = match line.split_once(" = ") {
            Some((target, _)) if is_name(target) && target != "let" => target.len() + 3,
            _ => 0,
        };
        let bytes = line.as_bytes();
        let mut i = start;
        while i < bytes.len() {
            if is_start(bytes[i]) && (i == 0 || !is_part(bytes[i - 1])) {
                let j = (i..bytes.len())
                    .find(|&j| !is_part(bytes[j]))
                    .unwrap_or(bytes.len());
                if i == 0 || bytes[i - 1] != b'.' {
                    out.push(line[i..j].to_string());
                }
                i = j;
            } else {
                i += 1;
            }
        }
    }
    out
}

fn is_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_part(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_name(s: &str) -> bool {
    !s.is_empty() && is_start(s.as_bytes()[0]) && s.bytes().all(is_part)
}
