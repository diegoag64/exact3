//! Immutable M0 snapshots. The table owns the ABI and its readers (LLP 1177 §2).
#![forbid(unsafe_code)]

include!(concat!(env!("OUT_DIR"), "/scene.rs"));
pub const C_HEADER: &str = include_str!(concat!(env!("OUT_DIR"), "/Scene.h"));
pub const SWIFT: &str = include_str!(concat!(env!("OUT_DIR"), "/Scene.swift"));

/// Rust retains these arenas until the consumer releases the entire revision.
#[derive(Debug)]
pub struct Revision {
    pub header: Header,
    pub nodes: Vec<Node>,
    pub utf8: Vec<u8>,
}

impl Revision {
    /// The session's first revision.
    pub fn first(kernel: &exact_kernel::Kernel, session: u64) -> Result<Self, String> {
        Self::after(kernel, session, 0)
    }

    /// A whole snapshot of the settled kernel that follows revision `base`. M0 walks the tree
    /// on every revision; M1 replaces the walk with change receipts.
    pub fn after(kernel: &exact_kernel::Kernel, session: u64, base: u64) -> Result<Self, String> {
        let sequence = base
            .checked_add(1)
            .ok_or("revision sequence exhausted; restart the session")?;
        if session == 0 {
            return Err("session identity is zero; supply a nonzero session identity".into());
        }
        let mut nodes = Vec::new();
        let mut utf8 = Vec::new();
        let roots = kernel.roots();
        for id in kernel.preorder_where(&roots, |_, _| true) {
            let n = kernel.node(id).ok_or("settled node disappeared")?;
            if n.node_type != exact_kernel::NodeType::Text {
                return Err(format!(
                    "M0 cannot present {:?}; use one text node",
                    n.node_type
                ));
            }
            let text: String = n.text_runs().iter().map(|r| r.text.as_ref()).collect();
            let text_offset = u32::try_from(utf8.len()).map_err(|_| "text arena exceeds u32")?;
            let text_count = u32::try_from(text.len()).map_err(|_| "text exceeds u32")?;
            utf8.extend_from_slice(text.as_bytes());
            let siblings = match n.parent {
                Some(parent) => kernel.node(parent).ok_or("missing parent")?.children(),
                None => roots.clone(),
            };
            let order = siblings
                .iter()
                .position(|&s| s == id)
                .ok_or("missing sibling")?;
            nodes.push(Node {
                session,
                node: id,
                generation: n.key.generation,
                parent: n.parent.unwrap_or(0),
                order: u32::try_from(order).map_err(|_| "sibling count exceeds u32")?,
                x: n.frame.x,
                y: n.frame.y,
                width: n.frame.width,
                height: n.frame.height,
                kind: Kind::Text as u32,
                tier: Kind::Text.tier() as u32,
                text_offset,
                text_count,
                font_size: n.text_style().font_size,
            });
        }
        if nodes.len() != 1 {
            return Err("M0 requires exactly one text node; compile hello".into());
        }
        Ok(Self {
            header: Header {
                schema: SCHEMA,
                generation: 1,
                session,
                sequence,
                base,
                node_count: nodes.len() as u32,
                utf8_count: utf8.len() as u32,
            },
            nodes,
            utf8,
        })
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({"revision": self.header, "nodes": self.nodes, "utf8": self.utf8})
    }

    pub fn follows(&self, session: u64, generation: u32, sequence: u64) -> bool {
        self.header.schema == SCHEMA
            && self.header.session == session
            && self.header.generation == generation
            && self.header.base == sequence
            && Some(self.header.sequence) == sequence.checked_add(1)
    }
}

#[cfg(test)]
mod tests;
