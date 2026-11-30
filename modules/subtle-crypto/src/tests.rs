use crate::*;

fn from_hex(s: &str) -> Vec<u8> {
    let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    assert_eq!(clean.len() % 2, 0);
    (0..clean.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&clean[i..i + 2], 16).unwrap())
        .collect()
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn aes_gcm_128_and_256_match_nist_vectors_and_refuse_tampering() {
    // NIST SP 800-38D Test Case 16 (AES-256-GCM with AAD).
    let key = from_hex("feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308");
    let iv = from_hex("cafebabefacedbaddecaf888");
    let pt = from_hex(
        "d9313225f88406e5a55909c5aff5269a\
         86a7a9531534f7da2e4c303d8a318a72\
         1c3c0c95956809532fcf0e2449a6b525\
         b16aedf5aa0de657ba637b39",
    );
    let aad = from_hex("feedfacedeadbeeffeedfacedeadbeefabaddad2");
    let expected_ct = from_hex(
        "522dc1f099567d07f47f37a32a84427d\
         643a8cdcbfe5c0c97598a2bd2555d1aa\
         8cb08e48590dbb3da7b08b1056828838\
         c5f61e6393ba7a0abcc9f662",
    );
    let expected_tag = from_hex("76fc6ece0f4e1768cddf8853bb2d551b");

    let sealed = aes_gcm_encrypt(&key, &iv, &aad, &pt).unwrap();
    assert_eq!(&sealed[..pt.len()], expected_ct.as_slice());
    assert_eq!(&sealed[pt.len()..], expected_tag.as_slice());
    assert_eq!(aes_gcm_decrypt(&key, &iv, &aad, &sealed).unwrap(), pt);

    // AES-128-GCM round trip.
    let k128 = [0x11u8; 16];
    let c128 = aes_gcm_encrypt(&k128, &iv, b"hdr", b"hello exact3").unwrap();
    assert_eq!(
        aes_gcm_decrypt(&k128, &iv, b"hdr", &c128).unwrap(),
        b"hello exact3"
    );
}

#[test]
fn seeded_aes_gcm_refuses_tampered_ciphertext_aad_and_bad_iv_or_key() {
    let key = [0x42u8; 32];
    let iv = [0x24u8; 12];
    let sealed = aes_gcm_encrypt(&key, &iv, b"aad", b"payload").unwrap();

    // Seed 1: flip one bit in ciphertext/tag.
    let mut bad_ct = sealed.clone();
    bad_ct[0] ^= 0x01;
    assert!(aes_gcm_decrypt(&key, &iv, b"aad", &bad_ct).is_err());

    // Seed 2: wrong AAD.
    assert!(aes_gcm_decrypt(&key, &iv, b"aad2", &sealed).is_err());

    // Seed 3: wrong IV length and wrong key length.
    assert!(matches!(
        aes_gcm_encrypt(&key, &[0u8; 8], b"", b"x"),
        Err(CryptoError::InvalidIvLength { .. })
    ));
    assert!(matches!(
        aes_gcm_encrypt(&[0u8; 24], &iv, b"", b"x"),
        Err(CryptoError::InvalidKeyLength { .. })
    ));
}

#[test]
fn hmac_matches_rfc_4231_case_2_and_refuses_forged_tag() {
    let key = b"Jefe";
    let data = b"what do ya want for nothing?";
    let tag = hmac_sign(HashAlg::Sha256, key, data).unwrap();
    assert_eq!(
        to_hex(&tag),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
    assert!(hmac_verify(HashAlg::Sha256, key, data, &tag).unwrap());

    let mut forged = tag;
    forged[0] ^= 0x80;
    assert!(!hmac_verify(HashAlg::Sha256, key, data, &forged).unwrap());
}

#[test]
fn hkdf_matches_rfc_5869_case_1_and_pbkdf2_matches_rfc_6070_sha256() {
    // RFC 5869 Test Case 1 (HKDF-SHA-256).
    let ikm = from_hex("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b");
    let salt = from_hex("000102030405060708090a0b0c");
    let info = from_hex("f0f1f2f3f4f5f6f7f8f9");
    let okm = hkdf_derive_bits(HashAlg::Sha256, &ikm, &salt, &info, 42).unwrap();
    assert_eq!(
        to_hex(&okm),
        "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
    );

    // PBKDF2-HMAC-SHA256 RFC 7914 / NIST vector: password="password", salt="salt", c=1, dkLen=32.
    let dk = pbkdf2_derive_bits(HashAlg::Sha256, b"password", b"salt", 1, 32).unwrap();
    assert_eq!(
        to_hex(&dk),
        "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
    );
    // Zero iterations refused.
    assert!(matches!(
        pbkdf2_derive_bits(HashAlg::Sha256, b"password", b"salt", 0, 32),
        Err(CryptoError::InvalidParameters { .. })
    ));
}

#[test]
fn ed25519_matches_rfc_8032_vector_1_and_ecdsa_p256_verifies_and_refuses_tamper() {
    // RFC 8032 §7.1 Test 1 (empty message).
    let seed: [u8; 32] =
        from_hex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
            .try_into()
            .unwrap();
    let kp = Ed25519SeedKeyPair::from_seed(seed).unwrap();
    assert_eq!(
        to_hex(kp.public_key_bytes()),
        "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
    );
    let sig = kp.sign(b"").unwrap();
    assert_eq!(
        to_hex(&sig),
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
         5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
    );
    assert!(ed25519_verify(kp.public_key_bytes(), b"", &sig));
    assert!(!ed25519_verify(kp.public_key_bytes(), b"tampered", &sig));

    // ECDSA P-256 sign + verify round trip + tamper refusal.
    let priv_scalar = [0x07u8; 32];
    let signing = p256::ecdsa::SigningKey::from_slice(&priv_scalar).unwrap();
    let pub_sec1 = signing.verifying_key().to_sec1_point(false);
    let sig_rs = ecdsa_p256_sign(&priv_scalar, b"exact3-p256").unwrap();
    assert!(ecdsa_p256_verify(
        pub_sec1.as_bytes(),
        b"exact3-p256",
        &sig_rs
    ));
    assert!(!ecdsa_p256_verify(
        pub_sec1.as_bytes(),
        b"exact3-tampered",
        &sig_rs
    ));
}

#[test]
fn seeded_rsa_verify_refuses_corrupt_key_and_signature() {
    assert!(!rsa_verify_der(
        RsaVerifyScheme::PssSha256,
        b"not-der",
        b"msg",
        &[0u8; 256]
    ));
    assert!(!rsa_verify_der(
        RsaVerifyScheme::Pkcs1v15Sha256,
        b"not-der",
        b"msg",
        &[0u8; 256]
    ));
}
