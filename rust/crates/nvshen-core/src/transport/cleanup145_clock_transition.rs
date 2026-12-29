//! Child of original cleanup: only a written11075/11076 result may enter fixed1199.
use super::*;

impl Actor {
    pub(super) fn cleanup_result_to_clock145(&mut self,owner:&CleanupOwner)->Result<(),Cause> {
        let cleanup=self.recruit_cleanup.as_ref().ok_or(Cause::ScopeChanged)?;
        cleanup.live()?;owner.current().map_err(|_|Cause::ScopeChanged)?;
        if !cleanup.owner.same(owner)||cleanup.reading||cleanup.fixed_clock_refresh {return Err(Cause::ScopeChanged);}
        let query=cleanup.query.as_ref().ok_or(Cause::ScopeChanged)?;
        let send=query.send.as_ref().filter(|send|send.written_at.is_some()).ok_or(Cause::ScopeChanged)?;
        let packet=query.reply.as_ref().ok_or(Cause::ScopeChanged)?;
        if !matches!(query.command,11075|11076)||packet.command!=query.command||send.floor!=query.floor
            ||send.body!=query.body||packet.sequence<=query.floor||self.buffer.len()>MAX_BYTES {
            return Err(Cause::ScopeChanged);
        }
        let expected=Codec::bundled().map_err(|_|Cause::InvalidPacket)?.encode(query.command,&owner.values())
            .map_err(|_|Cause::InvalidPacket)?;
        if send.body.as_ref()!=expected {return Err(Cause::ScopeChanged);}
        owner.0.admission.result_clock_precheck(&self.codec,self.session_nonce,self.latest_role.as_ref())?;
        self.recruit_cleanup.as_mut().ok_or(Cause::ScopeChanged)?.fixed_clock_refresh=true;
        self.cleanup_live(owner,false,true)
    }
    pub(super) fn cleanup_clock_precheck145(&self,owner:&CleanupOwner)->Result<(),Cause> {
        let cleanup=self.recruit_cleanup.as_ref().ok_or(Cause::ScopeChanged)?;
        cleanup.live()?;
        if !cleanup.owner.same(owner)||!cleanup.fixed_clock_refresh {return Err(Cause::ScopeChanged);}
        owner.current().map_err(|_|Cause::ScopeChanged)?;
        owner.0.admission.result_clock_precheck(&self.codec,self.session_nonce,self.latest_role.as_ref())
    }
    pub(super) fn cleanup_fixed_clock_send145(&self,command:u16,body:&[u8])->Result<(),Cause> {
        let cleanup=self.recruit_cleanup.as_ref().ok_or(Cause::ScopeChanged)?;
        if !cleanup.fixed_clock_refresh {return Ok(());}
        if !cleanup.reading||command!=1199||body!=self.codec.encode(1199,&json!({})).map_err(|_|Cause::InvalidPacket)? {
            return Err(Cause::ScopeChanged);
        }
        let pending=self.recruit_reads.pending.as_ref().or_else(||self.recruit_reads.writing.as_ref().map(|writing|&writing.pending))
            .ok_or(Cause::ScopeChanged)?;
        if pending.read!=Read::Clock||pending.floor!=self.sequence||pending.body.as_ref()!=body {return Err(Cause::ScopeChanged);}
        self.cleanup_clock_precheck145(&cleanup.owner)
    }
}
impl CleanupState {
    pub(super) fn received_fixed_clock145(&mut self,packet:&Packet,reader:&ReadState)->Result<(),Cause> {
        if !self.fixed_clock_refresh {return Ok(());}
        if !self.reading {return Err(Cause::ScopeChanged);}
        let active=reader.active(&self.owner.0.admission)?;
        if active.send.read!=Read::Clock||active.send.floor>=packet.sequence {return Err(Cause::ScopeChanged);}
        if packet.command==1199 {
            if !active.replies.iter().any(|original|state::original(original,packet)) {return Err(Cause::ScopeChanged);}
            self.fixed_clock_refresh=false;
        } else if matches!(packet.command,10102)||crate::recruit_domain::protection::invalidates_protection(packet.command)
            ||matches!(packet.command,10500|10504|10510|10511|10512|23200|23201|23202|23204|16607) {
            return Err(Cause::ScopeChanged);
        }
        Ok(())
    }
}
