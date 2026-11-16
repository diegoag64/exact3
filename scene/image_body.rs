//! The optional scene uses the core's algorithms and its own generated record types.
pub fn body(source: &str) -> Result<&str, String> {
    let start = "/// A side table's rows by key";
    let end = "#[cfg(test)]\nmod tests;";
    for anchor in [start, end] {
        let count = source.matches(anchor).count();
        if count != 1 {
            return Err(format!(
                "scene algorithm anchor {anchor:?} occurs {count} times; restore exactly one"
            ));
        }
    }
    let start = source.find(start).unwrap();
    let end = source.find(end).unwrap();
    source
        .get(start..end)
        .ok_or_else(|| "scene algorithm anchors are reversed; restore their order".into())
}

pub fn paint(source: &str) -> Result<String, String> {
    let anchor = "fn pair(";
    if source.matches(anchor).count() != 1 {
        return Err("image colour hook must occur exactly once; restore fn pair(".into());
    }
    Ok(source
        .replacen(anchor, "pub(crate) fn pair(", 1)
        .lines()
        .map(|l| l.replacen("//!", "//", 1))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n")
}
