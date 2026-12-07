//! The tweaks' view of the registry, through winreg.

use std::io::ErrorKind;

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, RegType};

use pctools_core::tweaks::{Hive, Registry, Value};

#[derive(Debug, Default, Clone, Copy)]
pub struct WinRegistry;

fn root(hive: Hive) -> RegKey {
    RegKey::predef(match hive {
        Hive::User => HKEY_CURRENT_USER,
        Hive::Machine => HKEY_LOCAL_MACHINE,
    })
}

fn gone(e: &std::io::Error) -> bool {
    e.kind() == ErrorKind::NotFound
}

impl Registry for WinRegistry {
    fn get(&self, hive: Hive, key: &str, name: &str) -> Result<Option<Value>, String> {
        let k = match root(hive).open_subkey_with_flags(key, KEY_READ) {
            Ok(k) => k,
            Err(e) if gone(&e) => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        match k.get_raw_value(name) {
            Ok(v) => Ok(match v.vtype {
                RegType::REG_DWORD if v.bytes.len() >= 4 => {
                    Some(Value::Dword(u32::from_le_bytes([v.bytes[0], v.bytes[1], v.bytes[2], v.bytes[3]])))
                }
                RegType::REG_SZ | RegType::REG_EXPAND_SZ => {
                    let wide: Vec<u16> = v
                        .bytes
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .take_while(|c| *c != 0)
                        .collect();
                    Some(Value::Str(String::from_utf16_lossy(&wide)))
                }
                // Another type than a tweak writes: it can't match, so report it as text.
                other => Some(Value::Str(format!("({other:?})"))),
            }),
            Err(e) if gone(&e) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn key_exists(&self, hive: Hive, key: &str) -> bool {
        root(hive).open_subkey_with_flags(key, KEY_READ).is_ok()
    }

    fn set(&self, hive: Hive, key: &str, name: &str, value: &Value) -> Result<(), String> {
        let (k, _) = root(hive).create_subkey_with_flags(key, KEY_WRITE).map_err(|e| e.to_string())?;
        match value {
            Value::Dword(n) => k.set_value(name, n),
            Value::Str(s) => k.set_value(name, s),
        }
        .map_err(|e| e.to_string())
    }

    fn delete_value(&self, hive: Hive, key: &str, name: &str) -> Result<(), String> {
        let k = match root(hive).open_subkey_with_flags(key, KEY_WRITE) {
            Ok(k) => k,
            Err(e) if gone(&e) => return Ok(()),
            Err(e) => return Err(e.to_string()),
        };
        match k.delete_value(name) {
            Err(e) if !gone(&e) => Err(e.to_string()),
            _ => Ok(()),
        }
    }

    fn delete_key(&self, hive: Hive, key: &str) -> Result<(), String> {
        match root(hive).delete_subkey_all(key) {
            Err(e) if !gone(&e) => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}
