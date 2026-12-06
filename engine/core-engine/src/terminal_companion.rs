//! Revision-stamped companion metadata for `host/terminal` (LLP 1211 D3).
//!
//! Captured atomically alongside `take_revision()` and linked only when a host calls
//! [`CoreEngine::take_revision_with_terminal`], leaving `scene/tables/scene.json`
//! untouched and costing zero bytes in mobile and web builds (P9, P12).

use super::*;
use alloc::collections::BTreeMap;
use exact_core::scene_delta::StringProperty;
pub use exact_core_plan::terminal_surface::Sample as TerminalSurfaceSample;
use exact_core_plan::vocab::PropId;

/// Per-node presentation facts read by `host/terminal` alongside `exact_scene::Snapshot`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerminalNodeMeta {
    pub id: Option<String>,
    pub test_id: Option<String>,
    pub href: Option<String>,
    pub placeholder: Option<String>,
    pub value: Option<String>,
    pub image_source: Option<String>,
    pub semantic_tag: Option<String>,
    pub aria_keyshortcuts: Option<String>,
    pub secure: bool,
    pub role_log: bool,
    pub aria_busy: bool,
    pub markup_markdown: bool,
    pub has_press: bool,
    pub has_key: bool,
    pub border_style: [u8; 4],
    pub opacity: f32,
    pub text_decoration_line: u8,
    pub font_slant: u8,
    pub white_space: u8,
    pub text_overflow: u8,
    pub content_bottom: Option<f32>,
}

/// Companion snapshot locked to a specific `exact_scene::Revision` sequence number.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerminalCompanion {
    pub revision: u64,
    pub open_modals: Vec<String>,
    pub nodes: BTreeMap<u32, TerminalNodeMeta>,
}

fn carried_str(row: &exact_core::scene_delta::TextNode, prop: PropId) -> Option<String> {
    let set = row.properties.carried()?;
    match set.get(prop as u16)? {
        exact_core::scene_delta::columns::Value::Str(s) => s.try_string().ok(),
        _ => None,
    }
}

fn carried_bool(row: &exact_core::scene_delta::TextNode, prop: PropId) -> bool {
    let Some(set) = row.properties.carried() else {
        return false;
    };
    match set.get(prop as u16) {
        Some(exact_core::scene_delta::columns::Value::Bool(b)) => *b,
        Some(exact_core::scene_delta::columns::Value::Str(s)) => {
            s.with_str(|t| t.eq_ignore_ascii_case("true"))
        }
        _ => false,
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u16>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Construct a `CoreEngine` configured for a terminal plan using
    /// `exact_core_link::terminal()` (`StyleColumn::Terminal` + cell-quantized layout).
    pub fn open_terminal(
        plan: Plan,
        id: u64,
        platform: Box<dyn exact_scene::text::StyledPlatform>,
        viewport: Viewport,
        links: Links,
    ) -> Result<Self, String> {
        Self::product(
            plan,
            id,
            HostInputs {
                viewport,
                platform,
                column: exact_core_plan::StyleColumn::Terminal,
            },
            links,
        )
    }

    /// Dialog IDs currently opened via `showModal(...)`.
    pub fn open_modals(&self) -> Vec<String> {
        self.session
            .as_ref()
            .and_then(|s| s.open_modals())
            .map(|m| m.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Update the synchronous `exactSurface("terminal")` resource sample without triggering
    /// a layout resize (LLP 1211 D6).
    pub fn update_terminal_surface(
        &mut self,
        sample: TerminalSurfaceSample,
    ) -> Result<bool, String> {
        let Some(session) = self.session.as_mut() else {
            return Ok(false);
        };
        let changed = session
            .update_terminal_surface(sample)
            .map_err(|e| format!("terminal surface update failed: {e:?}"))?;
        if changed {
            self.publication.changed(false);
        }
        Ok(changed)
    }

    /// Take the next pending scene revision paired atomically with its revision-stamped
    /// [`TerminalCompanion`] metadata (LLP 1211 D3).
    pub fn take_revision_with_terminal(
        &mut self,
    ) -> Result<Option<(Revision, TerminalCompanion)>, String> {
        let Some(rev) = self.take_revision()? else {
            return Ok(None);
        };
        let companion = self.extract_terminal_companion(rev.header.revision);
        Ok(Some((rev, companion)))
    }

    /// Drain host commands emitted by committed actions (`close`, `openURL`,
    /// `scrollIntoView`, `scrollBy`, `focus`, `showModal`).
    pub fn drain_terminal_commands(&mut self) -> Vec<(String, Vec<exact_plan::Value>)> {
        self.session
            .as_mut()
            .map(|s| s.drain_commands())
            .unwrap_or_default()
    }

    /// Dispatch a keyboard chord to `node` (bubbling through ancestors up to `modal_node`
    /// when a modal dialog is active). Returns `Ok(true)` only when a bound `key` handler
    /// actually mutated state, enqueued a host command, or changed open modals — so an
    /// unhandled chord falls through cleanly to host `Ctrl-C`, `Tab`, and `Escape`.
    pub fn dispatch_terminal_key(
        &mut self,
        node: Option<u32>,
        modal_node: Option<u32>,
        chord: &str,
    ) -> Result<bool, String> {
        let Some(session) = self.session.as_mut() else {
            return Ok(false);
        };
        let raw_reader = session.reader();
        let modal_slot = modal_node.and_then(|n| self.numbers.resolve(&raw_reader, n));
        let mut target_slot = node.and_then(|n| self.numbers.resolve(&raw_reader, n));
        let mut chosen = None;
        while let Some(slot) = target_slot {
            if session.handler(slot, exact_plan::EventKind::Key).is_some() {
                chosen = Some(slot);
                break;
            }
            if modal_slot == Some(slot) {
                break;
            }
            target_slot = raw_reader
                .get(slot)
                .and_then(|r| r.layout)
                .and_then(|l| l.parent);
        }
        // Fallback: when a modal is open, never bubble out to the page root; check only
        // the modal root itself. Otherwise fall back to root slots.
        if chosen.is_none() {
            if let Some(ms) = modal_slot {
                if session.handler(ms, exact_plan::EventKind::Key).is_some() {
                    chosen = Some(ms);
                }
            } else {
                for &root in &self.sites.roots {
                    if session.handler(root, exact_plan::EventKind::Key).is_some() {
                        chosen = Some(root);
                        break;
                    }
                }
            }
        }
        let Some(slot) = chosen else {
            return Ok(false);
        };
        let cmds_before = session.commands().len();
        let modals_before = session.open_modals().map(<[String]>::to_vec);
        let changed = session
            .dispatch_at(
                slot,
                exact_plan::EventKind::Key,
                Some(exact_plan::Value::str(chord)),
                None,
            )
            .map_err(|e| format!("key dispatch failed: {e:?}"))?;
        let acted = !changed.is_empty()
            || session.commands().len() > cmds_before
            || session.open_modals().map(<[String]>::to_vec) != modals_before;
        if acted {
            self.publication.changed(false);
        }
        Ok(acted)
    }

    /// Programmatically close an open modal `id` without firing `EventKind::Cancel`.
    pub fn close_terminal_modal_silently(&mut self, modal_id: &str) -> bool {
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        let closed = session.close_modal(modal_id);
        if closed {
            self.publication.changed(false);
        }
        closed
    }

    /// Close an open modal `id` on user dismissal (Escape / backdrop) and fire
    /// `EventKind::Cancel` on its dialog node only when it transitioned from open to closed.
    pub fn dismiss_terminal_modal(
        &mut self,
        modal_id: &str,
        dialog_node: Option<u32>,
    ) -> Result<bool, String> {
        let Some(session) = self.session.as_mut() else {
            return Ok(false);
        };
        let closed = session.close_modal(modal_id);
        if closed {
            if let Some(node) = dialog_node {
                let raw_reader = session.reader();
                if let Some(slot) = self.numbers.resolve(&raw_reader, node) {
                    if session
                        .handler(slot, exact_plan::EventKind::Cancel)
                        .is_some()
                    {
                        session
                            .dispatch(slot, exact_plan::EventKind::Cancel, None)
                            .map_err(|e| format!("cancel dispatch failed: {e:?}"))?;
                    }
                }
            }
            self.publication.changed(false);
        }
        Ok(closed)
    }

    fn extract_terminal_companion(&self, revision: u64) -> TerminalCompanion {
        let Some(session) = self.session.as_ref() else {
            return TerminalCompanion {
                revision,
                ..Default::default()
            };
        };
        let open_modals = session
            .open_modals()
            .map(<[String]>::to_vec)
            .unwrap_or_default();
        let reader = session.style_reader();
        let raw_reader = session.reader();
        let mut nodes = BTreeMap::new();
        let item_ids: Vec<u32> = self
            .last
            .as_ref()
            .map(|proj| proj.tables.items.iter().map(|i| i.node.node).collect())
            .unwrap_or_default();
        for node_num in item_ids {
            let Some(slot_id) = self.numbers.resolve(&raw_reader, node_num) else {
                continue;
            };
            let Some(row) = raw_reader.get(slot_id) else {
                continue;
            };
            let site_info = self.sites.site(session.core(), slot_id);
            let mut meta = TerminalNodeMeta {
                opacity: 1.0,
                ..Default::default()
            };
            meta.id = row.properties.owned(StringProperty::Id).ok().flatten();
            meta.test_id = row
                .properties
                .owned(StringProperty::TestId)
                .ok()
                .flatten()
                .or_else(|| {
                    session
                        .role(slot_id)
                        .and_then(|(_, name)| name.map(str::to_owned))
                });
            meta.href = row
                .properties
                .owned(StringProperty::Href)
                .ok()
                .flatten()
                .filter(|s| !s.is_empty());
            meta.placeholder = row
                .properties
                .owned(StringProperty::Placeholder)
                .ok()
                .flatten();
            meta.value = row.properties.owned(StringProperty::Value).ok().flatten();
            meta.image_source = row
                .properties
                .owned(StringProperty::ImageSource)
                .ok()
                .flatten();
            meta.semantic_tag = row
                .properties
                .owned(StringProperty::SemanticTag)
                .ok()
                .flatten();
            meta.aria_keyshortcuts = carried_str(&row, PropId::AccessibilityKeyShortcuts);
            meta.aria_busy = carried_bool(&row, PropId::AccessibilityBusy);
            meta.markup_markdown = carried_str(&row, PropId::Markup)
                .is_some_and(|m| m.eq_ignore_ascii_case("markdown"));
            let role_tokens = row
                .properties
                .owned(StringProperty::RoleTokens)
                .ok()
                .flatten();
            meta.role_log = row.properties.role() == Some(exact_scene::Role::Log as u32)
                || role_tokens
                    .as_deref()
                    .is_some_and(|r| r.split_ascii_whitespace().any(|t| t == "log"));
            if let Some((_, site)) = site_info {
                let ctrl = self.sites.control(site);
                meta.secure = ctrl.is_some_and(|t| t.eq_ignore_ascii_case("password"));
                let decl = exact_plan::NodesId(site.declaration);
                for h in self.plan.node(decl).handlers.iter() {
                    let hr = self.plan.handler(h);
                    match hr.event {
                        exact_plan::EventKind::Press => meta.has_press = true,
                        exact_plan::EventKind::Key => meta.has_key = true,
                        _ => {}
                    }
                }
            }
            if let Some(style) = reader.computed_style(slot_id) {
                meta.border_style = style.border_style;
                meta.font_slant = style.text.face.slant;
                meta.opacity = style.opacity();
                meta.text_decoration_line = style.text_decoration_line();
                meta.white_space = style.white_space();
                meta.text_overflow = style.text_overflow();
            }
            if let Some(ext) = reader.reader_extended(slot_id) {
                if let Some(scroll) = ext.scroll {
                    meta.content_bottom = Some(scroll.overflow_bottom as f32 / 64.0);
                }
            }
            nodes.insert(node_num, meta);
        }
        TerminalCompanion {
            revision,
            open_modals,
            nodes,
        }
    }
}
