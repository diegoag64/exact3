//! The optional scene uses the core's algorithms and its own generated record types.
pub fn paint(source: &str) -> Result<String, String> {
    let anchor = "fn pair(";
    if source.matches(anchor).count() != 1 {
        return Err("image colour hook must occur exactly once; restore fn pair(".into());
    }
    Ok(source.replacen(anchor, "pub(crate) fn pair(", 1).replace("//!", "//"))
}
