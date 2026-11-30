//! Apple Keychain implementation of `TypedBackend` / `exact_data::secrets::Backend`
//! (LLP 1198 D2; LLP 1172.009 E5).

use crate::{check_name, SecretError, TypedBackend};
use std::ffi::{c_char, c_int, c_uchar, c_void, CStr, CString};

extern "C" {
    fn exact_darwin_keychain_get(
        service: *const c_char,
        name: *const c_char,
        out_value: *mut *mut c_uchar,
        out_len: *mut usize,
        out_error: *mut *mut c_char,
    ) -> c_int;
    fn exact_darwin_keychain_set(
        service: *const c_char,
        name: *const c_char,
        value: *const c_uchar,
        len: usize,
        out_error: *mut *mut c_char,
    ) -> c_int;
    fn exact_darwin_keychain_forget(
        service: *const c_char,
        name: *const c_char,
        out_error: *mut *mut c_char,
    ) -> c_int;
    fn exact_darwin_keychain_free(ptr: *mut c_void);
}

#[derive(Debug, Clone)]
pub struct KeychainBackend {
    service: CString,
}

impl KeychainBackend {
    pub fn new(service: impl Into<String>) -> Self {
        let s: String = service.into();
        Self {
            service: CString::new(s).unwrap_or_else(|_| CString::new("exact.secrets").unwrap()),
        }
    }

    fn account(name: &str) -> Result<CString, SecretError> {
        check_name(name)?;
        CString::new(name).map_err(|_| SecretError::InvalidName(name.into()))
    }
}

fn take_error(rc: c_int, raw: *mut c_char, op: &str, name: &str) -> SecretError {
    let message = if raw.is_null() {
        format!("keychain {op} {name} failed")
    } else {
        unsafe {
            let m = CStr::from_ptr(raw).to_string_lossy().into_owned();
            exact_darwin_keychain_free(raw as *mut c_void);
            format!("keychain {op} {name}: {m}")
        }
    };
    if rc == -2 {
        SecretError::UnavailableBeforeFirstUnlock(message)
    } else {
        SecretError::Io(message)
    }
}

impl TypedBackend for KeychainBackend {
    fn read_typed(&self, name: &str) -> Result<Option<String>, SecretError> {
        let account = Self::account(name)?;
        let mut value: *mut c_uchar = std::ptr::null_mut();
        let mut len: usize = 0;
        let mut error: *mut c_char = std::ptr::null_mut();
        let rc = unsafe {
            exact_darwin_keychain_get(
                self.service.as_ptr(),
                account.as_ptr(),
                &mut value,
                &mut len,
                &mut error,
            )
        };
        match rc {
            0 => {
                let bytes = unsafe { std::slice::from_raw_parts(value, len).to_vec() };
                unsafe { exact_darwin_keychain_free(value as *mut c_void) };
                String::from_utf8(bytes)
                    .map(Some)
                    .map_err(|_| SecretError::Io(format!("keychain: {name} is not UTF-8")))
            }
            1 => Ok(None),
            other => Err(take_error(other, error, "read", name)),
        }
    }

    fn write_typed(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        let account = Self::account(name)?;
        let mut error: *mut c_char = std::ptr::null_mut();
        let rc = match value {
            Some(v) => unsafe {
                exact_darwin_keychain_set(
                    self.service.as_ptr(),
                    account.as_ptr(),
                    v.as_ptr(),
                    v.len(),
                    &mut error,
                )
            },
            None => unsafe {
                exact_darwin_keychain_forget(self.service.as_ptr(), account.as_ptr(), &mut error)
            },
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(take_error(
                rc,
                error,
                if value.is_some() { "write" } else { "forget" },
                name,
            ))
        }
    }
}

crate::impl_exact_backend!(KeychainBackend);
