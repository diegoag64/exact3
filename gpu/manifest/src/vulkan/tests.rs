use super::*;
use exact_gpu_device::ShaderKey;

#[test]
fn seeded_vulkan_artifact_and_layout_substitutions_are_refused() {
    let mut artifact = BakedVulkanShader {
        reflection: ShaderReflection {
            key: ShaderKey([0; 32]),
            entries: vec![],
        },
        vertex_layouts: vec![[0; 32]],
        words: vec![MAGIC, VERSION, 0, 1, 0, 2 << 16 | 17, 1],
        manifest_sha256: [0; 32],
    };
    artifact.manifest_sha256 = artifact.digest();
    artifact.verify().unwrap();
    for edit in [
        |a: &mut BakedVulkanShader| a.words[3] = 2,
        |a: &mut BakedVulkanShader| a.vertex_layouts[0][0] = 1,
    ] {
        let mut changed = artifact.clone();
        edit(&mut changed);
        assert!(changed.verify().unwrap_err().contains("SHA-256 mismatch"));
    }
}

#[test]
fn a_malformed_module_with_a_matching_digest_is_refused() {
    let base = BakedVulkanShader {
        reflection: ShaderReflection {
            key: ShaderKey([0; 32]),
            entries: vec![exact_gpu_device::ShaderEntryReflection {
                name: "vs".into(),
                stage: Stages::Vertex,
                vertex_inputs: vec![],
                bindings: vec![],
            }],
        },
        vertex_layouts: vec![[0; 32]],
        // OpCapability Shader; OpEntryPoint Vertex %1 "vs".
        words: vec![
            MAGIC,
            VERSION,
            0,
            2,
            0,
            2 << 16 | 17,
            1,
            4 << 16 | 15,
            0,
            1,
            0x7376,
        ],
        manifest_sha256: [0; 32],
    };
    let sealed = |mut a: BakedVulkanShader| {
        a.manifest_sha256 = a.digest();
        a.verify()
    };
    sealed(base.clone()).unwrap();
    for (edit, reason) in [
        (vec![0], "word count"),
        (vec![2 << 16 | 17, 5], "capability"),
        (vec![9 << 16 | 17, 1], "word count"),
    ] {
        let mut a = base.clone();
        a.words.extend(edit);
        let error = sealed(a).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
    let mut renamed = base.clone();
    renamed.reflection.entries[0].name = "fs".into();
    assert!(sealed(renamed).unwrap_err().contains("missing"));
    let mut fragment = base;
    fragment.words[8] = 4;
    assert!(sealed(fragment).unwrap_err().contains("missing"));
}
