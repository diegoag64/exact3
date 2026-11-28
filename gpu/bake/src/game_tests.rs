use super::*;
use exact_gpu_manifest::decode_metal_manifest;

fn request(text: &str) -> ShaderRequest<'_> {
    ShaderRequest {
        source_sha256: sha256(text.as_bytes()),
        wgsl: text,
        vertices: &[],
    }
}
#[test]
fn seeded_changed_or_missing_game_source_refuses_before_compilation() {
    let target = GameTarget::Metal(MetalTarget::MacOs, MetalMathMode::DefaultFast);
    let mut ledger =
        GameShaderLedger::from([("empty", Vec::new()), ("used", vec![request("first")])]);
    assert!(
        decode_metal_manifest(&bake_game(&ledger, "empty", &target).unwrap())
            .unwrap()
            .is_empty()
    );
    assert!(
        bake_game(&ledger, "missing", &target)
            .unwrap_err()
            .contains("unknown shader census game missing")
    );
    let mut stale = request("first");
    stale.wgsl = "second";
    ledger.get_mut("used").unwrap().push(stale);
    assert!(
        bake_game(&ledger, "used", &target)
            .unwrap_err()
            .contains("conflicting source")
    );
    ledger.get_mut("used").unwrap().remove(0);
    assert!(
        bake_game(&ledger, "used", &target)
            .unwrap_err()
            .contains("stale source digest")
    );
}

// One backend call per distinct module on Vulkan or module/layout pair on Metal,
// regardless of duplicate pipeline requests or the registrations of other games.
#[test]
fn seeded_repeated_compile_exceeds_the_game_closure() {
    use exact_gpu_device::VertexStep;
    fn bounded<T>(jobs: impl Iterator<Item = T>, bound: usize) -> Result<usize, usize> {
        let calls = jobs.count();
        if calls == bound {
            Ok(calls)
        } else {
            Err(calls)
        }
    }
    let extra = [VertexLayout {
        stride: 4,
        step: VertexStep::Vertex,
        attributes: vec![],
    }];
    for n in [1, 8] {
        let start = std::time::Instant::now();
        let sources = (0..n).map(|i| format!("// module {i}")).collect::<Vec<_>>();
        let mut rows = Vec::new();
        for text in &sources {
            rows.push(request(text));
            rows.push(request(text));
            rows.push(ShaderRequest {
                vertices: &extra,
                ..request(text)
            });
        }
        let mut ledger = GameShaderLedger::from([("selected", rows)]);
        ledger.insert(
            "unrelated",
            (0..n * 8)
                .map(|_| ShaderRequest {
                    source_sha256: [0; 32],
                    ..request("unused")
                })
                .collect(),
        );
        let plan = select(&ledger, "selected").unwrap();
        assert_eq!(bounded(plan.vulkan(), n), Ok(n));
        assert_eq!(bounded(plan.metal(), 2 * n), Ok(2 * n));
        assert_eq!(
            bounded(plan.vulkan().chain(plan.vulkan().take(1)), n),
            Err(n + 1)
        );
        assert_eq!(
            bounded(plan.metal().chain(plan.metal().take(1)), 2 * n),
            Err(2 * n + 1)
        );
        println!(
            "{} selected requests, {} unrelated, {n} Vulkan and {} Metal compile calls, {:?}",
            3 * n,
            8 * n,
            2 * n,
            start.elapsed()
        );
    }
}

#[test]
fn every_byte_of_a_source_is_in_its_key() {
    let text = "@vertex fn vs()->@builtin(position) vec4f{return vec4f(1.);}";
    assert_eq!(crate::shader_key(text), crate::shader_key(text));
    assert_ne!(
        crate::shader_key(text),
        crate::shader_key(&format!("{text}\n"))
    );
}
