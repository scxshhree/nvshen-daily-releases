//! Read-only original-role exclusion before a public driver is constructed.
use super::*;
use crate::economic_callers::stonedun_origin06::StonedunSourceContext;

impl Journal {
    pub(crate) async fn recheck_free_sweep(&self,source:&StonedunSourceContext,session:&crate::transport::Session,
        cancel:&tokio_util::sync::CancellationToken)->Result<(),String>{
        source.check_current()?;
        if self.identity!=source.identity() || self.path!=source.journal_path(){return Err("日常副本来源已变化".into());}
        let pending=self.stonedun_pending().map_err(|e|e.to_string())?;
        let [row]=pending.as_slice() else{return Ok(())};
        let handed=row["state"]=="handed" && row["before"]["proposal"]["command"]==13032
            && row["before"]["proposal"]["attempt"]["cost"]==0;
        if !handed && (!matches!(row["state"].as_str(),Some("known"|"acknowledged")) || row["ack"]["packet"]["command"]!=13032) {return Ok(());}
        let codec=Codec::bundled().map_err(|e|e.to_string())?;
        let role=session.latest_role().await.ok_or("缺少当前角色")?;
        let mut packets=vec![role];
        for (command,expected) in [(13030,13030)].into_iter().chain(handed.then_some((13030,13030))).chain([(10300,10302),(1199,1199)]) {
            source.check_current()?;
            let query=crate::transport::RequestSpec{command,expected,effect:crate::transport::Effect::ReadOnly,timeout:Duration::from_secs(6)};
            packets.push(session.request(codec,query,&json!({}),cancel).await.map_err(|e|e.to_string())?);
        }
        let facts=packets.iter().map(native::fact).collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
        let current=||{
            if !session.is_connected() || cancel.is_cancelled(){return Err(Error::Changed);}
            source.check_current().map_err(|_|Error::Changed)
        };
        self.database(|db|{
            current()?;
            let attempt=scan_rows(db,true)?.into_iter().find(|old|old.identity==self.identity && row["id"]==old.id).ok_or(Error::Changed)?;
            if (attempt.debit_id.is_some() && attempt.cost.is_none()) || attempt.state!=row["state"]
                || attempt.version!=1+u32::from(attempt.ack.is_some())+u32::from(attempt.known.is_some())+u32::from(attempt.cost.is_some()) || attempt.terminal.is_some()
                || attempt.before.journal!=self.path || attempt.before.origin.rid!=source.role().rid
                || attempt.before.origin.server!=source.role().server_id {return Err(Error::Pending);}
            let i=usize::from(handed);
            let proof=Terminal::RecheckedSweep{before_sha256:attempt.before.digest()?,
                role:facts[0].clone(),state:facts[1].clone(),second:handed.then(||facts[2].clone()),wallet:facts[2+i].clone(),clock:facts[3+i].clone()};
            if db.execute("UPDATE stonedun_attempts_v1 SET state='checked_sweep',terminal_json=?,version=version+1,updated=MAX(updated,?)
                WHERE id=? AND identity=? AND state=? AND version=? AND terminal_json IS NULL",
                params![raw(&proof)?,chrono::Utc::now().timestamp(),attempt.id,self.identity,attempt.state,attempt.version]).map_err(|_|Error::Storage)?!=1 {return Err(Error::Changed);}
            scan_rows(db,true)?;
            current()
        }).map_err(|e|format!("原扫荡记录和当前次数未核清：{e:?}"))
    }
    pub(crate) fn preflight_original_stonedun(
        &self, source: &StonedunSourceContext,
    ) -> Result<(), Error> {
        source.check_current().map_err(|_| Error::Changed)?;
        if self.identity != source.identity()
            || self.path != source.journal_path()
        { return Err(Error::Changed); }
        self.check_bound_role(source.role().rid, &source.role().server_id)?;
        self.checked_paths()?;
        if self.path.try_exists().map_err(|_| Error::Storage)? {
            let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|_| Error::Storage)?;
            db.busy_timeout(Duration::from_secs(5)).map_err(|_| Error::Storage)?;
            Journal::schema(&db)?;
            if let Some(day)=source.manual_sweep_day().map_err(|_|Error::Changed)? {
                // Preflight is read-only. Reservation rechecks the actual quote below.
                let owner=self.role_owner.as_ref().ok_or(Error::Proof)?;
                check_role_reservation(&db, &owner.for_free_sweep(day))?;
            } else {
                check_journal_reservation(&db,self)?;
            }
            foreign_in(&db, &self.identity)?;
        }
        source.check_current().map_err(|_| Error::Changed)
    }
}
