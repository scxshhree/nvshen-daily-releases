//! Standalone caretaker point-gold facts from the original free producer.
use super::*;
use crate::login::service::periodic_gold::Scope;
use std::sync::Arc;
pub(crate) struct PointGoldFacts{scope:Arc<Scope>,terminals:Vec<crate::receipts::PointGoldTerminal>,at:i64,complete:bool}
impl PointGoldFacts{
    pub(super) fn capture(scope:Arc<Scope>,terminals:Vec<crate::receipts::PointGoldTerminal>,at:i64,complete:bool)->Result<Self,String>{let facts=Self{scope,terminals,at,complete};facts.require_scope(&facts.scope)?;Ok(facts)}
    pub(crate) fn require_scope(&self,scope:&Arc<Scope>)->Result<(),String>{
        if !Arc::ptr_eq(&self.scope,scope){return Err("Foreign scheduled point-gold native facts".into());}scope.original()?;scope.check_time(self.at)?;let identity=scope.identity()?;
        for terminal in &self.terminals{
            let proof=terminal.proof(&identity,scope.nonce())?;let(before,old)=points(proof["before"].clone())?;let(after,fresh)=points(proof["after"].clone())?;
            if proof["ack"]["code"]!=1||proof["ack"]["id"]!=1||before.ref_time!=after.ref_time||before.camp_type!=after.camp_type||old[&1].num.checked_add(1)!=Some(fresh[&1].num)||old[&1].max!=fresh[&1].max||old[&1].gain!=fresh[&1].gain||old[&2]!=fresh[&2]||old[&3]!=fresh[&3]{return Err("Original point-gold free increment changed".into());}
        }Ok(())
    }
    pub(crate) fn complete(&self)->bool{self.complete}
    pub(crate) fn recorded_at(&self)->i64{self.at}
}
impl Engine<'_>{
    pub(crate) async fn point_gold_caretaker(&self,scope:Arc<Scope>,role:&Role)->(ResultSummary,Result<PointGoldFacts,String>){
        let(summary,facts)=self.point_gold_native(false,true,role,Some(scope)).await;(summary,facts.and_then(|facts|facts.ok_or("Original point-gold native facts missing".into())))
    }
}
