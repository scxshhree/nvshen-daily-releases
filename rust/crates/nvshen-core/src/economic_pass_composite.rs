//! Sealed view of an actually closed original battlepass_runs row.
use super::*;
#[derive(Clone)]
pub(crate) struct CompositePassTerminal{journal:Journal,id:String,target:NativeTarget,target_raw:String,progress_raw:String,progress:Progress}
impl PassPermit{
    pub(crate) fn composite_terminal(&self)->Result<CompositePassTerminal,Error>{
        if self.target.admission().composite_stage().is_none()||!self.clean||self.progress.pending()||self.progress.state()!="confirmed"||self.progress.awaiting_native_close||self.progress.native_close.is_none(){return Err(Error::Proof);}
        let terminal=CompositePassTerminal{journal:self.journal.clone(),id:self.id.clone(),target:self.target.clone(),target_raw:self.target_raw.clone(),progress_raw:self.progress_raw.clone(),progress:self.progress.clone()};
        terminal.require(self.target.admission().composite_stage().ok_or(Error::Proof)?).map_err(|_|Error::Proof)?;Ok(terminal)
    }
}
impl CompositePassTerminal{
    pub(crate) fn require(&self,stage:&crate::login::service::festivalclaim_scope::StageScope)->Result<(),String>{
        stage.original()?;if self.target.admission().composite_stage().is_none_or(|original|!original.same(stage))||self.target.stored().query!=29331||self.target.stored().recipe.cost!=0{return Err("外来复合招募战令terminal".into());}
        self.journal.checked_paths().map_err(|e|e.to_string())?;
        let db=Connection::open_with_flags(&self.journal.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|"原战令journal无法重开")?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|"原战令journal等待无效")?;
        let key=role_key(self.target.stored()).map_err(|e|e.to_string())?;
        let row=rows(&db,&self.journal.identity,Some(&key)).map_err(|e|e.to_string())?.into_iter().find(|row|row.id==self.id).ok_or("原战令terminal已消失")?;
        if row.target_raw!=self.target_raw||row.progress_raw!=self.progress_raw||row.progress.pending()||row.progress.awaiting_native_close||row.progress.native_close.is_none()||row.progress.state()!="confirmed"{return Err("原战令terminal行已变化".into());}
        stage.original()
    }
    pub(crate) fn confirmed(&self)->usize{self.progress.confirmed_claims(self.target.stored())}
}
