//! Original selected equipment bag read, retained through the 250ms quiet window.
use super::*;
impl Actor{
    #[inline(never)]
    pub(super) fn selected_equipment_inventory<'a>(&'a mut self,admission:&'a ServerSelectedDailyAdmission,cancel:&'a CancellationToken,closed:bool)
        ->std::pin::Pin<Box<impl std::future::Future<Output=Result<native::InventoryWindow,Error>>+Send+'a>>{
        Box::pin(self.selected_equipment_inventory_inner(admission,cancel,closed))
    }
    async fn selected_equipment_inventory_inner(&mut self,admission:&ServerSelectedDailyAdmission,cancel:&CancellationToken,closed:bool)->Result<native::InventoryWindow,Error>{
        let(guard,_)=self.selected_daily_context(admission,cancel,closed).map_err(Error::before)?;
        let permit=guard.account_send_permit().map_err(Error::before)?;
        let request_cursor=self.sequence;let body=self.codec.encode(10501,&json!({})).map_err(|_|Error::before(Cause::InvalidPacket))?;
        let spec=RequestSpec{command:10501,expected:10501,effect:Effect::ReadOnly,timeout:Duration::from_secs(9)};
        self.trace.begin(ClosePhase::Request,CloseStage::Encoding);let stop=self.stop.clone();let diagnostic=self.diagnostic.clone();
        let work=async{
            let sent=self.send(10501,&body).await;drop(permit);sent.map_err(|failure|TerminalFailure::after(failure,Effect::ReadOnly))?;
            let mut related=0;let mut due=None;
            loop{
                self.selected_daily_context(admission,cancel,closed).map_err(|cause|TerminalFailure::after(cause.into(),Effect::ReadOnly))?;
                let frames=self.selected_daily_frames(request_cursor).map_err(|cause|TerminalFailure::after(cause.into(),Effect::ReadOnly))?;
                let count=frames.iter().filter(|frame|matches!(frame.command,10501|10505)).count();
                if count!=related{related=count;due=Some(Instant::now()+Duration::from_millis(250));}
                if related>0&&due.is_some_and(|end|Instant::now()>=end){
                    if !self.buffer.is_empty(){return Err(TerminalFailure::after(Cause::InvalidPacket.into(),Effect::ReadOnly));}
                    let window=native::InventoryWindow{request_cursor,end_cursor:self.sequence,frames};
                    window.totals(&self.codec).map_err(|_|TerminalFailure::after(Cause::InvalidPacket.into(),Effect::ReadOnly))?;return Ok(window);
                }
                self.trace.stage(if related>0{CloseStage::BagQuietWindow}else{CloseStage::AwaitingReply});
                if let Some(end)=due{
                    tokio::select!{biased;
                        _=tokio::time::sleep_until(end)=>continue,
                        packet=self.read_actor_packet()=>self.remember(packet.map_err(|failure|TerminalFailure::after(failure,Effect::ReadOnly))?).map_err(|failure|TerminalFailure::after(failure,Effect::ReadOnly))?,
                    }
                }else{
                    let packet=self.read_actor_packet().await.map_err(|failure|TerminalFailure::after(failure,Effect::ReadOnly))?;
                    self.remember(packet).map_err(|failure|TerminalFailure::after(failure,Effect::ReadOnly))?;
                }
            }
        };
        let result=tokio::select!{biased;
            _=stop.cancelled()=>Err(TerminalFailure::cancelled(diagnostic.stop_reason(),Effect::ReadOnly)),
            _=cancel.cancelled()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::ReadOnly)),
            result=tokio::time::timeout(spec.timeout,work)=>match result{Ok(value)=>value,Err(_)=>Err(TerminalFailure::timeout(Effect::ReadOnly))},
        };
        self.terminal_result(ClosePhase::Request,spec,result)
    }
}
