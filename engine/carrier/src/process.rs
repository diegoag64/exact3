//! The session's end of the pipe: a carrier process, each answer heard on a thread of its
//! own, and its end heard once.
use crate::{Answered, Asked, MARK};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};

/// What the session hears from a carrier.
#[derive(Debug, PartialEq)]
pub enum Heard {
    Answered(Answered),
    /// Its output closed, or carried a marked line that is not an answer: it answers no
    /// more, and what it was asked is unanswered.
    Ended(String),
}

/// A running carrier. Dropping it ends the process.
pub struct Carrier {
    child: Child,
    input: ChildStdin,
}

impl Carrier {
    /// Start `command` and hear each answer, then its end, through `heard`.
    pub fn start(
        mut command: Command,
        heard: impl Fn(Heard) + Send + 'static,
    ) -> Result<Self, String> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|e| format!("the carrier did not start: {e}"))?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let (Some(input), Some(output)) = (input, output) else {
            return Err("the carrier's pipes were not opened".into());
        };
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                let Some(json) = line.strip_prefix(MARK) else {
                    continue;
                };
                match serde_json::from_str(json) {
                    Ok(answered) => heard(Heard::Answered(answered)),
                    Err(e) => {
                        return heard(Heard::Ended(format!(
                            "it wrote an answer that does not decode: {e}"
                        )))
                    }
                }
            }
            heard(Heard::Ended("its output closed".into()));
        });
        Ok(Self { child, input })
    }

    /// Ask a call; refused when the carrier no longer reads.
    pub fn ask(&mut self, asked: &Asked) -> Result<(), String> {
        let line = serde_json::to_string(asked).expect("a call encodes");
        let written = writeln!(self.input, "{line}").and_then(|()| self.input.flush());
        written.map_err(|e| format!("the carrier does not read: {e}"))
    }

    /// End the process and say how it ended.
    pub fn end(mut self) -> String {
        let _ = self.child.kill();
        match self.child.wait() {
            Ok(status) => status.to_string(),
            Err(e) => e.to_string(),
        }
    }
}

impl Drop for Carrier {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
