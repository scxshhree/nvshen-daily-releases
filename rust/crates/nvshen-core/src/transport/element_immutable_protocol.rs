//! Retained immutable protocol spelling. Never a source, role, clock or wire grant.
use super::*;
pub(super) struct Original{codec:Arc<Codec>,checked:std::sync::OnceLock<Result<(),Cause>>}
impl Original{
    pub(super) fn capture(codec:Arc<Codec>)->Self{Self{codec,checked:std::sync::OnceLock::new()}}
    pub(super) fn current(&self,codec:&Arc<Codec>)->Result<(),Cause>{
        if !Arc::ptr_eq(codec,&self.codec){return Err(Cause::ScopeChanged);}
        *self.checked.get_or_init(||validate(&self.codec))
    }
}
pub(super) fn validate(codec:&Codec)->Result<(),Cause>{
    let bundled=Codec::bundled().map_err(|_|Cause::InvalidPacket)?;
        for command in [1197u16,1199,10300,10301,10302,10305,10500,10501,10502,10503,10504,10505,10510,10511,10512,11025,11000,11211,20001,20002,20004,20005,20006,20013,20019,20020,20027,20028,20030,20062,25000,25001,25002,25003,25004,25005]{
            if codec.schema.send.get(&command.to_string())!=bundled.schema.send.get(&command.to_string())||codec.schema.recv.get(&command.to_string())!=bundled.schema.recv.get(&command.to_string()){return Err(Cause::InvalidPacket);}
        }
    Ok(())
}
#[cfg(all(test,windows))]
#[path="element_immutable_protocol_tests.rs"]
mod tests;
