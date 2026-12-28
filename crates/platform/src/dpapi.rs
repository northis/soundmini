//! Windows DPAPI: secrets that only this user or this machine can decrypt.
//! On other systems the functions return an error.

use crate::base64;
use anyhow::Result;

#[cfg(windows)]
mod inner {
    use anyhow::{Context, Result};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_LOCAL_MACHINE, CRYPT_INTEGER_BLOB,
    };

    fn input(data: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
        Ok(CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(data.len())?,
            pbData: data.as_ptr().cast_mut(),
        })
    }

    /// Copy the output of a DPAPI call and free it.
    ///
    /// # Safety
    /// `blob` must come from a successful DPAPI call and must not be used again.
    unsafe fn take(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        let bytes = std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
        LocalFree(HLOCAL(blob.pbData.cast()));
        bytes
    }

    pub fn protect(data: &[u8], machine: bool) -> Result<Vec<u8>> {
        let mut output = CRYPT_INTEGER_BLOB::default();
        let flags = if machine {
            CRYPTPROTECT_LOCAL_MACHINE
        } else {
            0
        };
        // SAFETY: the input blob points to `data`, which DPAPI only reads. After a
        // success `output` holds a buffer that belongs to us.
        unsafe {
            CryptProtectData(
                &input(data)?,
                PCWSTR::null(),
                None,
                None,
                None,
                flags,
                &mut output,
            )
            .context("CryptProtectData failed")?;
            Ok(take(output))
        }
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>> {
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: as in `protect`.
        unsafe {
            CryptUnprotectData(&input(data)?, None, None, None, None, 0, &mut output).context(
                "CryptUnprotectData failed (the secret was stored by another user or on another machine)",
            )?;
            Ok(take(output))
        }
    }
}

#[cfg(not(windows))]
mod inner {
    use anyhow::{bail, Result};

    pub fn protect(_data: &[u8], _machine: bool) -> Result<Vec<u8>> {
        bail!("DPAPI secrets are only available on Windows")
    }

    pub fn unprotect(_data: &[u8]) -> Result<Vec<u8>> {
        bail!("DPAPI secrets are only available on Windows")
    }
}

pub use inner::{protect, unprotect};

pub fn unprotect_b64(encoded: &str) -> Result<String> {
    let plain = unprotect(&base64::decode(encoded)?)?;
    Ok(String::from_utf8_lossy(&plain).to_string())
}

/// `machine` lets every user of this machine decrypt the secret.
pub fn protect_b64(plain: &str, machine: bool) -> Result<String> {
    Ok(base64::encode(&protect(plain.as_bytes(), machine)?))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_protected_secret_is_read_back() {
        for machine in [false, true] {
            let secret = protect_b64("пароль", machine).unwrap();
            assert_eq!(unprotect_b64(&secret).unwrap(), "пароль");
        }
        assert!(unprotect_b64("Zm9v").is_err());
    }
}
