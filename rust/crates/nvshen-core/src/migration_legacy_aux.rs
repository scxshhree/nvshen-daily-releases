//! Preserve legacy ledger statistics and audit evidence; none grants send authority.
use rusqlite::{Connection,types::ValueRef};
type Result<T>=std::result::Result<T,String>;
fn bad()->String{"原钻石账本的统计或核查记录结构无效，原记录保留".into()}
const LIMIT:usize=100_000;
const TABLES:&[(&str,&[(&str,&str,bool,u32)])]=&[
    ("dispatch_rewards",&[("identity","TEXT",true,1),("order_key","TEXT",true,2),("day","INTEGER",true,0),("diamonds","INTEGER",false,0),("state","TEXT",true,0)]),
    ("resolution_audit",&[("entry_id","TEXT",false,1),("identity","TEXT",true,0),("original_state","TEXT",true,0),("resolution","TEXT",true,0),("reserved","INTEGER",true,0),("evidence","TEXT",true,0),("created","INTEGER",true,0)]),
    ("blocked_send_reconciliation",&[("entry_id","TEXT",false,1),("audit_file","TEXT",true,0),("reason","TEXT",true,0)]),
    ("local_guard_reconciliations",&[("entry_id","TEXT",false,1),("original","TEXT",true,0),("evidence","TEXT",true,0),("created","INTEGER",true,0)]),
    ("operation_settlement_audit",&[("entry_id","TEXT",false,1),("original","TEXT",true,0),("evidence","TEXT",true,0)]),
    ("dispatch_debit_proofs_v1",&[("entry_id","TEXT",false,1),("binding","TEXT",true,0),("evidence","TEXT",false,0)]),
];
fn digest(value:&str)->bool{value.len()==64&&value.bytes().all(|c|c.is_ascii_hexdigit())}
fn entry_id(value:&str)->bool{value.len()==32&&value.bytes().all(|c|c.is_ascii_hexdigit())}
pub(super) fn validate(db:&Connection)->Result<()>{
    for &(table,fields) in TABLES{
        let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",[table],|r|r.get(0)).map_err(|_|bad())?;
        if !exists{continue;}
        let mut statement=db.prepare(&format!("PRAGMA table_info({table})")).map_err(|_|bad())?;
        let actual=statement.query_map([],|r|Ok((r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,bool>(3)?,r.get::<_,Option<String>>(4)?,r.get::<_,u32>(5)?))).map_err(|_|bad())?.collect::<rusqlite::Result<Vec<_>>>().map_err(|_|bad())?;
        if actual.len()!=fields.len()||actual.iter().zip(fields).any(|(a,e)|a.0!=e.0||!a.1.eq_ignore_ascii_case(e.1)||a.2!=e.2||a.3.is_some()||a.4!=e.3){return Err(bad());}
        let mut query=db.prepare(&format!("SELECT * FROM {table} ORDER BY rowid")).map_err(|_|bad())?;
        let mut rows=query.query([]).map_err(|_|bad())?;let mut count=0;
        while let Some(row)=rows.next().map_err(|_|bad())?{
            count+=1;if count>LIMIT{return Err(bad());}
            for (index,field) in fields.iter().enumerate(){
                match row.get_ref(index).map_err(|_|bad())?{
                    ValueRef::Text(raw) if field.1=="TEXT"=>{let value=std::str::from_utf8(raw).map_err(|_|bad())?;if value.is_empty()||value.len()>4*1024*1024{return Err(bad());}
                        if ["identity","order_key","binding"].contains(&field.0)&&!digest(value){return Err(bad());}
                        if field.0=="entry_id"{if !entry_id(value){return Err(bad());}
                            let linked:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM entries WHERE id=?)",[value],|r|r.get(0)).map_err(|_|bad())?;if !linked{return Err(bad());}
                        }
                        // A legacy original snapshot is evidence only. Keep its exact text.
                        if field.0=="original"&&!serde_json::from_str::<serde_json::Value>(value).map_err(|_|bad())?.is_array(){return Err(bad());}
                    },
                    ValueRef::Integer(value) if field.1=="INTEGER"=>{if value<0||field.0=="created"&&value==0{return Err(bad());}},
                    ValueRef::Null if table=="dispatch_rewards"&&field.0=="diamonds"=>{},
                    ValueRef::Null if table=="dispatch_debit_proofs_v1"&&field.0=="evidence"=>{},
                    _=>return Err(bad()),
                }
            }
            if table=="dispatch_rewards"{let state:String=row.get(4).map_err(|_|bad())?;if !matches!(state.as_str(),"assigned"|"pending"|"confirmed"){return Err(bad());}}
            if table=="resolution_audit"{
                let id:String=row.get(0).map_err(|_|bad())?;let identity:String=row.get(1).map_err(|_|bad())?;let original:String=row.get(2).map_err(|_|bad())?;
                let resolution:String=row.get(3).map_err(|_|bad())?;let reserved:i64=row.get(4).map_err(|_|bad())?;
                let entry:(String,i64)=db.query_row("SELECT identity,reserved FROM entries WHERE id=?",[id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(|_|bad())?;
                if original!="pending"||!matches!(resolution.as_str(),"accounted"|"confirmed-no-debit"|"confirmed"|"cancelled")||entry!=(identity,reserved){return Err(bad());}
            }
            if table=="dispatch_debit_proofs_v1"{
                let id:String=row.get(0).map_err(|_|bad())?;
                let binding:String=row.get(1).map_err(|_|bad())?;
                let raw:Option<String>=row.get(2).map_err(|_|bad())?;
                let (category,reserved,spent,income,state):(String,i64,Option<i64>,i64,String)=db.query_row(
                    "SELECT category,reserved,spent,income,state FROM entries WHERE id=?",[&id],
                    |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).map_err(|_|bad())?;
                if category!="dispatch"||reserved!=30||income!=0{return Err(bad());}
                match (state.as_str(),spent,raw) {
                    ("pending",None,None)=>{},
                    (state @ ("confirmed"|"cancelled"),spent,Some(raw))=>{
                        let proof:serde_json::Value=serde_json::from_str(&raw).map_err(|_|bad())?;
                        if proof["binding"]!=binding||proof["receiptId"]!=id{return Err(bad());}
                        if state=="confirmed" {
                            if spent!=Some(30)||proof["kind"]!="dispatch-original-native-debit-v1"
                                ||proof["receiptConfirmed"]!=false||proof["grantsReplay"]!=false||!proof["native"].is_object(){return Err(bad());}
                        } else if spent.is_some_and(|value|value!=0)||proof["kind"]!="dispatch-original-unsent-debit-v1"
                            ||proof["terminal"].as_str().is_none_or(str::is_empty){return Err(bad());}
                    }
                    _=>return Err(bad()),
                }
            }
        }
    }Ok(())
}
