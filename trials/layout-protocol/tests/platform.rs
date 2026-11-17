use layout_protocol::platform::{self, CONTEXTS};

#[test]
fn every_bare_tag_and_context_keeps_its_platform_start() {
    let mut failures = Vec::new();
    let mut tags = 0;
    let mut starts = 0;
    for (name, _) in contract_lower::vocab::tags() {
        tags += 1;
        match platform::compare(platform::bare(name), false) {
            Ok((n, differences)) => {
                starts += n;
                failures.extend(differences.into_iter().map(|d| format!("{name}: {d}")));
            }
            Err(e) => failures.push(format!("{name}: {e}")),
        }
    }
    for (name, src) in CONTEXTS {
        match contract::compile(&format!("component A\n  view\n    {src}\n"))
            .map_err(|e| format!("{e:?}"))
            .and_then(|p| platform::compare(p, false))
        {
            Ok((n, differences)) => {
                starts += n;
                failures.extend(differences.into_iter().map(|d| format!("{name}: {d}")));
            }
            Err(e) => failures.push(format!("{name}: {e}")),
        }
    }
    println!(
        "{tags} bare tags; {} contexts; {starts} protected nodes; {} differences",
        CONTEXTS.len(),
        failures.len()
    );
    assert!(tags >= 80 && starts >= 10, "{}", failures.join("\n"));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_reset_on_a_projected_control_is_refused() {
    let src = format!("component A\n  view\n    {}\n", CONTEXTS[0].1);
    let (_, differences) = platform::compare(contract::compile(&src).unwrap(), true).unwrap();
    println!("seeded control reset: {}", differences.join("; "));
    assert!(!differences.is_empty());
}

#[test]
fn platform_starts_are_preserved_in_each_separate_host_process() {
    let mut failures = Vec::new();
    for column in ["web", "neutral", "ios", "mac", "material", "terminal"] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_layout-protocol"))
            .args(["platform", column])
            .output()
            .unwrap();
        println!("{column}: {}", String::from_utf8_lossy(&output.stdout));
        if !output.status.success() {
            failures.push(format!(
                "{column}: {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
