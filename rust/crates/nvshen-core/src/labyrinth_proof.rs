use super::*;
use crate::{codec::Codec,transport::Packet};
fn one<'a>(history:&'a[Packet],command:u16,floor:u64)->Result<&'a Packet>{let matches=history.iter().filter(|packet|packet.command==command&&packet.sequence>floor).collect::<Vec<_>>();if matches.len()!=1{return Err(bad());}Ok(matches[0])}
pub(crate) fn control_body(codec:&Codec,command:u16)->Result<Vec<u8>>{let value=match command{10958=>json!({"combat_msg":"[fight_type:6]"}),20001|20028|20019|20005=>json!({}),_=>return Err(bad())};codec.encode(command,&value).map_err(|_|bad())}
pub(crate) fn control_valid(codec:&Codec,before:&Snapshot,control:&Control,packet:&Packet)->Result<()>{let value=native(codec,packet)?;if packet.sequence<=before.cursor||control.trigger!=packet.sequence||control.floor<packet.sequence||control.through!=control.floor{return Err(bad());}let expected=match packet.command{10957=>10958,20013=>20028,20027|20020=>20001,20002=>20019,20004=>20005,_=>return Err(bad())};if packet.command!=10957&&value["combat_type"]!=6||control.command!=expected||control.body!=control_body(codec,expected)?{return Err(bad());}crate::usegift::outbound(codec,control.command,&control.wire,&control.body)?;
    if [20013,20020,20027].contains(&packet.command){let selected=before.team.fighter()?.ok_or_else(bad)?;if selected!=before.team.current||!rows(value,"objects")?.iter().any(|row|row["group"]==1&&row["owner_id"]==before.role["rid"]&&row["owner_srv_id"]==before.role["srv_id"]&&row["object_id"]==selected){return Err(bad());}}Ok(())}
pub(crate) fn delivered(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,ack:&Packet,history:&[Packet],controls:&[Control])->Result<Value>{
    if after.time<before.time||before.role["rid"]!=after.role["rid"]||before.role["srv_id"]!=after.role["srv_id"]||before.role["name"]!=after.role["name"]||!plan.original_time(i64::from(before.time)){return Err(bad());}
    let pushed=plan.result_push(ack.command);
    let mut cursor=before.cursor;for packet in history{if cursor.checked_add(1)!=Some(packet.sequence){return Err(bad());}cursor=packet.sequence;native(codec,packet)?;}if cursor!=after.cursor||(!pushed&&ack.command!=plan.command())||ack.sequence<=before.cursor||history.iter().filter(|packet|packet.command==ack.command).count()!=1||!history.iter().any(|packet|packet.sequence==ack.sequence&&packet.body==ack.body){return Err(bad());}
    let reply=native(codec,ack)?;
    let accepted=if pushed && plan.phase==Phase::DialogueDetail {
        let room=before.rooms.find(plan.room)?;
        if history.iter().any(|p|p.command==plan.command()) || room.status!=2
            || room.event!=plan.event || reply["evt_id"]!=plan.event
            || before.rooms!=after.rooms || before.team.current!=after.team.current
            || before.team.heroes!=after.team.heroes || before.team.raw["combat_num"]!=after.team.raw["combat_num"] {
            return Err(bad());
        }
        Rules::bundled()?.npc_free(plan.event,uint(reply,"id")?)?;
        true
    } else if pushed && plan.phase==Phase::QuestionDetail {
        // A resumed preview may contain only the question. Never infer an answer.
        let room=before.rooms.find(plan.room)?;
        if history.iter().any(|packet|packet.command==plan.command())
            || room.status!=2 || room.event!=plan.event || before.rooms!=after.rooms
            || before.team.current!=after.team.current || before.team.heroes!=after.team.heroes
            // Reopening an unanswered question may clear the combat counter.
            || (before.team.raw["combat_num"]!=after.team.raw["combat_num"] && !(before.team.raw["combat_num"]==1
                && after.team.raw["combat_num"]==0 && reply["ret"]==0 && reply["sel_val"]==0
                && reply["ret_items"].as_array().is_some_and(|items|items.is_empty())
                && before.idle["is_in_combat"]==0 && after.idle["is_in_combat"]==0))
            || uint(reply,"bid")?==0
            || reply["ret"].as_u64().unwrap_or(0)!=0 || reply["sel_val"].as_u64().unwrap_or(0)!=0 {
            return Err(bad());
        }
        true
    } else if pushed {
        // A stand-alone result does not identify its room. A matching native
        // room update and a later independently read completed room are both
        // required, along with the selected fist and exact resource delta below.
        if history.iter().any(|packet|packet.command==plan.command()) {return Err(bad());}
        let changed=one(history,20603,before.cursor)?;
        let room=before.rooms.find(plan.room)?;
        let changes=RoomList::parse(native(codec,changed)?.clone(),false)?;
        let updated=changes.find(plan.room)?;
        if room.status!=2 || updated.event!=plan.event || updated.status!=3
            || after.rooms.find(plan.room)?.status!=3 || changed.sequence>=ack.sequence {
            return Err(bad());
        }
        true
    } else {
        let code=uint(reply,"code")?;
        if code>2||plan.command()!=20620&&code>1{return Err(bad());}
        code>0
    };
    let mut awards=plan.awards.clone();let mut costs=plan.costs.clone();let mut detail=None;let mut room_complete=false;let mut fight=false;let mut loss=false;let mut stop_loss=false;
    if !pushed&&plan.command()==20620&&(reply["room_id"]!=plan.room||reply["action"]!=plan.body["action"]){return Err(bad());}
    if plan.phase==Phase::MerchantBuy&&(!accepted||reply["id"]!=plan.body["id"]||!plan.original_time(i64::from(after.time))){return Err(bad());}
    if !accepted{if before.base!=after.base||before.rooms!=after.rooms||before.team!=after.team||before.chests!=after.chests||before.shop!=after.shop||before.buffs!=after.buffs||before.skills!=after.skills||before.idle!=after.idle{return Err(bad());}awards.clear();costs.clear();}
    else{match plan.phase{
        Phase::SelectTeam=>{if !before.team.heroes.is_empty(){return Err(bad());}let selected=plan.body["plist"].as_array().ok_or_else(bad)?.iter().map(|row|uint(row,"id")).collect::<Result<BTreeSet<_>>>()?;if selected.is_empty()||selected!=after.team.heroes.keys().copied().collect(){return Err(bad());}
            if after.base.start!=before.base.start||after.base.end!=before.base.end{if !after.base.open(i64::from(after.time))||after.base.all||after.base.pass!=before.base.pass||Rules::bundled()?.floor(u32::from(after.base.floor)).is_none(){return Err(bad());}}
            else{before.base.same_cycle(&after.base,i64::from(after.time))?;}for id in selected{let selected=rows(&before.roster,"partners")?.iter().find(|hero|hero["partner_id"]==id).ok_or_else(bad)?;let actual=after.team.heroes.get(&id).ok_or_else(bad)?;if selected["bid"]!=actual["bid"]||selected["lev"]!=actual["lev"]||selected["star"]!=actual["star"]||actual["now_hp"]==0{return Err(bad());}}},
        Phase::SelectHero=>{before.base.same_floor(&after.base,i64::from(after.time))?;if reply["id"]!=plan.body["id"]||after.team.current!=uint(&plan.body,"id")?||before.rooms!=after.rooms{return Err(bad());}before.team.same_members(&after.team,false)?;},
        Phase::RoundChest=>{if before.base!=after.base||before.rooms!=after.rooms||before.team!=after.team{return Err(bad());}before.chests.claimed(&after.chests,uint(&plan.body,"id")? as u8)?;},
        Phase::MerchantBuy=>{if reply["id"]!=plan.body["id"]||before.base!=after.base||before.rooms!=after.rooms||before.team!=after.team||before.chests!=after.chests{return Err(bad());}before.shop.bought(&after.shop,uint(&plan.body,"id")?)?;},
        Phase::Portal=>{
            before.base.same_cycle(&after.base,i64::from(after.time))?;
            let room=before.rooms.find(plan.room)?;
            if !room.portal()||room.status!=3||after.base.floor!=before.base.floor+1
                ||Rules::bundled()?.floor(u32::from(after.base.floor)).is_none(){return Err(bad());}
            before.team.same_members(&after.team,false)?;
            // 20606 is the floor summary, including rewards already credited
            // in individual rooms. It normally precedes the 20620 reply.
            let mut summaries=history.iter().filter(|packet|packet.command==20606);
            if let Some(packet)=summaries.next(){
                reward_items(&native(codec,packet)?["items_list"])?;
                if summaries.next().is_some(){return Err(bad());}
            }
            awards=Rules::bundled()?.floor_awards(u32::from(before.base.floor))?;
        },
        phase=>{before.base.same_floor(&after.base,i64::from(after.time))?;let room=before.rooms.find(plan.room)?;let found=after.rooms.find(plan.room)?;if room.event!=plan.event{return Err(bad());}
            if before.rooms.values.iter().filter(|room|room.id!=plan.room).any(|old|after.rooms.find(old.id).is_err()){return Err(bad());}
            match phase{
                Phase::OpenRoom=>{if room.status!=1||reply["room_id"]!=room.id||![2,3].contains(&found.status){return Err(bad());}if found.status==3{Rules::bundled()?.event(found.event)?;room_complete=true;awards=reward_pairs(&Rules::bundled()?.event(found.event)?["items"])?;}},
                Phase::DialogueDetail|Phase::QuestionDetail|Phase::ShopBrowse=>{let command=plan.needs_detail().ok_or_else(bad)?;let packet=one(history,command,before.cursor)?;let kind=match phase{Phase::DialogueDetail=>DetailKind::Dialogue,Phase::QuestionDetail=>DetailKind::Question,_=>DetailKind::Shop};let value=Detail{kind,raw:native(codec,packet)?.clone(),room:plan.room,floor:before.base.floor,event:plan.event,sequence:packet.sequence,body:packet.body.to_vec()};value.current(&before.base,room)?;
                    if phase==Phase::ShopBrowse&&found.status==3{room.completed(found,&before.base,&after.base)?;room_complete=true;}else if found!=room||before.base!=after.base{return Err(bad());}detail=Some(value);},
                Phase::QuestionAnswer=>{let original=plan.detail.as_ref().ok_or_else(bad)?;original.current(&before.base,room)?;let packet=one(history,20623,before.cursor)?;let question=native(codec,packet)?;let choice=uint(&plan.body["ext_list"][0],"val")?;if question["sel_val"]!=choice||![1,2].contains(&uint(question,"ret")?)||question["max"]!=original.raw["max"]||uint(question,"bid")?>0&&uint(question,"num")?!=uint(&original.raw,"num")?+1{return Err(bad());}
                    awards=reward_items(&question["ret_items"])?;if question["bid"]==0{room.completed(found,&before.base,&after.base)?;room_complete=true;}else{if found!=room{return Err(bad());}let value=Detail{kind:DetailKind::Question,raw:question.clone(),room:plan.room,floor:before.base.floor,event:plan.event,sequence:packet.sequence,body:packet.body.to_vec()};value.current(&after.base,found)?;detail=Some(value);}},
                Phase::Fight=>{let settled=one(history,20006,ack.sequence)?;let value=native(codec,settled)?;if value["combat_type"]!=6||![1,2].contains(&uint(value,"result")?)||uint(value,"room_id")?!=0&&value["room_id"]!=plan.room||before.idle["is_in_combat"]!=0||after.idle["is_in_combat"]!=0{return Err(bad());}
                    let mut pending=BTreeMap::new();let mut used=BTreeSet::new();for packet in history.iter().filter(|packet|packet.sequence>ack.sequence&&packet.sequence<settled.sequence){let value=native(codec,packet)?;if [20001,20028].contains(&packet.command){let floor=pending.remove(&packet.command).ok_or_else(bad)?;if packet.sequence<=floor||value["code"]!=1{return Err(bad());}}
                        if [10957,20013,20020,20027,20002,20004].contains(&packet.command){let matches=controls.iter().filter(|control|control.trigger==packet.sequence).collect::<Vec<_>>();if matches.len()!=1{return Err(bad());}let control=matches[0];control_valid(codec,before,control,packet)?;if !used.insert(control.trigger){return Err(bad());}if [20001,20028].contains(&control.command)&&pending.insert(control.command,control.floor).is_some(){return Err(bad());}}}
                    if !pending.is_empty()||controls.iter().any(|control|control.trigger>0&&!used.contains(&control.trigger)){return Err(bad());}before.team.same_members(&after.team,true)?;loss=value["result"]==2;awards=reward_items(&value["item_rewards"])?;
                    if loss{if found!=room||after.base!=before.base{return Err(bad());}}else{room.completed(found,&before.base,&after.base)?;room_complete=true;fight=true;}},
                Phase::Guess|Phase::ItemChest|Phase::DialogueChoice|Phase::FreeEvent=>{room.completed(found,&before.base,&after.base)?;room_complete=true;if let Some(command)=plan.needs_detail(){let packet=one(history,command,before.cursor)?;let result=native(codec,packet)?;awards=reward_items(&result["items"])?;if phase==Phase::Guess{if result["sel_val"]!=plan.body["ext_list"][0]["val"]||uint(result,"ret")?>2||![1,2,3].contains(&uint(result,"ret_val")?){return Err(bad());}for bid in costs.keys() { stop_loss |= after.money(*bid)? < before.money(*bid)?; }}}
                    if phase==Phase::DialogueChoice{let original=plan.detail.as_ref().ok_or_else(bad)?;original.current(&before.base,room)?;let selected=Rules::bundled()?.npc_free(plan.event,uint(&original.raw,"id")?)?.ok_or_else(bad)?;if plan.body["ext_list"]!=json!([{"type":1,"val":selected}]){return Err(bad());}}},
                _=>return Err(bad()),
            }
            if phase!=Phase::Fight{let event=if phase==Phase::OpenRoom{found.event}else{room.event};before.team.same_members(&after.team,[1,4,20].contains(&Rules::bundled()?.kind(event)?))?;if before.team.current!=after.team.current{return Err(bad());}}
        },
    }}
    if !plan.is_battle()&&controls.iter().any(|control|control.trigger>0){return Err(bad());}
    if accepted && room_complete && plan.phase==Phase::FreeEvent && costs.is_empty()
        && awards.is_empty() && Rules::bundled()?.kind(plan.event)?==10 {
        awards=super::resources::chest_items(codec,before,after,history)?;
    }
    let resources=super::resources::resources(codec,before,after,history,&costs,&awards)?;
    Ok(json!({"accepted":accepted,"roomCompleted":room_complete,"fightWon":fight,"actualLoss":loss,"stopAfterLoss":loss||stop_loss,"phase":plan.phase,"detail":detail,"resources":resources,"before":before,"after":after,"grantsReplay":false}))
}
