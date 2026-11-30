use super::*;

#[test]
fn wgsl_validation_and_dirty_uniform_tracking_work() {
    schema().validate().unwrap();
    let mut st = ShaderUniformState::default();
    let spec = ShaderProgramSpec {
        entry_point: "fs_main".into(),
        wgsl_source: "@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4(1.0); }"
            .into(),
        uniform_byte_size: 32,
    };
    assert_eq!(st.compile_pipeline(&spec).unwrap(), 1);
    assert!(st.set_uniform("u_time", vec![1.0, 0.0, 0.0, 0.0]));
    assert!(!st.set_uniform("u_time", vec![1.0, 0.0, 0.0, 0.0]));
    assert_eq!(st.dirty_version(), 1);
}

#[test]
fn seeded_refuses_unaligned_uniforms_and_missing_entry_point() {
    assert_eq!(
        validate_shader_program(&ShaderProgramSpec {
            entry_point: "fs_main".into(),
            wgsl_source: "@fragment fn fs_main() {}".into(),
            uniform_byte_size: 12,
        }),
        Err(ShaderError::UnalignedUniformSize(12))
    );
    assert_eq!(
        validate_shader_program(&ShaderProgramSpec {
            entry_point: "missing".into(),
            wgsl_source: "@fragment fn fs_main() {}".into(),
            uniform_byte_size: 16,
        }),
        Err(ShaderError::MissingEntryPoint("missing".into()))
    );
}
