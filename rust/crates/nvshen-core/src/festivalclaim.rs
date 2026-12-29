//! Actual final composite factory. Pure plans never create sender authority.
use crate::{codec::Codec,transport::Packet};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
type Result<T>=std::result::Result<T,String>;
fn bad()->String{"活動總領獎原始参数、当前页面或独立结算无效".into()}
fn number(value:&Value,key:&str)->Result<u32>{value.get(key).and_then(Value::as_u64).and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)}
fn array<'a>(value:&'a Value,key:&str)->Result<&'a Vec<Value>>{value.get(key).and_then(Value::as_array).ok_or_else(bad)}
fn original_empty(value:&Value)->bool{match value{Value::Null=>true,Value::Bool(v)=>!*v,Value::Number(v)=>v.as_f64()==Some(0.0),Value::String(v)=>v.is_empty(),Value::Array(v)=>v.is_empty(),Value::Object(v)=>v.is_empty()}}
fn object<'a>(value:&'a Value)->Result<&'a serde_json::Map<String,Value>>{value.as_object().ok_or_else(bad)}
#[path="festivalclaim_dict.rs"]mod original_dict;
#[path="festivalclaim_manual_tier.rs"]mod manual_tier;
pub use manual_tier::ManualActivityTier;
pub(crate) use manual_tier::reward_tiers;
#[cfg(test)]#[path="festivalclaim_r3_domain_tests.rs"]mod revision3;
fn rows(value:&Value,key:&str,id:&str,minimum:u32)->Result<BTreeMap<u32,Value>>{
    let mut result=BTreeMap::new();for row in array(value,key)?{let id=number(row,id)?;if id<minimum||result.insert(id,row.clone()).is_some(){return Err(bad());}}Ok(result)
}
pub(crate) fn unique_native_rows(value:&Value,key:&str,id:&str)->Result<BTreeMap<u32,Value>>{rows(value,key,id,1)}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options{#[serde(default,skip_serializing_if="Option::is_none")]pub(crate) independent:Option<crate::activity_entries::Options>,#[serde(default,skip_serializing_if="Option::is_none")]pub(crate) activity_group:Option<crate::cycle_groups::ActivityScope>,saved:Value,all_tasks:Value,#[serde(default,skip_serializing_if="BTreeMap::is_empty")]dictionary_items:BTreeMap<String,Value>,pub(crate) dry:bool,pub(crate) festival:bool,pub(crate) holiday:bool,pub(crate) hook:bool}
impl Options{
    pub(crate) fn parse(saved:&Value,all_tasks:&Value)->Result<Self>{
        Self::parse_items(saved,all_tasks,BTreeMap::new())
    }
    pub(crate) fn from_source(source:&Value)->Result<Self>{
        let dictionary_items=match source.get("dictItemRows"){None=>BTreeMap::new(),Some(raw)=>serde_json::from_value::<BTreeMap<String,Value>>(raw.clone()).map_err(|_|bad())?};
        for(key,items)in &dictionary_items{if !["festival","actclaim","hangji","ts","starup"].contains(&key.as_str()){return Err(bad());}original_dict::OriginalDictionary::require_items(source["completeTaskRows"].get(key).ok_or_else(bad)?,items)?;}
        if source.get("activityEntry").is_some(){let independent=crate::activity_entries::Options::from_source(source)?;
            return Ok(Self{independent:Some(independent.clone()),activity_group:None,saved:source["festivalclaim"].clone(),all_tasks:source["completeTaskRows"].clone(),dictionary_items,dry:independent.dry,festival:independent.key=="actclaim"&&independent.allows(93018)&&!independent.pyramid,holiday:true,hook:false});}
        if let Some(raw)=source.get("activityGroup"){
            let group:crate::cycle_groups::ActivityScope=serde_json::from_value(raw.clone()).map_err(|_|bad())?;group.require_source(source)?;
            let tasks=source["completeTaskRows"].clone();if !tasks.is_object(){return Err(bad());}
            let tail_dry=if group.options.key=="reset_2day"{let original=tasks.get("festival").unwrap_or(&Value::Null);let fields=original_dict::OriginalDictionary::capture_with_items(original,dictionary_items.get("festival"))?.named_fields();fields.get("dry_run").map_or(Ok(false),|v|v.as_bool().ok_or_else(bad))?}else{false};
            return Ok(Self{independent:None,activity_group:Some(group.clone()),saved:source["festivalclaim"].clone(),all_tasks:tasks,dictionary_items,dry:group.options.preview||tail_dry,festival:group.selected.contains(&93018),holiday:group.selected.iter().any(|bid|*bid!=93018),hook:false});
        }
        Self::parse_items(&source["festivalclaim"],&source["completeTaskRows"],dictionary_items)
    }
    fn parse_items(saved:&Value,all_tasks:&Value,dictionary_items:BTreeMap<String,Value>)->Result<Self>{
        let empty=serde_json::Map::new();let row=if original_empty(saved){&empty}else{object(saved)?};if !original_empty(all_tasks){object(all_tasks)?;}
        let flag=|key:&str,default|row.get(key).map_or(Ok(default),|v|v.as_bool().ok_or_else(bad));
        let value=Self{independent:None,activity_group:None,saved:saved.clone(),all_tasks:all_tasks.clone(),dictionary_items,dry:flag("dry_run",false)?,festival:flag("do_festival",true)?,holiday:flag("do_holiday",true)?,hook:flag("do_hook",true)?};
        for(enabled,key)in[(value.festival,"festival"),(value.holiday,"actclaim"),(value.hook,"hangji")]{if enabled{value.child(key)?;}}Ok(value)
    }
    pub(crate) fn saved(&self)->&Value{&self.saved}
    pub(crate) fn phase(&self,index:u8)->Result<Self>{
        let mut selected=self.clone();selected.festival=self.festival&&index==0;selected.holiday=self.holiday&&index==1;selected.hook=self.hook&&index==2;
        if index>2{return Err(bad());}Ok(selected)
    }
    pub(crate) fn original_tasks(&self)->&Value{&self.all_tasks}
    pub(crate) fn writes(&self)->bool{!self.dry&&(self.festival||self.holiday||self.hook)}
    pub(crate) fn child(&self,key:&str)->Result<Value>{
        if self.independent.as_ref().is_some_and(|entry|entry.key=="actclaim")&&key=="festival"{return Ok(json!({"dry_run":self.dry,"allow_closed":true}));}
        if let Some(entry)=&self.independent{if entry.key=="starup"&&key=="starup"{let original=self.all_tasks.get(key).unwrap_or(&Value::Null);let mut row=original_dict::OriginalDictionary::capture_with_items(original,self.dictionary_items.get(key))?.named_fields();row.insert("dry_run".into(),json!(self.dry));row.insert("standalone_starup".into(),json!(true));return Ok(Value::Object(row));}}
        if let Some(group)=&self.activity_group{group.validate()?;if key=="actclaim"{return Ok(json!({"bids":group.selected,"dry_run":group.options.preview}));}if key=="festival"{if group.options.key=="reset_2day"{let original=self.all_tasks.get(key).unwrap_or(&Value::Null);let mut fields=original_dict::OriginalDictionary::capture_with_items(original,self.dictionary_items.get(key))?.named_fields();fields.remove("standalone_starup");fields.insert("dry_run".into(),json!(self.dry));fields.insert("expected_camp".into(),json!(group.event(93018)?.camp));return Ok(Value::Object(fields));}return Ok(json!({"dry_run":group.options.preview,"expected_camp":group.event(93018)?.camp}));}}
        let original=self.all_tasks.get(key).unwrap_or(&Value::Null);let mut row=original_dict::OriginalDictionary::capture_with_items(original,self.dictionary_items.get(key))?.named_fields();row.remove("standalone_starup");
        row.insert("dry_run".into(),json!(self.dry));Ok(Value::Object(row))
    }
    pub(crate) fn holiday_options(&self,catalog:&Catalog)->Result<Value>{
        let mut child=self.child("actclaim")?;
        if let Some(entry)=&self.independent{if entry.key=="actclaim"{let bids=entry.bids.clone().unwrap_or_else(||catalog.order.clone());if bids.iter().any(|bid|!catalog.events.contains_key(bid)){return Err("所选活动不在原当前目录".into());}child["bids"]=json!(bids.into_iter().filter(|bid|*bid!=93018).collect::<Vec<_>>());}}
        else if let Some(group)=&self.activity_group{group.require_catalog(catalog)?;child["bids"]=json!(group.selected.iter().copied().filter(|bid|*bid!=93018).collect::<Vec<_>>());}else{child["bids"]=json!(catalog.order.iter().copied().filter(|bid|*bid!=93018).collect::<Vec<_>>());}if self.independent.is_none(){child["generic_only"]=json!(false);}
        for key in ["free_pyramid","pyramid_only","native_charge_only"]{if child.get(key).is_some_and(|value|!value.is_boolean()){return Err(bad());}}
        let scope=child["bids"].as_array().ok_or_else(bad)?;
        if child.get("pyramid_only")==Some(&json!(true))&&scope!=&vec![json!(993105)]&&!scope.is_empty(){return Err("原首次祈願单页设置与总领奖当前范围不一致，未扩大原范围".into());}
        if child.get("native_charge_only")==Some(&json!(true))&&scope!=&vec![json!(991036)]{return Err("原積天好禮单页设置与当前总领奖范围不一致".into());}Ok(child)
    }
    pub(crate) fn festival_maximum(&self)->Result<u32>{let child=self.child("festival")?;child.get("max_claim").map_or(Ok(60),|n|n.as_u64().and_then(|n|u32::try_from(n).ok()).filter(|n|*n<=200).ok_or_else(bad))}
    pub(crate) fn idle_headroom(&self)->Result<u32>{let child=self.child("hangji")?;child.get("idle_headroom").map_or(Ok(2000),|n|n.as_u64().and_then(|n|u32::try_from(n).ok()).filter(|n|*n<=100000).ok_or_else(bad))}
}
pub(crate) fn original_dictionary_items(raw:&[u8],tasks:&Value)->Result<Value>{original_dict::source_items(raw,tasks)}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Event{pub(crate) bid:u32,pub(crate) camp:u32,pub(crate) panel:u32,pub(crate) cli:u32,pub(crate) remain:u32,pub(crate) raw:Value}
impl Event{
    pub(crate) fn same_identity(&self,other:&Self)->bool{self.bid==other.bid&&self.camp==other.camp&&self.panel==other.panel&&self.cli==other.cli}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Catalog{pub(crate) events:BTreeMap<u32,Event>,pub(crate) order:Vec<u32>}
impl Catalog{
    pub(crate) fn parse(value:&Value)->Result<Self>{
        let mut events=BTreeMap::new();let mut order=Vec::new();for row in array(value,"holiday_list")?{
            let bid=number(row,"bid")?;let event=Event{bid,camp:number(row,"camp_id")?,panel:number(row,"panel_type")?,cli:number(row,"cli_type")?,remain:number(row,"remain_sec")?,raw:row.clone()};
            if bid==0||events.insert(bid,event).is_some(){return Err(bad());}order.push(bid);
        }Ok(Self{events,order})
    }
    pub(crate) fn advertised(&self,value:&Value)->Result<Vec<u32>>{
        let mut ids=BTreeSet::new();let mut order=Vec::new();for row in array(value,"holiday_list")?{let bid=number(row,"bid")?;
            if bid==0||!ids.insert(bid){return Err(bad());}if number(row,"can_get_num")?>0{if !self.events.contains_key(&bid){return Err(bad());}if bid!=93018{order.push(bid);}}}
        let remaining=self.order.iter().copied().filter(|bid|*bid!=93018&&!order.contains(bid)).collect::<Vec<_>>();order.extend(remaining);Ok(order)
    }
    pub(crate) fn recheck(&self,other:&Self)->Result<()>{
        if self.order!=other.order||self.events.len()!=other.events.len(){return Err(bad());}
        for(bid,event)in &self.events{let actual=other.events.get(bid).ok_or_else(bad)?;
            if !event.same_identity(actual)||actual.remain>event.remain{return Err("活动页面、批次或倒计时已变化".into());}}Ok(())
    }
}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(tag="route",rename_all="snake_case",deny_unknown_fields)]
pub(crate) enum Route{Festival,Theme{group:u8},Starup,FixedStarup,Monday,Myth,Honor,Victory,Diy,SelfSelect,BattlePass,Pyramid,
    NativeReadonly{bid:u32,command:u16},Generic{bid:u32},ManualTier{bid:u32,aim:u32},Idle}
impl Route {
    pub(crate) fn manual_tier(self)->Option<ManualActivityTier>{
        match self{Self::ManualTier{bid,aim}=>Some(ManualActivityTier{bid,aim}),_=>None}
    }
}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub(crate) enum Phase{Single,ThemeStar,ThemeGift,GenericScan,GenericClaims}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Stage{pub(crate) route:Route,pub(crate) phase:Phase,pub(crate) event:Option<Event>,pub(crate) child:Value}
impl Stage{
    pub(crate) fn verify_readonly(&self,value:&Value,now:u32)->Result<()>{
        let event=self.event.as_ref().ok_or_else(bad)?;if event.camp==0||event.remain==0{return Err(bad());}
        match self.route{
            Route::NativeReadonly{bid:93208,command:30300}=>{
                if number(value,"camp_id")?!=event.camp||number(value,"start_time")?>now||number(value,"end_time")?<=now{return Err("精英招募当前批次或期限未确认".into());}
            },
            Route::NativeReadonly{bid:997031,command:29363}=>{
                if number(value,"bid")?!=event.bid||number(value,"end_time")?==0{return Err(bad());}
                for row in rows(value,"exchange_list","exchange_id",1)?.values(){
                    let limit=number(row,"limit")?;let count=number(row,"cnt")?;if limit>0&&count>limit||["src_bid","src_num","target_bid","target_num"].iter().any(|key|number(row,key).map_or(true,|value|value==0)){return Err("限時兌換身份、材料或限购未确认".into());}
                }
            },_=>return Err(bad()),
        }Ok(())
    }
    pub(crate) fn pyramid_options(&self)->Result<crate::pyramid::Options>{
        if self.route!=Route::Pyramid{return Err(bad());}let mut child=self.child.clone();let row=child.as_object_mut().ok_or_else(bad)?;
        row.insert("bids".into(),json!([993105]));row.insert("pyramid_only".into(),json!(true));row.insert("generic_only".into(),json!(false));
        crate::pyramid::Options::parse(Some(&child))
    }
    pub(crate) fn key(&self)->String{format!("{:?}:{:?}:{}",self.route,self.phase,self.event.as_ref().map_or(0,|event|event.bid))}
    pub(crate) fn manual_proposals(&self,before:&Value)->Result<Vec<Proposal>>{
        let tier=self.route.manual_tier().ok_or_else(bad)?;
        if self.phase!=Phase::Single
            ||!self.event.as_ref().is_some_and(|event|event.remain>0&&tier.accepts(event)){
            return Err(bad());
        }
        if !self.child["manualLevel"].is_null()&&before["holiday_lev"]!=self.child["manualLevel"]{
            return Err("夺宝活动等级已变化，未领取，请重新预览".into());
        }
        tier.proposals(before)
    }
    pub(crate) fn reads(&self)->Vec<(u16,Value)>{match(self.route,self.phase){
        (Route::Festival,_)=>vec![(24810,json!({}))],
        (Route::Theme{group},Phase::ThemeStar)=>vec![(30400,json!({"group_id":group})),(30401,json!({"group_id":group}))],
        (Route::Theme{group},Phase::ThemeGift)=>vec![(30400,json!({"group_id":group})),(30416,json!({"group_id":group}))],
        (Route::Starup,_)=>if self.child["standalone_starup"]==true{vec![(29201,json!({})),(29200,json!({}))]}else{vec![(29200,json!({}))]},(Route::FixedStarup,_)=>vec![(29211,json!({}))],
        (Route::Monday,_)=>vec![(10924,json!({})),(30116,json!({}))],
        (Route::Myth,_)=>vec![(29391,json!({}))],(Route::Honor,_)=>vec![(29398,json!({}))],(Route::Victory,_)=>vec![(29396,json!({}))],
        (Route::Diy,_)=>vec![(29366,json!({}))],(Route::SelfSelect,_)=>vec![(29301,json!({}))],(Route::BattlePass,_)=>vec![(29331,json!({}))],
        (Route::Generic{bid},_)=>vec![(16603,json!({"bid":bid}))],
        (Route::ManualTier{bid,aim},Phase::Single)=>ManualActivityTier{bid,aim}.read_command()
            .into_iter().map(|command|(command,json!({}))).collect(),
        (Route::NativeReadonly{bid,command},_)=>vec![(command,json!({"bid":bid}))],
        (Route::Idle,_)=>vec![(13017,json!({}))],
        (Route::Pyramid,_)=>crate::pyramid::SNAPSHOT_COMMANDS.into_iter().map(|command|(command,if command==16605{json!({"bid_list":[{"bid":993105}]})}else{json!({})})).collect(),
        _=>vec![],
    }}
}
#[derive(Clone,Debug,Deserialize)]
struct ThemeRule{function_id:u32,group_id:u8,holiday_id:u32}
#[derive(Clone)]
pub(crate) struct Rules{themes:Vec<ThemeRule>,shop:Value}
impl Rules{
    pub(crate) fn bundled()->Result<&'static Self>{
        static RULES:std::sync::OnceLock<Result<Rules>>=std::sync::OnceLock::new();
        RULES.get_or_init(Self::parse_bundled).as_ref().map_err(Clone::clone)
    }
    fn parse_bundled()->Result<Self>{
        let raw=crate::embedded_json::gunzip_bytes(include_bytes!("../../../data/gz/festivalclaim-native-rules.json.gz")).map_err(|_|bad())?;
        let value:Value=serde_json::from_slice(&raw).map_err(|_|bad())?;
        if value["schema"]!=1{return Err(bad());}let themes:Vec<ThemeRule>=serde_json::from_value(value["themes"].clone()).map_err(|_|bad())?;
        let mut cli=BTreeSet::new();let mut groups=BTreeSet::new();let mut holidays=BTreeSet::new();
        for row in &themes{if row.function_id==0||row.group_id==0||row.holiday_id==0||!cli.insert(row.function_id)||!groups.insert(row.group_id)||!holidays.insert(row.holiday_id){return Err(bad());}}
        if themes.is_empty()||value["shop"].as_object().is_none_or(|row|row.is_empty())||value["festival"].as_object().is_none_or(|row|row.is_empty()){return Err(bad());}
        Ok(Self{themes,shop:value["shop"].clone()})
    }
    pub(crate) fn route(&self,event:&Event)->Result<Route>{
        if let Some(theme)=self.themes.iter().find(|row|row.function_id==event.cli){if theme.holiday_id!=event.bid{return Err(bad());}return Ok(Route::Theme{group:theme.group_id});}
        if self.themes.iter().any(|row|row.holiday_id==event.bid){return Err(bad());}
        if let Some(route)=match event.panel{155=>Some(Route::Starup),159=>Some(Route::FixedStarup),161=>Some(Route::SelfSelect),168=>Some(Route::Diy),_=>None}{return Ok(route);}
        if let Some(route)=match(event.bid,event.cli){(993107,621)=>Some(Route::Monday),(993103,546)=>Some(Route::Myth),(993109,551)=>Some(Route::Honor),(993108,550)=>Some(Route::Victory),(993059,544)=>Some(Route::BattlePass),_=>None}{return Ok(route);}
        if event.bid==993105{return Ok(Route::Pyramid);}
        if event.bid==93208{if event.panel!=149||event.cli!=40{return Err(bad());}return Ok(Route::NativeReadonly{bid:event.bid,command:30300});}
        if event.bid==997031{if event.panel!=167||event.cli!=55{return Err(bad());}return Ok(Route::NativeReadonly{bid:event.bid,command:29363});}
        if event.bid==93018{return Ok(Route::Festival);}Ok(Route::Generic{bid:event.bid})
    }
    pub(crate) fn stages(&self,options:&Options,catalog:Option<&Catalog>,overview:Option<&Value>)->Result<Vec<Stage>>{
        let mut out=Vec::new();
        if let Some(entry)=options.independent.as_ref().filter(|entry|entry.manual_tier.is_some()){
            if !options.holiday{return Ok(out);}
            let tier=entry.manual_tier.ok_or_else(bad)?;
            let event=catalog.and_then(|catalog|catalog.events.get(&tier.bid))
                .filter(|event|event.remain>0&&tier.accepts(event))
                .ok_or("所选活动批次已变更或结束，请重新读取")?;
            return Ok(vec![Stage{route:Route::ManualTier{bid:tier.bid,aim:tier.aim},
                phase:Phase::Single,event:Some(event.clone()),child:json!({"manualLevel":entry.manual_level})}]);
        }
        if options.independent.as_ref().is_some_and(|entry|entry.key=="starup"){if options.holiday{out.push(Stage{route:Route::Starup,phase:Phase::Single,event:None,child:options.child("starup")?});}return Ok(out);}
        if options.festival{
            let catalog=catalog.ok_or_else(bad)?;if let Some(group)=&options.activity_group{group.require_catalog(catalog)?;}let child=options.child("festival")?;
            let allow_closed=child.get("allow_closed").map_or(Ok(false),|value|value.as_bool().ok_or_else(bad))?;
            let event=catalog.events.get(&93018).filter(|event|event.remain>0||options.independent.is_some()||options.activity_group.as_ref().is_some_and(|group|group.selected.contains(&93018))).cloned();
            if event.is_none()&&!allow_closed{return Err("盛典活躍挑戰当前未开放；保留总领奖原停止语义".into());}
            if let Some(event)=event{if child.get("expected_camp").is_some_and(|camp|camp!=&json!(event.camp)){return Err(bad());}
                out.push(Stage{route:Route::Festival,phase:Phase::Single,event:Some(event),child});}
        }
        if options.holiday{
            let catalog=catalog.ok_or_else(bad)?;let child=options.holiday_options(catalog)?;
            let candidates=if catalog.order.iter().all(|bid|*bid==93018){vec![]}else if child["pyramid_only"]==true{vec![993105]}else{catalog.advertised(overview.ok_or_else(bad)?)?.into_iter().filter(|bid|options.activity_group.as_ref().is_none_or(|group|group.selected.contains(bid))&&options.independent.as_ref().is_none_or(|entry|entry.allows(*bid))).collect()};let mut routed=BTreeSet::new();let mut generic=Vec::new();
            let theme_events=catalog.order.iter().filter_map(|bid|catalog.events.get(bid)).filter(|event|options.activity_group.as_ref().is_none_or(|group|group.selected.contains(&event.bid))&&options.independent.as_ref().is_none_or(|entry|entry.allows(event.bid))).filter_map(|event|match self.route(event){Ok(Route::Theme{group})=>Some(Ok((event.clone(),group))),Ok(_)=>None,Err(error)=>Some(Err(error))}).collect::<Result<Vec<_>>>()?;
            for bid in candidates{let event=catalog.events.get(&bid).ok_or_else(bad)?;let route=self.route(event)?;if options.independent.as_ref().is_some_and(|entry|entry.generic)&&(!matches!(route,Route::Generic{..})||event.panel!=16){return Err("单活动通用范围需要原专用领奖流程".into());}
                let once=match route{Route::Theme{..}=>Some("theme"),Route::Starup=>Some("starup"),Route::FixedStarup=>Some("fixed_starup"),Route::Monday=>Some("monday"),Route::Myth=>Some("myth"),Route::Honor=>Some("honor"),Route::Victory=>Some("victory"),Route::Diy=>Some("diy"),Route::SelfSelect=>Some("self_select"),Route::BattlePass=>Some("battle_pass"),_=>None};
                if let Some(key)=once{if !routed.insert(key){continue;}
                    // The original actclaim factory derives both rows before
                    // dispatching any dedicated route, even Monday/gift/pass.
                    options.child("ts")?;options.child("starup")?;
                }
                if matches!(route,Route::Theme{..}){
                    for(event,group)in &theme_events{for phase in[Phase::ThemeStar,Phase::ThemeGift]{out.push(Stage{route:Route::Theme{group:*group},phase,event:Some(event.clone()),child:options.child("ts")?});}}
                }else{
                    let mut selected=match route{Route::Starup|Route::FixedStarup=>options.child("starup")?,Route::BattlePass=>json!({"claim":true,"unlock_profitable":false,"max_claim":50,"dry_run":options.dry}),_=>child.clone()};
                    if matches!(route,Route::Starup|Route::FixedStarup){selected["do"]=json!(true);}
                    let stage=Stage{route,phase:if matches!(route,Route::Generic{..}){Phase::GenericScan}else{Phase::Single},event:Some(event.clone()),child:selected};
                    if matches!(route,Route::Generic{..}){let mut claims=stage.clone();claims.phase=Phase::GenericClaims;generic.push(claims);}out.push(stage);
                }
            }
            out.extend(generic);
        }
        if options.hook{out.push(Stage{route:Route::Idle,phase:Phase::Single,event:None,child:options.child("hangji")?});}Ok(out)
    }
    pub(crate) fn self_choices(&self,options:&Value)->Result<BTreeMap<u32,BTreeMap<u32,[u32;2]>>>{
        let raw=options.get("self_select_choices").unwrap_or(&Value::Null);let parsed=match raw{Value::Null=>json!({}),Value::String(text)if text.is_empty()=>json!({}),Value::String(text)=>serde_json::from_str(text).map_err(|_|bad())?,value=>value.clone()};
        let mut result=BTreeMap::new();for(key,slots)in object(&parsed)?{let id=key.parse::<u32>().map_err(|_|bad())?;
            let cfg=self.shop["self_select"].get(key).ok_or_else(bad)?;if id.to_string()!=*key||number(cfg,"charge_id")?!=0{return Err(bad());}
            let mut choices=BTreeMap::new();for(key,pair)in object(slots)?{let slot=key.parse::<u32>().map_err(|_|bad())?;let pair:[u32;2]=serde_json::from_value(pair.clone()).map_err(|_|bad())?;
                if slot.to_string()!=*key||pair.iter().any(|n|*n==0)||!cfg["slots"][key].as_array().is_some_and(|rows|rows.contains(&json!(pair))){return Err(bad());}choices.insert(slot,pair);}
            result.insert(id,choices);
        }Ok(result)
    }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Proposal{pub(crate) route:Route,pub(crate) command:u16,pub(crate) values:Value,pub(crate) query:u16,pub(crate) query_values:Value,
    pub(crate) before:Value,pub(crate) expected:Value,pub(crate) awards:BTreeMap<u32,u64>,pub(crate) setup:bool,pub(crate) absolute_end:Option<u32>}
fn awards(rows:&[Value],bid:&str,count:&str)->Result<BTreeMap<u32,u64>>{
    let mut out=BTreeMap::<u32,u64>::new();for row in rows{let id=number(row,bid)?;let amount=number(row,count)?;
        if id==0||amount==0{return Err(bad());}let sum=out.entry(id).or_default();*sum=sum.checked_add(u64::from(amount)).ok_or_else(bad)?;}Ok(out)
}
fn status(value:&Value,key:&str,maximum:u32)->Result<u32>{let n=number(value,key)?;if n>maximum{return Err(bad());}Ok(n)}
#[allow(clippy::too_many_arguments)]
fn claim(route:Route,command:u16,values:Value,query:u16,query_values:Value,before:&Value,expected:Value,awards:BTreeMap<u32,u64>,absolute_end:Option<u32>)->Proposal{
    Proposal{route,command,values,query,query_values,before:before.clone(),expected,awards,setup:false,absolute_end}
}
pub(crate) fn generic_proposals(event:&Event,before:&Value)->Result<Vec<Proposal>>{
    if number(before,"bid")?!=event.bid{return Err(bad());}let finish=number(before,"finish")?;
    let special=event.bid==991036&&event.panel==117&&event.cli==15&&number(before,"cli_type")?==15;
    let map=rows(before,"aim_list","aim",0)?;let mut plans=Vec::new();
    for(id,row)in map{let value=status(&row,"status",if special{3}else{2})?;if value!=1||finish==0&&!special{continue;}
        let mut expected=before.clone();let target=expected["aim_list"].as_array_mut().ok_or_else(bad)?.iter_mut().find(|row|row["aim"]==id).ok_or_else(bad)?;target["status"]=json!(2);
        plans.push(claim(Route::Generic{bid:event.bid},16604,json!({"bid":event.bid,"aim":id,"arg":0}),16603,json!({"bid":event.bid}),before,expected,
            awards(array(&row,"item_list")?,"bid","num")?,None));
    }Ok(plans)
}
pub(crate) fn star_proposals(route:Route,before:&Value,now:u32)->Result<(Vec<Proposal>,Option<String>)>{
    if !matches!(route,Route::Starup|Route::FixedStarup|Route::Theme{..}){return Err(bad());}
    let expiry=if matches!(route,Route::Theme{..}){None}else{Some(number(before,"end_time")?)};
    if expiry.is_some_and(|end|end<=now){return Ok((vec![],None));}
    if route==Route::Starup{let selected=number(before,"choose_partner_bid")?;let locked=status(before,"islock",1)?;
        number(before,"choose_partner_star")?;if selected==0||locked==0{return Ok((vec![],Some("升星计划需先选择并锁定伙伴，未自动更改".into())));}}
    if route==Route::FixedStarup&&number(before,"partner_bid")?==0{return Err(bad());}
    if matches!(route,Route::Theme{..}){number(before,"partner_star")?;}
    let map=rows(before,"award_list","star",1)?;let mut out=Vec::new();
    for(star,row)in map{if status(&row,"free_state",2)?!=1{continue;}if star>255{return Err(bad());}
        let id=number(&row,"free_itemid")?;let amount=number(&row,"free_num")?;if id==0||amount==0{return Err(bad());}
        let(mut values,query_values,query,command)=match &route{Route::Starup=>(json!({"partner_star":star}),json!({}),29200,29204),Route::FixedStarup=>(json!({"partner_star":star}),json!({}),29211,29212),
            Route::Theme{group}=>(json!({"group_id":group,"star":star}),json!({"group_id":group}),30401,30402),_=>return Err(bad())};
        let mut expected=before.clone();expected["award_list"].as_array_mut().ok_or_else(bad)?.iter_mut().find(|row|row["star"]==star).ok_or_else(bad)?["free_state"]=json!(2);
        out.push(claim(route,command,std::mem::take(&mut values),query,query_values,before,expected,BTreeMap::from([(id,u64::from(amount))]),expiry));
    }Ok((out,None))
}
pub(crate) fn monday_proposals(before:&Value)->Result<Vec<Proposal>>{
    let remaining=number(before,"end_time")?;let rewards=array(before,"reward_list")?;
    if remaining>0&&rewards.len()!=3{return Err(bad());}let mut out=Vec::new();
    // 30117 does not carry a tier. Bind every allowed complete outcome to one
    // actual before page; settlement selects only the observed changed tiers.
    let ready=rewards.iter().enumerate().filter_map(|(index,row)|(row.get("state")==Some(&json!(1))).then_some(index)).collect::<Vec<_>>();
    for row in rewards{status(row,"state",2)?;array(row,"item_list")?;}
    if ready.is_empty(){return Ok(out);}let mut expected=before.clone();let mut total=BTreeMap::<u32,u64>::new();
    for index in ready{let row=&rewards[index];let reward=awards(array(row,"item_list")?,"item_id","item_num")?;
        if reward.is_empty(){return Err(bad());}for(id,amount)in reward{let sum=total.entry(id).or_default();*sum=sum.checked_add(amount).ok_or_else(bad)?;}
        expected["reward_list"][index]["state"]=json!(2);
    }
    out.push(claim(Route::Monday,30117,json!({}),30116,json!({}),before,expected,total,None));Ok(out)
}
pub(crate) fn stage_proposals(route:Route,before:&Value)->Result<Vec<Proposal>>{
    let(grouped,query,command)=match route{Route::Myth=>(true,29391,29392),Route::Honor=>(false,29398,29399),Route::Victory=>(false,29396,29397),_=>return Err(bad())};
    let gifts=if grouped{rows(before,"gift_list","gift_id",1)?}else{BTreeMap::from([(number(before,"gift_id")?,before.clone())])};
    let mut plans=Vec::new();for(id,gift)in gifts{if id>255{return Err(bad());}number(&gift,"charge_id")?;
        let map=rows(&gift,"reward_list","reward_id",1)?;let mut expected=before.clone();let mut total=BTreeMap::<u32,u64>::new();let mut ready=false;
        for(reward,row)in map{let state=status(&row,"state",2)?;let items=array(&row,"item_list")?;
            if state!=1{continue;}ready=true;let added=awards(items,"item_bid","item_num")?;if added.is_empty(){return Err(bad());}
            for(bid,amount)in added{let sum=total.entry(bid).or_default();*sum=sum.checked_add(amount).ok_or_else(bad)?;}
            let target=if grouped{expected["gift_list"].as_array_mut().ok_or_else(bad)?.iter_mut().find(|row|row["gift_id"]==id).ok_or_else(bad)?}else{&mut expected};
            target["reward_list"].as_array_mut().ok_or_else(bad)?.iter_mut().find(|row|row["reward_id"]==reward).ok_or_else(bad)?["state"]=json!(2);
        }
        if ready{plans.push(claim(route,command,if grouped{json!({"gift_id":id})}else{json!({})},query,json!({}),before,expected,total,None));}
    }Ok(plans)
}
pub(crate) fn diy_proposal(before:&Value)->Result<(Option<Proposal>,Option<String>)>{
    number(before,"end_time")?;let state=status(before,"state",2)?;let selected=number(before,"selected_id")?;
    let gifts=rows(before,"gift_list","gift_id",1)?;for row in gifts.values(){if number(row,"item_bid")?==0||number(row,"item_num")?==0{return Err(bad());}}
    if selected>255||selected>0&&!gifts.contains_key(&selected){return Err(bad());}if state!=1{return Ok((None,None));}
    if selected==0{return Ok((None,Some("已获得礼包仍需自选，未自动配置".into())));}
    let gift=gifts.get(&selected).ok_or_else(bad)?;let mut expected=before.clone();expected["state"]=json!(2);
    Ok((Some(claim(Route::Diy,29368,json!({}),29366,json!({}),before,expected,BTreeMap::from([(number(gift,"item_bid")?,u64::from(number(gift,"item_num")?))]),None)),None))
}
pub(crate) fn theme_gift_proposal(group:u8,before:&Value)->Result<Option<Proposal>>{
    if group==0{return Err(bad());}let gifts=rows(before,"gift_list","id",0)?;let mut expected=before.clone();let mut total=BTreeMap::<u32,u64>::new();let mut ready=false;
    for(id,row)in gifts{let price=number(&row,"price")?;let count=number(&row,"cnt")?;let limit=number(&row,"limit")?;
        if count>limit||id==0&&price!=0{return Err(bad());}if price>0||count==limit{continue;}ready=true;
        for(bid,amount)in awards(array(&row,"rewards")?,"item_id","num")?{let sum=total.entry(bid).or_default();*sum=sum.checked_add(amount).ok_or_else(bad)?;}
        expected["gift_list"].as_array_mut().ok_or_else(bad)?.iter_mut().find(|row|row["id"]==id).ok_or_else(bad)?["cnt"]=json!(count+1);
    }
    Ok(ready.then(||claim(Route::Theme{group},30417,json!({"group_id":group}),30416,json!({"group_id":group}),before,expected,total,None)))
}
impl Rules{
    pub(crate) fn self_select_proposals(&self,before:&Value,choices:&BTreeMap<u32,BTreeMap<u32,[u32;2]>>)->Result<(Vec<Proposal>,Vec<String>)>{
        number(before,"end_time")?;let mut plans=Vec::new();let mut notes=Vec::new();let gifts=array(before,"gift_list")?;
        if choices.keys().any(|id|*id==0||*id as usize>gifts.len()){return Err(bad());}
        for(index,gift)in gifts.iter().enumerate(){let id=u32::try_from(index+1).map_err(|_|bad())?;let key=id.to_string();let config=self.shop["self_select"].get(&key).ok_or_else(bad)?;
            let charge=number(gift,"charge_id")?;let count=number(gift,"buy_times")?;let limit=number(gift,"limit_buy")?;
            if number(config,"gift_id")?!=id||number(config,"charge_id")?!=charge||limit>number(config,"limit_buy")?||limit>255||count>limit{return Err(bad());}
            let slots=rows(gift,"slot_list","slot_id",1)?;for(slot,row)in &slots{let pair=json!([number(row,"item_id")?,number(row,"num")?]);
                if !config["slots"][slot.to_string()].as_array().is_some_and(|rows|rows.contains(&pair)){return Err(bad());}}
            if charge>0||count==limit{continue;}let mut needs_setup=false;
            if let Some(chosen)=choices.get(&id){for(slot,pair)in chosen{if slots.get(slot).is_some_and(|row|row["item_id"]==pair[0]&&row["num"]==pair[1]){continue;}
                needs_setup=true;let mut expected=before.clone();let target=&mut expected["gift_list"][index]["slot_list"];
                if let Some(row)=target.as_array_mut().ok_or_else(bad)?.iter_mut().find(|row|row["slot_id"]==*slot){row["item_id"]=json!(pair[0]);row["num"]=json!(pair[1]);}
                else{target.as_array_mut().ok_or_else(bad)?.push(json!({"slot_id":slot,"item_id":pair[0],"num":pair[1]}));}
                let mut plan=claim(Route::SelfSelect,29302,json!({"gift_id":id,"slot_id":slot,"item_id":pair[0],"num":pair[1]}),29301,json!({}),before,expected,BTreeMap::new(),None);plan.setup=true;plans.push(plan);
            }}
            if needs_setup{continue;}
            let required=object(&config["slots"] )?.keys().map(|key|key.parse::<u32>().map_err(|_|bad())).collect::<Result<BTreeSet<_>>>()?;
            if slots.keys().copied().collect::<BTreeSet<_>>()!=required{notes.push(format!("零元礼包{id}仍需自选，未自动选择"));continue;}
            let mut total=BTreeMap::<u32,u64>::new();for row in slots.values(){let sum=total.entry(number(row,"item_id")?).or_default();*sum=sum.checked_add(u64::from(number(row,"num")?)).ok_or_else(bad)?;}
            let mut expected=before.clone();expected["gift_list"][index]["buy_times"]=json!(count+1);
            plans.push(claim(Route::SelfSelect,29303,json!({"gift_id":id}),29301,json!({}),before,expected,total,None));
        }Ok((plans,notes))
    }
}
impl Proposal{
    pub(crate) fn same_before(&self,actual:&Value,elapsed:u32)->Result<()>{
        if let Some(tier)=self.route.manual_tier(){return tier.same_page(actual,&self.before);}
        let mut expected=self.before.clone();if self.route==Route::Monday{
            let old=number(&expected,"end_time")?;let now=number(actual,"end_time")?;if now>old||old-now>elapsed.saturating_add(3){return Err(bad());}expected["end_time"]=json!(now);
        }if actual!=&expected{return Err("原活动完整页面在领取前变化".into());}Ok(())
    }
    pub(crate) fn verify_ack(&self,codec:&Codec,packet:&Packet)->Result<bool>{
        if packet.command!=self.command{return Err(bad());}let value=crate::economic_resources::complete_native_packet(codec,packet).map_err(|error|error.to_string())?;
        if let Some(tier)=self.route.manual_tier(){return tier.verify_ack_payload(&self.before,value);}
        if self.command==29302&&number(value,"gift_id")?!=number(&self.values,"gift_id")?{return Err(bad());}
        let verdict=number(value,if self.command==29333{"flag"}else{"code"})?;if verdict>1{return Err(bad());}Ok(verdict==1)
    }
    pub(crate) fn verify_after(&self,after:&Value,elapsed:u32)->Result<()>{
        if let Some(tier)=self.route.manual_tier(){return tier.verify_after(&self.before,after);}
        if self.route==Route::Starup&&self.setup{return crate::activity_entries::setup_after(self,after);}
        let mut expected=self.expected.clone();
        if matches!(self.route,Route::Monday|Route::BattlePass){let old=number(&self.before,"end_time")?;let next=number(after,"end_time")?;
            if next>old||old-next>elapsed.saturating_add(3){return Err(bad());}expected["end_time"]=json!(next);}
        if after!=&expected||after==&self.before{return Err("领奖后的完整状态不等于原计划的独立交付结果".into());}Ok(())
    }
    /// Multi-reward commands choose their actual observed subset. All unrelated
    /// fields and previously claimed rows remain exact; no missing credit is
    /// replaced by the whole advertised reward list.
    pub(crate) fn settled_awards(&self,after:&Value,elapsed:u32)->Result<BTreeMap<u32,u64>>{
        let mut expected=self.before.clone();let mut result=BTreeMap::<u32,u64>::new();let mut changed=false;
        let mut add=|items:BTreeMap<u32,u64>|->Result<()>{for(bid,amount)in items{let total=result.entry(bid).or_default();*total=total.checked_add(amount).ok_or_else(bad)?;}Ok(())};
        match self.route{
            Route::Monday=>{let old=array(&self.before,"reward_list")?;let new=array(after,"reward_list")?;if old.len()!=new.len(){return Err(bad());}
                for(index,(before,after))in old.iter().zip(new).enumerate(){let was=status(before,"state",2)?;let now=status(after,"state",2)?;
                    if was==1&&now==2{changed=true;expected["reward_list"][index]["state"]=json!(2);add(awards(array(before,"item_list")?,"item_id","item_num")?)?;}
                    else if was!=now{return Err(bad());}}
                let old_end=number(&self.before,"end_time")?;let new_end=number(after,"end_time")?;if new_end>old_end||old_end-new_end>elapsed.saturating_add(3){return Err(bad());}expected["end_time"]=json!(new_end);
            },
            Route::Myth|Route::Honor|Route::Victory=>{
                let grouped=self.route==Route::Myth;let id=if grouped{number(&self.values,"gift_id")?}else{number(&self.before,"gift_id")?};
                let before=if grouped{array(&self.before,"gift_list")?.iter().find(|row|row["gift_id"]==id).ok_or_else(bad)?}else{&self.before};
                let after=if grouped{array(after,"gift_list")?.iter().find(|row|row["gift_id"]==id).ok_or_else(bad)?}else{after};
                let before_rows=rows(before,"reward_list","reward_id",1)?;let after_rows=rows(after,"reward_list","reward_id",1)?;if before_rows.len()!=after_rows.len(){return Err(bad());}
                for(reward,row)in before_rows{let current=after_rows.get(&reward).ok_or_else(bad)?;let was=status(&row,"state",2)?;let now=status(current,"state",2)?;
                    if was==1&&now==2{changed=true;let target=if grouped{expected["gift_list"].as_array_mut().ok_or_else(bad)?.iter_mut().find(|row|row["gift_id"]==id).ok_or_else(bad)?}else{&mut expected};
                        target["reward_list"].as_array_mut().ok_or_else(bad)?.iter_mut().find(|row|row["reward_id"]==reward).ok_or_else(bad)?["state"]=json!(2);add(awards(array(&row,"item_list")?,"item_bid","item_num")?)?;
                    }else if was!=now{return Err(bad());}}
            },
            Route::Theme{..}if self.command==30417=>{
                let before=rows(&self.before,"gift_list","id",0)?;let actual=rows(after,"gift_list","id",0)?;if before.len()!=actual.len(){return Err(bad());}
                for(id,row)in before{let next=actual.get(&id).ok_or_else(bad)?;let prior=number(&row,"cnt")?;let count=number(next,"cnt")?;
                    if count==prior{continue;}if number(&row,"price")?!=0||prior>=number(&row,"limit")?||count!=prior+1{return Err(bad());}
                    changed=true;expected["gift_list"].as_array_mut().ok_or_else(bad)?.iter_mut().find(|row|row["id"]==id).ok_or_else(bad)?["cnt"]=json!(count);add(awards(array(&row,"rewards")?,"item_id","num")?)?;
                }
            },
            _=>{self.verify_after(after,elapsed)?;return Ok(self.awards.clone());},
        }
        if !changed||after!=&expected{return Err("活动奖励实际交付子集或原页面其它字段未确认".into());}Ok(result)
    }
}
// Festival and Battlepass plans are owned by their existing native producers.

#[path="festivalclaim_target.rs"]
mod target;
pub(crate) use target::ClaimTarget;
pub use target::CanonicalClaim;
#[path="festivalclaim_delivery.rs"]
mod delivery;
pub(crate) use delivery::Inventory;
#[cfg(test)]
#[path="festivalclaim_domain_tests.rs"]
mod tests;
