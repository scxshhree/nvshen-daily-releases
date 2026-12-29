//! Child of settings::dispatch_plan: retain exact whole archive and source bytes in receipts.
use super::*;

impl Original {
    pub(crate) fn receipt_snapshot(&self) -> Result<Value> {
        #[cfg(all(test,windows))] let _dispatch_scope_cost=crate::transport::arena235::cost235_test("dispatch.settings.receipt-snapshot");
        self.recheck()?;
        let evidence = self.retained_receipt_snapshot()?;
        self.recheck()?;
        Ok(evidence)
    }

    pub(crate) fn retained_receipt_snapshot(&self) -> Result<Value> {
        #[cfg(all(test,windows))] let _dispatch_scope_cost=crate::transport::arena235::cost235_test("dispatch.settings.retained-snapshot");
        // Original imported files remain fenced; saved protected edits only stop new work.
        self.recheck_source_bytes()?;
        let mut evidence = self.evidence();
        evidence["wholeArchive"] = serde_json::to_value(&self.archive)
            .map_err(|_|"The original whole archive cannot be retained")?;
        evidence["rawSources"] = serde_json::to_value(self.files.iter().map(|(name,file)|(
            name.clone(),file.as_ref().map(|file|file.raw.to_vec()),
        )).collect::<BTreeMap<_,_>>()).map_err(|_|"Original source bytes cannot be retained")?;
        validate_stored_capture(&evidence)?;
        self.recheck_source_bytes()?;
        Ok(evidence)
    }
}

pub(crate) fn validate_stored_capture(evidence: &Value) -> Result<()> {
    #[cfg(all(test,windows))] let _dispatch_scope_cost=crate::transport::arena235::cost235_test("dispatch.settings.validate-stored");
    let object = evidence.as_object().ok_or("Stored original settings are not an object")?;
    let mut names = vec![
        "kind","revision","archiveSha256","sourceHashes","originalRow","protectedRow",
        "protectedRowIsImporterDefault","originalCaretakerDocument","careDocument",
        "grantsSendAdmission","grantsFinanceAdmission","wholeArchive","rawSources",
    ];
    let local=evidence["kind"]==LOCAL_CAPTURE;
    let partial=evidence["kind"]==PARTIAL_CAPTURE||evidence["kind"]==PARTIAL_SAVED_CAPTURE;
    let edited=uses_saved_row(evidence);
    if edited { names.push("savedOverrides"); }
    if object.len() != names.len() || names.iter().any(|name|!object.contains_key(*name))
        || !edited && !partial && evidence["kind"] != LEGACY_CAPTURE
        || evidence["grantsSendAdmission"] != false || evidence["grantsFinanceAdmission"] != false
    {
        return Err("The stored whole original settings contract changed".into());
    }
    let archive: BTreeMap<String,Value> = serde_json::from_value(evidence["wholeArchive"].clone())
        .map_err(|_|"Stored whole archive is malformed")?;
    if evidence["archiveSha256"] != digest(
        &serde_json::to_vec(&archive).map_err(|_|"Stored archive cannot be encoded")?)
    {
        return Err("Stored whole archive differs from its original digest".into());
    }
    let raw: BTreeMap<String,Option<Vec<u8>>> =
        serde_json::from_value(evidence["rawSources"].clone())
            .map_err(|_|"Stored raw source documents are malformed")?;
    if raw.keys().map(String::as_str).collect::<Vec<_>>() != SOURCE_NAMES
        || !partial && raw.values().all(Option::is_none) != local
        || local && !archive.is_empty()
        || partial && !raw.iter().any(|(name, bytes)| bytes.is_none() && archive.contains_key(name))
    {
        return Err("Stored source document presence/names changed".into());
    }
    let mut documents = BTreeMap::new();
    let mut hashes = BTreeMap::new();
    for (name,bytes) in raw {
        let value = bytes.as_ref().map(|bytes| {
            let value: Value = serde_json::from_slice(
                bytes.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(bytes),
            ).map_err(|_|"Stored source bytes are not a complete original JSON document")?;
            if !value.is_object() { return Err("Stored source document is not an object"); }
            Ok(value)
        }).transpose()?;
        let archived = archive.get(&name);
        if partial && value.is_none() {
            if archived.is_some_and(|value| !value.is_object()) {
                return Err("Stored retained source document is not an object".into());
            }
        } else if value.as_ref() != archived {
            return Err("Stored source bytes differ from their whole archive entry".into());
        }
        hashes.insert(name.clone(),bytes.as_ref().map(|bytes|digest(bytes)));
        documents.insert(name,value);
    }
    if evidence["sourceHashes"] != serde_json::to_value(hashes)
        .map_err(|_|"Stored source digests cannot be encoded")?
    {
        return Err("Stored source byte digests changed".into());
    }
    let params = documents["task_params.json"].as_ref();
    let row = archive.get("task_params.json").and_then(|params|params.get("dispatch"));
    if row.is_some_and(|row|!row.is_object())
        || evidence["originalRow"] != row.cloned().unwrap_or(Value::Null)
    {
        return Err("Stored original row does not equal its exact source document".into());
    }
    let protected = (!evidence["protectedRow"].is_null()).then_some(&evidence["protectedRow"]);
    let imported = if edited { false } else { match (row,protected) {
        (Some(row),Some(protected)) if row == protected => false,
        (None,None) => false,
        (None,Some(protected))
            if default_document().params.get("dispatch") == Some(protected) => true,
        _ => return Err("Stored protected row is not its original or actual importer default".into()),
    }};
    if evidence["protectedRowIsImporterDefault"].as_bool() != Some(imported) {
        return Err("Stored source absence/default marker changed".into());
    }
    let care = documents["unattended_settings.json"].as_ref();
    if evidence["originalCaretakerDocument"] != care.cloned().unwrap_or(Value::Null)
        || !edited && !dispatch_saved_edits::matches_imported_care(
            &archive, params, care, &evidence["careDocument"], partial,
        )?
    {
        return Err("Stored complete caretaker source/profile changed".into());
    }
    if edited {
        let saved:super::super::dispatch_saved_edits::Saved=
            serde_json::from_value(evidence["savedOverrides"].clone())
                .map_err(|_|"Stored dispatch saved edits are malformed")?;
        super::super::dispatch_saved_edits::validate(&saved,&archive,protected,
            &evidence["careDocument"])?;
    }
    Ok(())
}

pub(crate) fn uses_saved_row(evidence: &Value) -> bool {
    matches!(evidence["kind"].as_str(), Some(LOCAL_CAPTURE | SAVED_CAPTURE | PARTIAL_SAVED_CAPTURE))
}
