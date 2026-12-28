//! String values in the Windows registry. On other systems nothing is stored.

use anyhow::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Root {
    CurrentUser,
    LocalMachine,
}

#[cfg(windows)]
mod inner {
    use super::Root;
    use crate::wide;
    use anyhow::{Context, Result};
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE,
        REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    impl Root {
        fn hkey(self) -> HKEY {
            match self {
                Root::CurrentUser => HKEY_CURRENT_USER,
                Root::LocalMachine => HKEY_LOCAL_MACHINE,
            }
        }
    }

    /// An open key, closed on drop.
    struct Key(HKEY);

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful open and is closed once.
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }

    pub fn get(root: Root, subkey: &str, name: &str) -> Option<String> {
        let name = HSTRING::from(name);
        let mut key = HKEY::default();
        // SAFETY: all pointers refer to locals that outlive the calls, and the
        // second query gets the size of the buffer it writes to.
        unsafe {
            let subkey = HSTRING::from(subkey);
            RegOpenKeyExW(root.hkey(), &subkey, 0, KEY_READ, &mut key)
                .ok()
                .ok()?;
            let key = Key(key);
            let mut size = 0u32;
            RegQueryValueExW(key.0, &name, None, None, None, Some(&mut size))
                .ok()
                .ok()?;
            if size == 0 {
                return None;
            }
            let mut buf = vec![0u16; (size as usize).div_ceil(2)];
            let data = Some(buf.as_mut_ptr().cast());
            RegQueryValueExW(key.0, &name, None, None, data, Some(&mut size))
                .ok()
                .ok()?;
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..end]))
        }
    }

    pub fn set(root: Root, subkey: &str, name: &str, value: &str, expand: bool) -> Result<()> {
        let mut key = HKEY::default();
        let kind = if expand { REG_EXPAND_SZ } else { REG_SZ };
        let data: Vec<u8> = wide(value).into_iter().flat_map(u16::to_le_bytes).collect();
        // SAFETY: all pointers refer to locals that outlive the calls.
        unsafe {
            RegCreateKeyExW(
                root.hkey(),
                &HSTRING::from(subkey),
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut key,
                None,
            )
            .ok()
            .with_context(|| format!("cannot create registry key {subkey}"))?;
            let key = Key(key);
            RegSetValueExW(key.0, &HSTRING::from(name), 0, kind, Some(&data))
                .ok()
                .with_context(|| format!("cannot write registry value {name}"))
        }
    }

    pub fn delete_tree(root: Root, subkey: &str) {
        // SAFETY: the key name is a local that outlives the call. A key that does
        // not exist is fine: it had to go anyway.
        let _ = unsafe { RegDeleteTreeW(root.hkey(), &HSTRING::from(subkey)) };
    }
}

#[cfg(not(windows))]
mod inner {
    use super::Root;
    use anyhow::{bail, Result};

    pub fn get(_root: Root, _subkey: &str, _name: &str) -> Option<String> {
        None
    }

    pub fn set(_root: Root, _subkey: &str, _name: &str, _value: &str, _expand: bool) -> Result<()> {
        bail!("the registry is only available on Windows")
    }

    pub fn delete_tree(_root: Root, _subkey: &str) {}
}

/// Read a value; an empty *name* is the default value of the key.
pub fn get(root: Root, subkey: &str, name: &str) -> Option<String> {
    inner::get(root, subkey, name)
}

/// Write a value and create its key. With `expand` Windows expands `%NAME%` in it.
pub fn set(root: Root, subkey: &str, name: &str, value: &str, expand: bool) -> Result<()> {
    inner::set(root, subkey, name, value, expand)
}

/// Delete a key with everything in it.
pub fn delete_tree(root: Root, subkey: &str) {
    inner::delete_tree(root, subkey)
}
