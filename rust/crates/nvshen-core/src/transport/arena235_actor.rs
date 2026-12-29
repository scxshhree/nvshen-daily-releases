use super::*;

impl Actor {

    #[cfg(all(test,windows))]
    pub(in crate::transport) fn arena235_cw_event(&self,stage:&'static str,fixed_end:Option<Instant>){
        let Some(state)=self.arena235.as_ref()else{return;};let now=Instant::now();
        let query=state.query.as_ref();let anchor=query.and_then(|query|query.last_received);
        let left=|end:Instant|if end>=now{end.duration_since(now).as_micros()as i128}else{-(now.duration_since(end).as_micros()as i128)};
        cw_diagnostics::event(cw_diagnostics::Event{stage,command:query.map(|query|query.command),query_age_us:query.map(|query|now.saturating_duration_since(query.began).as_micros()),
            anchor_from_query_us:query.and_then(|query|anchor.map(|(_,at)|at.saturating_duration_since(query.began).as_micros())),
            quiet_age_us:anchor.map(|(_,at)|now.saturating_duration_since(at).as_micros()),fixed_end_left_us:fixed_end.map(left),sequence:self.sequence,state_cursor:state.cursor,
            anchor_sequence:anchor.map(|(sequence,_)|sequence),reply_count:query.map(|query|query.replies.len()),buffered:self.buffer.len(),queued_controls:state.controls.len(),state_failure:state.failure,
            native_age_us:self.native_clock.as_ref().map(|clock|clock.sampled_at_for_test().elapsed().as_micros()),progress_age_us:state.progress_at.map(|at|now.saturating_duration_since(at).as_micros()),
            battle_end_left_us:state.battle_window.as_ref().map(|window|left(window.end))});
    }
    pub(super) fn arena235_check(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause> {
        self.arena235_check_inner(control,refresh,drain,true)
    }
    pub(super) fn arena235_read_poll(&mut self,refresh:bool,drain:bool)->Result<(),Cause> {
        self.arena235_check_inner(false,refresh,drain,false)
    }
    fn arena235_check_inner(&mut self,control:bool,refresh:bool,drain:bool,full:bool)->Result<(),Cause> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("actor.check");
        let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure {return Err(cause);}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()
            ||!invocation.reply_live.load(Ordering::SeqCst)||self.stop.is_cancelled() {return Err(Cause::Cancelled);}
        #[cfg(all(test,windows))] let deep_deadline_r1_check_pre=crate::transport::arena235::cost235_test("actor.check.invocation-before");
        // Without a drain this is one synchronous check of the same owner.
        // Keep a full check on both sides of a drain, which can consume frames.
        if full {invocation.current().map_err(|_reason|{
            #[cfg(all(test,windows))]{self.arena235_cw_event("check-invocation-before-refused",None);cw_diagnostics::note("invocation-before",&_reason);}
            Cause::ScopeChanged
        })?;} else {invocation.admission.live().map_err(|_|Cause::ScopeChanged)?;}
        #[cfg(all(test,windows))] drop(deep_deadline_r1_check_pre);
        #[cfg(all(test,windows))] let deep_deadline_r1_check_drain=crate::transport::arena235::cost235_test("actor.check.drain-optional");
        if drain {self.drain_recruit_input().map_err(|e|{
            #[cfg(all(test,windows))]{self.arena235_cw_event("check-optional-drain-refused",None);cw_diagnostics::note("optional-drain",&format!("{e:?}"));}
            e.cause
        })?;}
        #[cfg(all(test,windows))] drop(deep_deadline_r1_check_drain);
        if !self.buffer.is_empty()&&drain {return Err(Cause::ScopeChanged);}
        let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.cursor!=self.sequence {return Err(Cause::ScopeChanged);}
        if let Some(cause)=state.failure {return Err(cause);}
        #[cfg(all(test,windows))] let deep_deadline_r1_check_admission=crate::transport::arena235::cost235_test("actor.check.admission-clock");
        invocation.admission.check_actor_clock(&self.codec,self.session_nonce,self.latest_role.as_ref(),
            self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst),control,refresh).map_err(|cause|{
            #[cfg(all(test,windows))]{self.arena235_cw_event("check-original-admission-refused",None);cw_diagnostics::note("admission",&cause.to_string());}
            cause
        })?;
        #[cfg(all(test,windows))] drop(deep_deadline_r1_check_admission);
        #[cfg(all(test,windows))] let deep_deadline_r1_check_deadline=crate::transport::arena235::cost235_test("actor.check.deadline");
        if Instant::now()>=invocation.admission.deadline()? {return Err(Cause::ScopeChanged);}
        #[cfg(all(test,windows))] drop(deep_deadline_r1_check_deadline);
        #[cfg(all(test,windows))] let deep_deadline_r1_check_post=crate::transport::arena235::cost235_test("actor.check.invocation-after");
        if full&&drain {invocation.current().map_err(|_reason|{
            #[cfg(all(test,windows))]{self.arena235_cw_event("check-invocation-after-refused",None);cw_diagnostics::note("invocation-after",&_reason);}
            Cause::ScopeChanged
        })?;} else {invocation.admission.live().map_err(|_|Cause::ScopeChanged)?;}
        self.arena235_wait_current90().map_err(|cause|{
            #[cfg(all(test,windows))]{self.arena235_cw_event("check-original-battle-idle-bound-refused",None);cw_diagnostics::note("battle-idle-bound",&cause.to_string());}
            cause
        })
    }
    fn arena235_final(&mut self,owner:&AttemptOwner235,own_output:bool)->Result<(),Cause> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("actor.final");
        let invocation=&owner.0.invocation;
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()
            ||!invocation.reply_live.load(Ordering::SeqCst)||self.stop.is_cancelled() {return Err(Cause::Cancelled);}
        if self.arena235.as_ref().is_none_or(|state|!Arc::ptr_eq(&state.invocation,invocation)) {
            return Err(Cause::ScopeChanged);
        }
        // This attempt has not written anything yet. Drain under its live
        // owner, then check the durable inputs and clock once at the send gate.
        self.arena235_check_inner(true,false,true,false)?;
        self.arena235_check(true,false,false)?;
        let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
        if !state.invocation.admission.same(&owner.0.invocation.admission)
            ||state.attempt.as_ref().is_none_or(|original|!Arc::ptr_eq(&original.0,&owner.0))
            ||self.sequence!=owner.0.before.cursor()||!self.buffer.is_empty()
            ||owner.0.collected_at.elapsed()>=crate::run_scope::live_window(15, 60)
            ||owner.0.selected_at.elapsed()>=crate::run_scope::live_window(10, 45)
            ||(!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0) {
            #[cfg(all(test,windows))] cw_diagnostics::note("final-owner-bound",&format!(
                "collected_ms={} selected_ms={} sequence={} expected={} buffered={} wire={}",
                owner.0.collected_at.elapsed().as_millis(),owner.0.selected_at.elapsed().as_millis(),
                self.sequence,owner.0.before.cursor(),self.buffer.len(),owner.0.wire.load(Ordering::SeqCst)));
            return Err(Cause::ScopeChanged);
        }
        if let Some(query)=&state.query {
            if query.command!=20203||query.floor!=self.sequence||query.body!=self.codec.encode(20203,&owner.plan().values()).map_err(|_|Cause::InvalidPacket)? {return Err(Cause::ScopeChanged);}
            if Instant::now()>=query.began+Duration::from_secs(6) {return Err(Cause::Timeout);}
        }
        Ok(())
    }
    pub(in crate::transport) fn arena235_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure> {
        let Some(state)=&self.arena235 else {return Ok(None);};
        let invocation=state.invocation.clone();
        if let Some((control,original))=&state.control {
            if command!=*control||body!=original {return Err(Cause::ScopeChanged.into());}
            if state.control_end.is_none_or(|end|Instant::now()>=end) {return Err(Cause::Timeout.into());}
            // The full check runs in arena235_sending with this permit held.
            self.arena235_check_inner(true,false,false,false).map_err(Failure::from)?;
            return invocation.admission.read_send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged));
        }else{
            let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written {return Err(Cause::ScopeChanged.into());}
            if matches!(command,20206|20207) {
                let owner=state.control_owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();
                self.arena_control_final(&owner,false).map_err(Failure::from)?;
            }else if command==20203 {
                let owner=state.attempt.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();
                self.arena235_final(&owner,false).map_err(Failure::from)?;
            }else if self.arena235_fixed_read() {
                self.arena235_read_poll(command==1199,false).map_err(Failure::from)?;
                return invocation.admission.read_send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged));
            }else{self.arena235_check(false,command==1199,false).map_err(Failure::from)?;}
        }
        invocation.admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))
    }
    fn arena235_fixed_read(&self)->bool {
        self.arena235.as_ref().is_some_and(|state|
            state.read_assembly.is_some() && (state.battle_window.is_none() ||
                state.controls.is_empty() && state.attempt.as_ref().is_some_and(|owner|
                    state.frames.iter().any(|packet|packet.sequence>owner.0.before.cursor()&&packet.command==20210))))
    }
    pub(in crate::transport) fn arena235_signing_time(&self,command:u16,body:&[u8])->Result<Option<u32>,Failure> {
        let Some(state)=self.arena235.as_ref().filter(|_|matches!(command,20203|20206|20207)) else {return Ok(None);};
        let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;
        if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written {
            return Err(Cause::ScopeChanged.into());
        }
        // The receipt checks the request against this invocation's last native 1199.
        state.invocation.admission.mutation_signing_time(&self.codec,self.session_nonce,
            self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))
            .map(Some).map_err(Failure::from)
    }
    pub(in crate::transport) fn arena235_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure> {
        let Some(state)=&self.arena235 else {return Ok(());};
        if state.control.is_some() {
            if state.control_end.is_none_or(|end|Instant::now()>=end) {return Err(Cause::Timeout.into());}
            self.arena235_check(true,false,false).map_err(Failure::from)?;
            if self.arena235.as_ref().and_then(|state|state.control_end).is_none_or(|end|Instant::now()>=end) {return Err(Cause::Timeout.into());}
            return Ok(());
        }
        if matches!(command,20206|20207) {
            let owner=state.control_owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();
            let permit=state.control_permit.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();
            if owner.wire_state()!=0 {return Err(Cause::ScopeChanged.into());}
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            owner.enter_wire().map_err(Failure::from)?;
            let query=self.arena235.as_mut().and_then(|state|state.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if query.floor!=floor||query.body!=body||query.wire.is_some() {return Err(Cause::ScopeChanged.into());}
            query.wire=Some(wire.to_vec());
            self.arena_control_final(&owner,true).map_err(Failure::from)
        }else if command==20203 {
            let owner=state.attempt.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();
            let permit=state.permit.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();
            if owner.0.wire.load(Ordering::SeqCst)!=0 {return Err(Cause::ScopeChanged.into());}
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire).map_err(|_reason|{
                #[cfg(all(test,windows))] cw_diagnostics::note("wire-receipt",&_reason.to_string());
                Failure::from(Cause::ScopeChanged)
            })?;
            owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            // Real SQL waits are complete. Original source/input/control age still gate these bytes.
            self.arena235_final(&owner,true).map_err(Failure::from)
        }else{
            self.arena235_check(false,command==1199,false).map_err(Failure::from)?;
            let query=self.arena235.as_mut().and_then(|state|state.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if query.floor!=floor||query.body!=body||query.wire.is_some() {return Err(Cause::ScopeChanged.into());}
            query.wire=Some(wire.to_vec());Ok(())
        }
    }
    pub(in crate::transport) fn arena235_written(&mut self,command:u16)->Result<(),Failure> {
        let Some(state)=&mut self.arena235 else {return Ok(());};
        if let Some((control,_))=&state.control {
            if *control!=command {return Err(Cause::ScopeChanged.into());}state.control=None;state.control_end=None;return Ok(());
        }
        let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.written {return Err(Cause::ScopeChanged.into());}query.written=true;
        if matches!(command,20206|20207) {
            state.control_owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.mark_written().map_err(Failure::from)?;
        }
        if command==20203&&state.attempt.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.0.wire
            .compare_exchange(1,2,Ordering::SeqCst,Ordering::SeqCst).is_err() {return Err(Cause::ScopeChanged.into());}Ok(())
    }
    #[cfg(all(test,windows))]
    fn arena235_wait_diagnostic_r1(&self,point:&str,scheduled:Option<Instant>,packet:Option<u16>){
        let Some(state)=&self.arena235 else{return;};let Some(window)=&state.battle_window else{return;};let now=Instant::now();
        eprintln!("ARENA90_WAIT_R1 point={point}; packet={packet:?}; query={:?}; query_age_ms={:?}; progress_age_ms={:?}; battle_left_ms={:?}; wait_left_ms={:?}; wait_overrun_ms={:?}; controls={}; failure={:?}; cursor={}",
            state.query.as_ref().map(|query|query.command),state.query.as_ref().map(|query|now.saturating_duration_since(query.began).as_millis()),
            state.progress_at.map(|at|now.saturating_duration_since(at).as_millis()),window.end.checked_duration_since(now).map(|d|d.as_millis()),
            scheduled.and_then(|end|end.checked_duration_since(now)).map(|d|d.as_millis()),scheduled.and_then(|end|now.checked_duration_since(end)).map(|d|d.as_millis()),
            state.controls.len(),state.failure,state.cursor);
    }
    async fn arena235_receive(&mut self,end:Instant)->Result<(),Cause> {
        let refresh=self.arena235.as_ref().and_then(|state|state.query.as_ref()).is_some_and(|query|
            query.command==1199&&!query.replies.iter().any(|packet|packet.command==1199));
        // Receiving does not authorize a send. The full post-receive check
        // still runs before acting on combat frames or publishing results.
        self.arena235_read_poll(refresh,false)?;
        let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
        let invocation=state.invocation.clone();let stop=self.stop.clone();let input=self.stonedun_reads.input_counter();
        let end=end.min(invocation.admission.deadline()?);
        #[cfg(all(test,windows))]self.arena235_wait_diagnostic_r1("receive-enter",Some(end),None);
        let packet=tokio::select! {biased;
            _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
            _=stop.cancelled()=>return Err(Cause::Disconnected),
            result=tokio::time::timeout_at(end,self.read_actor_observed_packet(
                &input))=>
                match result {Ok(result)=>result.map_err(|e|e.cause)?,Err(_)=>{#[cfg(all(test,windows))]self.arena235_wait_diagnostic_r1("receive-timeout",Some(end),None);return Err(Cause::Timeout)}},
        };
        let received_at=Instant::now();
        #[cfg(all(test,windows))]self.arena235_wait_diagnostic_r1("packet-read",Some(end),Some(packet.command));
        self.remember_received_at(packet,received_at).map_err(|e|e.cause)?;
        #[cfg(all(test,windows))]
        if let Some(query)=self.arena235.as_ref().and_then(|state|state.query.as_ref()){
            if query.replies.iter().any(|reply|reply.command==query.command){quiet_received90(query.command,query.began,received_at);}
        }
        #[cfg(all(test,windows))]self.arena235_wait_diagnostic_r1("packet-remembered",Some(end),None);
        let refresh=self.arena235.as_ref().and_then(|state|state.query.as_ref()).is_some_and(|query|
            query.command==1199&&!query.replies.iter().any(|packet|packet.command==1199));
        // The already-written challenge only accumulates frames here. Its
        // controls and the final quiet barrier still require the full check.
        let challenge_in_flight=self.arena235.as_ref().and_then(|state|state.query.as_ref())
            .is_some_and(|query|query.command==20203&&query.written);
        if self.arena235_fixed_read()||challenge_in_flight {self.arena235_read_poll(refresh,false)}
        else {self.arena235_check(false,refresh,false)}
    }
    /// A complete active-battle clock query may see its next native progress
    /// in the kernel before Tokio has refreshed cached readiness. That is input
    /// for this same already-written read, not a new mutation permission.
    /// Return true only to await/remember that real Packet and restart quiet.
    fn arena235_clock_quiet_input(&mut self)->Result<bool,Failure> {
        let clock_read=self.arena235.as_ref().is_some_and(|state|
            state.battle_window.is_some()&&state.query.as_ref().is_some_and(|query|
                query.command==1199&&query.written&&query.replies.iter().any(|p|p.command==1199)));
        if !clock_read {self.drain_recruit_input()?;return Ok(false);}
        self.drain_scope_input()?;
        #[cfg(all(test,windows))]
        if let Some(state)=&self.arena235 {timing_point90("clock-quiet-native-peek90",state.invocation.admission.cancel());}
        #[cfg(windows)]
        let native={
            use std::os::windows::io::AsSocket;
            std::net::TcpStream::from(self.stream.as_socket().try_clone_to_owned()
                .map_err(|error|Failure::io(WireOperation::Read,&error,self.buffer.len()))?)
        };
        #[cfg(unix)]
        let native={
            use std::os::fd::AsFd;
            std::net::TcpStream::from(self.stream.as_fd().try_clone_to_owned()
                .map_err(|error|Failure::io(WireOperation::Read,&error,self.buffer.len()))?)
        };
        #[cfg(any(windows,unix))]
        match native.peek(&mut [0u8;1]) {
            Ok(0)=>{self.stonedun_reads.input_seen();Err(Failure::eof(self.buffer.len()))},
            Ok(_)=>{self.stonedun_reads.input_seen();Ok(true)},
            Err(error)if error.kind()==std::io::ErrorKind::WouldBlock=>Ok(false),
            Err(error)=>Err(Failure::io(WireOperation::Read,&error,self.buffer.len())),
        }
        #[cfg(not(any(windows,unix)))]
        {Err(Cause::ScopeChanged.into())}
    }
    pub(super) async fn arena235_query(&mut self,command:u16,values:Value)->Result<Vec<Packet>,Cause> {
        self.arena235_query_bound90(command,values,None).await
    }
    async fn arena235_query_bound90(&mut self,command:u16,values:Value,bound:Option<Instant>)->Result<Vec<Packet>,Cause> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("query.all");
        #[cfg(all(test,windows))]
        let _command_cost235=cost235_test(match command {1199=>"query.1199",10300=>"query.10300",20030=>"query.20030",
            20200=>"query.20200",20208=>"query.20208",20201=>"query.20201",20222=>"query.20222",10400=>"query.10400",
            10500=>"query.10500",20203=>"query.20203",20206=>"query.20206",20207=>"query.20207",_=>"query.other"});
        let fast_read=if let Some(assembly)=self.arena235.as_ref().and_then(|state|state.read_assembly.as_ref()) {
            if values!=json!({}) {return Err(Cause::ScopeChanged);}
            assembly.fast(command)?
        }else{false};
        let expected=match command {10300=>vec![10301,10302],10500=>vec![10500],1199|10400|20030|20060|20200|20201|20208|20222|20203|20206|20207=>vec![command],_=>return Err(Cause::ScopeChanged)};
        let fixed_read=self.arena235_fixed_read();
        if fixed_read {self.arena235_read_poll(command==1199,false)?;}
        else {self.arena235_check(command==20203,command==1199,false)?;}
        let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let began=Instant::now();let floor=self.sequence;
        let state=self.arena235.as_mut().ok_or(Cause::ScopeChanged)?;
        if state.query.is_some()||state.control.is_some() {return Err(Cause::ScopeChanged);}
        state.query=Some(Query235 {command,body:body.clone(),floor,began,expected,replies:Vec::new(),written:false,wire:None,last_received:None});
        let end=(began+Duration::from_secs(6)).min(state.invocation.admission.deadline()?);
        let invocation=state.invocation.clone();let stop=self.stop.clone();
        let send_end=self.arena235_wait_bound90(end,bound)?;if Instant::now()>=send_end{return Err(Cause::Timeout);}
        tokio::select! {biased;
            _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
            _=stop.cancelled()=>return Err(Cause::Disconnected),
            sent=tokio::time::timeout_at(send_end,Box::pin(self.send_inner(command,&body,invocation.asset_source)))=>match sent {Ok(result)=>result.map_err(|e|e.cause)?,Err(_)=>return Err(Cause::Timeout)},
        }
        loop {
            let receive_end=self.arena235_wait_bound90(end,bound)?;
            #[cfg(all(test,windows))]self.arena235_wait_diagnostic_r1("query-recomputed",Some(receive_end),None);
            if Instant::now()>=receive_end {
                #[cfg(all(test,windows))]
        self.arena235_cw_event("query-original-receive-end-expired",Some(receive_end));
                return Err(Cause::Timeout);
            }
            if command==20203 {self.arena235_controls(end).await?;}
            let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
            let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;
            let ready=query.expected.iter().all(|command|query.replies.iter().any(|p|p.command==*command));
            if ready {
                let original_last=query.last_received.ok_or(Cause::ScopeChanged)?;
                let at=original_last.1;
                if fast_read||Instant::now()>=at+QUIET235 {
                    let through=self.sequence;
                    #[cfg(all(test,windows))]
                    quiet_candidate90(command,began,at);
                    // Drain while the original query still owns every reply and
                    // receive instant, then retain the original fresh checks.
                    #[cfg(all(test,windows))]
        self.arena235_cw_event("quiet-first-drain-before",Some(end));
                    let native_pending=self.arena235_clock_quiet_input().map_err(|error|{
                        #[cfg(all(test,windows))]{self.arena235_cw_event("quiet-first-drain-refused",Some(end));cw_diagnostics::note("quiet-first-drain",&format!("{error:?}"));}
                        error.cause
                    })?;
                    if native_pending {
                        let limit=self.arena235_wait_bound90(end,bound)?;
                        self.arena235_receive(limit).await?;
                        continue;
                    }
                    #[cfg(all(test,windows))]
        self.arena235_cw_event("quiet-first-drain-after",Some(end));
                    if fixed_read {
                        // The fixed read already checked the invocation before sending;
                        // check it again when publishing the complete assembly.
                        self.arena235_read_poll(false,false)?;
                    } else {
                        self.arena235_check(false,false,false)?;
                    }
                    #[cfg(all(test,windows))]
        self.arena235_cw_event("quiet-original-fresh-after",Some(end));
                    // Fresh filesystem/account checks may take time. A packet
                    // consumed after them must restart quiet before any return.
                    #[cfg(all(test,windows))]
        self.arena235_cw_event("quiet-second-drain-before",Some(end));
                    let native_pending=self.arena235_clock_quiet_input().map_err(|error|{
                        #[cfg(all(test,windows))]{self.arena235_cw_event("quiet-second-drain-refused",Some(end));cw_diagnostics::note("quiet-second-drain",&format!("{error:?}"));}
                        error.cause
                    })?;
                    if native_pending {
                        let limit=self.arena235_wait_bound90(end,bound)?;
                        self.arena235_receive(limit).await?;
                        continue;
                    }
                    #[cfg(all(test,windows))]
        self.arena235_cw_event("quiet-second-drain-after",Some(end));
                    let limit=self.arena235_wait_bound90(end,bound)?;
                    let now=Instant::now();
                    if now>=limit {
                        #[cfg(all(test,windows))]
        self.arena235_cw_event("quiet-original-limit-expired",Some(limit));
                        return Err(Cause::Timeout);
                    }
                    let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
                    if let Some(cause)=state.failure{return Err(cause);}
                    let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;
                    if self.sequence!=through || query.last_received!=Some(original_last) {
                        #[cfg(all(test,windows))]
        self.arena235_cw_event("quiet-anchor-or-sequence-restart",Some(end));
                        continue;
                    }
                    if !self.buffer.is_empty(){return Err(Cause::ScopeChanged);}
                    if !fast_read&&now<at+QUIET235{continue;}
                    #[cfg(all(test,windows))]
                    quiet_completed90(command,began,original_last,now,fast_read);
                    let state=self.arena235.as_mut().ok_or(Cause::ScopeChanged)?;
                    let query=state.query.take().ok_or(Cause::ScopeChanged)?;
                    #[cfg(all(test,windows))]
                    cw_diagnostics::note("quiet-closed",&format!("command={command} began_elapsed_us={} last_sequence={} origin_from_query_us={} quiet_us={} fast={fast_read}",began.elapsed().as_micros(),original_last.0,original_last.1.saturating_duration_since(began).as_micros(),now.saturating_duration_since(original_last.1).as_micros()));
                    if command!=20203 {
                        let mut read=json!({"command":command,"body":query.body,"wire":query.wire.ok_or(Cause::ScopeChanged)?,
                            "floor":query.floor,"through":self.sequence,"written":query.written});
                        if let Some(assembly)=&mut state.read_assembly {
                            assembly.finish(command)?;read["assembly"]=json!(ASSEMBLY235);
                        }
                        state.reads.push(read);
                    }
                    return Ok(query.replies);
                }
                tokio::select! {biased;
                    _=tokio::time::sleep_until((at+QUIET235).min(receive_end))=>{},
                    result=self.arena235_receive(receive_end)=>{result?;},
                }
            }else{self.arena235_receive(receive_end).await?;}
            if Instant::now()>=end {
                #[cfg(all(test,windows))]
        self.arena235_cw_event("query-original6-expired",Some(end));
                return Err(Cause::Timeout);
            }
        }
    }
    pub(super) async fn arena235_before(&mut self)->Result<(domain::Before,Vec<Packet>,Vec<Value>,Instant),Cause> {
        let snapshot=self.arena235_read_snapshot().await?;
        // Delayed roster pushes can also overlap the post-fight read.
        // Keep all combat frames, but use a fresh, complete read for proof.
        if snapshot.1.iter().any(|p|p.command==11007)
            && self.arena235.as_ref().is_some_and(|s|s.control_owner.is_none() && s.control.is_none()) {
            let fresh=self.arena235_read_snapshot().await?;
            if fresh.1.iter().any(|p|p.command==11007) {return Err(Cause::ScopeChanged);}
            return Ok(fresh);
        }
        Ok(snapshot)
    }
    async fn arena235_read_snapshot(&mut self)->Result<(domain::Before,Vec<Packet>,Vec<Value>,Instant),Cause> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("phase.before");
        let collected_at=Instant::now();
        let state=self.arena235.as_mut().ok_or(Cause::ScopeChanged)?;
        if state.read_assembly.is_some()||state.query.is_some()||state.control.is_some() {return Err(Cause::ScopeChanged);}
        self.arena235_clock_turn().await.inspect_err(|e|eprintln!("arena clock before reads: {e:?}"))?;
        // Login pushes preceding the first request do not belong to its reply window.
        self.arena235.as_mut().ok_or(Cause::ScopeChanged)?.read_assembly=Some(ReadAssembly235::new());
        let floor=self.sequence;
        let read_floor=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        for (index,command) in READS235.into_iter().enumerate() {
            if index==READS235.len()-1 {self.arena235_clock_turn().await?;}
            self.arena235_query(command,json!({})).await.inspect_err(|e|eprintln!("arena read {command}: {e:?}"))?;
        }
        // The final1199 retains the complete250ms quiet barrier. Keep the
        // assembly closed during this last drain so no earlier reply can leak in.
        self.arena235_check(false,false,true)?;
        let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.read_assembly.as_ref().is_none_or(|assembly|!assembly.complete()) {return Err(Cause::ScopeChanged);}
        let packets=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();
        let before=domain::Before::observe(&self.codec,state.invocation.admission.role(),&packets).map_err(|_|Cause::InvalidPacket)?;
        if collected_at.elapsed()>=crate::run_scope::live_window(15, 60) {
            #[cfg(all(test,windows))]{self.arena235_cw_event("before-original15-expired",None);cw_diagnostics::note("before15",&format!("elapsed_us={}",collected_at.elapsed().as_micros()));}
            return Err(Cause::ScopeChanged);
        }
        let reads=state.reads[read_floor..].to_vec();
        self.arena235.as_mut().ok_or(Cause::ScopeChanged)?.read_assembly=None;
        Ok((before,packets,reads,collected_at))
    }
    fn arena235_wait_current90(&self)->Result<(),Cause>{
        let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
        let Some(window)=&state.battle_window else{return Ok(());};
        let end=self.arena235_wait_bound90(state.invocation.admission.deadline()?,Some(window.end))?;
        if Instant::now()>=end{return Err(Cause::Timeout);}Ok(())
    }
    // While a clock query is waiting, a real combat packet can renew idle20.
    // Recompute that one bound after each packet; never renew the battle90.
    fn arena235_wait_bound90(&self,end:Instant,battle:Option<Instant>)->Result<Instant,Cause>{
        let Some(battle)=battle else{return Ok(end);};
        let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
        let owner=state.attempt.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.frames.iter().any(|packet|packet.sequence>owner.0.before.cursor()&&packet.command==20210){return Ok(end);}
        Ok(end.min(battle).min(state.progress_at.ok_or(Cause::ScopeChanged)?+Duration::from_secs(20)))
    }
    async fn arena235_battle(&mut self)->Result<(),Cause> {
        #[cfg(all(test,windows))]
        let _cost235=crate::transport::arena235::cost235_test("phase.battle");
        let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
        let owner=state.attempt.as_ref().ok_or(Cause::ScopeChanged)?;
        let ack=state.frames.iter().find(|packet|packet.sequence>owner.0.before.cursor()&&packet.command==20203
            &&packet.data.as_ref().is_some_and(|value|value["code"]==1)).ok_or(Cause::ScopeChanged)?;
        let end=state.battle_window.as_ref().ok_or(Cause::ScopeChanged)?.deadline(owner.attempt(),ack.sequence)?
            .min(state.invocation.admission.deadline()?);
        loop {
            self.arena235_check(false,false,false)?;
            let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
            let owner=state.attempt.as_ref().ok_or(Cause::ScopeChanged)?;
            // remember() accepted this exact result inside both original
            // wait bounds. Its full independent postread remains mandatory.
            let result=state.frames.iter().any(|packet|packet.sequence>owner.0.before.cursor()&&packet.command==20210);
            if result&&state.controls.is_empty() {return Ok(());}
            let idle=(state.progress_at.ok_or(Cause::ScopeChanged)?+Duration::from_secs(20)).min(end);
            if Instant::now()>=idle {return Err(Cause::Timeout);}
            let refresh_at=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.observation(self.session_nonce)?
                .original_sampled_at()+Duration::from_secs(6);
            if Instant::now()>=refresh_at {self.arena235_query_bound90(1199,json!({}),Some(end)).await?;continue;}
            self.arena235_controls(idle).await?;
            let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
            let owner=state.attempt.as_ref().ok_or(Cause::ScopeChanged)?;
            if state.frames.iter().any(|packet|packet.sequence>owner.0.before.cursor()&&packet.command==20210) {return Ok(());}
            tokio::select! {biased;
                _=tokio::time::sleep_until(refresh_at.min(idle))=>{
                    if Instant::now()>=idle {return Err(Cause::Timeout);}
                    self.arena235_query_bound90(1199,json!({}),Some(end)).await?;
                },
                received=self.arena235_receive(idle)=>{received?;},
            }
        }
    }
    async fn arena235_controls(&mut self,original_end:Instant)->Result<(),Cause> {
        loop {
            let state=self.arena235.as_mut().ok_or(Cause::ScopeChanged)?;
            let Some((command,body))=state.controls.pop_front() else{return Ok(());};
            state.control=Some((command,body.clone()));
            let end=(Instant::now()+Duration::from_secs(6)).min(state.invocation.admission.deadline()?).min(original_end);
            if Instant::now()>=end {return Err(Cause::Timeout);}state.control_end=Some(end);
            let invocation=state.invocation.clone();let stop=self.stop.clone();
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                sent=tokio::time::timeout_at(end,self.send(command,&body))=>sent.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,
            }
        }
    }
    pub(in crate::transport) async fn arena235_message(&mut self,message:Message235)->bool {
        #[cfg(all(test,windows))]
        cost_diagnostics::begin();
        let Message235 {admission,cancel,recheck_only,reply,reply_live}=message;
        let initialized=(|| {
            if cancel.is_cancelled()||admission.cancel().is_cancelled()||!reply_live.load(Ordering::SeqCst)||self.stop.is_cancelled() {return Err(Cause::Cancelled);}
            if self.bossrealm.is_some()||self.endless2.is_some()||self.pyramid.is_some()||self.element.is_some()||self.heaven.is_some()||self.arena235.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some() {return Err(Cause::ScopeChanged);}
            admission.current().map_err(|_|Cause::ScopeChanged)?;
            let path=admission.journal_path();let journal=JournalCustody::capture(&path).map_err(|_|Cause::ScopeChanged)?;
            #[cfg(all(test,windows))]
            test_point235("journal-captured274");
            let legacy=admission.legacy_guard().map_err(|_|Cause::ScopeChanged)?;
            // Keep the original asset source for both sides of every fight.
            // A solicited first wallet must not become its own post-read.
            let asset_source=if self.latest_role.is_some() && self.latest_assets.as_ref().is_some_and(|s|s.data.is_some()) {
                AssetRead::SessionPair
            } else {AssetRead::Server};
            Ok(Arc::new(Invocation235 {admission,cancel,reply_live,recheck_only,run:uuid::Uuid::new_v4(),journal,legacy,asset_source}))
        })();
        let invocation=match initialized {Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
        self.arena235=Some(State235 {invocation:invocation.clone(),frames:Vec::new(),bytes:0,cursor:self.sequence,
            query:None,attempt:None,permit:None,controls:VecDeque::new(),control:None,failure:None,reads:Vec::new(),control_owner:None,control_permit:None,acknowledged:false,control_end:None,battle_initialized:false,read_assembly:None,battle_window:None,progress_at:None});
        #[cfg(all(test,windows))]
        cw_diagnostics::begin();
        let mut report=Report235::default();let result=self.arena235_owned(&invocation,&mut report,recheck_only).await;
        #[cfg(all(test,windows))]
        if let Err(cause)=&result {
            let now=Instant::now();let deadline=invocation.admission.deadline().ok();
            let query=self.arena235.as_ref().and_then(|state|state.query.as_ref());
            eprintln!("[arena-runtime-fix] cause={cause:?} settled={} wins={} refreshed={} deadline_remaining_ms={:?} deadline_overrun_ms={:?} query={:?} query_age_ms={:?} native_clock_age_ms={:?} buffered_bytes={}",
                report.settled,report.wins,report.refreshed,
                deadline.and_then(|end|end.checked_duration_since(now)).map(|age|age.as_millis()),
                deadline.and_then(|end|now.checked_duration_since(end)).map(|age|age.as_millis()),
                query.map(|query|query.command),query.map(|query|query.began.elapsed().as_millis()),
                self.native_clock.as_ref().map(|clock|clock.sampled_at_for_test().elapsed().as_millis()),self.buffer.len());
        }
        let mut entered=false;
        if let Some(state)=&self.arena235 {
            entered=state.attempt.as_ref().is_some_and(|owner|owner.0.wire.load(Ordering::SeqCst)!=0);
            if result.is_err() {
                if !entered {if let Some(permit)=&state.permit {let _=permit.lock().map(|mut permit|permit.not_sent());}}
                if let Some(owner)=&state.attempt {
                    let role=owner.role();
                    let observed=owner.identity().and_then(|identity|Journal::for_role(owner.path(),&identity,role.rid,&role.server_id)
                        .map_err(|e|e.to_string())).and_then(|journal|journal.observe_arena235(owner).map_err(|e|e.to_string()));
                    match observed {
                        Ok(Some(phase))=>{report.pending=!matches!(phase.as_str(),"complete"|"not_sent");},
                        Ok(None)=>{report.pending=entered;},
                        Err(_)=>{report.pending=true;report.observation_uncertain=true;},
                    }
                }
            }
        }
        if let Some(state)=&self.arena235 {
            if let Some(owner)=&state.control_owner {
                let control_entered=owner.wire_state()!=0;entered|=control_entered;
                if result.is_err() {
                    if !control_entered {
                        if let Some(permit)=&state.control_permit {
                            if permit.lock().map_err(|_|Cause::ScopeChanged).and_then(|mut permit|permit.not_sent().map_err(|_|Cause::ScopeChanged)).is_err() {
                                report.pending=true;report.observation_uncertain=true;
                            }
                        }
                    }else {report.pending=true;}
                }
            }
        }
        #[cfg(all(test,windows))]
        cost_diagnostics::report();
        #[cfg(all(test,windows))]
        {self.arena235_cw_event("message-result-before-release",None);cw_diagnostics::report(&result);}
        if let Err(cause)=result {
            if let Some(state)=&self.arena235 {
                let stage=if let Some(query)=&state.query {format!("请求 {}",query.command)}
                    else if state.attempt.is_some() && state.permit.is_none() {"挑战登记".to_owned()}
                    else if state.attempt.is_some() && !entered {"挑战发送前检查".to_owned()}
                    else if entered {"挑战结算".to_owned()} else {"读取挑战条件".to_owned()};
                report.stopped.get_or_insert_with(||format!("{stage}：{cause}"));
            }
            report.stopped.get_or_insert_with(||cause.to_string());
        }
        self.arena235=None;
        let fatal=entered&&report.stopped.is_some();
        if fatal&&self.diagnostic.get().is_none() {
            let _:Result<(),Error>=self.terminal_result(ClosePhase::Request,
                RequestSpec {command:20203,expected:20203,effect:Effect::Mutation,timeout:Duration::from_secs(6)},
                Err(TerminalFailure::after(Cause::ScopeChanged.into(),Effect::Mutation)));
        }
        let _=reply.send(Ok(report));fatal
    }
    async fn arena235_owned(&mut self,invocation:&Arc<Invocation235>,report:&mut Report235,recheck_only:bool)->Result<(),Cause> {
        let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        let role=invocation.admission.role();
        let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        let journal=if invocation.admission.daily_owner315().is_some() {
            journal.daily_arena_scope(invocation.admission.day()?)
        } else {journal};
        if invocation.admission.legacy_pending().map_err(|_|Cause::ScopeChanged)? {report.pending=true;report.stopped=Some("Original legacy arena battle is unresolved".into());return Ok(());}
        let legacy_wins=invocation.admission.legacy_wins(invocation.admission.day()?).map_err(|_|Cause::ScopeChanged)?;
        if journal.arena235_pending().map_err(|e|{Cause::ScopeChanged})? {
            report.pending=true;
            if !recheck_only && (invocation.admission.daily_owner315().is_none() || !crate::spending::is_full_approval_active()) {return Ok(());}
            let (_,packets,reads,_)=self.arena235_before().await.map_err(|e|{e})?;
            match journal.recheck_arena_attack(invocation.admission.day()?,&packets,&reads,||invocation.current()) {
                Ok(true) if !journal.arena235_pending().map_err(|_|Cause::ScopeChanged)? => {
                    report.pending=false;
                    report.facts.push(json!({"status":"previous-attack-rechecked","grantsReplay":false}));
                }
                Err(reason)=>{report.stopped=Some(reason);return Ok(());}
                _=>{
                    report.facts.push(json!({"status":"previous-arena-unresolved","grantsReplay":false}));
                    report.stopped=Some("旧竞技场记录待核实，本轮未发起挑战".into());
                    return Ok(());
                },
            }
        }
        if recheck_only {return Ok(());}
        let goals=invocation.admission.execution_goals();
        let options=goals.effective();
        let count=|key:&str,default:u64,max:u64|options.get(key).map_or(Ok(default),|value|
            value.as_u64().filter(|v|*v<=max).ok_or(Cause::InvalidPacket));
        let flag=|key:&str,default:bool|options.get(key).map_or(Ok(default),|value|value.as_bool().ok_or(Cause::InvalidPacket));
        let times=count("times",3,10)?;let mut limit=count("max_fights",6,12)?;
        let saved_buy_limit=domain::completion::buy_limit(options).map_err(|_|Cause::InvalidPacket)?;
        let daily_only=flag("daily_only",true)?;let daily_five=flag("daily_five",false)?;
        let target_wins=if options.get("target_wins").is_some()||daily_five {Some(count("target_wins",5,12)?)}else{None};
        let target_fights=if target_wins.is_none() {Some(count("target_fights",times,12)?)}else{None};
        if limit==0||target_wins==Some(0)||target_fights==Some(0) {report.goal_reached=true;return Ok(());}
        // No ticket, opponent or wallet is needed to verify an already
        // completed daily goal. Unsettled battles were handled above.
        if goals.is_daily() && daily_five && options.get("dry_run")!=Some(&json!(true)) {
            let day=invocation.admission.day()?;
            let (native_wins,fights)=journal.arena235_daily_counts(day).map_err(|_|Cause::ScopeChanged)?;
            let wins=legacy_wins.checked_add(native_wins).ok_or(Cause::ScopeChanged)?;
            limit=limit.saturating_sub(u64::from(fights));
            let enough_wins=u64::from(wins)>=target_wins.unwrap_or(5);
            if enough_wins || limit==0 {
                self.arena235_clock_turn().await?;
                let clock=self.arena235_query(1199,json!({})).await?;
                let daily=self.arena235_query(10400,json!({})).await?;
                self.arena235_check(false,false,true)?;
                let ([clock],[daily])=(clock.as_slice(),daily.as_slice()) else {return Err(Cause::InvalidPacket);};
                let at=clock.data.as_ref().and_then(|v|v["time"].as_i64()).ok_or(Cause::InvalidPacket)?;
                if crate::spending::server_day(at).ok()!=Some(day) || daily.sequence<=clock.sequence {
                    return Err(Cause::ScopeChanged);
                }
                let quests=daily.data.as_ref().and_then(|v|v["quest_list"].as_array()).ok_or(Cause::InvalidPacket)?;
                let mut matching=quests.iter().filter(|q|q["id"]==90005);
                let finish=matching.next().and_then(|q|q["finish"].as_u64()).ok_or(Cause::InvalidPacket)?;
                if matching.next().is_some() || finish>2 {return Err(Cause::InvalidPacket);}
                report.recorded_at315=Some(at);
                report.daily_complete=matches!(finish,1|2);
                report.goal_reached=report.daily_complete && enough_wins;
                report.facts.push(json!({"status":"daily-wins-rechecked","confirmedWins":wins,
                    "dailyFinish":finish,"checkedAt":at,"grantsReplay":false}));
                if !enough_wins {
                    report.stopped=Some(format!("当天已确认 {fights} 场、{wins} 胜，达到竞技场场次上限"));
                } else if !report.daily_complete {
                    report.stopped=Some("竞技场胜场已足，游戏日常进度尚未确认，未重复挑战".into());
                }
                return Ok(());
            }
        }
        let mut seen=std::collections::BTreeSet::new();
        let mut post_read=None;
        for _ in 0..limit {
            let (mut before,mut packets,mut reads,mut collected_at)=match post_read.take() {
                Some(snapshot)=>snapshot,
                None=>self.arena235_before().await?,
            };
            report.recorded_at315=Some(i64::from(before.server_now()));
            if daily_only||goals.is_daily() {
                let daily=packets.iter().find(|packet|packet.command==10400).and_then(|packet|packet.data.as_ref()).ok_or(Cause::InvalidPacket)?;
                let quests=daily["quest_list"].as_array().ok_or(Cause::InvalidPacket)?;
                let matching=quests.iter().filter(|quest|quest["id"]==90005).collect::<Vec<_>>();
                if matching.len()!=1 {return Err(Cause::InvalidPacket);}
                match matching[0]["finish"].as_u64() {
                    Some(1|2)=>{report.daily_complete=true;if daily_only {report.goal_reached=true;return Ok(());}},
                    Some(0)=>{report.daily_complete=false;},_=>return Err(Cause::InvalidPacket),
                }
            }
            let wins=if daily_five {legacy_wins.checked_add(journal.arena235_wins(invocation.admission.day()?).map_err(|_|Cause::ScopeChanged)?).ok_or(Cause::ScopeChanged)?}else{report.wins};
            if target_wins.is_some_and(|target|u64::from(wins)>=target)
                ||daily_five&&u64::from(wins)>=target_wins.unwrap_or(5)
                ||target_fights.is_some_and(|target|u64::from(report.settled)>=target) {report.goal_reached=true;return Ok(());}
            if !before.can_enter().map_err(|_|Cause::InvalidPacket)? {return Ok(());}
            if before.free()==0&&before.tickets().map_err(|_|Cause::InvalidPacket)?==0&&options.get("dry_run")!=Some(&json!(true)) {
                if u64::from(report.bought)>=saved_buy_limit {
                    if !goals.is_daily()&&!daily_five&&report.settled==0&&report.bought==0
                        &&report.refreshed==0&&before.ticket_absence().map_err(|_|Cause::ScopeChanged)? {
                        report.idle_reason=Some("競技場本轮没有免费次数或挑战券，未发起挑战");
                    }
                    return Ok(());
                }
                if !before.ticket_absence().map_err(|_|Cause::ScopeChanged)? {
                    report.facts.push(json!({"status":"ticket-absence-unconfirmed","grantsReplay":false}));
                    report.stopped=Some("原生背包未证明挑战券为零，保存的购买上限仍保留，未发起购买".into());return Ok(());
                }
                let facts=self.arena_control(invocation,&journal,domain::completion::ControlKind::Buy,report.bought,&seen,
                    before,packets,reads,collected_at).await?;
                report.bought+=1;report.facts.push(facts);
                (before,packets,reads,collected_at)=self.arena235_before().await?;
            }
            if !before.has_opponents()&&!goals.is_daily()&&!daily_five&&options.get("dry_run")!=Some(&json!(true))
                &&report.settled==0&&report.bought==0&&report.refreshed==0 {
                report.idle_reason=Some("競技場本轮没有可挑战对手，未发起挑战");
                return Ok(());
            }
            if before.exhausted(&seen)&&options.get("dry_run")!=Some(&json!(true)) {
                self.arena_refresh_wait(invocation,&before).await?;
                (before,packets,reads,collected_at)=self.arena235_before().await?;
                let facts=self.arena_control(invocation,&journal,domain::completion::ControlKind::Refresh,report.bought,&seen,
                    before,packets,reads,collected_at).await?;
                report.refreshed+=1;report.facts.push(facts);seen.clear();
                (before,packets,reads,collected_at)=self.arena235_before().await?;
                if !before.has_opponents() {return Ok(());}
            }
            let profile=goals.evidence();
            let Some(plan)=before.plan_excluding_profile(invocation.admission.options(),&seen,profile.as_ref()).map_err(|_|Cause::InvalidPacket)? else{
                report.facts.push(json!({"status":"native-no-op","before":before.evidence(),"grantsReplay":false}));
                return Ok(());
            };
            let owner=AttemptOwner235(Arc::new(OriginalAttempt235 {invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),
                before,packets,reads,plan,collected_at,selected_at:Instant::now(),wire:AtomicU8::new(0)}));
            self.arena235.as_mut().ok_or(Cause::ScopeChanged)?.attempt=Some(owner.clone());
            let permit=journal.reserve_arena235(&owner,||self.arena235_final(&owner,false).map_err(|e|e.to_string())).map_err(|_reason|{
                report.stopped=Some(format!("挑战登记失败：{_reason}"));
                #[cfg(all(test,windows))] cw_diagnostics::note("reserve",&_reason.to_string());
                Cause::ScopeChanged
            })?;
            let permit=Arc::new(Mutex::new(permit));self.arena235.as_mut().ok_or(Cause::ScopeChanged)?.permit=Some(permit.clone());
            let accepted=self.arena235_query(20203,owner.plan().values()).await?;
            if accepted.iter().find(|packet|packet.command==20203).and_then(|packet|packet.data.as_ref())
                .and_then(|value|value["code"].as_u64())!=Some(1) {return Err(Cause::ScopeChanged);}
            self.arena235_battle().await.inspect_err(|e|{
                if let Some(state)=&self.arena235 {
                    eprintln!("arena battle {e:?}, frames {:?}",state.frames.iter().rev().take(10).map(|p|p.command).collect::<Vec<_>>());
                }
            })?;
            let (after,after_packets,after_reads,after_at)=self.arena235_before().await?;
            report.recorded_at315=Some(i64::from(after.server_now()));
            let state=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?;
            let history=state.frames.iter().filter(|p|p.sequence>owner.0.before.cursor()).cloned().collect::<Vec<_>>();
            let mixed=history.iter().any(|p|p.command==11007);
            let facts=match domain::settle(&self.codec,&owner.0.before,owner.plan(),&history,&after) {
            result if goals.is_daily() && (mixed || result.as_ref().is_err_and(|why|why.ends_with("contradictory or repeated generic arena result"))) => {
                let proof=domain::recheck_daily_attack(&owner.0.before,owner.plan(),&after)
                    .map_err(|reason|{report.stopped=Some(reason);Cause::ScopeChanged})?;
                if !journal.recheck_arena_attack(invocation.admission.day()?,&after_packets,&after_reads,||invocation.current())
                    .map_err(|reason|{report.stopped=Some(reason);Cause::ScopeChanged})? {
                    return Err(Cause::ScopeChanged);
                }
                proof
            }
            Err(why)=>{report.stopped=Some(why);return Err(Cause::ScopeChanged);}
            Ok(facts)=>{
            permit.lock().map_err(|_|Cause::ScopeChanged)?.known(&history,&after_packets,&after_reads,facts.clone()).map_err(|_|Cause::ScopeChanged)?;
            let cursor=self.sequence;
            permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(|| {
                self.arena235_check(false,false,true).map_err(|e|e.to_string())?;
                if after_at.elapsed()>=crate::run_scope::live_window(15, 60) {return Err("Original arena postread aged before publication".into());}
                if self.sequence!=cursor {return Err("Original arena final input changed".into());}invocation.current()
            }).map_err(|_|Cause::ScopeChanged)?;
                facts
            }};
            seen.insert(owner.plan().target_identity());
            report.tickets_used+=u32::from(owner.0.before.free()==0);
            report.settled+=1;
            report.wins+=u32::from(facts["won"]==true);report.facts.push(facts);
            let quests=after_packets.iter().find(|packet|packet.command==10400).and_then(|packet|packet.data.as_ref())
                .and_then(|data|data["quest_list"].as_array()).ok_or(Cause::InvalidPacket)?;
            let matching=quests.iter().filter(|quest|quest["id"]==90005).collect::<Vec<_>>();
            if matching.len()!=1 {return Err(Cause::InvalidPacket);}
            report.daily_complete=match matching[0]["finish"].as_u64() {
                Some(1|2)=>true,Some(0)=>false,_=>return Err(Cause::InvalidPacket),
            };
            let state=self.arena235.as_mut().ok_or(Cause::ScopeChanged)?;
            state.attempt=None;state.permit=None;state.controls.clear();state.acknowledged=false;state.battle_initialized=false;state.battle_window=None;state.progress_at=None;
            #[cfg(all(test,windows))]
            timing_point90("after-confirmed-attempt90",&invocation.cancel);
            if daily_only&&report.daily_complete {report.goal_reached=true;return Ok(());}
            // The original Python owner returns after the complete native
            // postread and durable win settlement reach the saved goal. There
            // is no next mutation needing another preflight snapshot.
            self.arena235_check(false,false,true)?;
            let confirmed_wins=if daily_five {
                legacy_wins.checked_add(journal.arena235_wins(invocation.admission.day()?).map_err(|_|Cause::ScopeChanged)?).ok_or(Cause::ScopeChanged)?
            }else{report.wins};
            if target_wins.is_some_and(|target|u64::from(confirmed_wins)>=target)
                ||target_fights.is_some_and(|target|u64::from(report.settled)>=target) {
                #[cfg(all(test,windows))]
                test_point235("after-confirmed-goal");
                // Reuse no permission: current sources/account/role/clock and
                // every original arena role-pending row are checked now.
                self.arena235_check(false,false,true)?;
                if journal.arena235_pending().map_err(|e|{Cause::ScopeChanged})? {report.pending=true;return Err(Cause::ScopeChanged);}
                self.arena235_check(false,false,true)?;
                report.goal_reached=true;return Ok(());
            }
            // A verified post-read is already a complete preflight for the next
            // challenge. Retain its original cursor and age, never renew them.
            if goals.is_daily() && self.sequence==after.cursor() && self.buffer.is_empty()
                && after_at.elapsed()<Duration::from_secs(8)
                && self.native_clock.as_ref().is_some_and(|c|c.recent_for(crate::run_scope::NativeClockUse::JournalMutationPreparation)) {
                post_read=Some((after,after_packets,after_reads,after_at));
            }
        }
        report.goal_reached=target_wins.map_or(true,|target|u64::from(report.wins)>=target)
            &&target_fights.map_or(true,|target|u64::from(report.settled)>=target);
        if daily_five {report.goal_reached=u64::from(legacy_wins.checked_add(journal.arena235_wins(invocation.admission.day()?).map_err(|_|Cause::ScopeChanged)?).ok_or(Cause::ScopeChanged)?)>=target_wins.unwrap_or(5);}
        if daily_only {report.goal_reached&=report.daily_complete;}
        Ok(())
    }
}


impl Actor {
    pub(in crate::transport) fn arena_bossrealm_socket_guard(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::bossrealm::BossrealmSocketGuard>,Failure>{
        if !matches!(command,20203|20206|20207){return Ok(None);}let Some(state)=self.arena235.as_ref()else{return Ok(None);};
        if command==20203{
            let owner=state.attempt.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;let role=owner.role();let identity=owner.identity().map_err(|_|Failure::from(Cause::ScopeChanged))?;
            let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            #[cfg(all(test,windows))]late_pending_point("battle-socket-entering");
            #[cfg(all(test,windows))]crate::transport::bossrealm_native::reverse_test_point("arena-battle-lease-before-lock",owner.path());
            #[cfg(all(test,windows))]crate::transport::endless2_native::reverse_test_point("arena-battle-lease-before-lock",owner.path());
            let guard=journal.bossrealm_foreign_socket_guard(||owner.current(),|db|permit.lock().map_err(|_|crate::economic::Error::Proof)?.socket_current_in(db,self.sequence,body)).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.arena235_final(&owner,true).map_err(Failure::from)?;Ok(Some(guard))
        }else{
            let owner=state.control_owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;let role=owner.role();let identity=owner.identity().map_err(|_|Failure::from(Cause::ScopeChanged))?;
            let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            let permit=state.control_permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            #[cfg(all(test,windows))]late_pending_point("control-socket-entering");
            #[cfg(all(test,windows))]crate::transport::bossrealm_native::reverse_test_point("arena-control-lease-before-lock",owner.path());
            #[cfg(all(test,windows))]crate::transport::endless2_native::reverse_test_point("arena-control-lease-before-lock",owner.path());
            let guard=journal.bossrealm_foreign_socket_guard(||owner.current(),|db|permit.lock().map_err(|_|crate::economic::Error::Proof)?.socket_current_in(db,self.sequence,body)).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.arena_control_final(&owner,true).map_err(Failure::from)?;Ok(Some(guard))
        }
    }
}
