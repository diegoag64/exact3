use super::*;
pub fn presented(
    name: &str,
    source_text: String,
    cases: impl Fn(usize) -> Vec<(String, Value)>,
    seeds: &[(&str, &str)],
    check: impl Fn(&Value) -> Vec<String>,
    expected_count: usize,
) -> Result<()> {
    build::prebuild_resident()?;
    let name = format!("{name}-{}", std::process::id());
    let out = root().join("target").join(&name);
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let source = out.join("app.contract");
    let reference = out.join("reference.json");
    fs::write(&source, source_text).map_err(|e| e.to_string())?;
    fs::copy(root().join("apps/notes/app.json"), out.join("app.json"))
        .map_err(|e| e.to_string())?;
    let product = build::build_resident_from(&name, &out.join("product"), &source)?;
    let mut device = Simulator::named(&name)?;
    let socket = std::path::PathBuf::from(format!("/tmp/ex3-ty-{}.sock", std::process::id()));
    let result = (|| -> Result<()> {
        device.install(&product)?;
        let mut failures = vec![];
        let mut observations = vec![];
        for (scheme, category) in [
            ("light", "large"),
            ("dark", "large"),
            ("light", "extra-extra-extra-large"),
            ("dark", "extra-extra-extra-large"),
        ] {
            for (option, value) in [("appearance", scheme), ("content_size", category)] {
                exact_apple_tool::sdk_tool(
                    "xcrun",
                    &exact_apple_tool::strings(&["simctl", "ui", &device.id, option, value]),
                )?;
            }
            for (seed, required) in std::iter::once(&("", "")).chain(seeds.iter()) {
                let pid = device.start(
                    &product,
                    &[
                        "--applier-seed",
                        seed,
                        "--host-socket",
                        socket.to_str().unwrap(),
                        "--host-witness",
                        out.join("witness").to_str().unwrap(),
                        "--text-reference",
                        reference.to_str().unwrap(),
                    ],
                )?;
                let checked = (|| -> Result<Vec<String>> {
                    let mut stream = connect(&socket)?;
                    exchange(&mut stream, Record::Open("/".into()), None)?;
                    let mut errors = vec![];
                    for stage in 0..3 {
                        for (id, reference_value) in cases(stage) {
                            let answer = exchange(
                                &mut stream,
                                Record::Style {
                                    test_id: id.clone(),
                                    property: "text_color".into(),
                                },
                                Some((&reference, reference_value)),
                            )?;
                            let row = &answer["textStyle"];
                            let mut refused = super::typography::geometry(row);
                            refused.extend(compare(row).into_iter().map(String::from));
                            refused.extend(check(row));
                            errors.extend(refused.iter().map(|e| format!("{stage} {id}: {e}")));
                            observations.push(json!({"scheme":scheme,"category":category,"seed":seed,"stage":stage,"id":id,"readback":row,"failures":refused}));
                        }
                        if stage < 2 {
                            exchange(&mut stream, Record::Press("advance".into()), None)?;
                        }
                    }
                    Ok(errors)
                })();
                device.stop(pid)?;
                let _ = fs::remove_file(&socket);
                let errors = checked?;
                if seed.is_empty() {
                    failures.extend(errors);
                } else {
                    assert!(
                        errors.iter().any(|e| e.contains(required)),
                        "native mutation {seed} escaped acceptance"
                    );
                    eprintln!(
                        "native mutation {seed} refused: {} mismatches",
                        errors.len()
                    );
                }
            }
        }
        assert_eq!(
            observations.len(),
            expected_count,
            "every generated case must produce an observation"
        );
        fs::write(
            out.join("readback.json"),
            serde_json::to_vec_pretty(&observations).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        eprintln!("{}: {} native readbacks agree", name, observations.len());
        Ok(())
    })();
    device.delete()?;
    let _ = fs::remove_file(&socket);
    result
}
