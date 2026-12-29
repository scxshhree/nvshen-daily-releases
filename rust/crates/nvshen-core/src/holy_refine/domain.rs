use serde::{Deserialize,Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub(crate) type Attributes=BTreeMap<u8,(u32,u32)>;
pub(crate) type Result<T>=std::result::Result<T,String>;
pub(crate) fn bad()->String{"戰體洗練身份、属性或原记录无效，未继续".into()}
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct State{pub count:u32,pub saved:Attributes,pub pending:Attributes}
pub(crate) fn uint(value:&Value,key:&str)->Result<u32>{value[key].as_u64().and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)}
pub(crate) fn state(value:&Value)->Result<State>{
 let mut out=State{count:0,saved:BTreeMap::new(),pending:BTreeMap::new()};
 let rows=value["holy_eqm_attr"].as_array().ok_or_else(bad)?;
 for row in rows{if row.as_object().is_none_or(|r|r.len()!=3){return Err(bad());}
  let pos=uint(row,"pos")?;let ident=uint(row,"attr_id")?;let number=uint(row,"attr_val")?;
  if ident==0||number==0{return Err(bad());}
  let dest=match pos{1|2=>&mut out.saved,101|102=>&mut out.pending,_=>return Err(bad())};
  if dest.insert((pos%100) as u8,(ident,number)).is_some(){return Err(bad());}
 }
 let mut count=None;
 for row in value["extra"].as_array().ok_or_else(bad)?{if uint(row,"extra_k")?==10{if count.replace(uint(row,"extra_v")?).is_some(){return Err(bad());}}}
 out.count=count.unwrap_or(0);
 if !matches!(out.saved.keys().copied().collect::<Vec<_>>().as_slice(),[1]|[1,2])||!out.pending.is_empty()&&out.pending.keys().ne(out.saved.keys()){return Err(bad());}
 Ok(out)
}
#[derive(Clone,Debug,Deserialize,Serialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Input{pub desired:Vec<u32>,pub limit:u16,pub diamonds:u32,pub unlimited:bool}
impl Default for Input{fn default()->Self{Self{desired:vec![],limit:36,diamonds:0,unlimited:false}}}
impl Input{pub(crate) fn validate(&self)->Result<()>{if !(1..=500).contains(&self.limit)||self.diamonds>1_000_000||self.desired.is_empty()||self.desired.len()>2||self.desired.contains(&0){return Err("请选择一到两条目标属性和有效的洗練次数、钻石上限".into());}Ok(())}}
#[derive(Clone,Debug,Deserialize,Serialize)]
pub(crate) struct ItemRule{pub slots:u8,pub group:u32,pub cost:Vec<(u32,u32)>,pub name:String}
#[derive(Deserialize,Serialize)]
pub(crate) struct Rules{pub schema:u8,pub items:BTreeMap<u32,ItemRule>,pub maximums:BTreeMap<u32,BTreeMap<u32,u32>>,pub lock_gold:BTreeMap<u8,u32>,pub names:BTreeMap<u32,String>}
impl Rules{
 pub(crate) fn bundled()->Result<Self>{let value:Self=serde_json::from_str(include_str!("../../../../data/holy-refine-rules.json")).map_err(|_|bad())?;
  if value.schema!=1||value.items.is_empty()||value.maximums.is_empty()||value.lock_gold!=BTreeMap::from([(0,0),(1,50),(2,200)]){return Err(bad());}Ok(value)
 }
 pub(crate) fn item<'a>(&'a self,item:&Value)->Result<(&'a ItemRule,State,&'a BTreeMap<u32,u32>)>{
  if uint(item,"id")?==0{return Err(bad());}let info=self.items.get(&uint(item,"base_id")?).ok_or_else(bad)?;let state=state(item)?;
  if info.slots!=state.saved.len() as u8||!matches!(info.slots,1|2){return Err(bad());}Ok((info,state,self.maximums.get(&info.group).ok_or_else(bad)?))
 }
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) enum Decision{Done,Save,Roll(Vec<u8>)}
fn matched(attrs:&Attributes,desired:&[u32])->Vec<u8>{let mut left=desired.to_vec();let mut positions=Vec::new();for(pos,(id,_))in attrs{if let Some(index)=left.iter().position(|v|v==id){left.remove(index);positions.push(*pos);}}positions}
pub(crate) fn decide(state:&State,input:&Input,maximums:&BTreeMap<u32,u32>)->Result<Decision>{
 input.validate()?;if input.desired.len()>state.saved.len()||input.desired.iter().any(|id|maximums.get(id).is_none_or(|v|*v==0)){return Err(bad());}
 let old=matched(&state.saved,&input.desired);let new=matched(&state.pending,&input.desired);
 let full=|positions:&Vec<u8>,attrs:&Attributes|positions.len()==input.desired.len()&&positions.iter().all(|pos|maximums.get(&attrs[pos].0)==Some(&attrs[pos].1));
 if full(&old,&state.saved){return Ok(Decision::Done);}
 let mut remaining=new.iter().map(|p|state.pending[p].0).collect::<Vec<_>>();let preserves=old.iter().all(|p|{if let Some(i)=remaining.iter().position(|n|*n==state.saved[p].0){remaining.remove(i);true}else{false}});
 if new.len()>old.len()&&preserves||full(&new,&state.pending){return Ok(Decision::Save);}
 Ok(Decision::Roll(if old.len()==input.desired.len()&&state.count<36{vec![]}else{old}))
}
