//! Full account document transfer, including sealed legacy unknown fields.
use super::*;
use crate::migration::SecretVault;

fn archive(raw: &[u8]) -> Result<Map<String, Value>, String> {
    let Value::Object(row) =
        crate::settings::strict_config_object(raw).map_err(|_| crate::migration::invalid())?
    else {
        return Err(crate::migration::invalid());
    };
    Ok(row)
}

fn validate_archived_password(account: &str, raw: &[u8]) -> Result<(), String> {
    let password = std::str::from_utf8(raw).map_err(|_| crate::migration::invalid())?;
    if !password.is_empty() {
        validate_input(account, password).map_err(|_| crate::migration::invalid())?;
    }
    Ok(())
}

pub(crate) fn capture(raw:&[u8],vault:&mut SecretVault)->Result<(),String> {
    let rows=document(Some(raw)).map_err(|_|crate::migration::invalid())?;
    for row in rows.accounts {
        vault.capture(&row.password_protected)?;
        if let Some(extra) = row.extra_protected {
            vault.capture(&extra)?;
            let original = archive(vault.plain(&extra)?)?;
            if let Some(cipher) = original.get("password_protected").and_then(Value::as_str) {
                // An older transfer may already contain an opaque archive from another device.
                // Keep it intact when its original key is unavailable.
                let _ = vault.capture_validated(cipher, |password| {
                    validate_archived_password(&row.account, password)
                });
            }
        }
    }
    Ok(())
}
pub(crate) fn restore(raw:&[u8],vault:&SecretVault)->Result<Zeroizing<Vec<u8>>,String> {
    if raw.len()>MAX_BYTES {return Err(crate::migration::invalid());}
    let mut rows:Document=serde_json::from_slice(raw).map_err(|_|crate::migration::invalid())?;
    if rows.schema!=1||rows.accounts.len()>MAX_ACCOUNTS {return Err(crate::migration::invalid());}
    for row in &mut rows.accounts {
        row.password_protected=vault.reprotect(&row.password_protected)?;
        if let Some(extra) = &mut row.extra_protected {
            let original = vault.plain(extra)?;
            let mut archived = archive(original)?;
            if let Some(cipher) = archived.get_mut("password_protected") {
                if let Some(portable) = cipher.as_str().and_then(|cipher| vault.plain_if_present(cipher)) {
                    validate_archived_password(&row.account, portable)?;
                    *cipher = Value::String(credentials::protect(portable).map_err(|_| crate::migration::invalid())?);
                    let data = Zeroizing::new(serde_json::to_vec(&archived).map_err(|_| crate::migration::invalid())?);
                    *extra = credentials::protect(&data).map_err(|_| crate::migration::invalid())?;
                    continue;
                }
            }
            *extra = vault.reprotect(extra)?;
        }
    }
    let output=Zeroizing::new(serde_json::to_vec(&rows).map_err(|_|crate::migration::invalid())?);
    // Destination owning parser checks aliases, IDs, channels, bindings and local envelope.
    document(Some(&output)).map_err(|_|crate::migration::invalid())?;
    Ok(output)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn account_transfer_reprotects_archived_password_for_diagnostic_redaction() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("accounts_saved.json");
        let cipher = credentials::protect(b"old-fixture-credential").unwrap();
        fs::write(&old, serde_json::to_vec(&serde_json::json!([{
            "account": "fixture", "password_protected": cipher, "legacyTag": "kept"
        }])).unwrap()).unwrap();
        let source = Store::new(dir.path().join("source.json"));
        let added = source.import_legacy(None, &old).unwrap();
        source.edit(added.revision.as_deref(), &added.accounts[0].id, EditAccount {
            account: "fixture".into(), channel: Channel::Gjx, note: "".into(), enabled: true,
            password: Some(Zeroizing::new("new-fixture-credential".into())), clear_binding: false,
        }).unwrap();
        let original = fs::read(&source.path).unwrap();
        let mut vault = SecretVault::default();
        capture(&original, &mut vault).unwrap();
        let moved = restore(&original, &vault).unwrap();
        let doc = document(Some(&moved)).unwrap();
        let archived = credentials::unprotect(doc.accounts[0].extra_protected.as_deref().unwrap()).unwrap();
        let row = archive(&archived).unwrap();
        assert_ne!(row["password_protected"], cipher);
        assert_eq!(row["legacyTag"], "kept");
        let destination = Store::new(dir.path().join("destination.json"));
        fs::write(&destination.path, &*moved).unwrap();
        let redacted = crate::diagnostics::redact_session_rows(&destination, None, |redact| {
            redact("old-fixture-credential and new-fixture-credential")
        }).unwrap();
        assert_eq!(redacted, "[redacted] and [redacted]");
        assert_eq!(fs::read(&source.path).unwrap(), original);
    }

    #[test]
    fn account_transfer_reprotects_archived_empty_password() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("accounts_saved.json");
        let cipher = credentials::protect(b"").unwrap();
        fs::write(&old, serde_json::to_vec(&serde_json::json!([{
            "account": "fixture", "password_protected": cipher
        }])).unwrap()).unwrap();
        let source = Store::new(dir.path().join("source.json"));
        let imported = source.import_legacy(None, &old).unwrap();
        assert!(!imported.accounts[0].has_password);

        let original = fs::read(&source.path).unwrap();
        let mut vault = SecretVault::default();
        capture(&original, &mut vault).unwrap();
        assert_eq!(vault.plain_if_present(&cipher), Some(b"".as_slice()));
        let moved = restore(&original, &vault).unwrap();
        let doc = document(Some(&moved)).unwrap();
        assert!(!doc.accounts[0].has_password);
        let archived = credentials::unprotect(doc.accounts[0].extra_protected.as_deref().unwrap()).unwrap();
        let row = archive(&archived).unwrap();
        let replaced = row["password_protected"].as_str().unwrap();
        assert_ne!(replaced, cipher);
        assert!(credentials::unprotect(replaced).unwrap().is_empty());
    }
}
