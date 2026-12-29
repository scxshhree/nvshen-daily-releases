//! Full private settings transfer. Public Snapshot is deliberately not serialized.
use super::*;

const GIFT_INPUTS:&[&str]=&["gift_codes.json","giftcodes.txt","gift_codes.txt"];
fn input_error(location:&str)->String{format!("{location} 的外置禮包碼文件不能随包迁移，须先保存为文本码表。")}
fn gift_file<'a>(row:&'a Value,location:&str)->Result<Option<&'a str>>{
    let Some(value)=row.get("codes_file")else{return Ok(None);};
    let raw=value.as_str().ok_or_else(||format!("{location} 的禮包碼文件路径格式无效"))?;
    let raw=crate::giftcode_sources::migration_file_path(raw)?;
    if raw.is_empty(){Ok(None)}else{Ok(Some(raw))}
}

pub(super) fn keep_original_gift_codes(document: &mut Document, replace_current: bool) -> Result<()> {
    let source = document.legacy_source.as_deref().ok_or_else(storage_error)?;
    let freeze = |row: &mut Value, location: &str| {
        crate::giftcode_sources::freeze_directory_codes(source, row)
            .map_err(|error| format!("{location} 的原礼包码表无法保留，未更换目录：{error}"))
    };
    if !replace_current {
        if let Some(row) = document.params.get_mut("giftcode") {
            freeze(row, "当前设置")?;
        }
    }
    for preset in document.presets.values_mut() {
        if let Some(row) = preset.params.get_mut("giftcode") {
            freeze(row, &preset.name)?;
        }
    }
    Ok(())
}

fn gift_leaf(raw:&str,source:Option<&Path>,location:&str)->Result<String>{
    let source=source.and_then(Path::to_str).ok_or_else(||input_error(location))?;
    // Historical paths are text here; never open a foreign-platform saved path.
    let normalize=|raw:&str|{let text=raw.replace('\\',"/");text.strip_prefix("//?/").map(str::to_owned).unwrap_or(text)};
    let source=normalize(source);let normalized=normalize(raw);
    let leaf=if !normalized.contains('/')&&!normalized.contains(':'){normalized.clone()}else{
        let prefix=format!("{}/",source.trim_end_matches('/'));
        let windows=source.as_bytes().get(1)==Some(&b':')||source.starts_with("UNC/")||source.starts_with("//");
        let matches=if windows{normalized.get(..prefix.len()).is_some_and(|text|text.eq_ignore_ascii_case(&prefix))}else{normalized.starts_with(&prefix)};
        if !matches{return Err(input_error(location));}normalized.get(prefix.len()..).ok_or_else(||input_error(location))?.to_owned()
    };
    if !GIFT_INPUTS.contains(&leaf.as_str()){return Err(input_error(location));}Ok(leaf)
}
fn gift_rows(document:&Document)->impl Iterator<Item=(String,&Value)>{
    document.params.get("giftcode").map(|row|("当前设置".to_owned(),row)).into_iter().chain(document.presets.iter().filter_map(|(key,preset)|preset.params.get("giftcode").map(|row|(format!("预设 {key}"),row))))
}
fn gift_inputs(document:&Document,actual_source:Option<&Path>)->Result<Vec<source_files::SourceFile>>{
    let mut files=Vec::new();let mut captured=std::collections::BTreeSet::new();
    for(location,row)in gift_rows(document){if let Some(raw)=gift_file(row,&location)?{
        let leaf=gift_leaf(raw,document.legacy_source.as_deref(),&location)?;
        let source=actual_source.ok_or_else(||input_error(&location))?;
        if captured.insert(leaf.clone()){
            let file=source_files::SourceFile::capture(&source.join(&leaf),MAX_BYTES as u64)?.ok_or_else(||format!("{location} 指定的禮包碼文件 {leaf} 不存在，未导出或安装迁移设置"))?;
            files.push(file);
        }
    }}Ok(files)
}
fn relocate_gift_inputs(document:&mut Document,source:&Path)->Result<()>{
    let original=document.legacy_source.clone();
    if let Some(row)=document.params.get_mut("giftcode"){
        if let Some(raw)=gift_file(row,"当前设置")?{let leaf=gift_leaf(raw,original.as_deref(),"当前设置")?;row["codes_file"]=json!(source.join(leaf));}
    }
    for(key,preset)in &mut document.presets{
        if let Some(row)=preset.params.get_mut("giftcode"){let location=format!("预设 {key}");if let Some(raw)=gift_file(row,&location)?{let leaf=gift_leaf(raw,original.as_deref(),&location)?;row["codes_file"]=json!(source.join(leaf));}}
    }Ok(())
}

impl Store {
    pub fn save_gift_preset_codes(
        &self,
        revision: Option<&str>,
        key: &str,
        selected_codes: &str,
    ) -> Result<Snapshot> {
        self.update(revision, |document| {
            let preset = document.presets.get_mut(key).ok_or("礼包码预设已不存在")?;
            let row = preset.params.get_mut("giftcode").ok_or("预设没有礼包码参数")?;
            if gift_file(row, &preset.name)?.is_none() {
                return Err("预设没有需要替换的外置码表".into());
            }
            let inline = match row.get("codes") {
                Some(value) => value.as_str().ok_or("预设的原礼包码文本格式无效")?,
                None => "",
            };
            let codes = crate::giftcode_sources::merge_selected_text(selected_codes.as_bytes(), inline)?;
            row["codes"] = json!(codes);
            row["codes_file"] = json!("");
            Ok(())
        })
    }
}

pub(crate) fn capture(store:&Store,expected:Option<&str>)->Result<Zeroizing<Vec<u8>>>{
    let raw=read(&store.path)?;
    if raw.as_ref().map(|r|digest(r)).as_deref()!=expected{return Err("导出期间设置已变化".into());}
    let mut document=decode(raw.as_deref().map(Vec::as_slice))?;
    document.daily_preset_undo=None;
    view(document.clone(),expected.map(str::to_owned))?;
    let selected=store.selected_source(&document)?;
    if document.local_workspace.is_none() && stored_login_channel(&document.desktop).is_none() {
        if let Some(channel) = selected.as_deref().and_then(read_legacy_login_channel) {
            document.desktop.as_object_mut().ok_or_else(storage_error)?
                .insert(LEGACY_LOGIN_CHANNEL.into(), json!(channel));
        }
    }
    let source=if let Some(source)=selected.as_deref().filter(|_|document.local_workspace.is_none()){
        Some(stonedun::Original::capture_at_load(store,expected,Some(source)).map_err(|e|format!("迁移导出原设置来源校验失败：{e}"))?)
    }else{None};
    let gift_files=gift_inputs(&document,document.legacy_source.as_deref())?;
    let plain=Zeroizing::new(serde_json::to_vec(&document).map_err(|_|storage_error())?);
    if read(&store.path)?.as_ref().map(|r|digest(r)).as_deref()!=expected{return Err("导出期间设置已变化".into());}
    if document.local_workspace.is_some(){store.selected_source(&document)?;}
    if let Some(source)=source{source.recheck_current()?;}for file in gift_files{file.recheck()?;}
    Ok(plain)
}

pub(crate) fn only_local_preferences(path: &Path, raw: &[u8], allow_default_workspace: bool) -> Result<bool> {
    publication::check_clear(path)?;
    let mut document = decode(Some(raw))?;
    if allow_default_workspace && document.local_workspace.take().is_some() {
        document.legacy_source = None;
    }
    if let Some(value) = document.desktop.get(ACTIVITY_DISCOVERY_ENABLED) {
        if !value.is_boolean() {
            return Ok(false);
        }
        document.desktop.as_object_mut().ok_or_else(storage_error)?.remove(ACTIVITY_DISCOVERY_ENABLED);
    }
    Ok(first_attach_preferences::eligible(&document) && document.desktop.get(LAST_LOGIN_NAME).is_none())
}

pub(crate) fn is_local_preference_backup(path: &str, raw: &[u8]) -> bool {
    let Some(name) = path.strip_prefix("data/") else { return false };
    if let Some(before) = name.strip_prefix("settings-").and_then(|s| s.strip_suffix(".recovery")) {
        return before == digest(raw);
    }
    name.strip_prefix(".settings-native-")
        .and_then(|s| s.strip_suffix(".backup"))
        .is_some_and(|nonce| nonce.len() == 32 && nonce.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Only a new, inactive generation may be passed here. Parent owns activation.
/// Replaces current physical metadata, retaining all saved values and old receipt
/// bytes as historical evidence. It does not import defaults or clear pending.
pub(crate) fn install(path:&Path,legacy:&Path,plain:&[u8])->Result<String>{
    if plain.len()>MAX_BYTES||path.file_name().and_then(|n|n.to_str())!=Some("settings-v1.protected"){return Err(storage_error());}
    no_redirect(path).map_err(|_|storage_error())?;no_redirect(legacy).map_err(|_|storage_error())?;
    let parent=path.parent().ok_or_else(storage_error)?.canonicalize().map_err(|_|storage_error())?;
    let legacy=legacy.canonicalize().map_err(|_|storage_error())?;
    if legacy!=parent.join("legacy"){return Err(storage_error());}
    let mut document:Document=serde_json::from_value(source_files::object(plain)?).map_err(|_|storage_error())?;
    document.daily_preset_undo=None;
    view(document.clone(),None)?;
    let gift_files=gift_inputs(&document,Some(&legacy))?;
    relocate_gift_inputs(&mut document,&legacy)?;
    let capture=if document.local_workspace.is_some() {
        document.local_workspace=Some(super::local_workspace::Binding::capture(&legacy)?);
        recruit_policy::rebind_saved_source(&mut document,legacy.clone());
        None
    }else if let Some(original)=document.legacy_source.as_deref(){
        let mismatch = "迁移旧设置与原保护档案不一致";
        let proof = document.stonedun_import.as_ref();
        let mut parsed = BTreeMap::new();
        let mut hashes = BTreeMap::new();
        for name in source_files::CONFIGS {
            if let Some(file) = source_files::SourceFile::capture(&legacy.join(name), MAX_BYTES as u64)? {
                let value = source_files::object(file.raw())?;
                if document.archive.get(name) != Some(&value) { return Err(mismatch.into()); }
                hashes.insert(name, digest(file.raw()));
                parsed.insert(name.into(), value);
            } else if proof.is_none() && document.archive.contains_key(name) {
                return Err(mismatch.into());
            }
        }
        // A partial source switch can retain settings from a formerly imported directory.
        if let Some(proof) = proof {
            proof.check_transferred_config_hashes(original, &hashes).map_err(|_| mismatch)?;
        }
        let capture=stonedun::capture_import(&legacy,&parsed,&hashes)?;
        // This private source link is current policy metadata, not an old receipt.
        // Preserve every intent/zero/false value while relocating only its path.
        recruit_policy::rebind_saved_source(&mut document,legacy.clone());
        document.stonedun_import=Some(capture.proof());
        Some(capture)
    }else{
        if document.stonedun_import.is_some(){return Err(storage_error());}None
    };
    view(document.clone(),None)?;
    let plain=Zeroizing::new(serde_json::to_vec(&document).map_err(|_|storage_error())?);
    let protected=Zeroizing::new(credentials::protect(&plain).map_err(|_|storage_error())?);
    if protected.len()>MAX_BYTES{return Err(storage_error());}
    if let Some(capture)=&capture{capture.recheck()?;}
    for file in &gift_files{file.recheck()?;}
    let mut file=OpenOptions::new().write(true).create_new(true).open(path).map_err(|_|storage_error())?;
    file.write_all(protected.as_bytes()).and_then(|_|file.sync_all()).map_err(|_|storage_error())?;
    if let Some(capture)=&capture{capture.recheck()?;}
    for file in gift_files{file.recheck()?;}
    let raw=read(path)?.ok_or_else(storage_error)?;
    if raw.as_slice()!=protected.as_bytes(){return Err(storage_error());}
    let installed=Store::new(path.into());installed.snapshot()?;
    Ok(digest(&raw))
}

#[cfg(all(test,windows))]
#[path="migration_transfer_tests.rs"]
mod tests;
