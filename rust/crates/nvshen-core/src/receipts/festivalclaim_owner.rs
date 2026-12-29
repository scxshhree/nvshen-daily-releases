//! One actual committed Permit owns the final SQL wait and socket entry.
use super::*;
use std::sync::{Weak,atomic::{AtomicU8,Ordering}};

pub(crate) struct CompositeWriteOwner{
    track:Weak<CompositeTrack>,scope:StageScope,path:PathBuf,id:String,identity:String,
    action:FreeAction,day:i64,cycle:String,before:String,target:Option<crate::festivalclaim::ClaimTarget>,wire:AtomicU8,native:Option<NativeRead>,selected:std::time::Instant,inventory:crate::festivalclaim::Inventory,
}
pub(crate) struct CompositeSendLease{owner:Arc<CompositeWriteOwner>,connection:Connection,pair:Option<crate::settings::GuildsecretCrossLock>,economic_attached:bool,helper:Option<super::helper_boundary::EconomicLease>}
impl CompositeWriteOwner{
    fn track(&self)->Result<Arc<CompositeTrack>,String>{self.track.upgrade().ok_or_else(error)}
    pub(crate) fn scope(&self)->&StageScope{&self.scope}
    pub(crate) fn proven_not_sent(&self)->Result<(),String>{self.scope.original()?;if self.wire.load(Ordering::SeqCst)!=0{return Err("原活动操作可能已进入socket，保留待核实".into());}Ok(())}
    pub(crate) fn require_permit(&self,id:&str,identity:&str,action:&FreeAction,day:i64)->Result<(),String>{
        self.scope.original()?;if self.id!=id||self.identity!=identity||self.action.key()?!=action.key()?||self.day!=day{return Err("外来活动原许可".into());}Ok(())
    }
    pub(crate) fn skip_receipt(&self,identity:&str,task:&str)->Result<Option<&str>,String>{
        self.scope.original()?;Ok((identity==self.identity&&task==self.action.task()).then_some(self.id.as_str()))
    }
    pub(crate) fn verify_canonical_row(&self,db:&Connection)->Result<(),String>{
        Journal::validate_composite_schema(db)?;
        let actual:(String,String,String,String,i64,String,String,Option<String>)=db.query_row(
            "SELECT identity,task,action,cycle,day,before_json,state,after_json FROM free_reward_receipts WHERE id=?",[&self.id],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?))).map_err(|_|error())?;
        if actual.0!=self.identity||actual.1!=self.action.task()||actual.2!=self.action.key()?||actual.3!=self.cycle||actual.4!=self.day||actual.5!=self.before
            ||!matches!(actual.6.as_str(),"reserved"|"attempted")||actual.7.is_some(){return Err("原活动canonical许可行已变化".into());}Ok(())
    }
    pub(crate) fn require_request(&self,codec:&Codec,command:u16,body:&[u8])->Result<(),String>{
        self.scope.current_owner()?;self.track()?.current()?;
        if self.wire.load(Ordering::SeqCst)!=0||command!=self.action.command()||body!=codec.encode(command,&self.action.values()?).map_err(|_|error())?{return Err("原活动请求已消费或字节不符".into());}
        self.track()?.allowed(&self.action)?;if let Some(target)=&self.target{target.require_stage(self.scope.stage())?;}Ok(())
    }
    pub(crate) fn require_cached(&self,cache:&std::collections::VecDeque<Packet>,sequence:u64,complete:bool)->Result<(),String>{
        self.scope.current_owner()?;if !complete||cache.back().is_some_and(|p|p.sequence!=sequence){return Err(error());}
        let mut retained=self.inventory.packets().iter().cloned().collect::<std::collections::VecDeque<_>>();
        retained.extend(self.scope.native_history(self.inventory.cursor(),sequence)?);
        if !matches!(self.action,FreeAction::IdleReward){self.inventory.require_cached(Codec::bundled().map_err(|_|error())?,&retained)?;}
        if let Some(target)=&self.target{
            target.require_choices_cached(Codec::bundled().map_err(|_|error())?,cache)?;let selected=target.native_page()?;let current=cache.iter().rev().find(|p|p.command==selected.command).ok_or_else(error)?;
            let data=crate::economic_resources::complete_native_packet(Codec::bundled().map_err(|_|error())?,current).map_err(|e|e.to_string())?;
            if current.sequence<selected.sequence{return Err(error());}
            let mut expected=target.proposal().before.clone();
            if matches!(target.proposal().route,crate::festivalclaim::Route::Monday){
                let old=expected["end_time"].as_u64().ok_or_else(error)?;let fresh=data["end_time"].as_u64().ok_or_else(error)?;
                if fresh>old||old-fresh>9{return Err(error());}expected["end_time"]=serde_json::json!(fresh);
            }
            let same=target.proposal().route.manual_tier()
                .map_or_else(||data==&expected,|tier|tier.same_page(data,&expected).is_ok());
            if !same{return Err("原活动页面在最终SQL等待期间已变化".into());}
        }else if let Some(native)=&self.native{
            let packet=cache.iter().rev().find(|packet|packet.command==native.command).ok_or_else(error)?;
            let current=crate::economic_resources::complete_native_packet(Codec::bundled().map_err(|_|error())?,packet).map_err(|error|error.to_string())?;
            if packet.sequence<native.sequence{return Err(error());}
            if native.command==13017{
                let before=crate::legacy_idle::Pool::parse(native.data.clone())?;let after=crate::legacy_idle::Pool::parse(current.clone())?;
                if after.hook_time<before.hook_time||u64::from(after.hook_time-before.hook_time)>self.selected.elapsed().as_secs().saturating_add(3){return Err("原挂机池在SQL等待期间重置或时间异常".into());}
                let old=before.rewards()?;let new=after.rewards()?;if old.iter().any(|(bid,count)|new.get(bid).is_none_or(|fresh|fresh<count)){return Err("原挂机池在SQL等待期间减少".into());}
            }else if current!=&native.data{return Err("原免费生产者页面在最终SQL等待期间变化".into());}
        }
        Ok(())
    }
    pub(crate) fn send_lease(self:&Arc<Self>)->Result<CompositeSendLease,String>{
        self.scope.current_owner()?;let track=self.track()?;track.current()?;
        #[cfg(all(test,windows))]
        super::test_hooks::point("before-sql",&self.scope);
        crate::accounts::no_redirect(&self.path).map_err(|_|error())?;
        let cross=track.cross()?;let pair=cross.as_ref().map(|origin|origin.lock()).transpose()?;
        let connection=Connection::open_with_flags(&self.path,rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE|rusqlite::OpenFlags::SQLITE_OPEN_URI).map_err(|_|error())?;
        connection.busy_timeout(pair.as_ref().map(|pair|pair.remaining_sql()).transpose()?.unwrap_or(Duration::from_secs(5))).map_err(|_|error())?;
        if let(Some(pair),Some(fence))=(&pair,&track.helper_economic){fence.prepare_guildsecret_economic(pair)?;}
        let economic_attached=pair.as_ref().map(|pair|pair.attach(&connection,false)).transpose()?.unwrap_or(false);
        #[cfg(all(test,windows))]if economic_attached{if let Some(fence)=&track.helper_economic{fence.guildsecret_final_sql_point();}}
        connection.busy_timeout(pair.as_ref().map(|pair|pair.remaining_sql()).transpose()?.unwrap_or(Duration::from_secs(5))).map_err(|_|error())?;
        
        #[cfg(all(test,windows))]let guildsecret_busy=crate::economic::guildsecret_helper_sql_observer::before_begin(&connection,pair.as_ref().map(|pair|pair.remaining_sql()).transpose()?.unwrap_or(Duration::from_secs(5)));
        connection.execute_batch("BEGIN IMMEDIATE").map_err(|_|error())?;
        #[cfg(all(test,windows))]let _=guildsecret_busy.map(|observation|observation.acquired());
        self.verify_canonical_row(&connection)?;
        let own_state:String=connection.query_row("SELECT state FROM free_reward_receipts WHERE id=?",[&self.id],|r|r.get(0)).map_err(|_|error())?;
        if own_state!="attempted"{return Err("原活动操作尚未durable prepare".into());}
        // Validate each alias with the same validator as ordinary Journal. The
        // one allowed pending row is this exact committed original Permit.
        let aliases=self.scope.admission().aliases();aliases.current()?;
        for identity in aliases.identities()?{
            Journal::check_connection_for_composite_send(&connection,identity,self.action.task(),Some(self))?;
        }
        // Gift codes share this physical ledger but retain their original
        // lifetime RID/server digest rather than an account/channel identity.
        let(rid,server)=aliases.receipt_role()?;
        let gift_role=crate::legacy_giftcode::role_digest(rid,server)?;
        Journal::check_connection_for_composite_send(&connection,&gift_role,self.action.task(),Some(self))?;
        track.current_physical()?;let helper=if economic_attached{None}else{track.helper_economic.as_ref().map(|fence|fence.lease()).transpose()?};
        let lease=CompositeSendLease{owner:self.clone(),connection,pair,economic_attached,helper};
        #[cfg(all(test,windows))]
        lease.current().inspect(|_|super::super::blackshop_r3_sql_observer::observe("composite",&lease.connection,&self.id,&self.identity,&self.action,&self.cycle,self.day,&self.before,None))
            .inspect_err(|error|super::super::blackshop_r3_sql_observer::observe("composite",&lease.connection,&self.id,&self.identity,&self.action,&self.cycle,self.day,&self.before,Some(error.as_str())))?;
        #[cfg(not(all(test,windows)))]
        lease.current()?;
        Ok(lease)
    }
    pub(crate) fn socket_enter(&self)->Result<(),String>{
        self.scope.current_owner()?;self.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).map_err(|_|"原活动sender已进入socket".to_owned())?;Ok(())
    }
    pub(crate) fn written(&self)->Result<(),String>{
        self.scope.original()?;self.wire.compare_exchange(1,2,Ordering::SeqCst,Ordering::SeqCst).map_err(|_|"原活动socket写出状态不符".to_owned())?;Ok(())
    }
}
impl CompositeSendLease{
    pub(crate) fn current(&self)->Result<(),String>{if let Some(pair)=&self.pair{pair.current()?;}self.owner.scope.current_owner()?;self.owner.track()?.current_physical()?;
        if self.economic_attached{let(rid,server)=self.owner.scope.admission().aliases().receipt_role()?;crate::economic::guildsecret::check_receipt_role_pending_at(&self.connection,rid,server).map_err(|e|e.to_string())?;crate::economic::interstellar::check_receipt_role_pending_at(&self.connection,rid,server).map_err(|e|e.to_string())?;
            if let Some(fence)=&self.owner.track()?.helper_economic{fence.guildsecret_attached_current(&self.connection,self.pair.as_ref().ok_or_else(error)?)?;}
            else{crate::economic::helper::check_receipt_role_pending_at(&self.connection,rid,server).map_err(|e|e.to_string())?;crate::economic::blackshop::check_receipt_role_pending_at(&self.connection,rid,server).map_err(|e|e.to_string())?;}
        }else if let Some(lease)=&self.helper{lease.current()?;lease.blackshop_current()?;}
        self.owner.verify_canonical_row(&self.connection)?;if let Some(pair)=&self.pair{pair.current()?;}Ok(())}
}
impl Drop for CompositeSendLease{fn drop(&mut self){let _=self.connection.execute_batch("ROLLBACK");}}
impl CompositeTrack{
    pub(super) fn make_owner(self:&Arc<Self>,entry:&Entry,action:&FreeAction)->Result<Arc<CompositeWriteOwner>,String>{
        self.allowed(action)?;
        let target=if let FreeAction::FestivalClaim(canonical)=action{
            let target=self.selected.lock().map_err(|_|error())?.take().ok_or("原活动typed target未由实际producer选择")?;
            if target.canonical()?!=*canonical{return Err(error());}Some(target)
        }else{None};
        let native=if target.is_none(){let command=match action{FreeAction::FestivalQuest(_)=>24810,FreeAction::ThemeStar(..)=>30401,FreeAction::ThemeGift(..)=>30416,FreeAction::IdleReward=>13017,_=>return Err(error())};
            let native=self.reads.lock().map_err(|_|error())?.iter().rev().find(|read|read.command==command).cloned().ok_or("原免费producer没有本stage实际before回包")?;
            let ready=match action{
                FreeAction::FestivalQuest(target)=>{let values=target.values()?;native.data["quest_list"].as_array().is_some_and(|rows|rows.iter().any(|row|row["id"]==values["id"]&&row["finish"]==1))},
                FreeAction::ThemeStar(_,star)=>native.data["award_list"].as_array().is_some_and(|rows|rows.iter().any(|row|row["star"]==*star&&row["free_state"]==1)),
                FreeAction::ThemeGift(_)=>native.data["gift_list"].as_array().is_some_and(|rows|rows.iter().any(|row|row["price"]==0&&row["cnt"].as_u64().zip(row["limit"].as_u64()).is_some_and(|(count,limit)|count<limit))),
                FreeAction::IdleReward=>crate::legacy_idle::Pool::parse(native.data.clone())?.rewards()?.values().any(|count|*count>0),_=>false,
            };if !ready{return Err("原免费producer的真实before未证明该动作可领".into());}Some(native)
        }else{None};
        let selected=native.as_ref().map_or_else(std::time::Instant::now,|read|read.at);let inventory=self.inventory.lock().map_err(|_|error())?.take().ok_or("原活动producer缺少实际完整资源基线")?;
        let owner=Arc::new(CompositeWriteOwner{track:Arc::downgrade(self),scope:self.scope.clone(),path:self.path.clone(),id:entry.id.clone(),identity:entry.identity.clone(),action:action.clone(),day:entry.day,cycle:entry.cycle.clone(),before:entry.before.clone(),target,wire:AtomicU8::new(0),native,selected,inventory});
        self.scope.install_owner(owner.clone())?;
        if self.owners.lock().map_err(|_|error())?.insert(entry.id.clone(),owner.clone()).is_some(){return Err(error());}Ok(owner)
    }
    pub(in crate::receipts) fn owner_for_entry(&self,id:&str)->Result<Arc<CompositeWriteOwner>,String>{self.owners.lock().map_err(|_|error())?.get(id).cloned().ok_or_else(error)}
    pub(in crate::receipts) fn result_custody(&self,owner:&CompositeWriteOwner)->Result<(),String>{
        self.original()?;self.custody.current()?;if !owner.scope.same(&self.scope)||owner.path!=self.path{return Err(error());}owner.proven_not_sent()
    }
    pub(crate) fn path(&self)->&Path{&self.path}
    pub(crate) fn select_inventory(&self,inventory:crate::festivalclaim::Inventory)->Result<(),String>{
        self.current()?;let reads=self.reads.lock().map_err(|_|error())?;for packet in inventory.packets(){
            if !reads.iter().any(|read|read.sequence==packet.sequence&&read.command==packet.command&&read.body==packet.body.as_ref()&&packet.data.as_ref()==Some(&read.data)){return Err("活动资源基线不属于本stage实际原生窗口".into());}}
        drop(reads);let mut held=self.inventory.lock().map_err(|_|error())?;if held.is_some(){return Err("原活动资源基线已经选择".into());}*held=Some(inventory);Ok(())
    }
    pub(crate) fn select_target(&self,target:crate::festivalclaim::ClaimTarget)->Result<(),String>{
        self.current()?;target.require_stage(self.scope.stage())?;let packet=target.native_page()?;let boundary=target.boundary()?;
        let reads=self.reads.lock().map_err(|_|error())?;
        for packet in [&packet,&boundary]{if !reads.iter().any(|read|read.sequence==packet.sequence&&read.command==packet.command&&read.body==packet.body.as_ref()&&packet.data.as_ref()==Some(&read.data)){return Err("活动typed target缺少本stage实际原生读窗口".into());}}
        drop(reads);let mut selected=self.selected.lock().map_err(|_|error())?;if selected.is_some(){return Err(error());}*selected=Some(target);Ok(())
    }
}
