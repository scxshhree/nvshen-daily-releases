//! Same Actor owns at most one original native economic sender. The selected
//! sender's original lease replays both tables and its exact typed own matrix.
use super::*;
impl Actor {
    pub(in crate::transport) fn combined_socket_owner_exclusive(&self,_command:u16)->Result<(),Failure>{
        let owners=[self.recruit_action.is_some(),self.recruit_cleanup.is_some(),self.arena235.is_some(),
            self.guildboss.is_some(),self.guildbox.is_some(),self.usegift.is_some(),self.helper.is_some(),self.story_sweep.is_some(),
            self.heaven.is_some(),self.element.is_some(),self.pyramid.is_some(),self.bossrealm.is_some(),self.guildsecret.is_some(),self.endless2.is_some(),
            self.pass_native_active(),self.stonedun_battle.is_active(),self.stargod_send.is_some(),
            self.festivalclaim_send.is_some(),self.ordinary_free_send.is_some(),self.blackshop.is_some(),self.shop_purchase.is_some(),self.guild_modes.is_some(),self.home_progression.is_some(),self.crossarena.is_some(),self.crossladder.is_some(),self.elitematch.is_some(),self.interstellar.is_some(),self.labyrinth.is_some(),self.arena_team.is_some(),self.trial_training.is_some(),self.gemrealm.is_some(),self.practise_primus.is_some(),self.additional_play.is_some()];
        if owners.into_iter().filter(|held|*held).count()>1{return Err(Cause::ScopeChanged.into());}
        Ok(())
    }
}
#[cfg(all(test,windows))]
thread_local!{static LEASES:std::cell::RefCell<Vec<&'static str>>=const{std::cell::RefCell::new(Vec::new())};}
#[cfg(all(test,windows))]
pub(crate) fn record_lease(domain:&'static str){LEASES.with(|held|held.borrow_mut().push(domain));}
#[cfg(all(test,windows))]
pub(crate) fn take_leases()->Vec<&'static str>{LEASES.with(|held|std::mem::take(&mut *held.borrow_mut()))}
