//! Platform credential backends implementing `exact_data::secrets::Backend` (LLP 1198 D2;
//! LLP 1172.009 E5, E11).
//!
//! - Single trait: implements `exact_data::secrets::Backend` (no duplicate secret trait, P11),
//!   with typed `SecretError` distinguishing `UnavailableBeforeFirstUnlock` from `NotFound`
//!   (`Ok(None)`) and generic `Io`.
//! - Apple: Keychain `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly` (`darwin.rs`).
//! - Windows: Windows Credential Manager (`CredReadW`/`CredWriteW`/`CredDeleteW`).
//! - Android: Keystore-wrapped backend hook + backup exclusion rule verifier.
//! - Linux: Secret Service hook + explicitly logged `0600` file fallback.
//! - Session-scoped `SessionSecretBroker` replacing `data/src/secrets.rs:432–585` `BROKER`.

pub mod broker;
#[cfg(target_vendor = "apple")]
pub mod darwin;
#[cfg(windows)]
pub mod windows;

pub use broker::{SessionSecretBroker, MAX_LEASES_PER_SESSION};
#[cfg(target_vendor = "apple")]
pub use darwin::KeychainBackend;

use exact_data::secrets::Backend;
use std::collections::BTreeMap;
use std::fmt;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Typed secret backend errors preserving the distinction between absent keys (`Ok(None)`),
/// locked / pre-first-unlock keystores, invalid names, and I/O failures (LLP 1172.009 E5, E11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretError {
    /// Device or user credential vault is locked / before first unlock; never conflate with absent.
    UnavailableBeforeFirstUnlock(String),
    /// Secret name failed `[a-z0-9._-]{1,64}` validation.
    InvalidName(String),
    /// Backend unavailable on this platform or configuration.
    Unavailable(String),
    /// Storage I/O or OS API failure.
    Io(String),
}

impl SecretError {
    pub fn prefix(&self) -> &'static str {
        match self {
            Self::UnavailableBeforeFirstUnlock(_) => "secret EUNAVAILABLE_LOCKED: ",
            Self::InvalidName(_) => "secret EINVAL: ",
            Self::Unavailable(_) => "secret EUNAVAILABLE: ",
            Self::Io(_) => "secret EIO: ",
        }
    }
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnavailableBeforeFirstUnlock(m)
            | Self::InvalidName(m)
            | Self::Unavailable(m)
            | Self::Io(m) => write!(f, "{}{m}", self.prefix()),
        }
    }
}

impl std::error::Error for SecretError {}

/// Typed secret backend trait implemented by every platform credential store in this crate.
pub trait TypedBackend: Send + Sync {
    fn read_typed(&self, name: &str) -> Result<Option<String>, SecretError>;
    fn write_typed(&self, name: &str, value: Option<&str>) -> Result<(), SecretError>;
}

macro_rules! impl_exact_backend {
    ($ty:ty) => {
        impl $crate::Backend for $ty {
            fn read(&self, name: &str) -> Result<Option<String>, String> {
                <Self as $crate::TypedBackend>::read_typed(self, name).map_err(|e| e.to_string())
            }

            fn write(&self, name: &str, value: Option<&str>) -> Result<(), String> {
                <Self as $crate::TypedBackend>::write_typed(self, name, value)
                    .map_err(|e| e.to_string())
            }
        }
    };
}
pub(crate) use impl_exact_backend;

impl_exact_backend!(MemoryBackend);
impl_exact_backend!(LoggedFileBackend);

/// Validate secret names using the single `exact_grants::valid_name` rule (`[a-z0-9._-]{1,64}`).
pub fn check_name(name: &str) -> Result<(), SecretError> {
    if exact_grants::valid_name(name) {
        Ok(())
    } else {
        Err(SecretError::InvalidName(format!(
            "`{name}` is not a valid secret name ([a-z0-9._-]{{1,64}})"
        )))
    }
}

/// Ephemeral in-memory backend for tests and scripted agent drives.
#[derive(Debug, Default)]
pub struct MemoryBackend {
    locked: Mutex<bool>,
    values: Mutex<BTreeMap<String, String>>,
}

impl MemoryBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Simulate a locked / pre-first-unlock keychain (for W1 seeded error-distinction tests).
    pub fn set_locked(&self, locked: bool) {
        *self.locked.lock().unwrap_or_else(|e| e.into_inner()) = locked;
    }
}

impl TypedBackend for MemoryBackend {
    fn read_typed(&self, name: &str) -> Result<Option<String>, SecretError> {
        check_name(name)?;
        if *self.locked.lock().unwrap_or_else(|e| e.into_inner()) {
            return Err(SecretError::UnavailableBeforeFirstUnlock(
                "credential store unavailable before first unlock".into(),
            ));
        }
        Ok(self
            .values
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned())
    }

    fn write_typed(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        check_name(name)?;
        if *self.locked.lock().unwrap_or_else(|e| e.into_inner()) {
            return Err(SecretError::UnavailableBeforeFirstUnlock(
                "credential store unavailable before first unlock".into(),
            ));
        }
        let mut map = self.values.lock().unwrap_or_else(|e| e.into_inner());
        match value {
            Some(v) => {
                map.insert(name.into(), v.into());
            }
            None => {
                map.remove(name);
            }
        }
        Ok(())
    }
}

/// Linux fallback `0600` file backend used only when no Secret Service daemon is available;
/// logs an explicit journal notice on initialization (LLP 1172.009 E5; LLP 1198 D2).
pub struct LoggedFileBackend {
    dir: PathBuf,
    journal: Arc<Mutex<Vec<String>>>,
}

impl LoggedFileBackend {
    pub fn new(dir: impl Into<PathBuf>, journal: Arc<Mutex<Vec<String>>>) -> Self {
        let dir = dir.into();
        journal
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(format!(
                "secrets: Secret Service unavailable; falling back to 0600 files under {}",
                dir.display()
            ));
        Self { dir, journal }
    }

    pub fn journal(&self) -> Arc<Mutex<Vec<String>>> {
        Arc::clone(&self.journal)
    }

    fn check_root(&self) -> Result<(), SecretError> {
        match std::fs::symlink_metadata(&self.dir) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(SecretError::Io(e.to_string())),
            Ok(meta) if meta.file_type().is_symlink() => Err(SecretError::Io(
                "secret store root must not be a symbolic link".into(),
            )),
            Ok(meta) if !meta.is_dir() => Err(SecretError::Io(
                "secret store root is not a directory".into(),
            )),
            Ok(_) => Ok(()),
        }
    }
}

impl TypedBackend for LoggedFileBackend {
    fn read_typed(&self, name: &str) -> Result<Option<String>, SecretError> {
        check_name(name)?;
        self.check_root()?;
        let path = self.dir.join(name);
        match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(SecretError::Io(e.to_string())),
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(SecretError::Io(
                    "secret file must not be a symbolic link".into(),
                ));
            }
            Ok(_) => {}
        }
        std::fs::read_to_string(&path)
            .map(Some)
            .map_err(|e| SecretError::Io(e.to_string()))
    }

    fn write_typed(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        check_name(name)?;
        self.check_root()?;
        let path = self.dir.join(name);
        let Some(value) = value else {
            return match std::fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(SecretError::Io(e.to_string())),
            };
        };
        std::fs::create_dir_all(&self.dir).map_err(|e| SecretError::Io(e.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o700))
                .map_err(|e| SecretError::Io(e.to_string()))?;
        }
        let tmp = self.dir.join(format!(".tmp.{name}.{}", std::process::id()));
        let mut opts = OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts
            .open(&tmp)
            .map_err(|e| SecretError::Io(e.to_string()))?;
        file.write_all(value.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|e| SecretError::Io(e.to_string()))?;
        drop(file);
        std::fs::rename(&tmp, &path).map_err(|e| SecretError::Io(e.to_string()))?;
        Ok(())
    }
}

/// Relative storage path excluded from Android Auto Backup (`fullBackupContent` and
/// `dataExtractionRules`; LLP 1198 D2, Step 1 W1).
pub const ANDROID_SECRETS_STORE_PATH: &str = "exact_secrets";

/// Verify that an Android backup-rules XML (`fullBackupContent` / `dataExtractionRules`)
/// explicitly excludes `exact_secrets` from cloud backup and device transfer.
pub fn verify_android_backup_exclusion(xml: &str) -> Result<(), SecretError> {
    let has_exclude = xml.contains("<exclude")
        && xml.contains(ANDROID_SECRETS_STORE_PATH)
        && (xml.contains("domain=\"file\"") || xml.contains("domain=\"sharedpref\""));
    if has_exclude {
        Ok(())
    } else {
        Err(SecretError::Unavailable(format!(
            "Android backup configuration omits <exclude ... path=\"{ANDROID_SECRETS_STORE_PATH}\"/>"
        )))
    }
}
