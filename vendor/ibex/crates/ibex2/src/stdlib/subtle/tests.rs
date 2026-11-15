#[cfg(test)]
#[cfg(feature = "crypto")]
mod tests {
    use super::*;

    fn hex(value: &str) -> Vec<u8> {
        value
            .as_bytes()
            .chunks_exact(2)
            .map(|pair| {
                let text = std::str::from_utf8(pair).unwrap();
                u8::from_str_radix(text, 16).unwrap()
            })
            .collect()
    }

    #[test]
    fn fips_180_4_digests() {
        assert_eq!(
            digest(HashAlgorithm::Sha256, b"abc").unwrap(),
            hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert_eq!(digest(HashAlgorithm::Sha384, b"abc").unwrap(), hex("cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7"));
        assert_eq!(digest(HashAlgorithm::Sha512, b"abc").unwrap(), hex("ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"));
    }

    #[test]
    fn rfc_4231_hmac_sha256_case_one() {
        let key = import_raw_key(
            &[0x0b; 20],
            ImportAlgorithm::Hmac {
                hash: HashAlgorithm::Sha256,
                length_bits: None,
            },
            false,
            &[KeyUsage::Sign, KeyUsage::Verify],
        )
        .unwrap();
        let signature = sign(&key, b"Hi There").unwrap();
        assert_eq!(
            signature,
            hex("b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7")
        );
        assert!(verify(&key, &signature, b"Hi There").unwrap());
        assert!(!verify(&key, &signature, b"not it").unwrap());
    }

    #[test]
    fn rfc_4231_hmac_sha384_and_sha512_case_one() {
        for (hash, expected) in [
            (
                HashAlgorithm::Sha384,
                "afd03944d84895626b0825f4ab46907f15f9dadbe4101ec682aa034c7cebc59cfaea9ea9076ede7f4af152e8b2fa9cb6",
            ),
            (
                HashAlgorithm::Sha512,
                "87aa7cdea5ef619d4ff0b4241a1d6cb02379f4e2ce4ec2787ad0b30545e17cdedaa833b7d6b8a702038b274eaea3f4e4be9d914eeb61f1702e696c203a126854",
            ),
        ] {
            let key = import_raw_key(
                &[0x0b; 20],
                ImportAlgorithm::Hmac {
                    hash,
                    length_bits: None,
                },
                false,
                &[KeyUsage::Sign],
            )
           .unwrap();
            assert_eq!(sign(&key, b"Hi There").unwrap(), hex(expected));
        }
    }

    #[test]
    fn non_octet_hmac_import_masks_and_signs_with_retained_bits() {
        let key = import_raw_key(
            &[0xff; 20],
            ImportAlgorithm::Hmac {
                hash: HashAlgorithm::Sha256,
                length_bits: Some(155),
            },
            true,
            &[KeyUsage::Sign],
        )
        .unwrap();
        assert_eq!(
            key.algorithm(),
            &KeyAlgorithm::Hmac {
                hash: HashAlgorithm::Sha256,
                length_bits: 155,
            }
        );
        let mut expected_key = vec![0xff; 20];
        expected_key[19] = 0xe0;
        assert_eq!(
            export_key(KeyFormat::Raw, &key).unwrap(),
            ExportedKey::Raw(expected_key)
        );
        assert_eq!(
            sign(&key, b"ibex").unwrap(),
            hex("09dc61ba3ab858026005afe0e64a7e864f4be1256bedefce0e16d78dd5a571ae")
        );
        assert_eq!(
            import_raw_key(
                &[0xff; 20],
                ImportAlgorithm::Hmac {
                    hash: HashAlgorithm::Sha256,
                    length_bits: Some(152),
                },
                true,
                &[KeyUsage::Sign],
            )
            .unwrap_err()
            .name,
            ErrorName::DataError
        );
    }

    #[test]
    fn nist_gcm_empty_plaintext_case() {
        let key = import_raw_key(
            &[0; 16],
            ImportAlgorithm::AesGcm,
            false,
            &[KeyUsage::Encrypt, KeyUsage::Decrypt],
        )
        .unwrap();
        let params = AesGcmParams {
            iv: &[0; 12],
            additional_data: &[],
            tag_length_bits: 128,
        };
        let encrypted = encrypt(&key, params, &[]).unwrap();
        assert_eq!(encrypted, hex("58e2fccefa7e3061367f1d57a4e7455a"));
        assert_eq!(decrypt(&key, params, &encrypted).unwrap(), b"");

        let key = import_raw_key(
            &[0; 32],
            ImportAlgorithm::AesGcm,
            false,
            &[KeyUsage::Encrypt],
        )
        .unwrap();
        assert_eq!(
            encrypt(&key, params, &[]).unwrap(),
            hex("530f8afbc74536b9a963b4f1c4cb738b")
        );
        assert_eq!(
            import_raw_key(&[0; 24], ImportAlgorithm::AesGcm, false, &[])
                .unwrap_err()
                .name,
            ErrorName::NotSupportedError
        );
    }

    #[test]
    fn rfc_5869_hkdf_sha256_case_one() {
        let key = import_raw_key(
            &[0x0b; 22],
            ImportAlgorithm::Hkdf,
            false,
            &[KeyUsage::DeriveBits],
        )
        .unwrap();
        let output = derive_bits(
            DeriveAlgorithm::Hkdf {
                hash: HashAlgorithm::Sha256,
                salt: &hex("000102030405060708090a0b0c"),
                info: &hex("f0f1f2f3f4f5f6f7f8f9"),
            },
            &key,
            42 * 8,
        )
        .unwrap();
        assert_eq!(output, hex("3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"));
    }

    #[test]
    fn zero_length_hkdf_never_reaches_the_backend() {
        let key = import_raw_key(
            b"key",
            ImportAlgorithm::Hkdf,
            false,
            &[KeyUsage::DeriveBits],
        )
        .unwrap();
        // Over the budget at one output block, so a zero-length request that
        // still invoked ring would hash all of it uncounted.
        let info = vec![0x5a; MAX_HKDF_COMPRESSION_BLOCKS * 64];
        let hkdf = || DeriveAlgorithm::Hkdf {
            hash: HashAlgorithm::Sha256,
            salt: b"",
            info: &info,
        };
        assert_eq!(derive_bits(hkdf(), &key, 0).unwrap(), Vec::<u8>::new());
        assert_eq!(
            derive_bits(hkdf(), &key, 256).unwrap_err().name,
            ErrorName::OperationError
        );
    }

    #[test]
    fn hkdf_combined_work_is_bounded_for_bits_and_keys() {
        const WORK_BUDGET: usize = MAX_HKDF_COMPRESSION_BLOCKS;
        let key = import_raw_key(
            b"key",
            ImportAlgorithm::Hkdf,
            false,
            &[KeyUsage::DeriveBits, KeyUsage::DeriveKey],
        )
        .unwrap();

        // Empty salt and the three-byte key each account for one extract
        // compression block. At 255 output blocks, 257 expand blocks per
        // output block is the greatest whole-block cost below the budget.
        let expand_blocks = (WORK_BUDGET - 2) / 255;
        for hash in [HashAlgorithm::Sha256, HashAlgorithm::Sha512] {
            let maximum_info =
                expand_blocks * hash.compression_block_bytes() - 1 - hash.output_bytes();
            let info = vec![0x5a; maximum_info];
            derive_bits(
                DeriveAlgorithm::Hkdf {
                    hash,
                    salt: b"",
                    info: &info,
                },
                &key,
                255 * hash.output_bits(),
            )
            .unwrap();

            let info = vec![0x5a; maximum_info + 1];
            assert_eq!(
                derive_bits(
                    DeriveAlgorithm::Hkdf {
                        hash,
                        salt: b"",
                        info: &info,
                    },
                    &key,
                    255 * hash.output_bits(),
                )
                .unwrap_err()
                .name,
                ErrorName::OperationError
            );
        }

        // deriveKey requests only one SHA-256 output block, so crossing the
        // same work budget takes an info value of about 4 MiB.
        let info = vec![0x5a; (WORK_BUDGET - 2) * 64 - 32];
        assert_eq!(
            derive_key(
                DeriveAlgorithm::Hkdf {
                    hash: HashAlgorithm::Sha256,
                    salt: b"",
                    info: &info,
                },
                &key,
                DerivedKeyAlgorithm::Hmac {
                    hash: HashAlgorithm::Sha256,
                    length_bits: Some(256),
                },
                false,
                &[KeyUsage::Sign],
            )
            .unwrap_err()
            .name,
            ErrorName::OperationError
        );
    }

    #[test]
    fn pbkdf2_hmac_sha256_vector() {
        let key = import_raw_key(
            b"password",
            ImportAlgorithm::Pbkdf2,
            false,
            &[KeyUsage::DeriveBits],
        )
        .unwrap();
        let output = derive_bits(
            DeriveAlgorithm::Pbkdf2 {
                hash: HashAlgorithm::Sha256,
                salt: b"salt",
                iterations: 1,
            },
            &key,
            256,
        )
        .unwrap();
        assert_eq!(
            output,
            hex("120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b")
        );
    }

    #[test]
    fn caller_sized_work_is_bounded_before_backend_calls() {
        assert_eq!(
            generate_key(
                GenerateAlgorithm::Hmac {
                    hash: HashAlgorithm::Sha256,
                    length_bits: Some(MAX_HMAC_KEY_BITS + 8),
                },
                true,
                &[KeyUsage::Sign],
            )
            .unwrap_err()
            .name,
            ErrorName::OperationError
        );

        let hkdf = import_raw_key(
            b"key",
            ImportAlgorithm::Hkdf,
            false,
            &[KeyUsage::DeriveBits, KeyUsage::DeriveKey],
        )
        .unwrap();
        let hkdf_params = DeriveAlgorithm::Hkdf {
            hash: HashAlgorithm::Sha256,
            salt: b"",
            info: b"",
        };
        assert_eq!(
            derive_bits(hkdf_params, &hkdf, 255 * 256 + 8)
                .unwrap_err()
                .name,
            ErrorName::OperationError
        );
        assert_eq!(
            derive_key(
                hkdf_params,
                &hkdf,
                DerivedKeyAlgorithm::Hmac {
                    hash: HashAlgorithm::Sha256,
                    length_bits: Some(MAX_HMAC_KEY_BITS + 8),
                },
                true,
                &[KeyUsage::Sign],
            )
            .unwrap_err()
            .name,
            ErrorName::OperationError
        );

        let pbkdf2 = import_raw_key(
            b"password",
            ImportAlgorithm::Pbkdf2,
            false,
            &[KeyUsage::DeriveBits],
        )
        .unwrap();
        for iterations in [0, MAX_PBKDF2_ITERATIONS + 1] {
            assert_eq!(
                derive_bits(
                    DeriveAlgorithm::Pbkdf2 {
                        hash: HashAlgorithm::Sha256,
                        salt: b"salt",
                        iterations,
                    },
                    &pbkdf2,
                    8,
                )
                .unwrap_err()
                .name,
                ErrorName::OperationError
            );
        }
        assert_eq!(
            derive_bits(
                DeriveAlgorithm::Pbkdf2 {
                    hash: HashAlgorithm::Sha256,
                    salt: b"salt",
                    iterations: 1,
                },
                &pbkdf2,
                MAX_DERIVED_BITS + 8,
            )
            .unwrap_err()
            .name,
            ErrorName::OperationError
        );

        for hash in [
            HashAlgorithm::Sha256,
            HashAlgorithm::Sha384,
            HashAlgorithm::Sha512,
        ] {
            validate_pbkdf2_work(
                hash,
                MAX_PBKDF2_SALT_BYTES,
                MAX_PBKDF2_ITERATIONS,
                hash.output_bits(),
            )
            .unwrap();
            assert_eq!(
                validate_pbkdf2_work(
                    hash,
                    MAX_PBKDF2_SALT_BYTES,
                    MAX_PBKDF2_ITERATIONS,
                    hash.output_bits() + 8,
                )
                .unwrap_err()
                .name,
                ErrorName::OperationError
            );
        }

        assert_eq!(
            derive_key(
                hkdf_params,
                &hkdf,
                DerivedKeyAlgorithm::Hmac {
                    hash: HashAlgorithm::Sha256,
                    length_bits: Some(17),
                },
                true,
                &[KeyUsage::Sign],
            )
            .unwrap_err()
            .name,
            ErrorName::OperationError
        );
    }

    #[test]
    fn jwk_round_trip_and_nonextractable_rules() {
        let key = import_raw_key(
            &[7; 32],
            ImportAlgorithm::Hmac {
                hash: HashAlgorithm::Sha256,
                length_bits: None,
            },
            true,
            &[KeyUsage::Sign],
        )
        .unwrap();
        let ExportedKey::Jwk(jwk) = export_key(KeyFormat::Jwk, &key).unwrap() else {
            panic!()
        };
        let again = import_jwk_key(
            &jwk,
            ImportAlgorithm::Hmac {
                hash: HashAlgorithm::Sha256,
                length_bits: None,
            },
            true,
            &[KeyUsage::Sign],
        )
        .unwrap();
        assert_eq!(
            export_key(KeyFormat::Raw, &again).unwrap(),
            ExportedKey::Raw(vec![7; 32])
        );
        let base = import_raw_key(
            b"password",
            ImportAlgorithm::Pbkdf2,
            false,
            &[KeyUsage::DeriveBits],
        )
        .unwrap();
        assert_eq!(
            export_key(KeyFormat::Raw, &base).unwrap_err().name,
            ErrorName::InvalidAccessError
        );
        assert_eq!(
            import_raw_key(
                b"password",
                ImportAlgorithm::Pbkdf2,
                true,
                &[KeyUsage::DeriveBits]
            )
            .unwrap_err()
            .name,
            ErrorName::SyntaxError
        );
    }
}
