use std::path::{Path, PathBuf};

pub fn hello() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/hello")
}

pub fn options(app: &Path, out: &Path) -> exact_static_web::Build {
    exact_static_web::Build {
        app: app.into(),
        out: out.into(),
        development: false,
        fragment: None,
    }
}

pub fn two_copies(temp: &Path) -> Vec<u8> {
    let mut fragments = Vec::new();
    for root in ["left", "right"] {
        let mut build = options(&hello(), &temp.join(root));
        build.fragment = Some(root.into());
        let result = exact_static_web::build(&build);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        fragments.push(std::fs::read_to_string(build.out.join("index.html")).unwrap());
    }
    include_str!("../two-copies.html")
        .replace("{{left}}", &fragments[0])
        .replace("{{right}}", &fragments[1])
        .into_bytes()
}
