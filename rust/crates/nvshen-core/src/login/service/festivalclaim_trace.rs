//! Raw packets retained by the actual sole Actor, independent of display cache.
use super::*;
impl StageScope{
    pub(crate) fn reported(&self)->bool{self.0.reported.load(Ordering::SeqCst)}
    pub(crate) fn actor_begin(&self,codec:&Codec,holiday_prefix:&[Packet],sequence:u64)->Result<(),String>{
        self.current_owner()?;let mut held=self.0.trace.lock().map_err(|_|"原活动原生历史不可用")?;if held.is_some(){return Err("原活动原生历史已开始".into());}
        let mut holiday=self.admission().0.holiday.lock().map_err(|_|"原活动原生货币目录不可用")?;
        for packet in holiday_prefix.iter().filter(|packet|matches!(packet.command,10350|10351)){
            crate::economic_resources::complete_native_packet(codec,packet).map_err(|error|error.to_string())?;
            let frame=crate::pyramid::Frame::capture(packet)?;if let Some(old)=holiday.iter().find(|old|old.sequence==frame.sequence){if old!=&frame{return Err("原活动货币原包冲突".into());}}
            else if holiday.last().is_none_or(|last|last.sequence<frame.sequence){holiday.push(frame);}
        }
        *held=Some(NativeTrace{floor:sequence,cursor:sequence,bytes:0,packets:Vec::new(),windows:Vec::new()});Ok(())
    }
    pub(crate) fn actor_observe(&self,codec:&Codec,packet:&Packet)->Result<(),String>{
        self.original()?;crate::economic_resources::complete_native_packet(codec,packet).map_err(|error|error.to_string())?;
        let mut held=self.0.trace.lock().map_err(|_|"原活动原生历史不可用")?;let trace=held.as_mut().ok_or("原活动历史未开始")?;
        if trace.cursor.checked_add(1)!=Some(packet.sequence)||trace.packets.len()>=8192{return Err("原活动原生历史不连续或超过原界限".into());}
        trace.bytes=trace.bytes.checked_add(packet.body.len()).filter(|bytes|*bytes<=32*1024*1024).ok_or("原活动原生历史过大")?;
        trace.cursor=packet.sequence;trace.packets.push(packet.clone());
        if matches!(packet.command,10350|10351){let mut holiday=self.admission().0.holiday.lock().map_err(|_|"原活动货币历史不可用")?;if holiday.len()>=4096{return Err("原活动货币历史过大".into());}holiday.push(crate::pyramid::Frame::capture(packet)?);}
        Ok(())
    }
    pub(crate) fn native_history(&self,after:u64,through:u64)->Result<Vec<Packet>,String>{
        self.original()?;let held=self.0.trace.lock().map_err(|_|"原活动原生历史不可用")?;let trace=held.as_ref().ok_or("原活动历史未开始")?;
        if after<trace.floor||through>trace.cursor||through<after{return Err("原活动原生历史范围变化".into());}
        let packets=trace.packets.iter().filter(|packet|after<packet.sequence&&packet.sequence<=through).cloned().collect::<Vec<_>>();
        if u64::try_from(packets.len()).ok()!=Some(through-after){return Err("原活动原生历史遗漏，不能以显示缓存代替".into());}Ok(packets)
    }
    pub(crate) fn holiday_prefix(&self,through:u64)->Result<Vec<Packet>,String>{
        self.original()?;let held=self.admission().0.holiday.lock().map_err(|_|"原活动货币历史不可用")?;
        held.iter().filter(|frame|frame.sequence<=through).map(crate::pyramid::Frame::packet).collect()
    }
}

impl StageScope{
    pub(crate) fn actor_complete_read(&self,window:crate::transport::festivalclaim_read::CompletedReadWindow)->Result<(),String>{
        self.current_owner()?;let mut held=self.0.trace.lock().map_err(|_|"原collection状态不可用")?;let trace=held.as_mut().ok_or("原collection未开始")?;
        window.require_scope(self)?;
        if window.floor()<trace.floor||window.through()!=trace.cursor||trace.windows.last().is_some_and(|old|old.through()>window.floor())||trace.windows.len()>=8192{return Err("原collection完成边界重复或顺序无效".into());}
        window.require(&trace.packets)?;trace.windows.push(window);Ok(())
    }
    pub(crate) fn completed_read_windows(&self,after:u64,through:u64)->Result<Vec<crate::transport::festivalclaim_read::CompletedReadWindow>,String>{
        self.original()?;let held=self.0.trace.lock().map_err(|_|"原collection状态不可用")?;let trace=held.as_ref().ok_or("原collection未开始")?;
        if after<trace.floor||through>trace.cursor||after>through{return Err("原collection范围无效".into());}
        Ok(trace.windows.iter().filter(|window|window.floor()>=after&&window.through()<=through).cloned().collect())
    }
}
impl StageScope{
    pub(crate) fn collection_identity(&self)->Result<Arc<()>,String>{self.original()?;Ok(self.0.collection_identity.clone())}
    pub(crate) fn claim_inventory_collections(&self,windows:&[crate::transport::festivalclaim_read::CompletedReadWindow])->Result<(),String>{
        self.current_owner()?;
        if windows.iter().map(|window|window.command()).collect::<Vec<_>>()!=[10500,10501,10502,10503,10300]{return Err("原完整资源collection顺序不符".into());}
        let held=self.0.trace.lock().map_err(|_|"原collection状态不可用")?;let trace=held.as_ref().ok_or("原collection未开始")?;
        let mut end=None;for window in windows{
            window.require_scope(self)?;window.require(&trace.packets)?;
            if end.is_some_and(|end|end>window.floor())||trace.windows.iter().filter(|original|original.same(window)).count()!=1{return Err("原collection重复、交叉或不属于本stage".into());}
            end=Some(window.through());
        }
        // A resource collection must be exactly the five actual last reads.
        // This uses their sealed objects, never a caller-supplied current cursor.
        if trace.windows.len()<windows.len()||!trace.windows[trace.windows.len()-windows.len()..].iter().zip(windows).all(|(a,b)|a.same(b)){return Err("原资源collection不是同一次实际五读闭合".into());}
        for window in windows{window.claim_inventory(self)?;}Ok(())
    }
    #[cfg(all(test,windows))]
    pub(crate) fn inventory_collections_for_test(&self)->Result<Vec<crate::transport::festivalclaim_read::CompletedReadWindow>,String>{
        self.current_owner()?;let held=self.0.trace.lock().map_err(|_|"原collection状态不可用")?;let trace=held.as_ref().ok_or("原collection未开始")?;if trace.windows.len()<5{return Err("原collection尚未五读".into());}Ok(trace.windows[trace.windows.len()-5..].to_vec())
    }
}
