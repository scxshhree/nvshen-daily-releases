//! Source-bound original PVP one-fight delegation. Never writes user settings.
use serde_json::{json,Value};
#[derive(Clone)]
pub(crate) struct Selection {original:crate::settings::festivalclaim::Original,key:&'static str,raw:Value,effective:Value}
impl Selection {
 pub(crate) fn capture(original:crate::settings::festivalclaim::Original,key:&'static str,raw:&Value)->Result<Self,String>{original.current()?;let options=crate::free_rewards::PvpOptions::from_saved(&original.tasks()["pvp"])?;if !options.writes()||!options.keys().contains(&key){return Err("原PVP总览未授权此分类出战".into());}let mut effective=match key{
  "arena"=>json!({"times":1,"target_fights":1,"max_fights":1,"max_buy":0,"daily_only":false,"daily_five":false,"is_auto":true,"pick":"weakest","dry_run":false}),
  "elitematch"=>json!({"times":1,"dry_run":false,"buy":false}),
  "ladder"=>json!({"times":1,"dry_run":false}),
  "guildwar"=>json!({"guildwar":{"fight":true,"claim_box":false,"max_fight":1,"difficulty":1,"wait_seconds":180,"dry_run":false}}),
  _=>return Err("原PVP分类未知".into())};let child_key=if key=="ladder"{"crossladder"}else{key};if &original.tasks()[child_key]!=raw{return Err("PVP子项原设置不符".into());}
  let evidence=json!({"entry":"pvp","mode":key,"savedPvp":original.tasks()["pvp"],"savedChild":raw,"originalSource":original.evidence(),"grantsWire":false});
  if key=="guildwar"{effective["guildwar"]["__pvpDelegation"]=evidence;}else{effective["__pvpDelegation"]=evidence;}let out=Self{original,key,raw:raw.clone(),effective};out.current()?;Ok(out)}
 pub(crate) fn current(&self)->Result<(),String>{self.original.current()?;let options=crate::free_rewards::PvpOptions::from_saved(&self.original.tasks()["pvp"])?;if !options.writes()||!options.keys().contains(&self.key){return Err("原PVP分类授权已变化".into());}Ok(())}
 pub(crate) fn effective(&self)->&Value{&self.effective}
 pub(crate) fn evidence(&self)->Value{json!({"entry":"pvp","mode":self.key,"savedPvp":self.original.tasks()["pvp"],"savedChild":self.raw,"effective":self.effective,"originalSource":self.original.evidence(),"grantsWire":false})}
}
