use crate::document::Node;
use crate::geometry::{Frame, Frames};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

pub struct Browser {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Browser {
    pub fn start() -> Result<Self, String> {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/browser.mjs");
        let mut child = Command::new("bun")
            .arg(script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("start Bun for the pinned browser: {e}"))?;
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut browser = Self {
            child,
            input,
            output,
        };
        if browser.line()? != "ready" {
            return Err("unexpected browser startup response".into());
        }
        Ok(browser)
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

    fn request(&mut self, request: Value) -> Result<Value, String> {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{request}").map_err(|e| format!("write browser request: {e}"))?;
        serde_json::from_str(&self.line()?).map_err(|e| format!("invalid browser response: {e}"))
    }

    /// The browser's computed values of `names` for every authored box.
    #[cfg(test)]
    pub fn computed(
        &mut self,
        documents: &[&Node],
        names: &[&str],
    ) -> Result<Vec<Vec<Vec<Option<String>>>>, String> {
        let html: Vec<_> = documents.iter().map(|node| node.browser_html()).collect();
        let output = self.request(json!({ "documents": html, "names": names }))?;
        serde_json::from_value(output).map_err(|e| format!("invalid computed style: {e}"))
    }

    pub fn capture(&mut self, documents: &[&Node]) -> Result<Vec<Frames>, String> {
        let html: Vec<_> = documents.iter().map(|node| node.browser_html()).collect();
        let output = self.request(json!({ "documents": html }))?;
        let cases = output
            .as_array()
            .ok_or("browser did not return a document list")?;
        if cases.len() != documents.len() {
            return Err(format!(
                "browser returned {} of {} documents",
                cases.len(),
                documents.len()
            ));
        }
        cases
            .iter()
            .zip(documents)
            .map(|(case, document)| {
                let boxes = case.as_array().ok_or("browser did not return a box list")?;
                if boxes.len() != document.count() {
                    return Err(format!(
                        "browser returned {} of {} boxes",
                        boxes.len(),
                        document.count()
                    ));
                }
                boxes.iter().map(frame).collect()
            })
            .collect()
    }
}

fn frame(value: &Value) -> Result<Option<Frame>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let values = value.as_array().ok_or("browser frame was not an array")?;
    let read = |i| {
        values
            .get(i)
            .and_then(Value::as_i64)
            .and_then(|n| i32::try_from(n).ok())
            .ok_or_else(|| format!("invalid layout unit at frame index {i}"))
    };
    if values.len() != 6 {
        return Err("browser frame needs four coordinates and two extents".into());
    }
    let rect = [read(0)?, read(1)?, read(2)?, read(3)?];
    let scroll = [read(4)?, read(5)?];
    Ok(Some(Frame { rect, scroll }))
}

impl Drop for Browser {
    fn drop(&mut self) {
        drop(self.input.take());
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        document::control_document,
        engine::{read, Reading},
        geometry::compare,
        property::Property,
    };

    #[test]
    #[ignore = "requires the pinned browser and font"]
    fn browser_property_controls() {
        let mut browser = Browser::start().unwrap();
        let rows: Vec<_> = Property::samples()
            .iter()
            .map(Property::declaration)
            .collect();
        let supported = browser.request(json!({ "properties": rows })).unwrap();
        let support = supported.as_array().unwrap();
        assert_eq!(rows.len(), support.len());
        for (row, supported) in rows.iter().zip(support) {
            assert_eq!(supported.as_bool(), Some(true), "browser rejected {row:?}");
        }
        assert_eq!(rows.len(), 55);
    }

    #[test]
    #[ignore = "requires the pinned browser and font"]
    fn browser_accepts_every_generated_declaration() {
        use crate::generate::{generate, Set};
        use std::collections::BTreeSet;
        // Every generated declaration and every value the reducer can put in
        // its place.
        fn collect(node: &Node, rows: &mut BTreeSet<(&'static str, String)>) {
            let mut pending = node.properties.clone();
            while let Some(property) = pending.pop() {
                pending.extend(property.simpler());
                rows.insert(property.declaration());
            }
            for child in &node.children {
                collect(child, rows);
            }
        }
        let mut rows = BTreeSet::new();
        for set in [Set::Development, Set::HeldOut] {
            for seed in set.seeds() {
                collect(&generate(seed), &mut rows);
            }
        }
        assert!(rows.len() > 300, "failed to enumerate generated CSS");
        let mut browser = Browser::start().unwrap();
        let rows: Vec<_> = rows.into_iter().collect();
        for chunk in rows.chunks(256) {
            let support = browser.request(json!({ "properties": chunk })).unwrap();
            let support = support.as_array().unwrap();
            assert_eq!(support.len(), chunk.len());
            for (row, verdict) in chunk.iter().zip(support) {
                assert_eq!(verdict.as_bool(), Some(true), "CSS parser refused {row:?}");
            }
        }
        println!(
            "Chrome accepted {} distinct generated declarations",
            rows.len()
        );
    }

    #[test]
    #[ignore = "requires the pinned browser and font"]
    fn browser_ahem_wraps_the_same_control_as_the_engine() {
        use crate::property::Size;
        let mut document = Node::default()
            .with(Property::Width(Size::Px(35)))
            .with(Property::FontSize(10))
            .with(Property::LineHeight(12));
        document.text = "XX XX".into();
        let expected = Browser::start()
            .unwrap()
            .capture(&[&document])
            .unwrap()
            .pop()
            .unwrap();
        let Ok(Reading::Frames(actual)) = read(&document) else {
            panic!("engine did not lay out Ahem")
        };
        assert_eq!(
            expected,
            vec![Some(Frame {
                rect: [0, 0, 2240, 1536],
                scroll: [35, 24]
            })]
        );
        assert_eq!(actual, expected);
    }

    #[test]
    #[ignore = "requires the pinned browser and font"]
    fn browser_geometry_control() {
        let mut browser = Browser::start().unwrap();
        let document = control_document();
        let expected = browser.capture(&[&document]).unwrap().pop().unwrap();
        let Ok(Reading::Frames(actual)) = read(&document) else {
            panic!("engine did not lay out the control")
        };
        // Rectangles are relative to the page: the root's 7 px margin and its
        // 17-unit relative offset move every box.
        assert_eq!(expected[0].unwrap().rect, [448, 17, 8640, 960]);
        assert_eq!(expected[0].unwrap().scroll, [130, 15]);
        assert_eq!(expected[1].unwrap().rect, [832, 145, 6465, 832]);
        assert_eq!(expected[3].unwrap().scroll, [120, 0]);
        assert_eq!(expected[2], None);
        assert_eq!(expected[3].unwrap().rect[3], 0);
        assert_eq!(
            compare(&expected, &actual),
            None,
            "{expected:?}\n{actual:?}"
        );
    }
}
