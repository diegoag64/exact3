use super::*;

#[test]
fn cbor_cose_parser_supports_es256_ed25519_rs256_tags_and_os_guard() {
    schema().validate().unwrap();

    // Map { 3: -7 } (ES256): 0xA1 0x03 0x26
    assert_eq!(
        parse_cose_key_algorithm(&[0xA1, 0x03, 0x26]).unwrap(),
        CoseAlgorithm::Es256
    );
    // Map { 3: -8 } (Ed25519 / EdDSA): 0xA1 0x03 0x27
    assert_eq!(
        parse_cose_key_algorithm(&[0xA1, 0x03, 0x27]).unwrap(),
        CoseAlgorithm::EdDsa
    );
    // Tagged(18, Map { 3: -257 }) (RS256): 0xD2 0xA1 0x03 0x39 0x01 0x00
    assert_eq!(
        parse_cose_key_algorithm(&[0xD2, 0xA1, 0x03, 0x39, 0x01, 0x00]).unwrap(),
        CoseAlgorithm::Rs256
    );
    // Full 64-bit u64::MAX decodes cleanly without overflow.
    let max_u64 = decode_cbor(&[0x1B, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]).unwrap();
    assert_eq!(max_u64, CborValue::Unsigned(u64::MAX));

    check_conditional_create_support(Target::Ios, 18).unwrap();
    check_conditional_create_support(Target::Macos, 15).unwrap();
}

#[test]
fn seeded_refuses_truncated_cbor_overflow_length_and_old_os_conditional_create() {
    // Byte string claiming u64::MAX length must not panic or OOM.
    assert!(matches!(
        decode_cbor(&[0x5B, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]),
        Err(PasskeysError::MalformedCbor(_))
    ));
    assert_eq!(
        check_conditional_create_support(Target::Ios, 17),
        Err(PasskeysError::ConditionalCreateUnsupportedOs {
            target: Target::Ios,
            os_major: 17
        })
    );
}
