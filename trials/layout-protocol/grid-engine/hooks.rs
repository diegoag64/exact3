pub fn attach(source: &str, anchor: &str, replacement: &str) -> Result<String, String> {
    let matches = source.match_indices(anchor).count();
    if matches != 1 {
        return Err(format!(
            "grid hook needs exactly one vendor anchor, found {matches}: {anchor}"
        ));
    }
    Ok(source.replacen(anchor, replacement, 1))
}
