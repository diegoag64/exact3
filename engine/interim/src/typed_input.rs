use super::*;
use exact_kernel::NodeType;
use exact_runner::agent::{shown_value, MASKED};

impl<S: Answering> Interim<S> {
    /// Dispatch a development carrier's text, resolving its field after earlier queued
    /// input runs. The accepting field's policy is the one before its handler runs.
    pub fn type_from_host(&mut self, test_id: &str, text: String) -> Result<Option<bool>, Verdict> {
        self.drain_posted(Self::input_event)?;
        let runner = self.runner.as_ref().ok_or(Verdict::Ended)?;
        let kernel = runner.kernel();
        let Some(first) = kernel.find_first_by_test_id(test_id) else {
            return Ok(None);
        };
        let eligible = |key| {
            let node = kernel.node_by_key(key)?;
            (node.node_type == NodeType::TextInput && !runner.inactive(node.id)).then_some(node)
        };
        let field = eligible(first).or_else(|| {
            kernel
                .find_by_test_id(test_id)
                .into_iter()
                .filter(|&key| key != first)
                .find_map(eligible)
        });
        let Some(field) = field else {
            return Ok(None);
        };
        // The display uses an empty string for empty fields regardless of their policy.
        let secure = shown_value(field.props, "text") == MASKED;
        let queued = self.post_input(
            Event::Text {
                node: field.id,
                text,
            },
            InputTime::Host(None),
        );
        let verdict = if queued == Verdict::Queued {
            self.run_posted(Self::input_event, Publisher::Ordinary)
        } else {
            queued
        };
        if verdict == Verdict::Accepted {
            Ok(Some(secure))
        } else {
            Err(verdict)
        }
    }
}
