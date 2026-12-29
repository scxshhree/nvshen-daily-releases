//! Data of a real selected native activity action. A target grants no wire authority.
use super::*;
use sha2::{Digest,Sha256};
#[derive(Clone,Debug,PartialEq,Eq)]
pub(crate) struct ClaimTarget{schema:u8,stage:Stage,proposal:Proposal,selected_at:u32,native:NativePage,boundary:NativePage,choices:Option<NativePage>}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct CanonicalClaim{schema:u8,route:Route,command:u16,values:Value,period:Value,setup:bool}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct NativePage{sequence:u64,command:u16,body:Vec<u8>,data:Value}
impl NativePage{
    fn capture(packet:&Packet)->Result<Self>{crate::economic_resources::complete_native_packet(Codec::bundled().map_err(|_|bad())?,packet).map_err(|error|error.to_string())?;
        Ok(Self{sequence:packet.sequence,command:packet.command,body:packet.body.to_vec(),data:packet.data.clone().ok_or_else(bad)?})}
    fn packet(&self)->Result<Packet>{let packet=Packet{sequence:self.sequence,command:self.command,body:self.body.clone().into(),data:Some(self.data.clone()),tail:Vec::new().into()};
        crate::economic_resources::complete_native_packet(Codec::bundled().map_err(|_|bad())?,&packet).map_err(|error|error.to_string())?;Ok(packet)}
}
impl ClaimTarget{
    pub(crate) fn capture(stage:&Stage,proposal:&Proposal,packet:&Packet,boundary:&Packet)->Result<Self>{
        let boundary=NativePage::capture(boundary)?;if boundary.command!=1199{return Err(bad());}let selected_at=number(&boundary.data,"time")?;
        let value=Self{schema:1,stage:stage.clone(),proposal:proposal.clone(),selected_at,native:NativePage::capture(packet)?,boundary,choices:None};value.validate()?;Ok(value)
    }
    pub(crate) fn capture_starup(stage:&Stage,proposal:&Proposal,packet:&Packet,boundary:&Packet,choices:Option<&Packet>)->Result<Self>{let boundary=NativePage::capture(boundary)?;let selected_at=number(&boundary.data,"time")?;let value=Self{schema:1,stage:stage.clone(),proposal:proposal.clone(),selected_at,native:NativePage::capture(packet)?,boundary,choices:choices.map(NativePage::capture).transpose()?};value.validate()?;Ok(value)}
    pub(crate) fn require_choices_cached(&self,codec:&Codec,packets:&std::collections::VecDeque<Packet>)->Result<()>{if let Some(choices)=&self.choices{let packet=packets.iter().rev().find(|p|p.command==29201).ok_or_else(bad)?;if packet.sequence<choices.sequence||crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|bad())?!=&choices.data{return Err("原可选伙伴列表在最后发送前变化".into());}}Ok(())}
    pub(crate) fn validate(&self)->Result<()>{
        if self.schema!=1||self.selected_at==0||self.boundary.command!=1199||number(&self.boundary.data,"time")?!=self.selected_at||self.boundary.sequence<=self.native.sequence
            ||self.native.command!=self.proposal.query||self.native.data!=self.proposal.before||self.stage.route!=self.proposal.route{return Err(bad());}
        self.boundary.packet()?;
        self.native.packet()?;let rules=Rules::bundled()?;
        let plans=match self.stage.route{
            Route::Generic{..}=>generic_proposals(self.stage.event.as_ref().ok_or_else(bad)?,&self.native.data)?,
            Route::ManualTier{..}=>self.stage.manual_proposals(&self.native.data)?,
            Route::Starup if self.stage.child["standalone_starup"]==true=>{if let Some(choices)=&self.choices{choices.packet()?;if choices.command!=29201||choices.sequence>=self.native.sequence{return Err(bad());}}crate::activity_entries::star_plans(&self.native.data,&self.stage.child,self.choices.as_ref().map(|p|&p.data),self.selected_at)?.0},
            Route::Starup|Route::FixedStarup=>star_proposals(self.stage.route,&self.native.data,self.selected_at)?.0,
            Route::Theme{..}=>return Err("主题奖励保留原ThemeStar/ThemeGift canonical生产者".into()),
            Route::Monday=>monday_proposals(&self.native.data)?,Route::Myth|Route::Honor|Route::Victory=>stage_proposals(self.stage.route,&self.native.data)?,
            Route::Diy=>diy_proposal(&self.native.data)?.0.into_iter().collect(),
            Route::SelfSelect=>rules.self_select_proposals(&self.native.data,&rules.self_choices(&self.stage.child)?)?.0,
            Route::BattlePass=>return Err("招募战令保留原同库typed native生产者".into()),
            Route::Festival=>return Err("盛典任务保留原FestivalQuest canonical生产者".into()),
            Route::Idle|Route::Pyramid|Route::NativeReadonly{..}=>return Err("该活动需要其真实专有producer，不接受通用活动target".into()),
        };
        if !plans.contains(&self.proposal){return Err("活动target不是原完整native页面可选计划".into());}
        let codec=Codec::bundled().map_err(|_|bad())?;codec.encode(self.proposal.command,&self.proposal.values).map_err(|_|bad())?;Ok(())
    }
    pub(crate) fn require_stage(&self,stage:&Stage)->Result<()>{self.validate()?;if &self.stage!=stage{return Err("外来活动总领奖选中步骤".into());}Ok(())}
    pub(crate) fn native_page(&self)->Result<Packet>{self.validate()?;self.native.packet()}
    pub(crate) fn boundary(&self)->Result<Packet>{self.validate()?;self.boundary.packet()}
    pub(crate) fn setup(&self)->bool{self.proposal.setup}
    pub(crate) fn command(&self)->u16{self.proposal.command}
    pub(crate) fn values(&self)->Result<Value>{self.validate()?;Ok(self.proposal.values.clone())}
    pub(crate) fn selected_at(&self)->u32{self.selected_at}
    pub(crate) fn proposal(&self)->&Proposal{&self.proposal}
    pub(crate) fn canonical(&self)->Result<CanonicalClaim>{
        self.validate()?;let event=self.stage.event.as_ref().map(|event|json!({"bid":event.bid,"camp":event.camp,"panel":event.panel,"cli":event.cli})).unwrap_or(Value::Null);
        let period=match self.stage.route{
            Route::Starup=>json!({"event":event,"end":self.proposal.before["end_time"],"partner":if self.proposal.setup{&self.proposal.expected["choose_partner_bid"]}else{&self.proposal.before["choose_partner_bid"]}}),
            Route::FixedStarup=>json!({"event":event,"end":self.proposal.before["end_time"],"partner":self.proposal.before["partner_bid"]}),
            Route::Monday=>json!({"event":event,"states":array(&self.proposal.before,"reward_list")?.iter().map(|row|row["state"].clone()).collect::<Vec<_>>()}),
            Route::Myth|Route::Honor|Route::Victory=>{let gift=if self.stage.route==Route::Myth{array(&self.proposal.before,"gift_list")?.iter().find(|row|row["gift_id"]==self.proposal.values["gift_id"]).ok_or_else(bad)?}else{&self.proposal.before};
                let mut gift=gift.clone();gift.as_object_mut().ok_or_else(bad)?.remove("end_time");json!({"event":event,"gift":gift})},
            Route::SelfSelect=>{let id=number(&self.proposal.values,"gift_id")?;json!({"event":event,"gift":self.proposal.before["gift_list"][id.saturating_sub(1)as usize]})},
            Route::Diy=>json!({"event":event,"selected":self.proposal.before["selected_id"],"state":self.proposal.before["state"]}),
            Route::ManualTier{bid:97060,..}=>json!({"event":event,"level":self.proposal.before["holiday_lev"]}),
            _=>json!({"event":event}),
        };
        Ok(CanonicalClaim{schema:1,route:self.stage.route,command:self.command(),values:self.proposal.values.clone(),period,setup:self.setup()})
    }
    pub(crate) fn cycle(&self)->Result<String>{self.validate()?;
        let digest=format!("{:x}",Sha256::digest(serde_json::to_vec(&self.canonical()?).map_err(|_|bad())?));
        Ok(format!("native-activity-{digest}"))
    }
}
impl CanonicalClaim{
    pub(crate) fn require_stage(&self,stage:&Stage)->Result<()>{self.validate()?;
        if self.route!=stage.route{return Err(bad());}if stage.event.is_none(){return if self.route==Route::Starup&&stage.child["standalone_starup"]==true&&self.period["event"].is_null(){Ok(())}else{Err(bad())};}let event=stage.event.as_ref().ok_or_else(bad)?;
        let expected=json!({"bid":event.bid,"camp":event.camp,"panel":event.panel,"cli":event.cli});
        if self.period.get("event")!=Some(&expected)
            || matches!(self.route,Route::ManualTier{bid:97060,..})&&self.period["level"]!=stage.child["manualLevel"]{
            return Err(bad());}Ok(())}
    pub(crate) fn command(&self)->u16{self.command}
    pub(crate) fn setup(&self)->bool{self.setup}
    pub(crate) fn values(&self)->Result<Value>{self.validate()?;Ok(self.values.clone())}
    pub(crate) fn validate(&self)->Result<()>{
        let allowed=match self.route{Route::Generic{bid}=>self.command==16604&&self.values["bid"]==bid&&self.values["arg"]==0,
            Route::ManualTier{bid,aim}=>ManualActivityTier{bid,aim}.command_values().is_ok_and(|(command,body)|command==self.command&&body==self.values),
            Route::Starup=>matches!(self.command,29202|29203|29204),Route::FixedStarup=>self.command==29212,Route::Monday=>self.command==30117,
            Route::Myth=>self.command==29392,Route::Honor=>self.command==29399,Route::Victory=>self.command==29397,
            Route::Diy=>self.command==29368,Route::SelfSelect=>matches!(self.command,29302|29303),_=>false};
        if self.schema!=1||!allowed||self.setup!=matches!(self.command,29202|29203|29302)||!self.period.is_object(){return Err(bad());}
        let codec=Codec::bundled().map_err(|_|bad())?;codec.encode(self.command,&self.values).map_err(|_|bad())?;
        let send=codec.schema.send.get(&self.command.to_string()).ok_or_else(bad)?;
        if object(&self.values)?.keys().map(String::as_str).collect::<BTreeSet<_>>()!=send.iter().map(|field|field.name.as_str()).collect(){return Err(bad());}
        let raw=self.period.get("event").ok_or_else(bad)?;
        if !raw.is_null()&&object(raw)?.keys().map(String::as_str).collect::<BTreeSet<_>>()!=BTreeSet::from(["bid","camp","panel","cli"]){return Err(bad());}
        let event=Event{bid:if raw.is_null(){990155}else{number(raw,"bid")?},camp:if raw.is_null(){0}else{number(raw,"camp")?},panel:if raw.is_null(){155}else{number(raw,"panel")?},cli:if raw.is_null(){0}else{number(raw,"cli")?},remain:0,raw:Value::Null};
        if raw.is_null()&&self.route!=Route::Starup{return Err(bad());}
        let same_route=if let Some(tier)=self.route.manual_tier(){tier.accepts(&event)}
            else{Rules::bundled()?.route(&event)?==self.route};
        if event.bid==0||!same_route{return Err("历史活动收据不属于其原页面路由".into());}
        let expected:&[&str]=match self.route{Route::Starup|Route::FixedStarup=>&["event","end","partner"],Route::Monday=>&["event","states"],Route::Myth|Route::Honor|Route::Victory|Route::SelfSelect=>&["event","gift"],Route::Diy=>&["event","selected","state"],Route::ManualTier{bid:97060,..}=>&["event","level"],_=>&["event"]};
        if object(&self.period)?.keys().map(String::as_str).collect::<BTreeSet<_>>()!=expected.iter().copied().collect(){return Err(bad());}
        match self.route{
            Route::Generic{bid}=>{if event.bid!=bid{return Err(bad());}number(&self.values,"aim")?;},
            Route::ManualTier{bid,..}=>{if bid==97060{number(&self.period,"level")?;}},
            Route::Starup|Route::FixedStarup=>{if number(&self.period,"end")?==0||number(&self.period,"partner")?==0||(!self.setup&&number(&self.values,"partner_star")?==0)||self.command==29202&&number(&self.values,"partner_id")?==0{return Err(bad());}},
            Route::Monday=>{let states=self.period["states"].as_array().ok_or_else(bad)?;if states.len()!=3||!states.contains(&json!(1))||states.iter().any(|state|state.as_u64().is_none_or(|state|state>2)){return Err(bad());}},
            Route::Diy=>if number(&self.period,"selected")?==0||self.period["state"]!=1{return Err(bad());},
            Route::Myth|Route::Honor|Route::Victory=>{let gift=&self.period["gift"];let id=number(gift,"gift_id")?;
                if id==0||self.route==Route::Myth&&self.values["gift_id"]!=id{return Err(bad());}
                let rewards=rows(gift,"reward_list","reward_id",1)?;if !rewards.values().any(|row|row["state"]==1){return Err(bad());}
                for row in rewards.values(){status(row,"state",2)?;awards(array(row,"item_list")?,"item_bid","item_num")?;}
            },
            Route::SelfSelect=>{let id=number(&self.values,"gift_id")?;let gift=&self.period["gift"];let rules=Rules::bundled()?;let config=rules.shop["self_select"].get(id.to_string()).ok_or_else(bad)?;
                let count=number(gift,"buy_times")?;let limit=number(gift,"limit_buy")?;if id==0||number(gift,"charge_id")?!=0||config["charge_id"]!=0||limit>number(config,"limit_buy")?||count>=limit{return Err(bad());}
                let selected=rows(gift,"slot_list","slot_id",1)?;for(slot,row)in &selected{if !config["slots"][slot.to_string()].as_array().is_some_and(|rows|rows.contains(&json!([row["item_id"],row["num"]]))){return Err(bad());}}
                if self.setup{let slot=number(&self.values,"slot_id")?;if !config["slots"][slot.to_string()].as_array().is_some_and(|rows|rows.contains(&json!([self.values["item_id"],self.values["num"]]))){return Err(bad());}}
                else if selected.keys().map(u32::to_string).collect::<BTreeSet<_>>()!=object(&config["slots"] )?.keys().cloned().collect(){return Err(bad());}
            },_=>return Err(bad()),
        }Ok(())
    }
}
