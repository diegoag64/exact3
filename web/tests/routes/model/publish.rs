use std::{fs, process::Command};

#[test]
#[ignore = "The route model comparison has its own gate unit"]
fn route_model_emitted() {
    let work = tempfile::tempdir().unwrap();
    let root = super::generate::root();
    let model = root.join("web/tests/routes/model/emitted.mjs");
    let bun = |step| {
        let mut command = Command::new("bun");
        command
            .arg(&model)
            .arg(step)
            .arg(work.path())
            .current_dir(&root);
        command
    };
    assert!(bun("--prepare").status().unwrap().success());

    let inputs = fs::read_dir(work.path()).unwrap();
    let mut publications = 0;
    let mut refusals = Vec::new();
    for input in inputs {
        let app = input.unwrap().path();
        let result = exact_static_web::build(&exact_static_web::Build {
            out: app.join("site"),
            app: app.clone(),
            development: true,
            fragment: None,
        });
        publications += 1;
        if result.exit_code != 0 || !result.findings.is_empty() {
            refusals.push(format!("{app:?}: {:?}", result.findings));
        }
    }
    assert!(publications > 0);
    assert!(refusals.is_empty(), "{}", refusals.join("\n"));
    assert!(bun("--compare").status().unwrap().success());
}
