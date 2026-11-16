use super::*;

/// Preserve readable locations without embedding checkout or generated-directory names.
pub(super) fn source_paths(args: &mut Vec<String>, out: &Path, sdk: &str) {
    for (from, to) in [
        (root().display().to_string(), "exact3"),
        (out.display().to_string(), "exact3/generated/apple"),
        (sdk.to_string(), "sdk"),
    ] {
        for flag in ["-file-prefix-map", "-debug-prefix-map"] {
            args.extend([flag.into(), format!("{from}={to}")]);
        }
    }
    args.extend(strings(&[
        "-file-compilation-dir",
        "exact3",
        "-Xlinker",
        "-oso_prefix",
        "-Xlinker",
    ]));
    args.push(format!("{}/", root().display()));
}
