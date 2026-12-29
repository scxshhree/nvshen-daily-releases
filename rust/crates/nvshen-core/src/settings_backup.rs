//! Legacy settings-only ZIPs. All members stay in bounded memory; no archive paths are extracted.
use serde::{Deserialize,Serialize};
use serde_json::Value;
use sha2::{Digest,Sha256};
use std::{collections::BTreeMap,io::{Cursor,Read,Write}};
use zip::{read::read_zipfile_from_stream,write::SimpleFileOptions,CompressionMethod,ZipArchive,ZipWriter};

type Files=BTreeMap<String,Vec<u8>>;
const NAMES:[&str;4]=["task_params.json","unattended_settings.json","whitelist.json","desktop_settings.json"];
const MANIFEST:&str="manifest.json";
// Schema 2 marks task rows as patches; older whole-file restorers reject it.
const SPARSE_TASK_SCHEMA:u8=2;
const FILE_LIMIT:usize=2_000_000;
pub const ARCHIVE_LIMIT:usize=12_000_000;

fn bad()->String{"配置备份的文件、清单或校验不匹配".into()}
fn limited()->String{"配置备份超过大小或数量上限".into()}
fn digest(bytes:&[u8])->String{format!("{:x}",Sha256::digest(bytes))}
fn reject_credentials(value:&Value)->Result<(),String>{
    match value{
        Value::Object(map)=>for(k,v)in map{
            if matches!(k.to_ascii_lowercase().as_str(),"password"|"password_protected"|"passwd"|"pwd"|"pw"|"token"|
                "access_token"|"refresh_token"|"secret"|"credential"|"authorization"|"logsign"|"session_key"|"api_key"){
                return Err("配置含凭据字段，未导出或恢复".into());
            }
            reject_credentials(v)?;
        },
        Value::Array(items)=>for v in items{reject_credentials(v)?;},
        _=>{}
    }
    Ok(())
}

pub(crate) fn normalize_restored_whitelist(value:&mut Value)->Result<(),String>{
    validate_whitelist(value)?;
    let invalid=||"白名单中含玩法无法识别的角色 ID，未恢复".to_owned();
    let Some(entries)=value.get_mut("rids").and_then(Value::as_array_mut) else {return Ok(());};
    for row in entries {
        let id=match row {
            Value::Object(fields) if fields.get("srv_id").is_none_or(|v|v.is_null()||v.is_string())=>fields.get_mut("rid"),
            Value::Array(pair) if pair.len()>=2 && pair[1].is_string()=>pair.first_mut(),
            Value::Number(_)=>Some(row),
            _=>None,
        }.ok_or_else(invalid)?;
        let rid=id.as_u64().and_then(|n|u32::try_from(n).ok())
            .or_else(||id.as_str()?.trim().parse().ok()).filter(|n|*n>0).ok_or_else(invalid)?;
        *id=rid.into();
    }
    Ok(())
}

pub(crate) fn validate_restored_whitelist(value:&Value)->Result<(),String>{
    let mut confirmed=value.clone();
    normalize_restored_whitelist(&mut confirmed)?;
    if &confirmed!=value {return Err(bad());}
    Ok(())
}

fn validate_whitelist(value:&Value)->Result<(),String>{
    reject_credentials(value)?;
    let row=value.as_object().ok_or_else(bad)?;
    for name in ["names","name_keywords","gnames","srv_prefixes"]{
        if row.get(name).is_some_and(|entry|entry.as_array().is_none_or(|items|items.iter().any(|item|!item.is_string()))){
            return Err(bad());
        }
    }
    if ["enabled","auto_from_roles","allow_robots"].iter().any(|k|row.get(*k).is_some_and(|v|!v.is_boolean()))
        ||row.get("rids").is_some_and(|v|!v.is_array()){
        return Err(bad());
    }
    Ok(())
}

fn check_file(name:&str,bytes:&[u8])->Result<(),String>{
    if bytes.len()>FILE_LIMIT{return Err(limited());}
    if !NAMES.contains(&name){return Err(bad());}
    let v=crate::settings::strict_config_object(bytes).map_err(|_|bad())?;
    if name=="whitelist.json"{return validate_whitelist(&v);}
    reject_credentials(&v)?;
    let row=v.as_object().ok_or_else(bad)?;
    match name{
        "task_params.json"=>{
            let known=crate::settings::contract()["params"].as_object().ok_or_else(bad)?;
            if row.iter().any(|(k,x)|!known.contains_key(k)||!x.is_object()){return Err(bad());}
        }
        "unattended_settings.json"=>{crate::care::validate(&v)?;}
        "desktop_settings.json"=>if row.len()!=3||v["schema"].as_u64()!=Some(1)||!v["close_to_tray"].is_boolean()||!v["prevent_sleep"].is_boolean(){return Err(bad());},
        _=>return Err(bad())
    }
    Ok(())
}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest{schema:u8,kind:String,#[serde(default,skip_serializing_if="Option::is_none")] at:Option<String>,files:BTreeMap<String,String>}

pub(crate) fn validate_files(files:&BTreeMap<String,Vec<u8>>)->Result<(),String>{
    if files.is_empty()||files.len()>NAMES.len(){return Err(bad());}
    for(name,raw) in files{check_file(name,raw)?;}Ok(())
}
pub fn encode(files:&BTreeMap<String,Vec<u8>>)->Result<Vec<u8>,String>{
    validate_files(files)?;
    let hashes=files.iter().map(|(name,raw)|(name.clone(),digest(raw))).collect();
    let manifest=serde_json::to_vec(&Manifest{schema:SPARSE_TASK_SCHEMA,kind:"settings-backup".into(),at:Some(chrono::Utc::now().to_rfc3339()),files:hashes}).map_err(|_|bad())?;
    let mut archive=ZipWriter::new(Cursor::new(Vec::new()));
    let options=SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).unix_permissions(0o600);
    for (name,raw) in std::iter::once((MANIFEST,manifest.as_slice())).chain(files.iter().map(|(n,b)|(n.as_str(),b.as_slice()))){
        archive.start_file(name,options).map_err(|_|bad())?;archive.write_all(raw).map_err(|_|bad())?;
    }
    let bytes=archive.finish().map_err(|_|bad())?.into_inner();
    if bytes.len()>ARCHIVE_LIMIT{return Err(limited());}Ok(bytes)
}

pub fn decode(bytes:&[u8])->Result<BTreeMap<String,Vec<u8>>,String>{
    if bytes.len()>ARCHIVE_LIMIT{return Err(limited());}
    // Both producers write a seekable, single-disk ZIP32 with no archive comment.
    // zip-rs indexes central entries by name. Check the original counts before
    // parsing to bound metadata allocation and reject duplicates hidden by that index.
    let footer=bytes.get(bytes.len().checked_sub(22).ok_or_else(bad)?..).ok_or_else(bad)?;
    if &footer[..8]!=b"PK\x05\x06\0\0\0\0"||footer[20..]!=[0,0]{return Err(bad());}
    let count=usize::from(u16::from_le_bytes([footer[10],footer[11]]));
    if !(2..=5).contains(&count)||footer[8..10]!=footer[10..12]{return Err(bad());}
    let directory=u32::from_le_bytes(footer[16..20].try_into().map_err(|_|bad())?) as usize;
    let directory_size=u32::from_le_bytes(footer[12..16].try_into().map_err(|_|bad())?) as usize;
    if directory.checked_add(directory_size)!=Some(bytes.len()-22){return Err(bad());}
    let mut archive=ZipArchive::new(Cursor::new(bytes)).map_err(|_|bad())?;
    if archive.len()!=count||archive.offset()!=0||archive.central_directory_start()!=directory as u64{return Err(bad());}
    let mut members=Files::new();let mut total=0usize;
    let mut locals=Vec::new();let mut headers=Vec::new();
    for i in 0..count{
        let entry=archive.by_index(i).map_err(|_|bad())?;
        let name=std::str::from_utf8(entry.name_raw()).map_err(|_|bad())?;
        if !(name==MANIFEST||NAMES.contains(&name))||name!=entry.name()||!entry.is_file()||entry.encrypted()
            ||entry.is_symlink()||entry.unix_mode().is_some_and(|m|!matches!(m&0o170000,0|0o100000))
            ||!entry.comment().is_empty()||entry.extra_data().is_some_and(|d|!d.is_empty())
            ||!matches!(entry.compression(),CompressionMethod::Stored|CompressionMethod::Deflated){return Err(bad());}
        let size=usize::try_from(entry.size()).map_err(|_|limited())?;
        total=total.checked_add(size).ok_or_else(limited)?;
        if size>FILE_LIMIT||total>ARCHIVE_LIMIT||entry.compressed_size()>ARCHIVE_LIMIT as u64{return Err(limited());}
        let start=usize::try_from(entry.header_start()).map_err(|_|bad())?;
        let data=usize::try_from(entry.data_start()).map_err(|_|bad())?;
        let end=data.checked_add(entry.compressed_size() as usize).filter(|n|*n<=directory).ok_or_else(bad)?;
        let central=usize::try_from(entry.central_header_start()).map_err(|_|bad())?;
        let c_end=central.checked_add(46+name.len()).ok_or_else(bad)?;
        if data!=start.checked_add(30+name.len()).ok_or_else(bad)?||c_end>bytes.len()-22{return Err(bad());}
        locals.push((start,end));headers.push((central,c_end));
        // Verify local and directory identities separately: by_index trusts the
        // directory name. Read through EOF for deflate length and CRC checks.
        let mut cursor=Cursor::new(bytes.get(start..end).ok_or_else(bad)?);
        let mut local=read_zipfile_from_stream(&mut cursor).map_err(|_|bad())?.ok_or_else(bad)?;
        if local.name_raw()!=entry.name_raw()||local.encrypted()||local.compression()!=entry.compression()
            ||local.size()!=entry.size()||local.compressed_size()!=entry.compressed_size()||local.crc32()!=entry.crc32(){return Err(bad());}
        let mut contents=Vec::with_capacity(size);
        local.by_ref().take(size as u64+1).read_to_end(&mut contents).map_err(|_|bad())?;
        if contents.len()!=size||members.insert(name.into(),contents).is_some(){return Err(bad());}
    }
    for (mut ranges,start,end) in [(locals,0,directory),(headers,directory,bytes.len()-22)]{
        ranges.sort_unstable();
        let mut cursor=start;for (a,b) in ranges{if a!=cursor||b<a{return Err(bad());}cursor=b;}
        if cursor!=end{return Err(bad());}
    }
    let raw=members.remove(MANIFEST).ok_or_else(bad)?;
    let json=crate::settings::strict_config_object(&raw).map_err(|_|bad())?;
    let manifest:Manifest=serde_json::from_value(json).map_err(|_|bad())?;
    if !matches!(manifest.schema,1|SPARSE_TASK_SCHEMA)||manifest.kind!="settings-backup"||manifest.files.keys().ne(members.keys())
        ||manifest.at.as_deref().is_some_and(|v|chrono::DateTime::parse_from_rfc3339(v).is_err()){return Err(bad());}
    for (name,raw) in &members{if manifest.files[name]!=digest(raw){return Err(bad());}check_file(name,raw)?;}
    Ok(members)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use serde_json::json;
    const NAME:&str="whitelist.json";
    fn stored(entries:&[(&str,&[u8])])->Vec<u8>{
        let mut z=ZipWriter::new(Cursor::new(Vec::new()));
        for (n,data) in entries {
            z.start_file(*n,SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap().into_inner()
    }
    fn raw_manifest(raw:&[u8])->Vec<u8>{
        serde_json::to_vec(&json!({"kind":"settings-backup","schema":1,"files":{(NAME):digest(raw)}})).unwrap()
    }
    #[test]
    fn settings_backup114_original_python_zip_and_four_scope_archive_retain_raw_config_bytes(){
        // A real Python zipfile.ZIP_DEFLATED archive using the old manifest layout.
        let py=base64::engine::general_purpose::STANDARD.decode(concat!(
          "UEsDBBQAAAAIAAUEc13qBPxejAAAAKwAAAANAAAAbWFuaWZlc3QuanNvbhWLWw6CMBAAr0L6q5jdPujjHF5g2bZSQTRpjR+Euwt/k8zMJipP6UUidHjtxFzWeKCoqbWyPmo/Es/fjzgUtVNIkEOP2KO/AwTAAPICLgCcSS5Lqke1id9UWlpKbbdnfa/naLUxxjsfbdZKksZELqOKOpOOwCSZR5eVYlQmsbLRAzENg1GQtZVS7Psf",
          "UEsDBBQAAAAIAAUEc12a3VWzMgAAADIAAAAOAAAAd2hpdGVsaXN0Lmpzb257v3t/tVJqXmJSTmqKklVaYk5xqo5SUWZKsZJVdKyOUl5ibiqIqZSWWVFSWpSqFFsLAFBLAQIUABQAAAAIAAUEc13qBPxejAAAAKwAAAANAAAAAAAAAAAAAACAAQAAAABtYW5pZmVzdC5qc29uUEsBAhQAFAAAAAgABQRzXZrdVbMyAAAAMgAAAA4AAAAAAAAAAAAAAIABtwAAAHdoaXRlbGlzdC5qc29uUEsFBgAAAAACAAIAdwAAABUBAAAAAA=="
        )).unwrap();
        let mut files=decode(&py).unwrap();
        assert_eq!(files[NAME],b"\xef\xbb\xbf{\"enabled\":false,\"rids\":[],\"names\":[\"fixture\"]}");
        files.insert("task_params.json".into(),br#"{"sign":{"dry_run":false,"opaque":[0,null]}}"#.to_vec());
        files.insert("desktop_settings.json".into(),br#"{"schema":1,"close_to_tray":false,"prevent_sleep":true}"#.to_vec());
        files.insert("unattended_settings.json".into(),serde_json::to_vec(&crate::care::defaults()).unwrap());
        let encoded=encode(&files).unwrap();
        assert_eq!(decode(&encoded).unwrap(),files);
        let mut archive=ZipArchive::new(Cursor::new(&encoded)).unwrap();
        assert_eq!(archive.len(),5);
        let manifest:Manifest=serde_json::from_reader(archive.by_name(MANIFEST).unwrap()).unwrap();
        assert_eq!(manifest.kind,"settings-backup");
        assert_eq!(manifest.schema,2);
        for (name,bytes) in &files {assert_eq!(manifest.files[name],digest(bytes));}
    }
    #[test]
    fn settings_backup114_refuses_path_duplicates_secrets_invalid_json_digest_and_crc(){
        let data=br#"{"enabled":true}"#;
        let m=raw_manifest(data);let valid=stored(&[(MANIFEST,&m),(NAME,data)]);
        assert_eq!(decode(&valid).unwrap()[NAME],data);
        let unknown_schema=serde_json::to_vec(&json!({"kind":"settings-backup","schema":3,"files":{(NAME):digest(data)}})).unwrap();
        assert!(decode(&stored(&[(MANIFEST,&unknown_schema),(NAME,data)])).is_err());
        for name in ["../whitelist.json","accounts.json","diamond_spending.sqlite3","WHITELIST.JSON","folder\\whitelist.json"]{
            assert!(decode(&stored(&[(MANIFEST,&m),(name,data)])).is_err());
            assert!(encode(&BTreeMap::from([(name.to_owned(),data.to_vec())])).is_err());
        }
        for contents in [br#"{"u":[{"PassWord_Protected":"anything"}]}"#.as_slice(),br#"{"enabled":true,"enabled":false}"#,br#"[]"#,br#"{"names":[5]}"#]{
            assert!(encode(&Files::from([(NAME.into(),contents.to_vec())])).is_err());
            assert!(decode(&stored(&[(MANIFEST,&raw_manifest(contents)),(NAME,contents)])).is_err());
        }
        assert!(decode(&stored(&[(MANIFEST,&raw_manifest(b"{}")),(NAME,data)])).is_err());
        let mut corrupt=valid.clone();let p=corrupt.windows(data.len()).position(|w|w==data).unwrap();corrupt[p+3]^=1;
        assert!(decode(&corrupt).is_err());
        let mut duplicate=stored(&[(MANIFEST,&m),(NAME,data),("otherfile.json",b"{}")]);
        let spans=duplicate.windows(14).enumerate().filter(|(_,w)|*w==b"otherfile.json").map(|(i,_)|i).collect::<Vec<_>>();
        assert_eq!(spans.len(),2);
        for i in spans{duplicate[i..i+14].copy_from_slice(NAME.as_bytes());}
        assert!(decode(&duplicate).is_err());
        let mut ambiguous=valid.clone();
        let p=ambiguous.windows(NAME.len()).position(|w|w==NAME.as_bytes()).unwrap();
        // The manifest contains the filename too. Locate the actual local header name.
        let p=ambiguous.windows(4).enumerate().find(|(i,w)|*i>p&&*w==b"PK\x03\x04").unwrap().0+30;
        ambiguous[p..p+14].copy_from_slice(b"otherfile.json");assert!(decode(&ambiguous).is_err());
        let mut extra=valid;extra.extend_from_slice(b"unlisted data");assert!(decode(&extra).is_err());
    }
    #[test]
    fn settings_backup114_stops_at_original_limits_on_export_and_actual_inflate(){
        let raw=vec![b' ';FILE_LIMIT+1];assert!(encode(&Files::from([(NAME.into(),raw.clone())])).is_err());
        let mut z=ZipWriter::new(Cursor::new(Vec::new()));
        let m=raw_manifest(&raw);
        for (n,b) in [(MANIFEST,m.as_slice()),(NAME,raw.as_slice())]{
            z.start_file(n,SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)).unwrap();
            z.write_all(b).unwrap();
        }
        let mut packed=z.finish().unwrap().into_inner();
        assert!(packed.len()<FILE_LIMIT);assert!(decode(&packed).is_err());
        let mut z=ZipArchive::new(Cursor::new(&packed)).unwrap();
        let f=z.by_name(NAME).unwrap();let local=f.header_start() as usize;let central=f.central_header_start() as usize;
        drop(f);drop(z);
        packed[local+22..local+26].copy_from_slice(&1u32.to_le_bytes());
        packed[central+24..central+28].copy_from_slice(&1u32.to_le_bytes());
        assert!(decode(&packed).is_err());
        assert!(decode(&vec![0;ARCHIVE_LIMIT+1]).is_err());
    }
}
