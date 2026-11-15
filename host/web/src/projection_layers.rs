//! CSS paint isolation shared by both projections.

/// `css` with the page's `isolation` when the node takes it.
pub fn with_isolation(mut css: String, isolated: bool) -> String {
    if isolated {
        css.push_str("isolation:isolate;");
    }
    css
}
