//! Original actclaim's one group-wide free gift command, including actual subsets.
//! Reuses the existing ThemeGift canonical receipt namespace and real work exit.
use super::*;
impl Engine<'_>{
    pub(super) async fn theme_composite_gifts(&self,dry:bool,role:&Role)->ResultSummary{
        let mut result=ResultSummary::new("ts");let mut left=0usize;
        let work=async{
            let track=self.composite.as_ref().ok_or("原主题总领奖track缺失")?;let stage=track.scope();stage.current(self.session)?;
            let crate::festivalclaim::Route::Theme{group}=stage.stage().route else{return Err("原主题复合group缺失".into());};
            if stage.stage().phase!=crate::festivalclaim::Phase::ThemeGift{return Err("原主题礼包phase不符".into());}
            if !dry{self.receipt_journal().ensure_clear_with_approval(self.identity,"ts",self.full_approval)?;}rules()?;
            let started=self.clock().await?;let wire_scope=self.mutation_scope(role,started)?;self.theme_role(role).await?;
            let mut scope=Scope{started,epoch:self.session.activity_epoch(),catalog:vec![],expires_at:None};
            let catalog=catalog(&self.codec,&self.theme_read(&scope,role,Read::Catalog,&mut result).await?)?;scope.catalog=catalog.stamp;
            let event=catalog.events.into_iter().find(|event|event.group.group_id==group).ok_or("原主题组已消失")?;
            let expected=stage.stage().event.as_ref().ok_or("原主题活动缺失")?;
            if event.stamp.bid!=expected.bid||event.stamp.camp_id!=expected.camp||event.stamp.cli_type!=expected.cli||u32::from(event.stamp.panel_type)!=expected.panel{return Err("原主题活动身份变化".into());}
            let expiry:Expiry=serde_json::from_value(self.theme_read(&scope,role,Read::Expiry(group),&mut result).await?).map_err(|_|"原主题截止期缺失")?;
            if i64::from(expiry.end_time)<=self.theme_scope(&scope,role,None).await?{return Ok::<(),String>(());}
            let expiry=expiry.end_time;scope.expires_at=Some(expiry);
            let before_stars=stars(self.theme_read(&scope,role,Read::Stars(group),&mut result).await?)?;
            let before=gifts(self.theme_read(&scope,role,Read::Gifts(group),&mut result).await?)?;let ready=before.ready()?;left=ready.len();
            if dry||ready.is_empty(){self.daily_remaining("ts",left)?;return Ok(());}
            self.theme_context(&scope,role,&event,expiry,&mut result).await?;
            let proposal=crate::festivalclaim::theme_gift_proposal(group,&serde_json::to_value(&before).map_err(|_|"原主题页面编码失败")?)?.ok_or("原主题礼包实际计划缺失")?;
            let baseline=self.composite_baseline(role).await?;
            use sha2::Digest;
            let digest=format!("{:x}",sha2::Sha256::digest(serde_json::to_vec(&before).map_err(|_|"原主题礼包周期编码失败")?));
            let receipt_cycle=format!("{}-composite-gifts-{digest}",cycle(&event,expiry));
            let proof=json!({"event":event.stamp,"expiry":expiry,"stars":before_stars,"gifts":before,"readyFreeGiftIds":ready,"wholeGroupCommand":true});
            let now=self.theme_scope(&scope,role,Some(expiry)).await?;
            let mut permit=self.receipt_journal().reserve(self.identity,FreeAction::ThemeGift(u32::from(group)),&receipt_cycle,now,&proof)?;permit.prepare_send(now)?;
            let preflight=async{
                self.theme_context(&scope,role,&event,expiry,&mut result).await?;
                let fresh_stars=stars(self.theme_read(&scope,role,Read::Stars(group),&mut result).await?)?;
                let fresh=gifts(self.theme_read(&scope,role,Read::Gifts(group),&mut result).await?)?;
                if fresh!=before||fresh_stars!=before_stars{return Err("原主题礼包完整页面在保留期间变化".into());}
                let mut constraints=Constraints::role_day();constraints.pin_catalog(scope.epoch)?;constraints.bound_absolute_expiry(expiry)?;
                self.mutation_guard(&wire_scope,&constraints).await
            }.await;
            let guard=match preflight{Ok(guard)=>guard,Err(cause)=>{permit.cancel_prepared_unsent()?;return Err(cause);}};
            let packet=permit.send_prepared_guarded(self.session,&guard,self.cancel).await.map_err(|error|error.detail)?;
            let ack:Ack=serde_json::from_value(Self::ack(packet.clone())?).map_err(|_|"原主题礼包应答缺失")?;
            let after=gifts(self.theme_read(&scope,role,Read::Gifts(group),&mut result).await?)?;
            let after_stars=stars(self.theme_read(&scope,role,Read::Stars(group),&mut result).await?)?;
            self.theme_context(&scope,role,&event,expiry,&mut result).await?;
            if after_stars!=before_stars{return Err("原主题礼包领取期间升星或付费状态变化".into());}
            if ack.code==0{if after!=before{return Err("原主题拒绝与礼包状态冲突，保持待核实".into());}permit.reject(&json!({"before":proof,"ack":ack,"after":after}))?;return Err("原主题礼包被明确拒绝".into());}
            if ack.code!=1{return Err("原主题礼包受理未知，保持待核实".into());}
            for row in &before.gift_list{if !ready.contains(&row.id)&&after.gift_list.iter().find(|fresh|fresh.id==row.id)!=Some(row){return Err("未ready、付费或旧已领主题礼包发生变化".into());}}
            let actual=serde_json::to_value(&after).map_err(|_|"原主题末态编码失败")?;let awards=proposal.settled_awards(&actual,0)?;
            let delivery=self.composite_credit(&baseline,role,&packet,&awards).await?.ok_or("原主题真实到账事实缺失")?;
            permit.confirm(&json!({"before":proof,"ack":ack,"after":after,"afterStars":after_stars,"delivery":delivery,"actualSubset":awards}))?;
            result.done=1;left=after.ready()?.len();self.daily_remaining("ts",left)?;
            result.evidence.push(json!({"group":group,"confirmed":true,"actualSubset":awards,"delivery":delivery,"remainingFreeGifts":left}));Ok(())
        }.await;
        self.daily_end("ts",work.is_ok());result.remaining_rewards=left;
        match work{Ok(())=>{result.kind=if dry{Kind::Queried}else if result.done>0{Kind::Completed}else{Kind::Ready};result.detail=format!("主题免费礼包独立确认{}次，仍可领{left}项",result.done);result},Err(cause)=>result.failed(cause)}
    }
}
