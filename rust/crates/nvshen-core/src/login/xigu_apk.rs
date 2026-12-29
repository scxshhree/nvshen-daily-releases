use super::PROFILE_ERROR;
use std::{
    collections::BTreeMap,
    io::{Read, Seek, SeekFrom},
};

const MAX_SIGNING_BLOCK: u64 = 1024 * 1024;

/// Read Walle's channel JSON without loading the game's assets or executing it.
pub(super) fn channel_values(
    mut input: impl Read + Seek,
    directory: u64,
) -> Result<BTreeMap<String, String>, String> {
    let fail = || PROFILE_ERROR.to_owned();
    if directory < 24 {
        return Ok(BTreeMap::new());
    }
    input
        .seek(SeekFrom::Start(directory - 24))
        .map_err(|_| fail())?;
    let mut footer = [0u8; 24];
    input.read_exact(&mut footer).map_err(|_| fail())?;
    if &footer[8..] != b"APK Sig Block 42" {
        return Ok(BTreeMap::new());
    }
    let size = u64::from_le_bytes(footer[..8].try_into().unwrap());
    if !(24..=MAX_SIGNING_BLOCK).contains(&size) {
        return Err(fail());
    }
    let start = directory.checked_sub(size + 8).ok_or_else(fail)?;
    input.seek(SeekFrom::Start(start)).map_err(|_| fail())?;
    let mut prefix = [0u8; 8];
    input.read_exact(&mut prefix).map_err(|_| fail())?;
    if u64::from_le_bytes(prefix) != size {
        return Err(fail());
    }
    let mut remaining = size - 24;
    let mut result = None;
    while remaining != 0 {
        if remaining < 12 {
            return Err(fail());
        }
        let mut header = [0u8; 12];
        input.read_exact(&mut header).map_err(|_| fail())?;
        let length = u64::from_le_bytes(header[..8].try_into().unwrap());
        if length < 4 || length > remaining - 8 {
            return Err(fail());
        }
        let id = u32::from_le_bytes(header[8..].try_into().unwrap());
        if id == 0x7177_7777 {
            if result.is_some() || length - 4 > 64 * 1024 {
                return Err(fail());
            }
            let mut raw = vec![0; (length - 4) as usize];
            input.read_exact(&mut raw).map_err(|_| fail())?;
            let value = crate::settings::strict_config_object(&raw).map_err(|_| fail())?;
            let values = value.as_object().ok_or_else(fail)?;
            if values.len() > 128 {
                return Err(fail());
            }
            let mut fields = BTreeMap::new();
            for key in ["channel", "promote_account", "game_appid"] {
                if let Some(value) = values.get(key) {
                    let text = match value {
                        serde_json::Value::String(value) => value.clone(),
                        serde_json::Value::Number(value) if value.is_u64() => value.to_string(),
                        _ => return Err(fail()),
                    };
                    fields.insert(key.to_owned(), text);
                }
            }
            result = Some(fields);
        } else {
            input
                .seek(SeekFrom::Current((length - 4) as i64))
                .map_err(|_| fail())?;
        }
        remaining -= 8 + length;
    }
    Ok(result.unwrap_or_default())
}
