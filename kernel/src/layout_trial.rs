//! Reset exclusions read from the live platform starts. LLP 1177.020 §3.1.
use crate::{arena::NodeArena, ControlKind, NodeType, PropId, StyleId, StyleMask};

impl NodeArena {
    /// Rows a reset must leave unsaid, including host-supplied control floors.
    pub fn layout_trial_platform_rows(&self, slot: u32) -> StyleMask {
        let mut rows = StyleMask::EMPTY;
        for start in self.style_starts(slot) {
            rows = rows.union(start.mask);
        }
        let role = self.props(slot).str(PropId::AccessibilityRole);
        let kind = self.node_type(slot);
        // Compilation reserves starts on every host, even when its own
        // process uses the headless column. These predicates do not read a
        // process's selected look.
        if self.props(slot).str(PropId::SemanticTag) == Some("header")
            && self
                .parent(slot)
                .is_some_and(|p| self.props(p).get(PropId::NavigationKey).is_some())
        {
            rows = rows.union(Self::header_rows());
        }
        if role == Some("alertdialog") {
            rows.set(StyleId::BoxSizing);
        }
        if self.props(slot).str(PropId::AlertPart) == Some("message") {
            rows.set(StyleId::MinHeight);
        }
        if self.parent(slot).is_some_and(|p| {
            self.props(p).get(PropId::ListRows) == Some(&crate::PropValue::Bool(true))
        }) {
            rows.set(StyleId::BoxSizing);
        }

        // Native measurements and projections own both axes. Field chrome
        // also converts its minimum through the node's box-sizing.
        if ControlKind::of(kind, self.props(slot)).is_some()
            || matches!(kind, NodeType::TextInput | NodeType::NativeView)
            || matches!(role, Some("tablist" | "radiogroup"))
        {
            for row in [StyleId::MinWidth, StyleId::MinHeight, StyleId::BoxSizing] {
                rows.set(row);
            }
        }
        if self.neutral_tab_min_height(slot).is_some() || self.neutral_header_title(slot) {
            rows.set(StyleId::MinHeight);
        }
        if self.segmented_radios(slot).is_some()
            || crate::rows::row_inset(self, slot).is_some()
            || self.props(slot).str(PropId::SemanticTag) == Some("table")
        {
            rows.set(StyleId::BoxSizing);
        }
        rows
    }
}
