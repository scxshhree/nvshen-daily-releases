//! A later server day retires a free daily quota, not the result of its last use.
use super::*;

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Frame {command:u16,sequence:u64,body:Vec<u8>,data:Value}
impl Frame {
    fn capture(p:&Packet)->Result<Self,Error>{
        let data=crate::economic_resources::complete_native_packet(
            Codec::bundled().map_err(|_|Error::Proof)?,p).map_err(|_|Error::Proof)?;
        Ok(Self{command:p.command,sequence:p.sequence,body:p.body.to_vec(),data:data.clone()})
    }
    fn validate(&self)->Result<(),Error>{
        let packet=Packet{command:self.command,sequence:self.sequence,body:self.body.clone().into(),
            data:Some(self.data.clone()),tail:Vec::new().into()};
        if self.sequence==0 || Self::capture(&packet)?!=*self {return Err(Error::Proof);}
        Ok(())
    }
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Reset {role:Frame,idle:Frame,quests:Frame,clock:Frame}
impl Reset {
    pub(super) fn check(&self,rid:u32,server:&str,day:i64,quest:u32)->Result<(),Error>{
        for frame in [&self.role,&self.idle,&self.quests,&self.clock] {frame.validate()?;}
        if [self.role.command,self.idle.command,self.quests.command,self.clock.command]!=[10301,20030,10400,1199]
            || !(self.role.sequence<self.idle.sequence && self.idle.sequence<self.quests.sequence
                && self.quests.sequence<self.clock.sequence)
            || self.role.data["rid"]!=rid || self.role.data["srv_id"]!=server
            || self.idle.data["is_in_combat"]!=0 {return Err(Error::Proof);}
        check_reset(&self.quests.data,self.clock.data["time"].as_i64().ok_or(Error::Proof)?,day,quest)
    }
}
pub(super) fn check_reset(quests:&Value,time:i64,day:i64,id:u32)->Result<(),Error>{
    if crate::spending::server_day(time).map_err(|_|Error::Proof)?<=day {return Err(Error::Proof);}
    let mut rows=quests["quest_list"].as_array().ok_or(Error::Proof)?.iter().filter(|q|q["id"]==id);
    let task=rows.next().ok_or(Error::Proof)?;
    let target=match id {90003|90005=>3,90018=>1,_=>return Err(Error::Proof)};
    let [p]=task["progress"].as_array().ok_or(Error::Proof)?.as_slice() else{return Err(Error::Proof)};
    if rows.next().is_some() || task["finish"]!=0 || p["target_val"]!=target || p["finish"]!=0 || p["value"]!=0 {
        return Err(Error::Proof);
    }
    Ok(())
}
impl Journal {
    pub(crate) fn daily_reset_needed(&self,day:i64)->Result<bool,Error>{
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(false);}
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        for (table,field) in [("arena_attempts235_v1","record_json"),("endless2_attempts_v1","record_json"),
                              ("recruit_draw_attempts_v1","before_json")] {
            if !Journal::exists(&db,table)? {continue;}
            let predicate=if field=="record_json" {
                "json_extract(record_json,'$.state') IN ('wire_entered','ack') AND json_extract(record_json,'$.before.day')<?2 AND json_type(record_json,'$.daily_reset') IS NULL"
            }else{"state='wire_entered' AND day<?2 AND debit_id IS NULL AND terminal_json IS NULL"};
            let sql=format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE identity=?1 AND {predicate})");
            if db.query_row(&sql,params![self.identity,day],|r|r.get::<_,bool>(0)).map_err(|_|Error::Storage)? {return Ok(true);}
        }
        Ok(false)
    }
    pub(crate) fn record_daily_reset(&self,packets:&[Packet;4],day:i64)->Result<usize,Error>{
        let [role,idle,quests,clock]=packets;
        let proof=Reset{role:Frame::capture(role)?,idle:Frame::capture(idle)?,
            quests:Frame::capture(quests)?,clock:Frame::capture(clock)?};
        if crate::spending::server_day(proof.clock.data["time"].as_i64().ok_or(Error::Proof)?).ok()!=Some(day)
            || proof.idle.data["is_in_combat"]!=0 {return Ok(0);}
        self.database(|db|{
            let arena=arena235::record_daily_reset(db,self,day,&proof)?;
            let endless=endless2::record_daily_reset(db,self,day,&proof)?;
            let recruit=recruit::record_daily_reset(db,self,day,packets)?;
            Ok(arena+endless+recruit)
        })
    }
}
