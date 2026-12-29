//! Current normal/king series; only24906 closes the complete match.
use super::*;
use std::collections::VecDeque;
use tokio::time::Instant;
use std::time::Duration;
pub(crate) struct Battle{kind:u32,pub(crate) floor:u64,pub(crate) target:String,own:String,own_id:u32,own_server:String,target_identity:Option<(u32,String)>,pub(crate) teams:u8,pub(crate) round:u32,pub(crate) last_skill:Option<u32>,
    initialized:bool,pending_ready:Option<u16>,skills:BTreeSet<(u8,u32)>,tokens:BTreeSet<(u16,u64)>,pub(crate) controls:VecDeque<(u16,Value,u64)>,
    pub(crate) end:Instant,pub(crate) progress:Instant,pub(crate) settlement:Option<Packet>,pub(crate) probed:BTreeSet<(u8,u32)>,resume:bool,speed_sent:bool,allow_direct:bool}
impl Battle{
    pub(crate) fn challenge(plan:&Plan,role:&Role,kind:u32,floor:u64,at:Instant)->Result<Self>{let Plan::Challenge{target,..}=plan else{return Err(bad());};
        let mut out=Self::new(role.name.clone(),target["name"].as_str().ok_or_else(bad)?.into(),kind,floor,at,false)?;
        out.own_id=role.rid;out.own_server=role.server_id.clone();out.target_identity=Some((n(target,"rid")?,target["srv_id"].as_str().ok_or_else(bad)?.into()));Ok(out)}
    pub(crate) fn resumed(plan:&Plan,role:&Role,kind:u32,packet:&Packet,at:Instant)->Result<Self>{let Plan::Resume{target,status_floor,resume_sequence,..}=plan else{return Err(bad());};
        if packet.command!=20013||packet.sequence!=*resume_sequence||packet.sequence<=*status_floor{return Err(bad());}
        let mut out=Self::new(role.name.clone(),target["name"].as_str().ok_or_else(bad)?.into(),kind,*status_floor,at,true)?;out.own_id=role.rid;out.own_server=role.server_id.clone();out.target_identity=Some((n(target,"rid")?,target["srv_id"].as_str().ok_or_else(bad)?.into()));out.observe(Codec::bundled().map_err(|_|bad())?,packet,at)?;Ok(out)}
    fn new(own:String,target:String,kind:u32,floor:u64,at:Instant,resume:bool)->Result<Self>{if own.is_empty()||target.is_empty(){return Err(bad());}
        Ok(Self{kind,floor,target,own,own_id:0,own_server:String::new(),target_identity:None,teams:0,round:0,last_skill:None,initialized:false,pending_ready:None,skills:BTreeSet::new(),tokens:BTreeSet::new(),controls:VecDeque::new(),end:at+Duration::from_secs(90),progress:at,settlement:None,probed:BTreeSet::new(),resume,speed_sent:resume,allow_direct:false})}
    pub(crate) fn live(&self,at:Instant)->Result<()>{if self.settlement.is_none()&&(at>=self.end||at>=self.progress+Duration::from_secs(20)){return Err("序列段位当前整场战斗窗口已结束，原尝试待核实".into());}Ok(())}
    pub(crate) fn observe(&mut self,codec:&Codec,packet:&Packet,at:Instant)->Result<()>{
        if packet.sequence<=self.floor{return Err(bad());}let value=native(codec,packet)?;
        if self.settlement.is_some(){return if matches!(packet.command,24906|20027|20020|20013|20002|20004|20006){Err(bad())}else{Ok(())};}
        if matches!(packet.command,20001|20028){if self.pending_ready!=Some(packet.command)||n(value,"code")?!=1{return Err(bad());}self.pending_ready=None;self.progress=at;return Ok(());}
        if packet.command==24906{if n(value,"result")?>2||n(value,"combat_type")?!=combat(self.kind)||value["target_role_name"]!=self.target||self.pending_ready.is_some()||at>=self.end||self.teams==0&&!self.allow_direct||n(value,"win_count")?.checked_add(n(value,"lose_count")?).is_none_or(|sum|sum!=u32::from(self.teams)){return Err(bad());}self.settlement=Some(packet.clone());return Ok(());}
        if !matches!(packet.command,20027|20020|20013|20002|20004|20006|10957){return Ok(());}
        if at>=self.end{return Err(bad());}
        if packet.command==10957{self.controls.push_back((10958,json!({"combat_msg":format!("[fight_type:{}]",combat(self.kind))}),packet.sequence));return Ok(());}
        if n(value,"combat_type")?!=combat(self.kind){return Err(bad());}
        let control=match packet.command{
            20027|20020|20013=>{
                if value["actor_role_name"]!=self.own||value["target_role_name"]!=self.target||self.teams>=if self.kind==2{3}else{1}{return Err(bad());}
                // Only a fresh current initialization or the one explicit
                // continuation probe may reset initialization for this team.
                if self.initialized&&!self.resume{return Err(bad());}
                let objects=list(value,"objects")?;let has=|rid:u32,server:&str|objects.iter().any(|o|o["owner_id"]==rid&&o["owner_srv_id"]==server);
                if !has(self.own_id,&self.own_server)||self.target_identity.as_ref().is_some_and(|(rid,srv)|!has(*rid,srv)){return Err(bad());}
                self.initialized=true;self.round=if packet.command==20013{n(value,"action_count")?}else{0};
                if self.round>MAX_ACTIONS{return Err(bad());}self.resume=false;
                let cmd=if packet.command==20013{20028}else{20001};self.pending_ready=Some(cmd);Some(cmd)
            },
            20002=>{let round=n(value,"action_count")?;if !self.initialized||self.pending_ready.is_some()||round<=self.round||round>MAX_ACTIONS+1{return Err(bad());}self.round=round;
                if !self.speed_sent{self.speed_sent=true;self.controls.push_back((20022,json!({"speed":3}),packet.sequence));}Some(20019)},
            20004=>{if !self.initialized||self.pending_ready.is_some()||n(value,"action_count")?!=self.round||self.round==0||self.round>MAX_ACTIONS||!self.skills.insert((self.teams,self.round)){return Err(bad());}self.last_skill=Some(self.round);Some(20005)},
            20006=>{if !self.initialized||self.pending_ready.is_some()||!(1..=2).contains(&n(value,"result")?)||value["target_role_name"]!=self.target||self.teams>=if self.kind==2{3}else{1}{return Err(bad());}
                self.teams+=1;self.initialized=false;self.round=0;self.last_skill=None;self.speed_sent=false;None},_=>None};
        self.progress=at;if let Some(cmd)=control{if !self.tokens.insert((cmd,packet.sequence)){return Err(bad());}self.controls.push_back((cmd,json!({}),packet.sequence));}Ok(())
    }
    pub(crate) fn begin_probe(&mut self)->Result<u32>{let round=self.last_skill.ok_or_else(bad)?;if !self.probed.insert((self.teams,round)){return Err(bad());}Ok(round)}
    pub(crate) fn resume_probe(&mut self,codec:&Codec,packets:&[Packet],round:u32,at:Instant)->Result<()>{
        let status=packets.iter().filter(|p|p.command==20060).collect::<Vec<_>>();if status.len()!=1||native(codec,status[0])?!=&json!({"combat_type":combat(self.kind),"type":1}){return Err(bad());}
        let frames=packets.iter().filter(|p|p.command==20013).collect::<Vec<_>>();
        if frames.len()>1{return Err(bad());}
        if let Some(frame)=frames.first(){let v=native(codec,frame)?;if v["actor_role_name"]!=self.own||v["target_role_name"]!=self.target||n(v,"action_count")?!=round{return Err(bad());}self.resume=true;self.observe(codec,frame,at)?;}
        else{let next=packets.iter().filter(|p|p.command==20002).collect::<Vec<_>>();if next.is_empty(){self.progress=at;}else{for p in next{self.observe(codec,p,at)?;}}}
        Ok(())
    }
}
pub(crate) fn verify_transcript(codec:&Codec,role:&Role,kind:u32,plan:&Plan,resume:Option<&Packet>,ack:Option<&Packet>,history:&[Packet],reads:&[Read],controls:&[Control])->Result<()>{
let at=Instant::now();
    let(mut battle,floor)=if matches!(plan,Plan::Resume{..}){let p=resume.ok_or_else(bad)?;(Battle::resumed(plan,role,kind,p,at)?,p.sequence)}else{let ack=ack.ok_or_else(bad)?;(Battle::challenge(plan,role,kind,ack.sequence,at)?,ack.sequence)};
    for read in reads{if read.command!=20060||read.body!=codec.encode(20060,&json!({"combat_type":combat(kind)})).map_err(|_|bad())?||read.floor<floor||read.through<=read.floor||crate::usegift::outbound(codec,read.command,&read.wire,&read.body).is_err(){return Err(bad());}
        let window=history.iter().filter(|p|read.floor<p.sequence&&p.sequence<=read.through).collect::<Vec<_>>();if window.last().is_none_or(|p|p.sequence!=read.through)||window.iter().filter(|p|p.command==20060).count()!=1{return Err(bad());}
    }
    let mut tokens=BTreeSet::new();
    for control in controls{if !tokens.insert((control.command,control.token))||control.token>control.floor||crate::usegift::outbound(codec,control.command,&control.wire,&control.body).is_err(){return Err(bad());}
        let source=history.iter().chain(resume).find(|p|p.sequence==control.token).ok_or_else(bad)?;
        let values=if control.command==20022{if source.command!=20002{return Err(bad());}json!({"speed":3})}else if control.command==10958{if source.command!=10957{return Err(bad());}json!({"combat_msg":format!("[fight_type:{}]",combat(kind))})}else{let expected=match source.command{20027|20020=>20001,20013=>20028,20002=>20019,20004=>20005,_=>return Err(bad())};if expected!=control.command{return Err(bad());}json!({})};
        if control.body!=codec.encode(control.command,&values).map_err(|_|bad())?{return Err(bad());}
    }
    for p in history.iter().filter(|p|p.sequence>floor){
        if p.command==20013{let read=reads.iter().find(|r|r.command==20060&&r.floor<p.sequence&&p.sequence<=r.through).ok_or_else(bad)?;
            let status=history.iter().find(|s|s.command==20060&&read.floor<s.sequence&&s.sequence<=read.through).ok_or_else(bad)?;if native(codec,status)?!=&json!({"combat_type":combat(kind),"type":1}){return Err(bad());}
            let round=battle.begin_probe()?;if n(native(codec,p)?,"action_count")?!=round{return Err(bad());}battle.resume=true;
        }
        battle.observe(codec,p,at)?;
    }
    for p in history.iter().chain(resume).filter(|p|p.sequence>floor||resume.is_some_and(|r|r.sequence==p.sequence)){
        if let Some(command)=match p.command{20027|20020=>Some(20001),20013=>Some(20028),20002=>Some(20019),20004=>Some(20005),_=>None}{
            if !tokens.contains(&(command,p.sequence)){return Err(bad());}
        }
    }
    if battle.settlement.is_none(){return Err(bad());}Ok(())
}


pub(crate) fn match_settled(codec:&Codec,before:&Snapshot,after:&Snapshot,history:&[Packet],reads:&[Read])->Result<Value>{if before.role!=after.role||before.kind!=after.kind||after.now<before.now||before.matched["is_match"]!=0||!enemies(&before.matched)?.is_empty()||after.matched["is_match"]!=0||enemies(&after.matched)?.len()!=1||n(&before.info,"day_combat_count")?.checked_sub(1)!=Some(n(&after.matched,"day_combat_count")?)||before.team!=after.team||after.idle["is_in_combat"]!=0{return Err(bad());}cycle(&before.info,&after.info,1)?;let delivery=resources::prove_unchanged(codec,before,after,history,reads)?;Ok(json!({"matched":after.matched,"before":before,"after":after,"delivery":delivery,"matchingVerified":true,"grantsReplay":false}))}
pub(crate) fn settled(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,ack:Option<&Packet>,history:&[Packet],reads:&[Read])->Result<Value>{if matches!(plan,Plan::Match{..}){return match_settled(codec,before,after,history,reads);}let target=plan.target().ok_or_else(bad)?;if before.role!=after.role||before.kind!=after.kind||after.now<before.now||crate::spending::server_day(i64::from(before.now)).ok()!=crate::spending::server_day(i64::from(after.now)).ok()||before.team!=after.team||after.idle["is_in_combat"]!=0{return Err(bad());}cycle(&before.info,&after.info,0)?;if let Some(ack)=ack{if ack.command!=24903||n(native(codec,ack)?,"code")?!=1{return Err(bad());}}
 let results=history.iter().filter(|p|p.command==24906).collect::<Vec<_>>();if results.len()!=1{return Err(bad());}let result=native(codec,results[0])?;if n(result,"combat_type")?!=combat(before.kind)||n(result,"result")?>2||result["target_role_name"]!=target["name"]||after.info["lev"]!=result["new_elite_lev"]||after.info["score"]!=result["end_score"]{return Err(bad());}let mut rewards=BTreeMap::<u32,u64>::new();for row in list(result,"awards")?{let bid=n(row,"item_id")?;let amount=u64::from(n(row,"item_num")?);if bid==0||amount==0{return Err(bad());}let sum=rewards.entry(bid).or_default();*sum=sum.checked_add(amount).ok_or_else(bad)?;}let delivery=resources::prove(codec,before,after,rewards,history,reads)?;Ok(json!({"settlement":result,"before":before,"after":after,"delivery":delivery,"result":result["result"],"battleVerified":true,"grantsReplay":false}))}

pub(crate) fn rejected(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,ack:&Packet,history:&[Packet],reads:&[Read])->Result<Value>{if !matches!(plan,Plan::Challenge{..})||ack.command!=24903||n(native(codec,ack)?,"code")?!=0||before.role!=after.role||before.info!=after.info||before.team!=after.team||before.matched!=after.matched||history.iter().any(|p|matches!(p.command,20027|20020|20013|20002|20004|20006|24906)){return Err(bad());}let delivery=resources::prove_unchanged(codec,before,after,history,reads)?;Ok(json!({"explicitRejected":true,"before":before,"after":after,"delivery":delivery,"grantsReplay":false}))}
