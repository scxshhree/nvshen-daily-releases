//! Durable original source data only; no account, current or sender authority.
use super::*;
use super::source_files::CONFIGS;
use base64::{engine::general_purpose::STANDARD,Engine as _};
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredSource{kind:String,schema:u8,protected:String,revision:String,document:String,
    settings_path:PathBuf,source:PathBuf,raw_sources:BTreeMap<String,Option<String>>,options:Value,
    #[serde(default,skip_serializing_if="Option::is_none")]
    caretaker:Option<CaretakerSelection>}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct CaretakerSelection{kind:String,task:String,identity:String,account:String,channel:String,rid:u32,server:String,name:String}
const KIND:&str="labyrinth-original-source-v1";
const WORKSPACE_SCHEMA:u8=2;
fn bad()->String{"隕落迷宮原保护设置与原来源记录不符".into()}
fn encoded<T:Serialize>(value:&T)->Result<Vec<u8>>{serde_json::to_vec(&serde_json::to_value(value).map_err(|_|bad())?).map_err(|_|bad())}
fn decoded(raw:&str)->Result<Vec<u8>>{
    if raw.len()>((MAX_BYTES+2)/3)*4{return Err(bad());}
    let value=STANDARD.decode(raw).map_err(|_|bad())?;
    if value.len()>MAX_BYTES||STANDARD.encode(&value)!=raw{return Err(bad());}Ok(value)
}
impl Original{
    pub(crate) fn receipt_source(&self)->Result<Value>{
        self.current()?;let raw=self.0.protected.as_ref().ok_or_else(bad)?;
        let mut raw_sources=BTreeMap::new();
        for name in CONFIGS{raw_sources.insert(name.into(),self.0.configs.get(name).ok_or_else(bad)?.as_ref().map(|file|STANDARD.encode(file.raw())));}
        let stored=StoredSource{kind:KIND.into(),schema:if self.is_local_workspace(){WORKSPACE_SCHEMA}else{1},protected:STANDARD.encode(raw.raw()),revision:digest(raw.raw()),
            document:serde_json::to_string(&self.0.document).map_err(|_|bad())?,settings_path:self.0.protected_path.clone(),
            source:self.source().ok_or_else(bad)?.to_path_buf(),raw_sources,options:self.options().clone(),caretaker:None};
        let value=serde_json::to_value(stored).map_err(|_|bad())?;replay(&value)?;self.current()?;Ok(value)
    }
}
fn checked(value:&Value)->Result<StoredSource>{
    let stored:StoredSource=serde_json::from_value(value.clone()).map_err(|_|bad())?;
    if encoded(&stored)?!=encoded(value)?||stored.kind!=KIND||!matches!(stored.schema,1|WORKSPACE_SCHEMA)
        ||!crate::migration_lineage::historical_absolute(&stored.settings_path)||!crate::migration_lineage::historical_absolute(&stored.source)
        ||stored.raw_sources.len()!=CONFIGS.len()||CONFIGS.iter().any(|name|!stored.raw_sources.contains_key(*name))
    {return Err(bad());}
    let protected=decoded(&stored.protected)?;
    if protected.is_empty()||digest(&protected)!=stored.revision{return Err(bad());}
    let text=std::str::from_utf8(&protected).map_err(|_|bad())?;
    let plain=crate::migration_lineage::historical_unprotect(text).map_err(|_|bad())?;
    let document:Document=serde_json::from_value(source_files::object(&plain).map_err(|_|bad())?).map_err(|_|bad())?;
    if serde_json::to_string(&document).map_err(|_|bad())?!=stored.document
        ||document.legacy_source.as_ref()!=Some(&stored.source)
        ||document.params.get("labyrinth").cloned().unwrap_or_else(||json!({}))!=stored.options
    {return Err(bad());}
    view(document.clone(),Some(stored.revision.clone()))?;
    let any=source_files::verify_receipt_source_configs(&document,&stored.source,|name|
        stored.raw_sources[name].as_deref().map(decoded).transpose()).map_err(|_|bad())?;
    let local=document.local_workspace.is_some();
    if (!any && !local)||(stored.schema==WORKSPACE_SCHEMA && !local){return Err(bad());}
    crate::labyrinth::Options::parse(Some(&stored.options))?;Ok(stored)
}
/// Replay the protected saved options under the receipt's original wager rule.
pub(crate) fn replay(value:&Value)->Result<Value>{
    let stored=checked(value)?;if stored.caretaker.is_some(){return Err(bad());}
    effective_saved(&stored.options,stored.schema==WORKSPACE_SCHEMA)
}
/// A caretaker selector names one original role; its effective options are
/// recomputed solely from the authenticated protected care profile and saved row.
pub(crate) fn replay_for(value:&Value,account:&str,channel:&str,role:&crate::login::gateway::Role)->Result<Value>{
    let stored=checked(value)?;
    let options=effective_saved(&stored.options,stored.schema==WORKSPACE_SCHEMA)?;
    let Some(selection)=&stored.caretaker else{return Ok(options);};
    let identity=crate::spending::identity(account,channel,role.rid,&role.server_id).map_err(|_|bad())?;
    if selection.kind!="caretaker-exploration-v1"||selection.task!="labyrinth"||selection.identity!=identity
        ||selection.account!=account||selection.channel!=channel||selection.rid!=role.rid
        ||selection.server!=role.server_id||selection.name!=role.name||role.rid==0{return Err(bad());}
    let document:Document=serde_json::from_str(&stored.document).map_err(|_|bad())?;
    let profile=crate::care::for_identity(&document.care,&identity)?;
    if profile["exploration"]["enabled"]!=true||profile["exploration"]["labyrinth"]!=true{return Err(bad());}
    let effective=crate::care::planner::exploration_effective_options("labyrinth",&options,&profile)?;
    crate::labyrinth::Options::parse(Some(&effective))?;Ok(effective)
}
impl Original{
    pub(crate) fn receipt_source_for(&self,owner:Option<&crate::care::runtime_store::exploration::ExplorationRole>)->Result<Value>{
        let value=self.receipt_source()?;
        let Some(owner)=owner else{return Ok(value);};
        let mut stored:StoredSource=serde_json::from_value(value).map_err(|_|bad())?;
        let selection:CaretakerSelection=serde_json::from_value(owner.receipt_selection("labyrinth",&self.0.document.care)?).map_err(|_|bad())?;
        let role=crate::login::gateway::Role{rid:selection.rid,server_id:selection.server.clone(),name:selection.name.clone(),level:0};
        let account=selection.account.clone();let channel=selection.channel.clone();stored.caretaker=Some(selection);
        let value=serde_json::to_value(stored).map_err(|_|bad())?;
        if replay_for(&value,&account,&channel,&role)?!=owner.options("labyrinth",&self.configured_options()?)?{return Err(bad());}
        self.current()?;Ok(value)
    }
}
