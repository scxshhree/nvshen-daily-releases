//! Private export-only redaction. No method returns the credential list.
use crate::accounts::{DiagnosticCredentialContext,Error,Store};
use regex::Regex;
use serde_json::{Map,Value};
use std::{collections::BTreeMap,path::Path,sync::OnceLock};
use zeroize::Zeroizing;

const MASK:&str="[redacted]";
const LIMIT:usize=8_000_000;
const MAX_WORK:usize=64_000_000;
fn invalid()->String{"排错包的凭据上下文无法核实，未导出".into()}
fn large()->String{"排错包脱敏内容超过上限".into()}
pub(crate) fn private_key(k:&str)->bool{
    matches!(k.to_ascii_lowercase().as_str(),"password"|"password_protected"|"passwordprotected"|
        "extra_protected"|"extraprotected"|"passwd"|"pwd"|"pw"|"token"|"access_token"|"accesstoken"|
        "refresh_token"|"refreshtoken"|"secret"|"credential"|"ticket"|"authorization"|
        "logsign"|"session_key"|"sessionkey"|"api_key"|"apikey"|"sdk_code"|"sdkcode"|"sign"|
        "cookie"|"set-cookie"|"proxy-authorization"|"client_secret"|"clientsecret"|"id_token"|"idtoken")
}
fn patterns()->&'static [Regex;3]{
    static PATTERNS:OnceLock<[Regex;3]>=OnceLock::new();
    PATTERNS.get_or_init(||[
        Regex::new(r#"(?i)(\b(?:authorization|proxy-authorization|set-cookie|cookie)["']?\s*[:=][ \t]*)("(?:\\[^\r\n]|[^"\\\r\n])*"|'(?:\\[^\r\n]|[^'\\\r\n])*'|[^\r\n}]+)"#).unwrap(),
        Regex::new(r#"(?i)((?:\b(?:bearer|basic)\s+)|(?:\b(?:password(?:_?protected)?|passwd|pwd|pw|token|access_?token|refresh_?token|id_?token|authorization|secret|client_?secret|credential|sdk_?code|session_?key|logsign|sign|ticket|api_?key|extra_?protected)["']?\s*[:=]\s*))("(?:\\.|[^"\\])*"|"(?:\\.|[^"\\])*|'(?:\\.|[^'\\])*'|'(?:\\.|[^'\\])*|[^\s,;&}]+)"#).unwrap(),
        Regex::new(r#"(?i)(\bcode["']?\s*[:=]\s*)(["']?[\w-]{8,}["']?)"#).unwrap(),
    ])
}
// Raw length is charged before allocation, even when every one-byte password
// expands into the longer mask. Zeroizing also clears intermediate pass buffers.
fn push(out:&mut String,segment:&str,cap:usize)->Result<(),String>{
    if segment.len()>cap.saturating_sub(out.len()){return Err(large());}
    out.push_str(segment);Ok(())
}
fn remember(ranges:&mut Vec<(usize,usize)>,start:usize,end:usize)->Result<bool,String>{
    if ranges.len()>=100_000{return Err(large());}
    ranges.push((start,end));Ok(false)
}
fn patterned_ranges(input:&str,ranges:&mut Vec<(usize,usize)>)->Result<(),String>{
    for regex in patterns(){for found in regex.captures_iter(input){
        let secret=found.get(2).ok_or_else(large)?;remember(ranges,secret.start(),secret.end())?;
    }}
    Ok(())
}
fn mask_ranges(input:&str,mut ranges:Vec<(usize,usize)>,marker:&str,cap:usize)->Result<String,String>{
    if ranges.is_empty(){return Ok(input.to_owned());}
    ranges.sort_unstable();
    let mut out=Zeroizing::new(String::new());let mut tail=0usize;
    for (start,end) in ranges {
        if start>=tail {
            push(&mut out,&input[tail..start],cap)?;push(&mut out,marker,cap)?;
        }
        tail=tail.max(end);
    }
    push(&mut out,&input[tail..],cap)?;
    Ok(std::mem::take(&mut *out))
}
pub(crate) fn scrub_unbound(input:&str)->Result<String,String>{
    if input.len()>LIMIT{return Err(large());}
    let mut ranges=Vec::new();
    patterned_ranges(input,&mut ranges)?;
    mask_ranges(input,ranges,MASK,LIMIT)
}
pub(crate) struct Redactor {
    context:DiagnosticCredentialContext,
    words:BTreeMap<u8,Vec<Zeroizing<String>>>,
    omit_free_text:bool,
}
impl Redactor {
    pub(crate) fn for_sources(accounts:&Store,legacy:Option<&Path>)->Result<Self,String>{
        Self::from_sources(accounts,legacy,false)
    }
    pub(crate) fn for_history_copy(accounts:&Store,legacy:Option<&Path>)->Result<Self,String>{
        Self::from_sources(accounts,legacy,true)
    }
    fn from_sources(accounts:&Store,legacy:Option<&Path>,allow_unreadable_archive:bool)->Result<Self,String>{
        let mut words:BTreeMap<u8,Vec<Zeroizing<String>>>=BTreeMap::new();let mut count=0usize;
        let context=accounts.diagnostic_credentials(legacy,|word|{
            if word.is_empty(){return Ok(());}
            if word.len()>4096{return Err(Error::Invalid);}
            let bucket=words.entry(word.as_bytes()[0]).or_default();
            if !bucket.iter().any(|v|v.as_str()==word){
                count=count.checked_add(word.len()).filter(|n|*n<=4*1024*1024).ok_or(Error::Invalid)?;
                bucket.push(Zeroizing::new(word.to_owned()));
            }
            Ok(())
        }).map_err(|_|invalid())?;
        let omit_free_text=context.has_unreadable_archived_credential();
        if omit_free_text&&!allow_unreadable_archive{return Err(invalid());}
        for list in words.values_mut(){list.sort_unstable_by_key(|x|std::cmp::Reverse(x.len()));}
        Ok(Self{context,words,omit_free_text})
    }
    pub(crate) fn current(&self)->Result<(),String>{self.context.current().map_err(|_|invalid())}
    pub(crate) fn into_context(self)->DiagnosticCredentialContext{self.context}
    pub(crate) fn omits_free_text(&self)->bool{self.omit_free_text}
    fn known(&self,input:&str,work:&mut usize,mut hit:impl FnMut(usize,usize)->Result<bool,String>)->Result<bool,String>{
        if self.words.is_empty(){return Ok(false);}
        let bytes=input.as_bytes();
        for (pos,c) in bytes.iter().enumerate(){
            if let Some(words)=self.words.get(c){
                for word in words {
                    *work=work.checked_sub(word.len().min(bytes.len()-pos)).ok_or_else(large)?;
                    if bytes[pos..].starts_with(word.as_bytes()){
                        if hit(pos,pos+word.len())?{return Ok(true);}
                        break; // The bucket is longest first at this position.
                    }
                }
            }
        }
        Ok(false)
    }
    fn marker(&self,work:&mut usize)->Result<&'static str,String>{
        Ok(if self.known(MASK,work,|_,_|Ok(true))?{""}else{MASK})
    }
    fn scrub(&self,input:&str,cap:usize,work:&mut usize)->Result<String,String>{
        if input.len()>LIMIT || input.len()>cap{return Err(large());}
        // Scan the same original string for both forms. A password may include
        // "token=" or even "Bearer ", so consecutive replacing passes can leak.
        let mut ranges=Vec::new();
        self.known(input,work,|start,end|remember(&mut ranges,start,end))?;
        patterned_ranges(input,&mut ranges)?;
        if ranges.is_empty(){return Ok(input.to_owned());}
        let mut out=Zeroizing::new(mask_ranges(input,ranges,self.marker(work)?,cap)?);
        if self.known(&out,work,|_,_|Ok(true))?{return Ok(String::new());}
        Ok(std::mem::take(&mut *out))
    }
    pub(crate) fn text(&self,input:&str)->String {
        self.checked_text(input).unwrap_or_default()
    }
    pub(crate) fn checked_text(&self,input:&str)->Result<String,String>{
        if self.omit_free_text{return Ok(if input.is_empty(){String::new()}else{"[已省略敏感内容]".into()});}
        let mut work=MAX_WORK;self.scrub(input,LIMIT,&mut work)
    }
    pub(crate) fn value(&self,source:&Value)->Result<Value,String>{
        if self.omit_free_text{return Err(invalid());}
        fn take(left:&mut usize,n:usize)->Result<(),String>{
            *left=left.checked_sub(n).ok_or_else(large)?;Ok(())
        }
        fn visit(red:&Redactor,v:&Value,depth:usize,left:&mut usize,work:&mut usize,nodes:&mut usize)->Result<Value,String>{
            if depth>128{return Err(large());}
            take(nodes,1)?;take(left,2)?;
            Ok(match v{
                Value::Object(rows)=>{
                    let mut out=Map::new();
                    for(k,v)in rows{
                        let key=red.scrub(k,*left,work)?;take(left,key.len())?;
                        let val=if private_key(k){
                            let marker=red.marker(work)?;
                            take(left,marker.len())?;Value::String(marker.into())
                        }
                            else{visit(red,v,depth+1,left,work,nodes)?};
                        if out.insert(key,val).is_some(){return Err("脱敏后的字段名冲突，未导出该内容".into());}
                    }
                    Value::Object(out)
                }
                Value::Array(rows)=>{let mut out=Vec::new();for item in rows{out.push(visit(red,item,depth+1,left,work,nodes)?);}Value::Array(out)}
                Value::String(s)=>{let v=red.scrub(s,*left,work)?;take(left,v.len())?;Value::String(v)}
                Value::Number(n)=>{
                    let raw=n.to_string();take(left,raw.len())?;
                    if red.known(&raw,work,|a,b|Ok(a==0&&b==raw.len()))?{
                        let marker=red.marker(work)?;take(left,marker.len())?;Value::String(marker.into())
                    }else{v.clone()}
                }
                _=>{take(left,8)?;v.clone()}
            })
        }
        let mut work=MAX_WORK;let mut left=LIMIT;let mut nodes=150_000;
        visit(self,source,0,&mut left,&mut work,&mut nodes)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use serde_json::json;
    use std::fs;
    fn local(words:&[&str])->(tempfile::TempDir,Redactor){
        let root=tempfile::tempdir().unwrap();let src=root.path().join("old");fs::create_dir(&src).unwrap();
        fs::write(src.join("accounts_saved.json"),serde_json::to_vec(&words.iter().enumerate().map(|(i,w)|json!({"account":format!("fixture{i}"),"password":w})).collect::<Vec<_>>()).unwrap()).unwrap();
        let red=Redactor::for_sources(&Store::new(root.path().join("absent")),Some(&src)).unwrap();(root,red)
    }
    #[test]
    fn numeric_passwords_in_unknown_fields_do_not_become_plain_numbers(){
        let (_dir,red)=local(&["753951"]);
        assert_eq!(red.value(&json!({"value":753951,"attempts":2,"unrelated":1753951})).unwrap(),
            json!({"value":"[redacted]","attempts":2,"unrelated":1753951}));
    }
    #[test]
    fn diagnostics116_numeric_password_masks_only_exact_body_values_not_manifest_hashes_or_schema(){
        use std::io::{Cursor,Read};
        use sha2::{Digest,Sha256};
        let (dir,_)=local(&["1"]);
        let old=dir.path().join("old");
        fs::write(old.join("task_params.json"),br#"{"observation":{"duration":101,"attempts":2,"value":1,"zero":0}}"#).unwrap();
        let store=Store::new(dir.path().join("absent"));
        let pkg=crate::diagnostics::build(dir.path(),Some(&old),&store,&Default::default()).unwrap();
        let mut zip=zip::ZipArchive::new(Cursor::new(pkg.bytes)).unwrap();
        let mut member=|name:&str|{let mut raw=Vec::new();zip.by_name(name).unwrap().read_to_end(&mut raw).unwrap();raw};
        let manifest:Value=serde_json::from_slice(&member("manifest.json")).unwrap();
        let env=member("environment.json");
        let body=member("settings/task_params.json");
        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["observation"],json!({"duration":101,"attempts":2,"value":"[redacted]","zero":0}));
        assert_eq!(manifest["schema"],1);assert_eq!(serde_json::from_slice::<Value>(&env).unwrap()["schema"],1);
        for (name,raw) in [("environment.json",&env),("settings/task_params.json",&body)]{
            assert_eq!(manifest["files"][name],format!("{:x}",Sha256::digest(raw)));
        }
    }
    #[test]
    fn diagnostics116_redacts_plaintext_json_keys_headers_and_never_treats_zero_counts_as_credentials(){
        let (_dir,red)=local(&["one-long","one-long-overlap","长密钥","pw=some words-secret-tail"]);
        let value=json!({"one-long-overlap-key":{"nested":["one-long","[长密钥]","ordinary"],"api_key":"contents",
            "mail":"email unchanged","where":"Authorization: Basic abcdef += \r\nnormal: remaining",
            "auth":"Authorization: Bearer looseToken\nnext","pwd":"another", "done":0,"flag":false,
            "untrusted":"prefix token=\"a\\\"b\" code:abcdefgh xx","s":"Bearer abc123+/==" }});
        let cleaned=red.value(&value).unwrap();let output=serde_json::to_string(&cleaned).unwrap();
        for secret in ["one-long","长密钥","another","contents","abcdef","looseToken","abc123","abcdefgh"]{assert!(!output.contains(secret),"{secret}");}
        assert_eq!(cleaned["[redacted]-key"]["done"],0);assert_eq!(cleaned["[redacted]-key"]["flag"],false);
        assert!(output.contains("ordinary")&&output.contains("email unchanged")&&output.contains("remaining"));
        assert!(red.value(&json!({"one-long":1,"one-long-overlap":2})).is_err());
        assert!(!red.text("prefix: pw=some words-secret-tail suffix").contains("words-secret-tail"));
        let (_dir,prefix)=local(&["Bearer "]);assert!(!prefix.text("Bearer private-token-tail").contains("private-token-tail"));
    }
    #[test]
    fn diagnostics116_caps_redaction_amplification_and_rechecks_changed_missing_and_unreadable_context(){
        let (root,red)=local(&["x"]);
        assert_eq!(red.text("x"),MASK);assert!(red.text(&"x".repeat(900_000)).is_empty());
        assert!(red.value(&Value::String("x".repeat(900_000))).is_err());
        let original=root.path().join("old").join("accounts_saved.json");
        fs::write(&original,b"[false]").unwrap();assert!(red.current().is_err());
        assert!(Redactor::for_sources(&Store::new(root.path().join("absent")),original.parent()).is_err());
        fs::write(&original,br#"[{"password":"p","password_protected":"corrupt"}]"#).unwrap();
        assert!(Redactor::for_sources(&Store::new(root.path().join("absent")),original.parent()).is_err());
        fs::write(&original,br#"[{"password":"first","password":"latter"}]"#).unwrap();
        assert!(Redactor::for_sources(&Store::new(root.path().join("absent")),original.parent()).is_err());
        fs::write(&original,br#"[{"password_protected":"dpapi-user-v1:!!!!"}]"#).unwrap();
        assert!(Redactor::for_sources(&Store::new(root.path().join("absent")),original.parent()).is_err());
        let native=Store::new(root.path().join("native"));let unbound=Redactor::for_sources(&native,None).unwrap();
        fs::write(root.path().join("native"),b"bad credential context").unwrap();
        assert!(unbound.current().is_err()&&Redactor::for_sources(&native,None).is_err());
        let (_dir,masked)=local(&["redacted"]);assert!(masked.text("redacted").is_empty());
    }
    #[cfg(windows)]
    #[test]
    fn history_copy_omits_all_free_text_when_a_transferred_archive_password_is_unavailable(){
        use crate::{
            accounts::{Binding,EditAccount,Store},credentials,free_rewards::{Kind,Observation,ObservationState},
            history::{ManualDailyHistoryStep,Outcome,Record,Verification},login::{Channel,service::ManualDailyPhase},
        };
        use std::fs;

        let root=tempfile::tempdir().unwrap();
        let legacy=root.path().join("accounts_saved.json");
        fs::write(&legacy,serde_json::to_vec(&json!([{"account":"fixture","password":"old-device-secret"}])).unwrap()).unwrap();
        let native_path=root.path().join("accounts-v1.json");
        let store=Store::new(native_path.clone());
        let imported=store.import_legacy(None,&legacy).unwrap();
        store.edit(imported.revision.as_deref(),&imported.accounts[0].id,EditAccount{
            account:"fixture".into(),channel:Channel::Gjx,note:String::new(),enabled:true,
            password:Some(Zeroizing::new("current-device-secret".into())),clear_binding:false,
        }).unwrap();

        let mut document:Value=serde_json::from_slice(&fs::read(&native_path).unwrap()).unwrap();
        let extra=document["accounts"][0]["extraProtected"].as_str().unwrap();
        let opened=credentials::unprotect(extra).unwrap();
        let mut archived:Value=serde_json::from_slice(&opened).unwrap();
        archived.as_object_mut().unwrap().remove("password");
        archived["password_protected"]=Value::String("dpapi-user-v1:foreign-device-ciphertext".into());
        document["accounts"][0]["extraProtected"]=Value::String(
            credentials::protect(&serde_json::to_vec(&archived).unwrap()).unwrap(),
        );
        fs::write(&native_path,serde_json::to_vec(&document).unwrap()).unwrap();
        let exact=fs::read(&native_path).unwrap();
        let accounts=Store::new(native_path.clone());

        assert!(Redactor::for_sources(&accounts,None).is_err());
        let redactor=Redactor::for_history_copy(&accounts,None).unwrap();
        assert!(redactor.value(&json!({"structured":1,"credential":"unverifiable"})).is_err());
        for value in ["old-device-secret","current-device-secret","role-name","server says token=foreign-device-secret"]{
            assert_eq!(redactor.checked_text(value).unwrap(),"[已省略敏感内容]");
        }
        assert!(redactor.checked_text("").unwrap().is_empty());
        redactor.current().unwrap();

        let mut record=Record::failed_attempt(
            &Binding{rid:7,server_id:"ns_300".into(),name:"role-name".into()},
            vec!["mail".into(),"unverified_field_payload".into()],"old-device-secret".into(),
        );
        record.steps.push(ManualDailyHistoryStep{
            task:"mail".into(),phase:ManualDailyPhase::Pending,detail:"step text".into(),
        });
        record.results.push(Outcome{
            task:"mail".into(),kind:Kind::Pending,done:0,remaining_rewards:1,detail:"outcome text".into(),
            observations:vec![Observation{label:"label text".into(),state:ObservationState::Pending,detail:"observation text".into()}],
        });
        record.verification.push(Verification{task:"mail".into(),write_result_unknown:true,mirror_finalization_pending:false});
        let prepared=crate::diagnostics::prepare_history_copy(&accounts,None,record.clone()).unwrap();
        let copy=&prepared.rendered;
        assert_eq!(copy.id,record.id);
        assert_eq!(copy.role.rid,7);
        assert_eq!(copy.remaining,["mail","unknown_task"]);
        assert_eq!(copy.results[0].remaining_rewards,1);
        assert!(copy.verification[0].write_result_unknown);
        for field in [&copy.role.name, copy.stop_reason.as_ref().unwrap(), &copy.steps[0].detail,
                      &copy.results[0].detail, &copy.results[0].observations[0].label, &copy.results[0].observations[0].detail]{
            assert_eq!(field,"[已省略敏感内容]");
        }
        assert_eq!(record.stop_reason.as_deref(),Some("old-device-secret"));
        prepared.current().unwrap();
        assert_eq!(fs::read(&native_path).unwrap(),exact);
    }
    #[cfg(windows)]
    #[test]
    fn diagnostics116_original_native_and_retired_imported_passwords_are_scrubbed_without_source_changes(){
        use crate::{accounts::EditAccount,login::Channel};
        let root=tempfile::tempdir().unwrap();let old=root.path().join("legacy");fs::create_dir(&old).unwrap();
        let source=old.join("accounts_saved.json");
        let frozen=crate::credentials::protect(b"early-password").unwrap();
        fs::write(&source,serde_json::to_vec(&json!([{"account":"fixture","password_protected":frozen}])).unwrap()).unwrap();
        let file=root.path().join("accounts.json");let store=Store::new(file.clone());
        let first=store.import_legacy(None,&source).unwrap();
        store.edit(first.revision.as_deref(),&first.accounts[0].id,EditAccount{account:"fixture".into(),channel:Channel::Gjx,note:"".into(),enabled:false,
            password:Some(Zeroizing::new("current-password".into())),clear_binding:false}).unwrap();
        fs::write(&source,serde_json::to_vec(&json!({"legacy-only":"unimported-password"})).unwrap()).unwrap();
        let before=(fs::read(&file).unwrap(),fs::read(&source).unwrap());
        let red=Redactor::for_sources(&store,Some(&old)).unwrap();
        assert_eq!(red.text("early-password,current-password,unimported-password"),"[redacted],[redacted],[redacted]");
        red.current().unwrap();
        let pending=red.into_context();pending.current().unwrap();
        assert_eq!((fs::read(&file).unwrap(),fs::read(&source).unwrap()),before);
        fs::write(&source,b"[]").unwrap();assert!(pending.current().is_err());
    }
}
