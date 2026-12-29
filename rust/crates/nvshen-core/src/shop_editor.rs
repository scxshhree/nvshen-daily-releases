//! Local editing of existing shop strings. A draft is neither a quote nor an order.
use crate::{blackshop,inventory,shop_purchase};
use serde::{Deserialize,Serialize};
use serde_json::json;

type Result<T>=std::result::Result<T,String>;
fn invalid()->String{"商品草稿的类型、编号或数量无效，原清单未修改".into()}

#[derive(Clone,Copy,Deserialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub enum Field {BlackshopItems,ExchangeItems,ExchangeKeep}
#[derive(Clone,Copy,Deserialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub enum Operation {Inspect,Put,Remove}
#[derive(Clone,Copy,Debug,Deserialize,Serialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub enum Kind {Shelf,Evt}
#[derive(Deserialize)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub struct EditQuery {
    pub field:Field,pub text:String,pub op:Operation,pub kind:Option<Kind>,
    pub owner:Option<u32>,pub id:Option<u32>,pub amount:Option<String>,
}
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct EditView {pub text:String,pub rows:Vec<Row>}
#[derive(Debug,Serialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub struct Row {pub kind:&'static str,pub owner:u32,pub id:u32,pub name:String,pub amount:String}
#[derive(Debug,Serialize)]
pub struct Choice {pub id:u32,pub name:String}
#[derive(Clone,Copy,PartialEq,Eq)]
enum Key{Item(u32),Offer(Kind,u32,u32)}
impl Key{
    fn format(self,n:u64)->String{match self{
        Self::Item(id)=>format!("{id}:{n}"),
        Self::Offer(Kind::Shelf,o,id)=>format!("{o}:{id}*{n}"),
        Self::Offer(Kind::Evt,o,id)=>format!("evt:{o}:{id}*{n}"),
    }}
    fn view(self,n:u64)->Row{
        let(kind,owner,id,name)=match self{
            Self::Item(id)=>("item",0,id,inventory::item_name(id)),
            Self::Offer(Kind::Shelf,o,id)=>("shelf",o,id,format!("货架 {o} · {id}")),
            Self::Offer(Kind::Evt,o,id)=>("evt",o,id,format!("活动 {o} · {id}")),
        };
        Row{kind,owner,id,name,amount:n.to_string()}
    }
}
fn parse(field:Field,text:&str)->Result<Vec<(Key,u64)>>{
    if text.len()>4*4096{return Err(invalid());}
    match field {
        Field::BlackshopItems=>Ok(blackshop::parse_cart(text)?.into_iter().map(|(k,v)|(Key::Item(k),u64::from(v))).collect()),
        Field::ExchangeKeep=>Ok(shop_purchase::ordered_keep(text)?.into_iter().map(|(k,v)|(Key::Item(k),v)).collect()),
        Field::ExchangeItems=>{
            let options=shop_purchase::Options::for_task("exchange",Some(&json!({"items":text})))?;
            options.cart.into_iter().map(|(k,o,id,v)|{
                let kind=match k.as_str(){"shelf"=>Kind::Shelf,"evt"=>Kind::Evt,_=>return Err(invalid())};
                Ok((Key::Offer(kind,o,id),u64::from(v)))
            }).collect()
        }
    }
}
pub fn edit(query:EditQuery)->Result<EditView>{
    let mut entries=parse(query.field,&query.text)?;
    let mut text=query.text;
    if query.op==Operation::Inspect {
        if query.kind.is_some()||query.owner.is_some()||query.id.is_some()||query.amount.is_some(){return Err(invalid());}
    }else{
        let id=query.id.filter(|n|*n>0).ok_or_else(invalid)?;
        let key=match (query.field,query.kind,query.owner) {
            (Field::ExchangeItems,Some(kind),Some(owner)) if owner>0=>Key::Offer(kind,owner,id),
            (Field::BlackshopItems|Field::ExchangeKeep,None,None)=>Key::Item(id),
            _=>return Err(invalid()),
        };
        let index=entries.iter().position(|(k,_)|*k==key);
        if query.op==Operation::Remove{
            if query.amount.is_some(){return Err(invalid());}
            entries.remove(index.ok_or_else(||"待移除的条目不在当前草稿".to_owned())?);
        }else{
            let raw=query.amount.as_deref().filter(|s|!s.is_empty()&&s.len()<=20&&s.bytes().all(|b|b.is_ascii_digit())).ok_or_else(invalid)?;
            let n=raw.parse::<u64>().map_err(|_|invalid())?;
            match (query.field,index) {
                (Field::ExchangeItems,Some(i))=>{entries.remove(i);entries.push((key,n));}
                (_,Some(i))=>entries[i].1=n,
                (_,None)=>entries.push((key,n)),
            }
        }
        text=entries.iter().map(|(key,n)|key.format(*n)).collect::<Vec<_>>().join(",");
        entries=parse(query.field,&text)?;
    }
    Ok(EditView{text,rows:entries.into_iter().map(|(k,n)|k.view(n)).collect()})
}
pub fn items(keyword:&str)->Result<Vec<Choice>>{
    if keyword.len()>512||keyword.chars().any(char::is_control){return Err("道具搜索条件无效".into());}
    let q=keyword.trim();
    if !q.is_empty() && q.bytes().all(|b|b.is_ascii_digit()){
        let id=q.parse::<u32>().ok().filter(|id|*id>0).ok_or_else(||"道具编号无效".to_owned())?;
        return Ok(vec![Choice{id,name:inventory::item_name(id)}]);
    }
    let q=q.to_lowercase();
    let mut rows:Vec<_>=inventory::names().iter().filter(|(_,name)|q.is_empty()||name.to_lowercase().contains(&q)).collect();
    rows.sort_unstable_by(|(a,x),(b,y)|x.cmp(y).then(a.cmp(b)));
    Ok(rows.into_iter().take(100).map(|(id,name)|Choice{id:*id,name:name.clone()}).collect())
}

#[cfg(test)]
mod tests{
    use super::*;
    use serde_json::Value;
    fn q(field:Field,text:&str,op:Operation)->EditQuery{EditQuery{field,text:text.into(),op,kind:None,owner:None,id:None,amount:None}}
    fn put(field:Field,text:&str,offer:Option<(Kind,u32)>,id:u32,n:&str)->Result<EditView>{
        let mut q=q(field,text,Operation::Put);q.kind=offer.map(|x|x.0);q.owner=offer.map(|x|x.1);q.id=Some(id);q.amount=Some(n.into());edit(q)
    }
    #[test]
    fn shop119_original_spelling_upsert_order_and_full_width_currency_amounts(){
        let cart=" 007x02， 3 ";
        let v=edit(q(Field::BlackshopItems,cart,Operation::Inspect)).unwrap();
        assert_eq!(v.text,cart);assert_eq!(v.rows[0],Row{kind:"item",owner:0,id:7,name:inventory::item_name(7),amount:"2".into()});
        assert_eq!(put(Field::BlackshopItems,cart,None,7,"4").unwrap().text,"7:4,3:1");
        let keep=" 9:01，3:18446744073709551615,2:0 ";
        let v=edit(q(Field::ExchangeKeep,keep,Operation::Inspect)).unwrap();
        assert_eq!(v.text,keep);assert_eq!(v.rows.iter().map(|r|r.id).collect::<Vec<_>>(),[9,3,2]);
        assert_eq!(v.rows[1].amount,"18446744073709551615");
        assert_eq!(put(Field::ExchangeKeep,keep,None,9,"0").unwrap().text,"9:0,3:18446744073709551615,2:0");
        assert_eq!(put(Field::ExchangeKeep,"",None,4,"18446744073709551615").unwrap().text,"4:18446744073709551615");
        let plan=" 04:01；event:4:1@3,2:1x2 ";
        let v=edit(q(Field::ExchangeItems,plan,Operation::Inspect)).unwrap();
        assert_eq!(v.text,plan);assert_eq!((v.rows[0].kind,v.rows[1].kind),("shelf","evt"));
        assert_eq!(put(Field::ExchangeItems,plan,Some((Kind::Shelf,4)),1,"1").unwrap().text,"evt:4:1*3,2:1*2,4:1*1");
        let mut remove=q(Field::ExchangeItems,plan,Operation::Remove);
        remove.kind=Some(Kind::Evt);remove.owner=Some(4);remove.id=Some(1);
        assert_eq!(edit(remove).unwrap().text,"4:1*1,2:1*2");
    }
    #[test]
    fn shop119_rejects_invalid_input_without_forgiving_an_old_plan_or_increasing_caps(){
        for (field,text) in [(Field::BlackshopItems,"7:1,7:2"),(Field::BlackshopItems,"7:100,8"),
            (Field::BlackshopItems,"7:0"),(Field::ExchangeKeep,"2:1,2:9"),(Field::ExchangeKeep,"0:0"),
            (Field::ExchangeKeep,"7:18446744073709551616"),(Field::ExchangeItems,"evt:3:9,a:3:9"),
            (Field::ExchangeItems,"1:7"),(Field::ExchangeItems,"4:7*51")]{
            assert!(edit(q(field,text,Operation::Inspect)).is_err(),"{text}");
            assert!(put(field,text,None,9,"1").is_err());
        }
        let thirty=(1..=30).map(|id|format!("{id}:1")).collect::<Vec<_>>().join(",");
        assert!(put(Field::BlackshopItems,&thirty,None,31,"1").is_err());
        let forty=(1..=40).map(|id|format!("4:{id}")).collect::<Vec<_>>().join(",");
        assert!(put(Field::ExchangeItems,&forty,Some((Kind::Shelf,4)),41,"1").is_err());
        let two_hundred="4:1*50,4:2*50,4:3*50,4:4*50";
        assert!(put(Field::ExchangeItems,two_hundred,Some((Kind::Shelf,4)),5,"1").is_err());
        assert!(put(Field::BlackshopItems,"",Some((Kind::Evt,1)),2,"1").is_err());
        assert!(put(Field::ExchangeItems,"",None,1,"1").is_err());
        assert!(put(Field::ExchangeKeep,"",None,1,"-1").is_err());
        let mut inspect=q(Field::ExchangeItems,"",Operation::Inspect);inspect.owner=Some(7);
        assert!(edit(inspect).is_err());
        assert!(serde_json::from_value::<EditQuery>(json!({"field":"exchangeKeep","text":"","op":"put","id":1,"amount":7})).is_err());
        assert!(serde_json::from_value::<EditQuery>(json!({"field":"exchangeKeep","text":"","op":"inspect","path":"foreign"})).is_err());
    }
    #[test]
    fn shop119_bounded_search_exact_unknown_numeric_and_unambiguous_saved_labels(){
        let hit=items("派遣情報").unwrap();assert!(hit.iter().any(|v|v.id==7&&v.name=="派遣情報"));
        let hit=items("4294967295").unwrap();assert_eq!(hit.len(),1);
        assert_eq!(hit[0].id,u32::MAX);assert!(hit[0].name.contains("4294967295"));
        assert!(items("4294967296").is_err()&&items("0").is_err());assert_eq!(items("").unwrap().len(),100);
        assert!(items(&"x".repeat(513)).is_err()&&items("a\nb").is_err());
        let row=&edit(q(Field::ExchangeItems,"92:3",Operation::Inspect)).unwrap().rows[0];
        assert_eq!(row.name,"货架 92 · 3");assert_ne!(row.name,inventory::item_name(3));
    }
    #[cfg(windows)]
    #[test]
    fn shop119_round_trip_native_store_only_edits_requested_values_and_reopens_original_options(){
        use crate::settings::Store;
        use std::fs;
        let tmp=tempfile::tempdir().unwrap();let legacy=tmp.path().join("legacy");fs::create_dir(&legacy).unwrap();
        let path=tmp.path().join("settings.protected");let store=Store::new(path.clone());
        let params=json!({"blackshop":{"items":"7x2","auto_coin":false,"allow_diamonds":false,"future":{"zero":0}},
            "exchange":{"items":"4:3*2,evt:4:3*1","keep":"9:1,3:0","types":[2,9],"expected_items":{"4:3":7},"allow_diamond":false,"opaque":false}});
        let original=serde_json::to_vec(&params).unwrap();fs::write(legacy.join("task_params.json"),&original).unwrap();
        let first=store.import_folder(None,&legacy).unwrap();
        let b=put(Field::BlackshopItems,"7x2",None,7,"5").unwrap();
        let second=store.save_task(first.revision.as_deref(),"blackshop",json!({"items":b.text})).unwrap();
        let e=put(Field::ExchangeKeep,"9:1,3:0",None,3,"9007199254740993").unwrap();
        store.save_task(second.revision.as_deref(),"exchange",json!({"keep":e.text})).unwrap();
        let reopened_store=Store::new(path);let reopened=reopened_store.snapshot().unwrap();
        let stored=reopened_store.backup_files(reopened.revision.as_deref()).unwrap();
        let raw:Value=serde_json::from_slice(&stored["task_params.json"]).unwrap();
        let mut expect_raw=params.clone();expect_raw["blackshop"]["items"]=json!("7:5");
        expect_raw["exchange"]["keep"]=json!("9:1,3:9007199254740993");
        assert_eq!(raw,expect_raw);
        assert!(raw["blackshop"].get("auto_refresh").is_none()&&raw["exchange"].get("max_items").is_none());
        let b=&raw["blackshop"];let e=&raw["exchange"];
        assert_eq!(b["future"]["zero"],0);assert_eq!(e["opaque"],false);assert_eq!(e["expected_items"],params["exchange"]["expected_items"]);
        assert_eq!(e["types"],params["exchange"]["types"]);assert_eq!(e["items"],params["exchange"]["items"]);
        let newb=blackshop::Options::parse(Some(b)).unwrap();let baseline=blackshop::Options::parse(Some(&params["blackshop"])).unwrap();
        let mut expected=baseline.editable();expected["items"]=Value::String("7:5".into());
        assert_eq!(newb.editable(),expected);
        let newe=shop_purchase::Options::for_task("exchange",Some(e)).unwrap();
        let olde=shop_purchase::Options::for_task("exchange",Some(&params["exchange"])).unwrap();
        assert_eq!(newe.cart,olde.cart);assert_eq!(newe.expected,olde.expected);assert_eq!(newe.shops,olde.shops);
        assert_eq!(newe.keep[&3],9007199254740993);assert_eq!(newe.keep[&9],1);
        assert!(!newe.allow_diamonds && newe.dry);assert_eq!(fs::read(legacy.join("task_params.json")).unwrap(),original);
        assert!(!legacy.join("diamond_spending.sqlite3").exists());
    }
}
