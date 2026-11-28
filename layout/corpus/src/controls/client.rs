//! The pinned browser, driven through the corpus's browser script with the
//! controls' own markup.
use crate::geometry::{Frame, Frames};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

pub struct Client {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Client {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn start() -> Result<Self, String> {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/browser-v2.mjs");
        Self::start_with(&script, &[])
    }

    pub(super) fn start_with(script: &Path, args: &[&str]) -> Result<Self, String> {
        let mut child = Command::new("bun")
            .arg(script)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("start Bun for the pinned browser: {e}"))?;
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut client = Self {
            child,
            input,
            output,
        };
        if client.line()? != "ready" {
            return Err("unexpected browser startup response".into());
        }
        Ok(client)
    }

    fn line(&mut self) -> Result<String, String> {
        let mut line = String::new();
        let n = self
            .output
            .read_line(&mut line)
            .map_err(|e| format!("read browser: {e}"))?;
        if n == 0 {
            return Err("browser exited before replying; see its diagnostic".into());
        }
        Ok(line.trim_end().to_owned())
    }

    #[cfg(test)]
    pub fn intervals(&mut self, pages: &[String]) -> Result<Vec<Vec<Option<[i32; 4]>>>, String> {
        writeln!(
            self.input.as_mut().unwrap(),
            "{}",
            json!({"intervals": pages})
        )
        .map_err(|e| format!("write endpoint request: {e}"))?;
        serde_json::from_str(&self.line()?).map_err(|e| format!("read endpoints: {e}"))
    }

    /// The frames of every `data-box` in each page, in box order.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn capture(&mut self, pages: &[String], counts: &[usize]) -> Result<Vec<Frames>, String> {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{}", json!({ "documents": pages }))
            .map_err(|e| format!("write browser request: {e}"))?;
        let output: Value = serde_json::from_str(&self.line()?)
            .map_err(|e| format!("invalid browser response: {e}"))?;
        let cases = output
            .as_array()
            .ok_or("browser returned no document list")?;
        if cases.len() != pages.len() {
            return Err("browser returned the wrong number of documents".into());
        }
        cases
            .iter()
            .zip(counts)
            .map(|(case, &count)| {
                let boxes = case.as_array().ok_or("browser returned no box list")?;
                if boxes.len() != count {
                    return Err(format!("browser returned {} of {count} boxes", boxes.len()));
                }
                boxes.iter().map(frame).collect()
            })
            .collect()
    }
}

pub fn frame(value: &Value) -> Result<Option<Frame>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let values = value.as_array().ok_or("browser frame was not an array")?;
    let n: Vec<i32> = values
        .iter()
        .map(|v| v.as_i64().and_then(|n| i32::try_from(n).ok()))
        .collect::<Option<_>>()
        .ok_or("invalid layout unit in a browser frame")?;
    let [x, y, w, h, sw, sh] = n[..] else {
        return Err("browser frame needs four coordinates and two extents".into());
    };
    Ok(Some(Frame::new([x, y, w, h], [sw, sh], None)))
}

impl Drop for Client {
    fn drop(&mut self) {
        drop(self.input.take());
        let _ = self.child.wait();
    }
}
