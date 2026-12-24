//! The few things this program does with the registry.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, WIN32_ERROR,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, KEY_WOW64_64KEY,
    REG_OPTION_NON_VOLATILE, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegEnumValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::{Error, HSTRING, PCWSTR, PWSTR};

/// Windows allows no longer name for a value: 16,383 characters and a zero.
const LONGEST_NAME: usize = 16_384;
/// More than any value here needs. A larger one is not what this program looks for.
const LARGEST_DATA: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hive {
    User,
    Machine,
}

impl Hive {
    fn handle(self) -> HKEY {
        match self {
            Self::User => HKEY_CURRENT_USER,
            Self::Machine => HKEY_LOCAL_MACHINE,
        }
    }
}

/// An open key.
pub(crate) struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened by this program, and nobody uses it any more.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Value {
    pub(crate) kind: REG_VALUE_TYPE,
    pub(crate) data: Vec<u8>,
}

impl Value {
    /// The text in it, up to the first zero.
    pub(crate) fn text(&self) -> Vec<u16> {
        let (units, _) = self.data.as_chunks();
        let units = units.iter().map(|&unit| u16::from_le_bytes(unit));
        units.take_while(|&unit| unit != 0).collect()
    }
}

impl Key {
    /// Opens a key to read it. `None` if it is not there.
    pub(crate) fn open(hive: Hive, path: &str) -> Result<Option<Self>, Error> {
        let mut key = HKEY::default();
        let rights = KEY_QUERY_VALUE | KEY_WOW64_64KEY;
        let path = HSTRING::from(path);
        // SAFETY: the hive is always open, `path` ends with a zero and `key` is live.
        let result = unsafe { RegOpenKeyExW(hive.handle(), &path, None, rights, &mut key) };
        if result == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        result.ok()?;
        Ok(Some(Self(key)))
    }

    /// Opens a key to write its values, and makes it if it is not there.
    pub(crate) fn create(hive: Hive, path: &str) -> Result<Self, Error> {
        let mut key = HKEY::default();
        let rights = KEY_SET_VALUE | KEY_WOW64_64KEY;
        let path = HSTRING::from(path);
        // SAFETY: the hive is always open, `path` ends with a zero and `key` is live.
        let result = unsafe {
            RegCreateKeyExW(
                hive.handle(),
                &path,
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                rights,
                None,
                &mut key,
                None,
            )
        };
        result.ok()?;
        Ok(Self(key))
    }

    /// The value with this name. `None` if it is not there.
    pub(crate) fn value(&self, name: &HSTRING) -> Result<Option<Value>, Error> {
        let mut kind = REG_VALUE_TYPE::default();
        let read = with_room(|data, length| {
            // SAFETY: the key is open, `name` ends with a zero, `kind` and `length` are live, and
            // `data` is writable for `length` bytes.
            unsafe {
                RegQueryValueExW(
                    self.0,
                    name,
                    None,
                    Some(&mut kind),
                    Some(data),
                    Some(length),
                )
            }
        });
        match read {
            Err(ERROR_FILE_NOT_FOUND) => Ok(None),
            Err(error) => Err(error.into()),
            Ok(data) => Ok(Some(Value { kind, data })),
        }
    }

    /// Every value and its name.
    pub(crate) fn values(&self) -> Result<Vec<(OsString, Value)>, Error> {
        let mut name = vec![0; LONGEST_NAME];
        let mut values = Vec::new();
        for index in 0.. {
            let mut name_length = 0;
            let mut kind = 0;
            let read = with_room(|data, length| {
                name_length = LONGEST_NAME as u32;
                // SAFETY: the key is open, `name` is writable for `name_length` characters and
                // `data` for `length` bytes, and the rest is live.
                unsafe {
                    RegEnumValueW(
                        self.0,
                        index,
                        Some(PWSTR(name.as_mut_ptr())),
                        &mut name_length,
                        None,
                        Some(&mut kind),
                        Some(data),
                        Some(length),
                    )
                }
            });
            match read {
                Err(ERROR_NO_MORE_ITEMS) => break,
                // Too large. It is not a command line.
                Err(ERROR_MORE_DATA) => {}
                Err(error) => return Err(error.into()),
                Ok(data) => {
                    let name = OsString::from_wide(&name[..name_length as usize]);
                    let kind = REG_VALUE_TYPE(kind);
                    values.push((name, Value { kind, data }));
                }
            }
        }
        Ok(values)
    }

    pub(crate) fn set(
        &self,
        name: &HSTRING,
        kind: REG_VALUE_TYPE,
        data: &[u8],
    ) -> Result<(), Error> {
        // SAFETY: the key is open, and `name` ends with a zero.
        unsafe { RegSetValueExW(self.0, PCWSTR(name.as_ptr()), None, kind, Some(data)) }.ok()
    }
}

/// Calls `read` with a buffer and its length, and with a larger one as long as it asks for that.
fn with_room(
    mut read: impl FnMut(*mut u8, &mut u32) -> WIN32_ERROR,
) -> Result<Vec<u8>, WIN32_ERROR> {
    let mut data = vec![0; 1024];
    loop {
        let mut length = data.len() as u32;
        let result = read(data.as_mut_ptr(), &mut length);
        // The length that is asked for may be out of date by the next call.
        if result == ERROR_MORE_DATA && data.len() < LARGEST_DATA {
            data.resize(data.len() * 4, 0);
            continue;
        }
        if result.is_err() {
            return Err(result);
        }
        data.truncate(length as usize);
        return Ok(data);
    }
}
