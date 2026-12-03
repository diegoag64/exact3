use super::{compile_script_to_hbc, BytecodeFormat, EngineConfig, HermesEngine, RuntimeFault};

#[test]
fn seeded_truncated_sections_are_refused_with_matching_file_length() {
    let engine = HermesEngine::new(EngineConfig::default()).unwrap();
    let mut bytes =
        compile_script_to_hbc("control.js", "42;", &|command| command.output()).unwrap();
    bytes.truncate(128 + 20);
    let len = bytes.len() as u32;
    bytes[32..36].copy_from_slice(&len.to_le_bytes());
    assert!(
        matches!(
            engine.ensure_ready(BytecodeFormat::Hermes, &bytes),
            Err(RuntimeFault::InvalidBytecode { detail }) if detail.contains("section bounds")
        ),
        "matching file length hid truncated bytecode sections"
    );
}

#[test]
fn seeded_misaligned_bytecode_is_refused_at_load() {
    let engine = HermesEngine::new(EngineConfig::default()).unwrap();
    let bytes = compile_script_to_hbc("control.js", "42;", &|command| command.output()).unwrap();
    engine.ensure_ready(BytecodeFormat::Hermes, &bytes).unwrap();
    let mut storage = vec![0; bytes.len() + 1];
    let offset = usize::from((storage.as_ptr() as usize) % 4 == 0);
    let misaligned = &mut storage[offset..offset + bytes.len()];
    misaligned.copy_from_slice(&bytes);
    assert_eq!(misaligned, bytes);
    assert!(matches!(
        engine.ensure_ready(BytecodeFormat::Hermes, misaligned),
        Err(RuntimeFault::InvalidBytecode { detail }) if detail.contains("misaligned")
    ));
}
