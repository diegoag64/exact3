#[test]
fn reply_only_list_maximum_stays_within_its_brotli_ceiling() {
    use std::fs;
    let rows: toml::Value =
        toml::from_str(include_str!("../ratchets/list_maximum_reply.toml")).unwrap();
    let limit = rows["list_maximum_reply"]["brotli_delta"]
        .as_integer()
        .unwrap() as usize;
    let fixture = include_str!("../tests/fixtures/list-maximum-reply.contract");
    assert_eq!(fixture.matches("Row[2]").count(), 2);
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Bounds","app":{"id":"dev.exact.bounds","name":"Bounds"}}"#,
    )
    .unwrap();
    let publish = |name: &str, source: &str, development| {
        let out = dir.path().join(name);
        fs::write(app.join("app.contract"), source).unwrap();
        let built = crate::build(&crate::Build {
            app: app.clone(),
            out: out.clone(),
            development,
            fragment: None,
        });
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        fs::read(out.join("index.html")).unwrap()
    };
    let unbounded = fixture.replace("Row[2]", "Row[]");
    for (mode, development) in [("release", false), ("development", true)] {
        let before = publish(&format!("{mode}-unbounded"), &unbounded, development);
        let bounded = publish(&format!("{mode}-bounded"), fixture, development);
        let base = super::brotli_bytes(&before).unwrap();
        let delta = |page: &[u8]| super::brotli_bytes(page).unwrap().saturating_sub(base);
        let added = delta(&bounded);
        eprintln!(
            "{mode}: raw {} -> {}, Brotli {base} -> {} (+{added})",
            before.len(),
            bounded.len(),
            super::brotli_bytes(&bounded).unwrap(),
        );
        if !development {
            let check = |page: &[u8]| {
                let added = delta(page);
                if added <= limit {
                    Ok(())
                } else {
                    Err(added)
                }
            };
            assert_eq!(
                check(&bounded),
                Ok(()),
                "release Brotli delta exceeds {limit}"
            );
            let mut seed = bounded;
            seed.extend_from_slice(
                b"<!-- 377106d75b735c96e821bac7af85ea64d74947c42b406ec210b2aa32d7407c1f -->",
            );
            let grown =
                check(&seed).expect_err("seeded publication growth must exceed the ceiling");
            eprintln!("seeded release Brotli delta +{grown} exceeds +{limit}");
        }
    }
}

#[test]
fn a_baked_reply_names_the_bounded_list_in_its_refusal() {
    use crate::app_data::rust_plan::Entry;
    use exact_plan::Value;

    let plan = contract::compile(
        "component App\n  resource rows = count() as shape number[2] else empty()\n  view\n    text rows.length.toString()\n",
    )
    .unwrap();
    let entry = Entry::new(&plan).unwrap();
    assert!(entry
        .evaluate(|_| Ok(Value::list(vec![Value::Number(1.0); 2])))
        .is_ok());
    let error = entry
        .evaluate(|_| Ok(Value::list(vec![Value::Number(1.0); 3])))
        .unwrap_err();
    assert_eq!(error.id, "web.rust-bake-type");
    assert!(
        error
            .detail
            .contains("list: list length 3 exceeds the declared maximum 2"),
        "{error:?}"
    );
}
