//! Removable W3C `SubtleCrypto` link unit (LLP 1172.008.000 §1.2, P9).
//!
//! Expands beyond SHA-2 and ECDSA P-256 signing to full standard `SubtleCrypto`:
//! AES-GCM (128/256), HMAC (SHA-256/384/512), HKDF, PBKDF2, Ed25519 sign/verify,
//! ECDSA P-256 sign/verify, and RSA-PSS/PKCS1-v1_5 verify.
//! Kept as its own removable link unit so apps that do not reach extended crypto
//! pay zero bytes (P9).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use p256::ecdsa::{
    signature::{Signer, Verifier},
    Signature as P256Signature, SigningKey as P256SigningKey, VerifyingKey as P256VerifyingKey,
};
use ring::{
    aead::{self, Aad, LessSafeKey, Nonce, UnboundKey},
    hkdf::{self, KeyType},
    hmac, pbkdf2,
    rand::{SecureRandom, SystemRandom},
    signature::{self, Ed25519KeyPair, KeyPair},
};
use std::num::NonZeroU32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HashAlg {
    Sha256,
    Sha384,
    Sha512,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CryptoError {
    InvalidKeyLength { expected: &'static str, got: usize },
    InvalidIvLength { expected: usize, got: usize },
    InvalidParameters { reason: String },
    OperationFailed { reason: String },
}

impl std::fmt::Display for CryptoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CryptoError::InvalidKeyLength { expected, got } => {
                write!(
                    f,
                    "invalid key length: expected {expected}, got {got} bytes"
                )
            }
            CryptoError::InvalidIvLength { expected, got } => {
                write!(f, "invalid IV length: expected {expected} bytes, got {got}")
            }
            CryptoError::InvalidParameters { reason } => write!(f, "invalid parameters: {reason}"),
            CryptoError::OperationFailed { reason } => {
                write!(f, "crypto operation failed: {reason}")
            }
        }
    }
}

impl std::error::Error for CryptoError {}

// ============================================================================
// AES-GCM (128-bit and 256-bit, 96-bit IV, 128-bit authentication tag)
// ============================================================================

fn aes_gcm_key(key: &[u8]) -> Result<LessSafeKey, CryptoError> {
    let alg = match key.len() {
        16 => &aead::AES_128_GCM,
        32 => &aead::AES_256_GCM,
        n => {
            return Err(CryptoError::InvalidKeyLength {
                expected: "16 (AES-128) or 32 (AES-256) bytes",
                got: n,
            });
        }
    };
    let unbound = UnboundKey::new(alg, key).map_err(|_| CryptoError::OperationFailed {
        reason: "failed to initialize AES-GCM key".into(),
    })?;
    Ok(LessSafeKey::new(unbound))
}

fn aes_gcm_nonce(iv: &[u8]) -> Result<Nonce, CryptoError> {
    let arr: [u8; 12] = iv.try_into().map_err(|_| CryptoError::InvalidIvLength {
        expected: 12,
        got: iv.len(),
    })?;
    Ok(Nonce::assume_unique_for_key(arr))
}

/// Encrypts `plaintext` with AES-GCM (128 or 256) and returns `ciphertext || 16-byte tag`.
pub fn aes_gcm_encrypt(
    key: &[u8],
    iv: &[u8],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let key = aes_gcm_key(key)?;
    let nonce = aes_gcm_nonce(iv)?;
    let mut buf = plaintext.to_vec();
    key.seal_in_place_append_tag(nonce, Aad::from(aad), &mut buf)
        .map_err(|_| CryptoError::OperationFailed {
            reason: "AES-GCM seal failed".into(),
        })?;
    Ok(buf)
}

/// Verifies tag and decrypts `ciphertext_and_tag` with AES-GCM (128 or 256).
pub fn aes_gcm_decrypt(
    key: &[u8],
    iv: &[u8],
    aad: &[u8],
    ciphertext_and_tag: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if ciphertext_and_tag.len() < aead::AES_256_GCM.tag_len() {
        return Err(CryptoError::OperationFailed {
            reason: "ciphertext shorter than authentication tag".into(),
        });
    }
    let key = aes_gcm_key(key)?;
    let nonce = aes_gcm_nonce(iv)?;
    let mut buf = ciphertext_and_tag.to_vec();
    let plain = key
        .open_in_place(nonce, Aad::from(aad), &mut buf)
        .map_err(|_| CryptoError::OperationFailed {
            reason: "AES-GCM authentication failed".into(),
        })?;
    Ok(plain.to_vec())
}

// ============================================================================
// HMAC (SHA-256, SHA-384, SHA-512)
// ============================================================================

fn hmac_alg(hash: HashAlg) -> hmac::Algorithm {
    match hash {
        HashAlg::Sha256 => hmac::HMAC_SHA256,
        HashAlg::Sha384 => hmac::HMAC_SHA384,
        HashAlg::Sha512 => hmac::HMAC_SHA512,
    }
}

pub fn hmac_sign(hash: HashAlg, key: &[u8], data: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if key.is_empty() {
        return Err(CryptoError::InvalidKeyLength {
            expected: "non-empty HMAC key",
            got: 0,
        });
    }
    let k = hmac::Key::new(hmac_alg(hash), key);
    Ok(hmac::sign(&k, data).as_ref().to_vec())
}

pub fn hmac_verify(
    hash: HashAlg,
    key: &[u8],
    data: &[u8],
    tag: &[u8],
) -> Result<bool, CryptoError> {
    if key.is_empty() {
        return Err(CryptoError::InvalidKeyLength {
            expected: "non-empty HMAC key",
            got: 0,
        });
    }
    let k = hmac::Key::new(hmac_alg(hash), key);
    Ok(hmac::verify(&k, data, tag).is_ok())
}

// ============================================================================
// HKDF (RFC 5869, SHA-256 / SHA-384 / SHA-512)
// ============================================================================

struct OutputLen(usize);

impl hkdf::KeyType for OutputLen {
    fn len(&self) -> usize {
        self.0
    }
}

pub fn hkdf_derive_bits(
    hash: HashAlg,
    ikm: &[u8],
    salt: &[u8],
    info: &[u8],
    output_bytes: usize,
) -> Result<Vec<u8>, CryptoError> {
    let alg = match hash {
        HashAlg::Sha256 => hkdf::HKDF_SHA256,
        HashAlg::Sha384 => hkdf::HKDF_SHA384,
        HashAlg::Sha512 => hkdf::HKDF_SHA512,
    };
    let max_bytes = alg.len() * 255;
    if output_bytes == 0 || output_bytes > max_bytes {
        return Err(CryptoError::InvalidParameters {
            reason: format!("HKDF output_bytes ({output_bytes}) must be in 1..={max_bytes}"),
        });
    }
    let prk = hkdf::Salt::new(alg, salt).extract(ikm);
    let info_slices = [info];
    let okm = prk
        .expand(&info_slices, OutputLen(output_bytes))
        .map_err(|_| CryptoError::OperationFailed {
            reason: "HKDF expand failed".into(),
        })?;
    let mut out = vec![0u8; output_bytes];
    okm.fill(&mut out)
        .map_err(|_| CryptoError::OperationFailed {
            reason: "HKDF fill failed".into(),
        })?;
    Ok(out)
}

// ============================================================================
// PBKDF2 (RFC 2898 / RFC 6070, SHA-256 / SHA-384 / SHA-512)
// ============================================================================

pub fn pbkdf2_derive_bits(
    hash: HashAlg,
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    output_bytes: usize,
) -> Result<Vec<u8>, CryptoError> {
    let iters = NonZeroU32::new(iterations).ok_or_else(|| CryptoError::InvalidParameters {
        reason: "PBKDF2 iterations must be >= 1".into(),
    })?;
    if output_bytes == 0 {
        return Err(CryptoError::InvalidParameters {
            reason: "PBKDF2 output_bytes must be >= 1".into(),
        });
    }
    let alg = match hash {
        HashAlg::Sha256 => pbkdf2::PBKDF2_HMAC_SHA256,
        HashAlg::Sha384 => pbkdf2::PBKDF2_HMAC_SHA384,
        HashAlg::Sha512 => pbkdf2::PBKDF2_HMAC_SHA512,
    };
    let mut out = vec![0u8; output_bytes];
    pbkdf2::derive(alg, iters, salt, password, &mut out);
    Ok(out)
}

// ============================================================================
// Ed25519 (RFC 8032): generate, sign, verify
// ============================================================================

#[derive(Clone)]
pub struct Ed25519SeedKeyPair {
    seed: [u8; 32],
    public: [u8; 32],
}

impl std::fmt::Debug for Ed25519SeedKeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ed25519SeedKeyPair")
            .field("public_len", &self.public.len())
            .finish()
    }
}

impl Ed25519SeedKeyPair {
    pub fn generate() -> Result<Self, CryptoError> {
        let rng = SystemRandom::new();
        let mut seed = [0u8; 32];
        rng.fill(&mut seed)
            .map_err(|_| CryptoError::OperationFailed {
                reason: "OS CSPRNG failed for Ed25519 generation".into(),
            })?;
        Self::from_seed(seed)
    }

    pub fn from_seed(seed: [u8; 32]) -> Result<Self, CryptoError> {
        let kp = Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|_| {
            CryptoError::OperationFailed {
                reason: "invalid Ed25519 seed".into(),
            }
        })?;
        let public: [u8; 32] =
            kp.public_key()
                .as_ref()
                .try_into()
                .map_err(|_| CryptoError::OperationFailed {
                    reason: "unexpected Ed25519 public key length".into(),
                })?;
        Ok(Self { seed, public })
    }

    pub fn public_key_bytes(&self) -> &[u8; 32] {
        &self.public
    }

    pub fn sign(&self, message: &[u8]) -> Result<[u8; 64], CryptoError> {
        let kp = Ed25519KeyPair::from_seed_unchecked(&self.seed).map_err(|_| {
            CryptoError::OperationFailed {
                reason: "invalid Ed25519 seed".into(),
            }
        })?;
        let sig = kp.sign(message);
        sig.as_ref()
            .try_into()
            .map_err(|_| CryptoError::OperationFailed {
                reason: "unexpected Ed25519 signature length".into(),
            })
    }
}

pub fn ed25519_verify(public_key: &[u8], message: &[u8], sig: &[u8]) -> bool {
    if public_key.len() != 32 || sig.len() != 64 {
        return false;
    }
    signature::UnparsedPublicKey::new(&signature::ED25519, public_key)
        .verify(message, sig)
        .is_ok()
}

// ============================================================================
// ECDSA P-256 verify (closing exact2's sign-only gap) + sign
// ============================================================================

/// Signs `message` with a raw 32-byte P-256 private scalar, returning 64-byte fixed `r || s`.
pub fn ecdsa_p256_sign(private_scalar: &[u8], message: &[u8]) -> Result<[u8; 64], CryptoError> {
    let key =
        P256SigningKey::from_slice(private_scalar).map_err(|_| CryptoError::InvalidKeyLength {
            expected: "valid 32-byte P-256 scalar",
            got: private_scalar.len(),
        })?;
    let sig: P256Signature = key.sign(message);
    sig.to_bytes()
        .as_slice()
        .try_into()
        .map_err(|_| CryptoError::OperationFailed {
            reason: "unexpected P-256 signature length".into(),
        })
}

/// Verifies a 64-byte fixed `r || s` ECDSA P-256 signature against an uncompressed/compressed SEC1 public key.
pub fn ecdsa_p256_verify(public_key_sec1: &[u8], message: &[u8], signature_rs: &[u8]) -> bool {
    let Ok(vk) = P256VerifyingKey::from_sec1_bytes(public_key_sec1) else {
        return false;
    };
    let Ok(sig) = P256Signature::from_slice(signature_rs) else {
        return false;
    };
    vk.verify(message, &sig).is_ok()
}

// ============================================================================
// RSA-PSS / RSA-PKCS1-v1_5 verification (SHA-256)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RsaVerifyScheme {
    PssSha256,
    Pkcs1v15Sha256,
}

/// Verifies an RSA signature against an ASN.1 DER `RSAPublicKey` (RFC 3447).
pub fn rsa_verify_der(
    scheme: RsaVerifyScheme,
    public_key_der: &[u8],
    message: &[u8],
    sig: &[u8],
) -> bool {
    let alg: &'static dyn signature::VerificationAlgorithm = match scheme {
        RsaVerifyScheme::PssSha256 => &signature::RSA_PSS_2048_8192_SHA256,
        RsaVerifyScheme::Pkcs1v15Sha256 => &signature::RSA_PKCS1_2048_8192_SHA256,
    };
    signature::UnparsedPublicKey::new(alg, public_key_der)
        .verify(message, sig)
        .is_ok()
}
