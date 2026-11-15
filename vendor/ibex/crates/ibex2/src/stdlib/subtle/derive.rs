#[cfg(feature = "crypto")]
pub(crate) fn preflight_derive_access(
    algorithm: DeriveAlgorithm<'_>,
    base_key: &CryptoKey,
    usage: KeyUsage,
) -> Result<()> {
    require_usage(base_key, usage)?;
    match algorithm {
        DeriveAlgorithm::Hkdf { .. } if base_key.algorithm != KeyAlgorithm::Hkdf => {
            Err(Error::invalid_access("HKDF requires an HKDF base key"))
        }
        DeriveAlgorithm::Pbkdf2 { .. } if base_key.algorithm != KeyAlgorithm::Pbkdf2 => {
            Err(Error::invalid_access("PBKDF2 requires a PBKDF2 base key"))
        }
        _ => Ok(()),
    }
}

#[cfg(feature = "crypto")]
fn validate_pbkdf2_work(
    hash: HashAlgorithm,
    salt_len: usize,
    iterations: u32,
    length_bits: usize,
) -> Result<()> {
    if iterations == 0 {
        return Err(Error::operation("PBKDF2 iterations must be non-zero"));
    }
    if iterations > MAX_PBKDF2_ITERATIONS {
        return Err(Error::operation(format!(
            "PBKDF2 iterations exceed the per-call limit of {MAX_PBKDF2_ITERATIONS}"
        )));
    }
    if salt_len > MAX_PBKDF2_SALT_BYTES {
        return Err(Error::operation(format!(
            "PBKDF2 salt exceeds the per-call limit of {MAX_PBKDF2_SALT_BYTES} bytes"
        )));
    }

    let output_bytes = length_bits / 8;
    let output_blocks = output_bytes.div_ceil(hash.output_bytes());
    let salt_bytes = salt_len
        .checked_add(4)
        .ok_or_else(|| Error::operation("PBKDF2 salt length overflow"))?;
    let salt_blocks = salt_bytes.div_ceil(hash.compression_block_bytes()).max(1);
    let per_output_block = u64::from(iterations)
        .checked_add(
            u64::try_from(salt_blocks)
                .map_err(|_| Error::operation("PBKDF2 salt work overflow"))?,
        )
        .ok_or_else(|| Error::operation("PBKDF2 work overflow"))?;
    let work = u64::try_from(output_blocks)
        .ok()
        .and_then(|blocks| blocks.checked_mul(per_output_block))
        .ok_or_else(|| Error::operation("PBKDF2 work overflow"))?;
    let maximum_salt_blocks = (MAX_PBKDF2_SALT_BYTES + 4)
        .div_ceil(hash.compression_block_bytes())
        .max(1);
    let maximum = u64::from(MAX_PBKDF2_ITERATIONS)
        + u64::try_from(maximum_salt_blocks).expect("the fixed PBKDF2 salt ceiling fits in u64");
    if work > maximum {
        return Err(Error::operation(format!(
            "PBKDF2 combined work {work} exceeds the per-call limit of {maximum} for {}",
            hash.name()
        )));
    }
    Ok(())
}

#[cfg(feature = "crypto")]
fn compression_blocks(input_bytes: usize, block_bytes: usize, label: &str) -> Result<usize> {
    input_bytes
        .checked_add(block_bytes - 1)
        .map(|bytes| (bytes / block_bytes).max(1))
        .ok_or_else(|| Error::operation(format!("{label} length overflow")))
}

#[cfg(feature = "crypto")]
fn validate_hkdf_work(
    hash: HashAlgorithm,
    salt_len: usize,
    key_len: usize,
    info_len: usize,
    length_bits: usize,
) -> Result<()> {
    let block_bytes = hash.compression_block_bytes();
    let extract = compression_blocks(salt_len, block_bytes, "HKDF salt")?
        .checked_add(compression_blocks(
            key_len,
            block_bytes,
            "HKDF key material",
        )?)
        .ok_or_else(|| Error::operation("HKDF extract work overflow"))?;
    let expand_input = info_len
        .checked_add(1)
        .and_then(|bytes| bytes.checked_add(hash.output_bytes()))
        .ok_or_else(|| Error::operation("HKDF info length overflow"))?;
    let expand_per_output = compression_blocks(expand_input, block_bytes, "HKDF info")?;
    let output_blocks = (length_bits / 8).div_ceil(hash.output_bytes());
    let expand = output_blocks
        .checked_mul(expand_per_output)
        .ok_or_else(|| Error::operation("HKDF expand work overflow"))?;
    let work = extract
        .checked_add(expand)
        .ok_or_else(|| Error::operation("HKDF combined work overflow"))?;
    if work > MAX_HKDF_COMPRESSION_BLOCKS {
        return Err(Error::operation(format!(
            "HKDF combined work {work} exceeds the per-call limit of {MAX_HKDF_COMPRESSION_BLOCKS} compression blocks for {}",
            hash.name()
        )));
    }
    Ok(())
}

#[cfg(feature = "crypto")]
fn derive_material(
    algorithm: DeriveAlgorithm<'_>,
    base_key: &CryptoKey,
    usage: KeyUsage,
    length_bits: usize,
) -> Result<Vec<u8>> {
    preflight_derive_access(algorithm, base_key, usage)?;
    if !length_bits.is_multiple_of(8) {
        return Err(Error::operation("derived length must be a multiple of 8"));
    }
    if length_bits > MAX_DERIVED_BITS {
        return Err(Error::operation(format!(
            "derived length exceeds the per-call limit of {MAX_DERIVED_BITS} bits"
        )));
    }

    // Validate the algorithm, key type, and all algorithm-specific work
    // limits before allocating the caller-selected output buffer.
    match algorithm {
        DeriveAlgorithm::Hkdf { hash, salt, info } => {
            let maximum = 255 * hash.output_bits();
            if length_bits > maximum {
                return Err(Error::operation(format!(
                    "HKDF output exceeds 255 times the {hash_name} length",
                    hash_name = hash.name()
                )));
            }
            validate_hkdf_work(
                hash,
                salt.len(),
                base_key.material.len(),
                info.len(),
                length_bits,
            )?;
        }
        DeriveAlgorithm::Pbkdf2 {
            hash,
            salt,
            iterations,
        } => {
            validate_pbkdf2_work(hash, salt.len(), iterations, length_bits)?;
        }
    }

    let mut output = vec![0; length_bits / 8];
    match algorithm {
        // A zero-length HKDF result is empty, and computing it would still
        // hash all of `info` once inside ring. The work budget counts no
        // expand blocks for it, so it must never reach the backend.
        DeriveAlgorithm::Hkdf { .. } if output.is_empty() => {}
        DeriveAlgorithm::Hkdf { hash, salt, info } => {
            let algorithm = match hash {
                HashAlgorithm::Sha256 => ring::hkdf::HKDF_SHA256,
                HashAlgorithm::Sha384 => ring::hkdf::HKDF_SHA384,
                HashAlgorithm::Sha512 => ring::hkdf::HKDF_SHA512,
            };
            struct Length(usize);
            impl ring::hkdf::KeyType for Length {
                fn len(&self) -> usize {
                    self.0
                }
            }
            let salt = ring::hkdf::Salt::new(algorithm, salt);
            let prk = salt.extract(&base_key.material);
            let info = [info];
            prk.expand(&info, Length(output.len()))
                .and_then(|okm| okm.fill(&mut output))
                .map_err(|_| Error::operation("HKDF requested too much output"))?;
        }
        DeriveAlgorithm::Pbkdf2 {
            hash,
            salt,
            iterations,
        } => {
            let iterations = std::num::NonZeroU32::new(iterations)
                .expect("PBKDF2 iterations were validated before allocation");
            let algorithm = match hash {
                HashAlgorithm::Sha256 => ring::pbkdf2::PBKDF2_HMAC_SHA256,
                HashAlgorithm::Sha384 => ring::pbkdf2::PBKDF2_HMAC_SHA384,
                HashAlgorithm::Sha512 => ring::pbkdf2::PBKDF2_HMAC_SHA512,
            };
            ring::pbkdf2::derive(algorithm, iterations, salt, &base_key.material, &mut output);
        }
    }
    Ok(output)
}

pub fn derive_bits(
    algorithm: DeriveAlgorithm<'_>,
    base_key: &CryptoKey,
    length_bits: usize,
) -> Result<Vec<u8>> {
    #[cfg(not(feature = "crypto"))]
    {
        let _ = (algorithm, base_key, length_bits);
        Err(Error::feature_unavailable())
    }
    #[cfg(feature = "crypto")]
    derive_material(algorithm, base_key, KeyUsage::DeriveBits, length_bits)
}

pub fn derive_key(
    algorithm: DeriveAlgorithm<'_>,
    base_key: &CryptoKey,
    derived: DerivedKeyAlgorithm,
    extractable: bool,
    usages: &[KeyUsage],
) -> Result<CryptoKey> {
    #[cfg(not(feature = "crypto"))]
    {
        let _ = (algorithm, base_key, derived, extractable, usages);
        Err(Error::feature_unavailable())
    }
    #[cfg(feature = "crypto")]
    {
        if usages.is_empty() {
            return Err(Error::syntax("derived secret keys need at least one usage"));
        }
        let (import, length_bits) = match derived {
            DerivedKeyAlgorithm::Hmac { hash, length_bits } => {
                let length_bits = length_bits.unwrap_or_else(|| hash.hmac_default_bits());
                validate_hmac_generated_length(length_bits)?;
                (
                    ImportAlgorithm::Hmac {
                        hash,
                        length_bits: Some(length_bits),
                    },
                    length_bits,
                )
            }
            DerivedKeyAlgorithm::AesGcm { length_bits } => {
                validate_aes_length(length_bits)?;
                (ImportAlgorithm::AesGcm, length_bits)
            }
        };
        // Refuse invalid derived-key usages before performing the KDF.
        match import {
            ImportAlgorithm::Hmac { .. } => {
                validate_usages(usages, &[KeyUsage::Sign, KeyUsage::Verify])?;
            }
            ImportAlgorithm::AesGcm => {
                validate_usages(
                    usages,
                    &[
                        KeyUsage::Encrypt,
                        KeyUsage::Decrypt,
                        KeyUsage::WrapKey,
                        KeyUsage::UnwrapKey,
                    ],
                )?;
            }
            _ => unreachable!(),
        }
        let material = derive_material(algorithm, base_key, KeyUsage::DeriveKey, length_bits)?;
        import_material(material, import, extractable, usages)
    }
}
