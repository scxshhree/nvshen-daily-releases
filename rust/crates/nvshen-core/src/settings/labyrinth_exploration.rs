//! Original Python exploration JSON is evidence and a fence, never replay permission.
use super::*;
use super::source_files::{Directory,SourceFile};
use std::collections::BTreeMap;
fn fail()->String{"原探索消费记录待核实或已变化，未重复发送".into()}
#[path="labyrinth_replacement.rs"]
mod replacement;
pub(crate) use replacement::ReplacementOrigin;
fn check<T>(value:std::result::Result<T,impl std::fmt::Display>)->Result<T>{value.map_err(|_|fail())}
fn python_json(value:&Value)->Result<String>{match value{
    Value::Null=>Ok("null".into()),Value::Bool(value)=>Ok(if *value{"true"}else{"false"}.into()),Value::Number(value)if value.as_u64().is_some()=>Ok(value.to_string()),
    Value::String(value)=>{let mut out=String::from("\"");for ch in value.chars(){match ch{'"'=>out.push_str("\\\""),'\\'=>out.push_str("\\\\"),'\n'=>out.push_str("\\n"),'\r'=>out.push_str("\\r"),'\t'=>out.push_str("\\t"),'\x08'=>out.push_str("\\b"),'\x0c'=>out.push_str("\\f"),ch if (' '..='~').contains(&ch)=>out.push(ch),ch=>{let mut encoded=[0u16;2];for word in ch.encode_utf16(&mut encoded){out.push_str(&format!("\\u{word:04x}"));}}}}out.push('"');Ok(out)},
    Value::Array(values)=>Ok(format!("[{}]",values.iter().map(python_json).collect::<Result<Vec<_>>>()?.join(", "))),_=>Err(fail()),
}}
struct Item {
    file: SourceFile,
    identity: Value,
}

pub(crate) struct ExplorationOrigin {
    parent: Directory,
    folder: Option<Directory>,
    names: Vec<String>,
    items: BTreeMap<String, Item>,
    previous_end:u32,
    rid: u32,
    server: String,
}

const WRITING: &str = "原探索正在写入或有未核实中间记录";

fn entries(path: &Path) -> Result<Vec<String>> {
    let mut names = vec![];
    for entry in check(std::fs::read_dir(path))? {
        let entry = check(entry)?;
        let name = entry.file_name().into_string().map_err(|_| fail())?;
        let mark = check(entry.file_type())?;
        let (stem, suffix) = name.rsplit_once('.').ok_or_else(fail)?;
        if !mark.is_file() || mark.is_symlink() || stem.len() != 64
            || !stem.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || !matches!(suffix, "json" | "lock" | "tmp") || names.len() >= 100000 {
            return Err(fail());
        }
        if suffix == "tmp" { return Err(WRITING.into()); }
        names.push(name);
    }
    names.sort_unstable();
    Ok(names)
}

// Replacement and source switches still require the entire store to be clear.
fn leaf_names(path: &Path) -> Result<Vec<String>> {
    let names = entries(path)?;
    if names.iter().any(|name| name.ends_with(".lock")) {return Err(WRITING.into());}
    Ok(names)
}

fn row(raw:&Value)->Result<(Value,String,u32,String)>{if raw["schema"]!=1{return Err(fail());}let identity=raw["identity"].as_array().filter(|values|values.len()>=4).ok_or_else(fail)?;let rid=identity[0].as_u64().and_then(|rid|u32::try_from(rid).ok()).filter(|rid|*rid>0).ok_or_else(fail)?;let server=identity[1].as_str().filter(|server|!server.is_empty()&&server.len()<=256&&!server.chars().any(char::is_control)).ok_or_else(fail)?;
    let tag = identity[2].as_str().ok_or_else(fail)?;
    let scalar = |value: &Value| value.as_u64().is_some_and(|v| (1..=u64::from(u32::MAX)).contains(&v));
    match tag {
        "guess" | "chest" | "merchant" => {
            if identity.len() != (if tag == "merchant" { 5 } else { 7 })
                || identity[3].as_array().is_none_or(|cycle| cycle.len()!=2 || cycle.iter().any(|v|v.as_u64().is_none_or(|n|n>u64::from(u32::MAX))))
                || !identity[4..].iter().all(scalar) {return Err(fail());}
        }
        // Other SpendReceipt users share the directory. They have a day or
        // cycle timestamp, not a pair of labyrinth cycle bounds.
        "holiday-boss" | "activity-supplement" | "requested-dispatch-claim" | "daily-arena-tickets"
        | "interstellar-revive" | "interstellar-revive-use" if identity.len()==4 && scalar(&identity[3]) => (),
        "requested-team-talents" | "requested-gem-shop" if identity.len()==5 && identity[3..].iter().all(scalar) => (),
        _ => return Err(fail()),
    }
    let state=raw["state"].as_str().filter(|state|["pending","confirmed"].contains(state)).ok_or_else(fail)?;let history=raw["history"].as_array().ok_or_else(fail)?;if history.len()>10000{return Err(fail());}for old in history{if old["schema"]!=1||old["identity"]!=raw["identity"]||old["state"]!="confirmed"||old.get("history").is_some(){return Err(fail());}}
    Ok((raw["identity"].clone(),state.into(),rid,server.into()))}
impl ExplorationOrigin {
    pub(crate) fn capture(source: &Path, rid: u32, server: &str) -> Result<Self> {
        Self::capture_at(source,rid,server,0)
    }
    pub(crate) fn capture_at(source:&Path,rid:u32,server:&str,now:i64)->Result<Self>{
        let mut previous_end=0u32;
        if rid == 0 || server.is_empty() { return Err(fail()); }
        let parent = check(Directory::capture(source))?;
        let path = source.join("exploration_receipts");
        let folder = check(Directory::optional(&path))?;
        let mut items = BTreeMap::new();
        let names = if folder.is_some() { entries(&path)? } else { Vec::new() };
        for name in &names {
            if let Some(stem) = name.strip_suffix(".lock") {
                if names.binary_search(&format!("{stem}.json")).is_err() {return Err(WRITING.into());}
                continue;
            }
            let file = check(SourceFile::capture(&path.join(name), 128*1024*1024))?.ok_or_else(fail)?;
            let raw = check(super::source_files::object(file.raw()))?;
            let (identity, state, owner_rid, owner_server) = row(&raw)?;
            let digest = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(python_json(&identity)?.as_bytes()));
            if *name != format!("{digest}.json") {return Err(fail());}
            // A validated hash binds the receipt and any matching lock to
            // the same role, server and operation. Never consume or remove it.
            if owner_rid != rid || owner_server != server || !matches!(identity[2].as_str(), Some("guess"|"chest"|"merchant")) {continue;}
            let locked=names.binary_search(&format!("{digest}.lock")).is_ok();
            if locked || state=="pending" {
                let start=identity[3][0].as_u64().ok_or_else(fail)?;
                let end=identity[3][1].as_u64().ok_or_else(fail)?;
                if identity[2]!="chest" || start==0 || start>=end || now<=end as i64 {return Err(if locked {WRITING.into()}else{fail()});}
                previous_end=previous_end.max(end as u32);
            }
            items.insert(name.clone(), Item{file, identity});
        }
        let value = Self {parent, folder, names, items, previous_end, rid, server: server.into()};
        value.current()?;
        Ok(value)
    }
    pub(crate) fn original(&self) -> Result<()> {
        // The validated identity and confirmed state are immutable. The held
        // file is independently compared against its original bytes below.
        if self.rid==0 || self.server.is_empty(){return Err(fail());}
        Ok(())
    }
    pub(crate) fn current(&self) -> Result<()> {
        self.original()?;
        check(self.parent.recheck())?;
        let path = self.parent.path().join("exploration_receipts");
        if let Some(folder) = &self.folder {
            check(folder.recheck())?;
            if entries(&path)? != self.names { return Err(fail()); }
            for item in self.items.values() {check(item.file.recheck())?;}
            check(folder.recheck())?;
        } else {check(super::source_files::absent(&path))?;}
        check(self.parent.recheck())
    }
    fn check_plan_period(&self,select_team:bool,start:u32,end:u32,free:bool)->Result<()>{
        if select_team && start==0 && end==0 && free {return Ok(());}
        self.check_period(start)
    }
    fn check_period(&self,start:u32)->Result<()>{if start<self.previous_end{return Err(fail());} Ok(())}
    pub(crate) fn require_plan(&self,plan:&crate::labyrinth::Plan)->Result<()>{self.current()?;self.check_plan_period(plan.phase==crate::labyrinth::Phase::SelectTeam,plan.start,plan.end,plan.costs.is_empty())?;let tag=match plan.phase{crate::labyrinth::Phase::Guess=>"guess",crate::labyrinth::Phase::ItemChest=>"chest",crate::labyrinth::Phase::MerchantBuy=>"merchant",_=>return Ok(())};
        let identity=if tag=="merchant"{json!([self.rid,self.server,tag,[plan.start,plan.end],plan.body["id"]])}else{json!([self.rid,self.server,tag,[plan.start,plan.end],plan.floor,plan.room,plan.event])};
        if self.items.values().any(|item|item.identity==identity&&(plan.start!=0||plan.end!=0)){return Err("此项原探索消费已有执行记录，未重复发送".into());}self.current()}
}
pub(crate) fn replacement_clear(source:&Path)->Result<()>{let path=source.join("exploration_receipts");if !check(path.try_exists())?{return Ok(());}let directory=check(Directory::capture(&path))?;for name in leaf_names(&path)?{let file=check(SourceFile::capture(&path.join(name),128*1024*1024))?.ok_or_else(fail)?;let raw=check(super::source_files::object(file.raw()))?;let(_,state,_,_)=row(&raw)?;if state!="confirmed"{return Err(fail());}check(file.recheck())?;}check(directory.recheck())}

#[cfg(test)]
mod role_receipts {
    use super::*;
    fn add(source:&Path, id:Value, state:&str)->PathBuf {
        let path=source.join("exploration_receipts");std::fs::create_dir_all(&path).unwrap();
        let digest=format!("{:x}",<sha2::Sha256 as sha2::Digest>::digest(python_json(&id).unwrap().as_bytes()));
        let file=path.join(format!("{digest}.json"));
        std::fs::write(&file,serde_json::to_vec(&json!({"schema":1,"identity":id,"state":state,"history":[]})).unwrap()).unwrap();file
    }
    #[test]
    fn previous_chest_requires_new_cycle(){
        let temp=tempfile::tempdir().unwrap();let root=temp.path();
        let f=add(root,json!([7,"ns_1","chest",[100,200],85,1,100117]),"pending");
        std::fs::write(f.with_extension("lock"),b"").unwrap();
        assert!(ExplorationOrigin::capture_at(root,7,"ns_1",199).is_err());
        let held=ExplorationOrigin::capture_at(root,7,"ns_1",301).unwrap();
        assert!(held.check_plan_period(true,0,0,true).is_ok());
        assert!(held.check_plan_period(true,0,0,false).is_err());
        assert!(held.check_plan_period(false,0,0,true).is_err());
        assert!(held.check_plan_period(true,0,200,true).is_err());
        assert!(held.check_period(100).is_err());assert!(held.check_period(300).is_ok());
        assert!(f.exists() && f.with_extension("lock").exists());
    }
    #[test]
    fn mixed_receipts_and_locked_other_server_do_not_block_own_maze() {
        let temp=tempfile::tempdir().unwrap();let root=temp.path();
        let other=add(root,json!([7,"ns_2","chest",[100,200],85,1,100117]),"pending");
        std::fs::write(other.with_extension("lock"),b"").unwrap();
        add(root,json!([7,"ns_1","holiday-boss",20795]),"pending");
        let own=add(root,json!([7,"ns_1","guess",[300,400],85,2,111]),"confirmed");
        let held=ExplorationOrigin::capture(root,7,"ns_1").unwrap();
        assert_eq!(held.items.len(),1);
        assert!(ExplorationOrigin::capture(root,7,"ns_2").is_err());
        assert!(ReplacementOrigin::capture(root).is_err());
        std::fs::write(own.with_extension("lock"),b"").unwrap();
        assert!(held.current().is_err());assert!(ExplorationOrigin::capture(root,7,"ns_1").is_err());
    }
    #[test]
    fn ambiguous_owner_and_unsettled_same_role_are_still_blocked() {
        let temp=tempfile::tempdir().unwrap();let root=temp.path();
        let path=add(root,json!([7,"ns_1","guess",[300,400],85,2,111]),"pending");
        assert!(ExplorationOrigin::capture(root,7,"ns_1").is_err());
        std::fs::rename(&path,path.with_extension("lock")).unwrap();
        assert!(ExplorationOrigin::capture(root,8,"ns_1").is_err());
        let foreign=add(root,json!([8,"ns_1","guess",[300,400],85,2,111]),"confirmed");
        std::fs::copy(foreign,path).unwrap();
        assert!(ExplorationOrigin::capture(root,7,"ns_1").is_err());
    }
}
