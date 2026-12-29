use super::*;

#[derive(Debug,Default,Serialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub struct DispatchSummary {
    pub today_reward:i64, pub reward:i64, pub orders:i64, pub expected:i64,
    pub assigned:i64, pub uncertain:i64, pub spent:i64, pub accounted:i64, pub pending:i64,
}

pub fn dispatch_summary(path:&Path,account:&Summary,at:i64)->Result<Option<DispatchSummary>> {
    let role=account.primary_role.as_ref().filter(|_|account.enabled).ok_or("托管账号未启用或未绑定角色")?;
    let owner=identity(&account.account,account.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
    let day=server_day(at).map_err(|e|e.to_string())?;
    with_ledger(path,|db|{
        let mut stats=DispatchSummary::default();
        if table_schema(db,"dispatch_rewards","PRAGMA table_info(dispatch_rewards)",&[
            ("identity","TEXT",1,1),("order_key","TEXT",1,2),("day","INTEGER",1,0),("diamonds","INTEGER",0,0),("state","TEXT",1,0),
        ])? {
            let mut statement=db.prepare("SELECT day,diamonds,state FROM dispatch_rewards WHERE identity=?").map_err(|_|unavailable())?;
            let rewards=statement.query_map([&owner],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,Option<i64>>(1)?,r.get::<_,String>(2)?))).map_err(|_|unavailable())?;
            for (i,row) in rewards.enumerate() {
                let (when,amount,state)=row.map_err(|_|unavailable())?;
                if i>=MAX_ROWS||!(18518..=47482).contains(&when)||amount.is_some_and(|n|n<0){return Err(unavailable());}
                if amount.is_none()||state=="pending"{stats.uncertain+=1;}
                let amount=amount.unwrap_or(0);
                match state.as_str(){
                    "confirmed"=>{stats.orders+=1;add(&mut stats.reward,amount)?;add(&mut stats.expected,amount)?;if when==day{add(&mut stats.today_reward,amount)?;}}
                    "assigned"=>{stats.assigned+=1;add(&mut stats.expected,amount)?;}
                    "pending"=>{}
                    _=>return Err(unavailable()),
                }
            }
        }
        if schema(db)?{
            let mut statement=db.prepare("SELECT spent,state FROM entries WHERE identity=? AND category='dispatch'").map_err(|_|unavailable())?;
            let expenses=statement.query_map([&owner],|r|Ok((r.get::<_,Option<i64>>(0)?,r.get::<_,String>(1)?))).map_err(|_|unavailable())?;
            for (i,row) in expenses.enumerate(){
                let (amount,state)=row.map_err(|_|unavailable())?;
                if i>=MAX_ROWS||amount.is_some_and(|n|n<0){return Err(unavailable());}
                match state.as_str(){
                    "confirmed"=>add(&mut stats.spent,amount.ok_or_else(unavailable)?)?,
                    "accounted"=>add(&mut stats.accounted,amount.ok_or_else(unavailable)?)?,
                    "pending"=>stats.pending+=1,
                    "cancelled"=>{},
                    _=>return Err(unavailable()),
                }
            }
        }
        Ok(stats)
    })
}
