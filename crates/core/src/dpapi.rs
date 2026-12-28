//! Windows DPAPI helpers for `dpapi:<base64>` secret values.
//!
//! Members of this module are compiled on Windows only; on other targets the
//! functions return an error so the `.env` file with `dpapi:` values is not
//! usable outside Windows, which is the intended scope.

#[cfg(windows)]
mod inner {
    use anyhow::{bail, Result};
    use std::ffi::c_void;

    #[repr(C)]
    struct DataBlob {
        cb: u32,
        data: *mut u8,
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            input: *const DataBlob,
            description: *const u16,
            entropy: *const DataBlob,
            reserved: *const c_void,
            prompt: *const c_void,
            flags: u32,
            output: *mut DataBlob,
        ) -> i32;
        fn CryptUnprotectData(
            input: *const DataBlob,
            description: *mut *mut u16,
            entropy: *const DataBlob,
            reserved: *const c_void,
            prompt: *const c_void,
            flags: u32,
            output: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(ptr: *mut c_void) -> *mut c_void;
    }

    pub fn protect(data: &[u8], machine: bool) -> Result<Vec<u8>> {
        let input = DataBlob {
            cb: data.len() as u32,
            data: data.as_ptr() as *mut u8,
        };
        let mut output = DataBlob {
            cb: 0,
            data: std::ptr::null_mut(),
        };
        let flags = if machine { 0x4 } else { 0 };
        let ok = unsafe {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                flags,
                &mut output,
            )
        };
        if ok == 0 {
            bail!("CryptProtectData failed");
        }
        let bytes = unsafe { std::slice::from_raw_parts(output.data, output.cb as usize).to_vec() };
        unsafe { LocalFree(output.data as *mut c_void) };
        Ok(bytes)
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>> {
        let input = DataBlob {
            cb: data.len() as u32,
            data: data.as_ptr() as *mut u8,
        };
        let mut output = DataBlob {
            cb: 0,
            data: std::ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                &mut output,
            )
        };
        if ok == 0 {
            bail!("CryptUnprotectData failed (secret was stored by another user or machine?)");
        }
        let bytes = unsafe { std::slice::from_raw_parts(output.data, output.cb as usize).to_vec() };
        unsafe { LocalFree(output.data as *mut c_void) };
        Ok(bytes)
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

const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode_b64(data: &[u8]) -> String {
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        out.push(TABLE[(b[0] >> 2) as usize] as char);
        out.push(TABLE[(((b[0] & 3) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((b[1] & 15) << 2) | (b[2] >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(b[2] & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub fn decode_b64(text: &str) -> anyhow::Result<Vec<u8>> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let Some(a) = val(bytes[i]) else {
            anyhow::bail!("invalid base64")
        };
        let b = val(*bytes.get(i + 1).unwrap_or(&b'A')).unwrap_or(0);
        out.push((a << 2) | (b >> 4));
        if i + 2 < bytes.len() && bytes[i + 2] != b'=' {
            let c = val(bytes[i + 2]).unwrap_or(0);
            out.push((b << 4) | (c >> 2));
            if i + 3 < bytes.len() && bytes[i + 3] != b'=' {
                let d = val(bytes[i + 3]).unwrap_or(0);
                out.push((c << 6) | d);
            }
        }
        i += 4;
    }
    Ok(out)
}

pub fn unprotect_b64(encoded: &str) -> anyhow::Result<String> {
    let bytes = decode_b64(encoded)?;
    let plain = unprotect(&bytes)?;
    Ok(String::from_utf8_lossy(&plain).to_string())
}

pub fn protect_b64(plain: &str, machine: bool) -> anyhow::Result<String> {
    let bytes = protect(plain.as_bytes(), machine)?;
    Ok(encode_b64(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard() {
        // RFC 4648, section 10, and bytes that need `+` and `/`.
        for (plain, text) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (&[0xFB, 0xEF, 0xFF], "++//"),
        ] {
            assert_eq!(encode_b64(plain), text);
            assert_eq!(decode_b64(text).unwrap(), plain);
        }
        assert_eq!(decode_b64("Zm9v\r\nYmFy\n").unwrap(), b"foobar");
        assert!(decode_b64("!").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_protected_secret_is_read_back() {
        for machine in [false, true] {
            let secret = protect_b64("пароль", machine).unwrap();
            assert_eq!(unprotect_b64(&secret).unwrap(), "пароль");
        }
        assert!(unprotect_b64("Zm9v").is_err());
    }
}
