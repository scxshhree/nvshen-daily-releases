use super::*;
use crate::receipts::FriendTarget;

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub dry: bool,
    pub onekey: bool,
    pub agree: bool,
}
impl Options {
    pub fn from_saved(value: &Value) -> Result<Self, String> {
        let flag = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_bool)
                .ok_or("好友操作开关必须为明确的布尔值")
        };
        Ok(Self {
            dry: flag("dry_run")?,
            onekey: flag("onekey")?,
            agree: flag("agree")?,
        })
    }
    pub fn enabled(self) -> bool {
        self.onekey || self.agree
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct Friend {
    #[serde(flatten)]
    target: FriendTarget,
    is_present: u8,
    is_draw: u8,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
struct State {
    present_count: u16,
    draw_count: u16,
    draw_all: u16,
    friend_list: Vec<Friend>,
}
type Friends = BTreeMap<FriendTarget, Friend>;
fn friends(rows: Vec<Friend>) -> Result<Friends, String> {
    let mut output = BTreeMap::new();
    if rows.len() > 1000 {
        return Err("好友数量超出本轮核查范围".into());
    }
    for row in rows {
        if !row.target.valid()
            || row.is_present > 2
            || row.is_draw > 2
            || output.insert(row.target.clone(), row).is_some()
        {
            return Err("好友角色身份或赠领状态重复、无效".into());
        }
    }
    Ok(output)
}
fn state(value: Value) -> Result<(State, Friends), String> {
    let state: State =
        serde_json::from_value(value).map_err(|_| "好友列表、剩余次数或状态不完整")?;
    let rows = friends(state.friend_list.clone())?;
    Ok((state, rows))
}
fn pending(value: Value, field: &str) -> Result<BTreeSet<FriendTarget>, String> {
    let rows: Vec<FriendTarget> =
        serde_json::from_value(value[field].clone()).map_err(|_| "好友申请名单不完整")?;
    let set: BTreeSet<_> = rows.iter().cloned().collect();
    if rows.len() > 1000 || set.len() != rows.len() || set.iter().any(|t| !t.valid()) {
        return Err("好友申请身份重复、无效或数量异常".into());
    }
    Ok(set)
}
fn flag(row: &Friend, mode: u8) -> u8 {
    if mode == 0 {
        row.is_present
    } else {
        row.is_draw
    }
}
fn eligible(row: &Friend, mode: u8) -> bool {
    flag(row, mode) == mode
}
fn final_flag(value: u8, mode: u8) -> bool {
    if mode == 0 {
        value == 1
    } else {
        value == 0 || value == 2
    }
}
fn remaining(state: &State, mode: u8) -> u16 {
    if mode == 0 {
        state.present_count
    } else {
        state.draw_count
    }
}
fn observation(state: &State, count: usize) -> Observation {
    Observation {
        label: "好友友情點".into(),
        state: ObservationState::Info,
        detail: format!(
            "好友 {count} 人；剩余赠送 {} 次 / 领取 {} 次",
            state.present_count, state.draw_count
        ),
    }
}
fn unchanged_before_send(
    before: &State,
    current: &Friends,
    protected: &State,
    fresh: &Friends,
) -> Result<Vec<FriendTarget>, String> {
    if before.present_count != protected.present_count
        || before.draw_count != protected.draw_count
        || before.draw_all != protected.draw_all
        || current.keys().ne(fresh.keys())
        || current.iter().any(|(key, old)| {
            let new = &fresh[key];
            old.is_present != new.is_present
                || old.is_draw != new.is_draw && !(old.is_draw == 0 && new.is_draw == 1)
        })
    {
        return Err("好友原定名单、次数或赠领状态已变化，未发送或重发".into());
    }
    Ok(current
        .iter()
        .filter(|(key, old)| old.is_draw == 0 && fresh[*key].is_draw == 1)
        .map(|(key, _)| key.clone())
        .collect())
}
fn verify(
    before: &State,
    current: &Friends,
    after: &State,
    fresh: &Friends,
    ack: &Friends,
    mode: u8,
) -> Result<Vec<FriendTarget>, String> {
    if current.keys().ne(fresh.keys())
        || ack.is_empty()
        || ack.len() > 10
        || before.draw_all != after.draw_all
    {
        return Err("好友赠领已受理，但新列表身份、上限或应答范围未确认".into());
    }
    let incoming: BTreeSet<_> = current
        .iter()
        .filter(|(key, row)| row.is_draw == 0 && fresh[*key].is_draw == 1)
        .map(|(key, _)| key.clone())
        .collect();
    let acknowledged: BTreeSet<_> = ack.keys().cloned().collect();
    if ack.iter().any(|(key, row)| {
        !current.get(key).is_some_and(|old| eligible(old, mode))
            || !final_flag(flag(row, mode), mode)
            || !final_flag(flag(&fresh[key], mode), mode)
    }) {
        return Err("好友赠领应答身份或状态不符，未重发".into());
    }
    let changed: BTreeSet<_> = current
        .iter()
        .filter(|(key, row)| flag(row, mode) != flag(&fresh[*key], mode))
        .map(|(key, _)| key.clone())
        .collect();
    let expected = if mode == 1 {
        acknowledged.union(&incoming).cloned().collect()
    } else {
        acknowledged
    };
    let count = u16::try_from(ack.len()).map_err(|_| "好友应答数量无效")?;
    if changed != expected
        || remaining(before, mode).checked_sub(count) != Some(remaining(after, mode))
        || remaining(before, 1 - mode) != remaining(after, 1 - mode)
        || current.iter().any(|(key, row)| {
            flag(row, 1 - mode) != flag(&fresh[key], 1 - mode)
                && !(mode == 0 && incoming.contains(key))
        })
    {
        return Err("好友赠领已受理，但次数或独立新状态未确认，未重发".into());
    }
    Ok(incoming.into_iter().collect())
}
impl Engine<'_> {
    pub async fn friends(&self, options: Options, role: &Role) -> ResultSummary {
        let mut result = ResultSummary::new("friendenergy");
        let work=async {
            let (scope,constraints)=self.basic_scope(role).await?;
            let (mut before,mut current)=state(self.basic_read(&scope,&constraints,13300).await?)?;
            self.basic_guard(&scope,&constraints).await?;
            result.observations.push(observation(&before,current.len()));
            result.evidence.push(json!({"command":13300,"state":before}));
            if options.dry || !options.enabled() {
                result.kind=Kind::Queried;result.detail="好友友情點仅查询，未赠领或同意申请".into();return Ok(());
            }
            self.receipt_journal().ensure_clear_with_approval(self.identity,"friendenergy",self.full_approval)?;
            if options.onekey {
                for mode in [0u8,1] {
                    let mut batches=0;
                    while remaining(&before,mode)>0 {
                        let selected:Vec<_>=current.iter().filter(|(_,row)|eligible(row,mode))
                            .take(10.min(usize::from(remaining(&before,mode)))).map(|(key,_)|key.clone()).collect();
                        if selected.is_empty(){break;}
                        if batches>=10 {return Err("好友操作达到本轮批次上限，已确认部分保留".into());}
                        let now=self.basic_guard(&scope,&constraints).await?.server_time();
                        let action=if mode==0{FreeAction::FriendGive(selected.clone())}else{FreeAction::FriendDraw(selected.clone())};
                        let cycle=format!("mode-{mode}-remaining-{}",remaining(&before,mode));
                        let proof=json!({"state":before,"selected":selected,"mode":mode});
                        let original_eligible:BTreeSet<_>=current.iter().filter(|(_,row)|eligible(row,mode))
                            .map(|(key,_)|key.clone()).collect();
                        #[cfg(test)]
                        tests::durable_boundary(false);
                        let mut permit=self.receipt_journal().reserve(self.identity,action,&cycle,now,&proof)?;
                        #[cfg(test)]
                        tests::durable_boundary(true);
                        permit.prepare_send(now)?;
                        let preflight=async {
                            let (protected,rows)=state(self.basic_read(&scope,&constraints,13300).await?)?;
                            let incoming=unchanged_before_send(&before,&current,&protected,&rows)?;
                            if selected.iter().any(|key|!rows.get(key).is_some_and(|row|eligible(row,mode))) {
                                return Err("好友原定目标不再符合赠领条件，未发送".into());
                            }
                            let guard=self.basic_guard(&scope,&constraints).await?;
                            Ok::<_,String>((protected,rows,incoming,guard))
                        }.await;
                        let (protected,protected_rows,pre_incoming,guard)=match preflight {
                            Ok(value)=>value,
                            Err(cause)=>return Err(Self::basic_unsent(&mut permit,&mut result,13317,cause)),
                        };
                        result.evidence.push(json!({"command":13317,"mode":mode,"selected":selected,"attempted":true,"confirmed":false}));
                        let index=result.evidence.len()-1;
                        #[cfg(test)]
                        tests::handoff_boundary();
                        let packet=match permit.send_prepared_guarded(self.session,&guard,self.cancel).await {
                            Ok(packet)=>packet,
                            Err(cause)=>{
                                result.evidence[index]["attempted"]=json!(!cause.not_sent);
                                result.evidence[index]["notSent"]=json!(cause.not_sent);
                                return Err(cause.detail);
                            }
                        };
                        let ack=Self::ack(packet)?;
                        let code=ack["code"].as_u64();
                        if !matches!(code,Some(0|1)) || ack["type"].as_u64()!=Some(mode.into()){
                            return Err("好友赠领应答结果或类型未确认，未重发".into());
                        }
                        if code==Some(0) {
                            let (after,fresh)=state(self.basic_read(&scope,&constraints,13300).await?)?;
                            let incoming=unchanged_before_send(&protected,&protected_rows,&after,&fresh)?;
                            let observed=self.basic_guard(&scope,&constraints).await?;
                            permit.reject(&json!({"before":proof,"protected":protected,"ack":ack,"after":after,
                                "incomingBeforeSend":pre_incoming,"concurrentIncoming":incoming,
                                "wireScope":observed.evidence()}))?;
                            result.evidence[index]["rejected"] = json!(true);
                            return Err("好友赠领被拒绝，未重发".into());
                        }
                        let rows:Vec<Friend>=serde_json::from_value(ack["list"].clone()).map_err(|_|"好友赠领应答名单不完整")?;
                        let acknowledged=friends(rows)?;
                        if acknowledged.len()>selected.len(){return Err("好友赠领应答数量超过提交范围".into());}
                        if acknowledged.keys().any(|key|!original_eligible.contains(key)) {
                            return Err("好友赠领应答扩大到原定可领名单之外，未重发".into());
                        }
                        let (after,fresh)=state(self.basic_read(&scope,&constraints,13300).await?)?;
                        let incoming=verify(&protected,&protected_rows,&after,&fresh,&acknowledged,mode)?;
                        let observed=self.basic_guard(&scope,&constraints).await?;
                        let outside:Vec<_>=acknowledged.keys().filter(|key|!selected.contains(key)).cloned().collect();
                        permit.confirm(&json!({"before":proof,"protected":protected,"ack":ack,"after":after,
                            "incomingBeforeSend":pre_incoming,"concurrentIncoming":incoming,
                            "serverSelectedOutsideRequest":outside,"wireScope":observed.evidence()}))?;
                        result.evidence[index]=json!({"command":13317,"mode":mode,"selected":selected,
                            "attempted":true,"confirmed":true,"confirmedFriends":acknowledged.len(),"after":after,
                            "incomingBeforeSend":pre_incoming,"concurrentIncoming":incoming,"serverSelectedOutsideRequest":outside});
                        result.done+=1;batches+=1;
                        before=after;current=fresh;
                        result.observations[0]=observation(&before,current.len());
                        if acknowledged.len()!=selected.len(){
                            return Err("好友部分赠领已独立确认，本轮未继续或重发".into());
                        }
                    }
                }
            }
            if options.agree {
                let requests=pending(self.basic_read(&scope,&constraints,13311).await?,"friend_req_list")?;
                self.daily_remaining("friendenergy",requests.len())?;
                let selected:Vec<_>=requests.iter().take(10).cloned().collect();
                if !selected.is_empty(){
                    let (original_friends,original_rows)=state(self.basic_read(&scope,&constraints,13300).await?)?;
                    if selected.iter().any(|key|original_rows.contains_key(key)) {
                        return Err("原定好友申请已经在好友名单中，未同意".into());
                    }
                    let now=self.basic_guard(&scope,&constraints).await?.server_time();
                    let proof=json!({"requests":requests,"selected":selected,"friends":original_friends});
                    #[cfg(test)]
                    tests::durable_boundary(false);
                    let mut permit=self.receipt_journal().reserve(self.identity,FreeAction::FriendAgree(selected.clone()),
                        "daily-agree",now,&proof)?;
                    #[cfg(test)]
                    tests::durable_boundary(true);
                    permit.prepare_send(now)?;
                    let preflight=async {
                        let pending=pending(self.basic_read(&scope,&constraints,13311).await?,"friend_req_list")?;
                        let (friends,rows)=state(self.basic_read(&scope,&constraints,13300).await?)?;
                        if selected.iter().any(|key|!pending.contains(key) || rows.contains_key(key)) {
                            return Err("原定好友申请已移除或已经成为好友，未发送".into());
                        }
                        let guard=self.basic_guard(&scope,&constraints).await?;
                        Ok::<_,String>((pending,friends,guard))
                    }.await;
                    let (protected_requests,protected_friends,guard)=match preflight {
                        Ok(value)=>value,
                        Err(cause)=>return Err(Self::basic_unsent(&mut permit,&mut result,13334,cause)),
                    };
                    result.evidence.push(json!({"command":13334,"selected":selected,"attempted":true,"confirmed":false}));
                    let index=result.evidence.len()-1;
                    #[cfg(test)]
                    tests::handoff_boundary();
                    let packet=match permit.send_prepared_guarded(self.session,&guard,self.cancel).await {
                        Ok(packet)=>packet,
                        Err(cause)=>{
                            result.evidence[index]["attempted"]=json!(!cause.not_sent);
                            result.evidence[index]["notSent"]=json!(cause.not_sent);
                            return Err(cause.detail);
                        }
                    };
                    let ack=Self::ack(packet)?;
                    let acknowledged=pending(ack.clone(),"role_ids")?;
                    if acknowledged!=selected.iter().cloned().collect() {
                        return Err("同意好友申请应答名单不符，未重发".into());
                    }
                    let after=pending(self.basic_read(&scope,&constraints,13311).await?,"friend_req_list")?;
                    let (friends_after,fresh)=state(self.basic_read(&scope,&constraints,13300).await?)?;
                    let observed=self.basic_guard(&scope,&constraints).await?;
                    if selected.iter().any(|key|after.contains(key) || !fresh.contains_key(key)) {
                        return Err("同意好友申请后新列表未确认，未重发".into());
                    }
                    permit.confirm(&json!({"before":proof,"protectedRequests":protected_requests,
                        "protectedFriends":protected_friends,"ack":ack,"afterRequests":after,
                        "afterFriends":friends_after,"wireScope":observed.evidence()}))?;
                    result.evidence[index]=json!({"command":13334,"selected":selected,
                        "attempted":true,"confirmed":true,"afterRequests":after,"afterFriends":friends_after});
                    result.observations[0]=observation(&friends_after,fresh.len());
                    self.daily_remaining("friendenergy",after.len())?;
                    result.done+=1;result.remaining_rewards=after.len();
                }
            }
            result.kind=if result.remaining_rewards>0{Kind::Pending}else if result.done>0{Kind::Completed}else{Kind::Ready};
            result.detail=format!("好友操作独立确认 {} 批",result.done);
            if result.remaining_rewards>0{result.detail.push_str(&format!("；仍有 {} 项好友申请未处理",result.remaining_rewards));}
            Ok::<(),String>(())
        }.await;
        self.daily_end("friendenergy",work.is_ok());
        match work {
            Ok(()) => result,
            Err(cause) => result.failed(cause),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::VecDeque, sync::Arc};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    const NOW: i64 = 1793621877;
    type DurableHook = Option<(bool, Box<dyn FnOnce()>)>;
    std::thread_local! {
        static DURABLE_BOUNDARY: std::cell::RefCell<DurableHook> =
            const { std::cell::RefCell::new(None) };
        static HANDOFF_BOUNDARY: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::RefCell::new(None) };
    }
    pub(super) fn durable_boundary(prepared: bool) {
        DURABLE_BOUNDARY.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.as_ref().is_some_and(|(wanted, _)| *wanted == prepared) {
                let (_, hook) = slot.take().unwrap();
                hook();
            }
        });
    }
    pub(super) fn handoff_boundary() {
        HANDOFF_BOUNDARY.with(|slot| {
            if let Some(hook) = slot.borrow_mut().take() {
                hook();
            }
        });
    }
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 70,
        }
    }
    fn role_data(codec: &Codec) -> Value {
        let mut value: Value = codec.schema.recv["10301"]
            .iter()
            .map(|field| {
                (
                    field.name.clone(),
                    match field.kind.as_str() {
                        "string" => json!(""),
                        "array" => json!([]),
                        _ => json!(0),
                    },
                )
            })
            .collect();
        value["rid"] = json!(7);
        value["srv_id"] = json!("ns_300");
        value["name"] = json!("Fixture");
        value["lev"] = json!(70);
        value
    }
    fn frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
        crate::codec::frame(
            command,
            &crate::codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0)
                .unwrap(),
        )
        .unwrap()
    }
    fn adapted_transcript(case: &Value) -> VecDeque<Value> {
        let original: Vec<Value> = serde_json::from_value(case["transcript"].clone()).unwrap();
        let mut script = VecDeque::new();
        let mut roster = None;
        let mut requests = None;
        for step in original {
            let command = step["command"].as_u64().unwrap();
            if command == 13317 {
                script.push_back(json!({"command":13300,"values":{},
                    "reply":roster.as_ref().unwrap()}));
            } else if command == 13334 {
                script.push_back(json!({"command":13300,"values":{},
                    "reply":roster.as_ref().unwrap()}));
                script.push_back(json!({"command":13311,"values":{},
                    "reply":requests.as_ref().unwrap()}));
                script.push_back(json!({"command":13300,"values":{},
                    "reply":roster.as_ref().unwrap()}));
            }
            script.push_back(step.clone());
            if command == 13300 {
                roster = Some(step["reply"].clone());
            }
            if command == 13311 {
                requests = Some(step["reply"].clone());
            }
            if command == 13317
                && step["reply"]["code"] == 0
                && step["reply"]["type"] == step["values"]["code"]
            {
                script.push_back(json!({"command":13300,"values":{},
                    "reply":roster.as_ref().unwrap()}));
            }
        }
        script
    }
    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    fn target(id: u32) -> FriendTarget {
        FriendTarget {
            rid: id,
            srv_id: "fixture".into(),
        }
    }
    #[test]
    fn saved_switches_and_bound_actions_reject_missing_coerced_duplicate_or_oversized_targets() {
        for value in [
            json!({}),
            json!({"dry_run":false,"onekey":1,"agree":false}),
            json!({"dry_run":false,"onekey":true,"agree":null}),
        ] {
            assert!(Options::from_saved(&value).is_err());
        }
        assert!(
            !Options::from_saved(&json!({"dry_run":false,"onekey":false,"agree":false}))
                .unwrap()
                .enabled()
        );
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("friends.sqlite3");
        let journal = Journal::new(&path);
        for targets in [
            vec![],
            vec![target(1); 2],
            (1..=11).map(target).collect(),
            vec![target(0)],
            vec![FriendTarget {
                rid: 1,
                srv_id: String::new(),
            }],
        ] {
            for action in [
                FreeAction::FriendGive(targets.clone()),
                FreeAction::FriendDraw(targets.clone()),
                FreeAction::FriendAgree(targets.clone()),
            ] {
                assert!(journal
                    .reserve(
                        &identity(),
                        action,
                        "daily",
                        NOW,
                        &json!({"synthetic":true})
                    )
                    .is_err());
            }
        }
        assert!(!path.exists());
        assert!(state(
            json!({"present_count":2,"draw_count":2,"draw_all":20,"friend_list":[
            {"rid":1,"srv_id":"fixture","is_present":0,"is_draw":1},
            {"rid":1,"srv_id":"fixture","is_present":0,"is_draw":1}]})
        )
        .is_err());
    }
    async fn replay(
        case: &Value,
        journal: &Journal,
        drop_ack: bool,
        cancel_write: bool,
    ) -> (ResultSummary, Vec<u16>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mut script = adapted_transcript(case);
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut commands = vec![];
            let anchor = std::time::Instant::now();
            let mut initialized = false;
            let mut index = 0;
            let mut signature = None;
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                if command == 1197 {
                    let mut at = 0;
                    let signed = crate::codec::decode_fields(
                        &codec.schema.send["1197"],
                        &bytes[2..],
                        &mut at,
                        0,
                    )
                    .unwrap();
                    assert_eq!(at, bytes.len() - 2);
                    index += 1;
                    assert_eq!(signed["idx"], index);
                    assert!(signature.replace(signed).is_none());
                    continue;
                }
                let signed = signature.take().unwrap();
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        index,
                        signed["time"].as_u64().unwrap() as u32
                    )
                );
                if !initialized {
                    stream
                        .write_all(&frame(&codec, 10301, &role_data(&codec)))
                        .await
                        .unwrap();
                    initialized = true;
                }
                if command == 1199 {
                    let raw = crate::codec::encode_fields(
                        &codec.schema.recv["1199"],
                        &json!({"time":NOW+anchor.elapsed().as_secs() as i64}),
                        0,
                    )
                    .unwrap();
                    stream
                        .write_all(&crate::codec::frame(1199, &raw).unwrap())
                        .await
                        .unwrap();
                    continue;
                }
                commands.push(command);
                let step = script
                    .pop_front()
                    .expect("unexpected duplicate friendship request");
                assert_eq!(u64::from(command), step["command"].as_u64().unwrap());
                assert_eq!(bytes[2..], codec.encode(command, &step["values"]).unwrap());
                if command == 13317 && (drop_ack || cancel_write) {
                    if cancel_write {
                        server_cancel.cancel();
                    }
                    break;
                }
                let raw = crate::codec::encode_fields(
                    &codec.schema.recv[&command.to_string()],
                    &step["reply"],
                    0,
                )
                .unwrap();
                stream
                    .write_all(&crate::codec::frame(command, &raw).unwrap())
                    .await
                    .unwrap();
            }
            if !drop_ack && !cancel_write {
                assert!(script.is_empty(), "unused Python transcript requests");
            }
            commands
        });
        let session = Session::connect(
            addr,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let id = identity();
        let engine = Engine::new(&session, journal, &id, &cancel).unwrap();
        let result = engine
            .friends(Options::from_saved(&case["options"]).unwrap(), &role())
            .await;
        session.close().await;
        (result, server.await.unwrap())
    }
    #[tokio::test]
    async fn python_friendship_transcripts_match_with_native_codec_and_durable_results() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../../data/friend-contract.json")).unwrap();
        for case in cases {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("friends.sqlite3");
            let journal = Journal::new(&path);
            let (result, commands) = replay(&case, &journal, false, false).await;
            assert_eq!(
                result.kind != Kind::Failed,
                case["ok"].as_bool().unwrap(),
                "{}: {}",
                case["name"],
                result.detail
            );
            assert_eq!(
                result.done as u64,
                case["done"].as_u64().unwrap(),
                "{}",
                case["name"]
            );
            if result.done > 0 {
                let text = format!(
                    "剩余赠送 {} 次 / 领取 {} 次",
                    case["after"]["present_count"], case["after"]["draw_count"]
                );
                assert!(
                    result.observations[0].detail.contains(&text),
                    "{}",
                    case["name"]
                );
            }
            assert!(commands.iter().all(|cmd| [13300, 13317].contains(cmd)));
            if ["preview", "disabled", "empty"].contains(&case["name"].as_str().unwrap()) {
                assert!(
                    !path.exists(),
                    "readonly friendship task must not create a receipt database"
                );
            }
            if case["name"] == "no-progress" {
                assert!(Journal::new(&path)
                    .ensure_clear(&identity(), "friendenergy")
                    .is_err());
                assert!(Journal::new(&path)
                    .ensure_clear(&identity(), "online")
                    .is_ok());
            }
            if case["name"] == "reject" {
                assert!(Journal::new(&path)
                    .ensure_clear(&identity(), "friendenergy")
                    .is_ok());
            }
        }
    }
    #[tokio::test]
    async fn disconnect_and_stop_after_one_send_leave_a_restart_fence_without_replay() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../../data/friend-contract.json")).unwrap();
        let case = cases.iter().find(|case| case["name"] == "normal").unwrap();
        for cancel in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("friends.sqlite3");
            let journal = Journal::new(&path);
            let (result, commands) = replay(case, &journal, !cancel, cancel).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, 0);
            assert_eq!(commands, vec![13300, 13300, 13317]);
            assert!(Journal::new(&path)
                .ensure_clear(&identity(), "friendenergy")
                .is_err());
            let db = rusqlite::Connection::open(path).unwrap();
            assert_eq!(
                db.query_row(
                    "SELECT COUNT(*) FROM free_reward_receipts WHERE state='attempted'",
                    [],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
                1
            );
        }
    }
    #[tokio::test]
    async fn agreeing_binds_exact_targets_and_requires_new_request_and_friend_lists() {
        let value = json!({"options":{"dry_run":false,"onekey":false,"agree":true},"transcript":[
            {"command":13300,"values":{},"reply":{"present_count":0,"draw_count":0,"draw_all":20,"friend_list":[]}},
            {"command":13311,"values":{},"reply":{"friend_req_list":[{"rid":1,"srv_id":"fixture"}]}},
            {"command":13334,"values":{"role_ids":[{"rid":1,"srv_id":"fixture"}]},"reply":{"role_ids":[{"rid":1,"srv_id":"fixture"}]}},
            {"command":13311,"values":{},"reply":{"friend_req_list":[]}},
            {"command":13300,"values":{},"reply":{"present_count":0,"draw_count":0,"draw_all":20,
                "friend_list":[{"rid":1,"srv_id":"fixture","is_present":0,"is_draw":0}]}}]});
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("friends.sqlite3"));
        let (result, commands) = replay(&value, &journal, false, false).await;
        assert_eq!(result.kind, Kind::Completed);
        assert_eq!(result.done, 1);
        assert_eq!(
            commands,
            vec![13300, 13311, 13300, 13311, 13300, 13334, 13311, 13300]
        );
        assert!(result.observations[0].detail.contains("好友 1 人"));
        for fault in ["wrong-ack", "still-pending", "missing-friend"] {
            let mut bad = value.clone();
            match fault {
                "wrong-ack" => {
                    bad["transcript"][2]["reply"]["role_ids"] =
                        json!([{"rid":2,"srv_id":"fixture"}]);
                    bad["transcript"].as_array_mut().unwrap().truncate(3);
                }
                "still-pending" => {
                    bad["transcript"][3]["reply"]["friend_req_list"] =
                        json!([{"rid":1,"srv_id":"fixture"}])
                }
                _ => bad["transcript"][4]["reply"]["friend_list"] = json!([]),
            }
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("friends.sqlite3");
            let (result, commands) = replay(&bad, &Journal::new(&path), false, false).await;
            assert_eq!(result.kind, Kind::Failed, "{fault}");
            assert_eq!(result.done, 0);
            assert_eq!(commands.iter().filter(|cmd| **cmd == 13334).count(), 1);
            assert!(Journal::new(&path)
                .ensure_clear(&identity(), "friendenergy")
                .is_err());
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Mode {
        Give,
        Draw,
        Agree,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Change {
        Stable,
        Rid,
        Server,
        Name,
        BadRole,
        TailRole,
        Day,
        ClockBack,
        BadClock,
        Quota,
        DrawAll,
        Roster,
        Present,
        Draw,
        Incoming,
        PostIncoming,
        OutsideOriginal,
        OutsideNew,
        RequestRemoved,
        AlreadyFriend,
        RequestArrival,
        Reject,
        RejectMode,
        RejectContext,
        RejectRole,
        Eof,
        Partial,
        QueueRid,
        QueueDay,
        MovingClock,
        FrozenClock,
        Cancel,
        CancelHandoff,
        CancelSaveFail,
    }
    struct GuardRun {
        result: ResultSummary,
        writes: Vec<u16>,
        rows: Vec<(String, String, String, i64)>,
    }
    fn own_rows(path: &std::path::Path) -> Vec<(String, String, String, i64)> {
        let db = rusqlite::Connection::open(path).unwrap();
        let mut statement=db.prepare(
            "SELECT state,before_json,cycle,day FROM free_reward_receipts WHERE identity=? ORDER BY id").unwrap();
        let rows = statement
            .query_map([identity()], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        rows
    }
    fn foreign_rows(path: &std::path::Path) -> Vec<Vec<rusqlite::types::Value>> {
        let db = rusqlite::Connection::open(path).unwrap();
        let mut statement = db
            .prepare("SELECT * FROM free_reward_receipts WHERE identity<>? ORDER BY id")
            .unwrap();
        let rows = statement
            .query_map([identity()], |row| {
                (0..11)
                    .map(|column| row.get(column))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        rows
    }
    fn native_roster(mode: Mode, partial: bool) -> Value {
        let rows = if mode == Mode::Agree {
            json!([])
        } else {
            json!([
            {"rid":1,"srv_id":"fixture","is_present":0,"is_draw":1},
            {"rid":2,"srv_id":"fixture","is_present":0,"is_draw":1},
            {"rid":3,"srv_id":"fixture","is_present":1,"is_draw":0}])
        };
        let count = if partial { 2 } else { 1 };
        json!({"present_count":if mode==Mode::Give {count}else{0},
            "draw_count":if mode==Mode::Draw {count}else{0},"draw_all":20,"friend_list":rows})
    }
    async fn guarded_fixture(mode: Mode, prepared: bool, change: Change) -> GuardRun {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("friends.sqlite3");
        let journal = Journal::new(&path);
        let foreign = crate::spending::identity("original", "gjx", 9, "ns_300").unwrap();
        let mut original = journal
            .reserve(
                &foreign,
                FreeAction::FriendGive(vec![target(9)]),
                "original-cycle",
                NOW,
                &json!({"original":"immutable"}),
            )
            .unwrap();
        original.prepare_send(NOW).unwrap();
        drop(original);
        let foreign_before = foreign_rows(&path);
        if change == Change::CancelSaveFail {
            rusqlite::Connection::open(&path).unwrap().execute_batch(
                "CREATE TRIGGER refuse_unsent BEFORE UPDATE OF state ON free_reward_receipts WHEN NEW.state='not_sent' BEGIN SELECT RAISE(ABORT,'fixture-save-fault'); END;").unwrap();
        }
        let (start, started) = std::sync::mpsc::channel();
        let (ready, wait_ready) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let (notice, mut noticed) = tokio::sync::oneshot::channel();
        let lock_path = path.clone();
        let lock = std::thread::spawn(move || {
            if started.recv().is_err() {
                return false;
            }
            let db = rusqlite::Connection::open(lock_path).unwrap();
            db.execute_batch("BEGIN IMMEDIATE").unwrap();
            let count: i64 = db
                .query_row(
                    "SELECT COUNT(*) FROM free_reward_receipts WHERE identity=?",
                    [identity()],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, i64::from(prepared));
            if prepared {
                let state: String = db
                    .query_row(
                        "SELECT state FROM free_reward_receipts WHERE identity=?",
                        [identity()],
                        |row| row.get(0),
                    )
                    .unwrap();
                assert_eq!(state, "reserved");
            }
            ready.send(()).unwrap();
            notice.send(()).unwrap();
            let released = released.recv().is_ok();
            db.execute_batch("COMMIT").unwrap();
            assert!(released, "actual friendship SQLite wait was not released");
            true
        });
        let (queue_ready, wait_queue) = std::sync::mpsc::channel();
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let anchor = std::time::Instant::now();
            let mut roster = native_roster(mode, change == Change::Partial);
            let mut requests = json!({"friend_req_list":[{"rid":1,"srv_id":"fixture"}]});
            let mut changed = false;
            let mut release = Some(release);
            let mut initialized = false;
            let mut last_clock = NOW;
            let mut last_clock_at = None;
            let mut frozen = None;
            let mut resampled_clock = false;
            let mut index = 0;
            let mut signature = None;
            let mut writes = vec![];
            let mut queue_reached = false;
            loop {
                let length = tokio::select! {
                    value=stream.read_u32()=>match value {Ok(value)=>value,Err(_)=>break},
                    held=&mut noticed,if !changed=>{
                        if held.is_err(){break;}
                        changed=true;
                        if change==Change::FrozenClock {frozen=Some(last_clock);}
                        let mut push=vec![];
                        match change {
                            Change::Rid|Change::Server|Change::Name=>{
                                let mut value=role_data(&codec);
                                match change {Change::Rid=>value["rid"]=json!(8),
                                    Change::Server=>value["srv_id"]=json!("ns_301"),
                                    _=>value["name"]=json!("OtherFixture")}
                                push.extend(frame(&codec,10301,&value));
                            },
                            Change::BadRole=>push.extend(crate::codec::frame(10301,&[0]).unwrap()),
                            Change::TailRole=>{
                                let mut body=crate::codec::encode_fields(&codec.schema.recv["10301"],&role_data(&codec),0).unwrap();
                                body.push(1);push.extend(crate::codec::frame(10301,&body).unwrap());
                            },
                            Change::Day=>push.extend(frame(&codec,1199,&json!({"time":NOW+86400}))),
                            Change::ClockBack=>push.extend(frame(&codec,1199,&json!({"time":NOW-20}))),
                            Change::BadClock=>push.extend(crate::codec::frame(1199,&[0]).unwrap()),
                            Change::Quota=>roster[if mode==Mode::Give {"present_count"}else{"draw_count"}]=json!(0),
                            Change::DrawAll=>roster["draw_all"]=json!(21),
                            Change::Roster=>{roster["friend_list"].as_array_mut().unwrap().pop();},
                            Change::Present=>roster["friend_list"][0]["is_present"]=json!(1),
                            Change::Draw=>roster["friend_list"][0]["is_draw"]=json!(2),
                            Change::Incoming|Change::OutsideNew=>roster["friend_list"][2]["is_draw"]=json!(1),
                            Change::RequestRemoved=>requests["friend_req_list"]=json!([]),
                            Change::AlreadyFriend=>roster["friend_list"]=json!([{"rid":1,"srv_id":"fixture","is_present":0,"is_draw":0}]),
                            Change::RequestArrival=>requests["friend_req_list"].as_array_mut().unwrap().push(json!({"rid":2,"srv_id":"fixture"})),
                            Change::Cancel|Change::CancelSaveFail=>remote_cancel.cancel(),
                            _=>{}
                        }
                        if !push.is_empty(){stream.write_all(&push).await.unwrap();}
                        tokio::time::sleep(Duration::from_millis(
                            if matches!(change,Change::MovingClock|Change::FrozenClock){1100}else{120})).await;
                        if matches!(change,Change::MovingClock|Change::FrozenClock) {
                            let first_at:std::time::Instant=last_clock_at.expect("initial native clock reply");
                            assert!(first_at.elapsed()>=Duration::from_secs(1));
                            let next=if change==Change::FrozenClock {last_clock}
                                else {NOW+anchor.elapsed().as_secs() as i64};
                            if change==Change::MovingClock {assert!(next>last_clock);}
                            stream.write_all(&frame(&codec,1199,&json!({"time":next}))).await.unwrap();
                            resampled_clock=true;
                        }
                        release.take().unwrap().send(()).unwrap();
                        continue;
                    }
                };
                let mut bytes = vec![0; length as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                let mut at = 0;
                let values = crate::codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &bytes[2..],
                    &mut at,
                    0,
                )
                .unwrap();
                assert_eq!(at, bytes.len() - 2);
                if command == 1197 {
                    index += 1;
                    assert_eq!(values["idx"], index);
                    assert!(signature.replace(values).is_none());
                    continue;
                }
                let signed = signature.take().unwrap();
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        index,
                        signed["time"].as_u64().unwrap() as u32
                    )
                );
                if !initialized {
                    stream
                        .write_all(&frame(&codec, 10301, &role_data(&codec)))
                        .await
                        .unwrap();
                    initialized = true;
                }
                let value = match command {
                    1199 => {
                        let time = frozen.unwrap_or(NOW + anchor.elapsed().as_secs() as i64);
                        last_clock = time;
                        json!({"time":time})
                    }
                    13300 => roster.clone(),
                    13311 => requests.clone(),
                    10905 => {
                        assert!(matches!(change, Change::QueueRid | Change::QueueDay));
                        queue_reached = true;
                        queue_ready.send(()).unwrap();
                        let push = if change == Change::QueueRid {
                            let mut value = role_data(&codec);
                            value["rid"] = json!(8);
                            frame(&codec, 10301, &value)
                        } else {
                            frame(&codec, 1199, &json!({"time":NOW+86400}))
                        };
                        stream.write_all(&push).await.unwrap();
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        json!({"world_lev":90})
                    }
                    13317 => {
                        writes.push(command);
                        assert_ne!(mode, Mode::Agree);
                        let selected: Vec<FriendTarget> =
                            serde_json::from_value(values["list"].clone()).unwrap();
                        let expected = if change == Change::Partial {
                            vec![target(1), target(2)]
                        } else {
                            vec![target(1)]
                        };
                        assert_eq!(selected, expected);
                        let number = if mode == Mode::Give { 0 } else { 1 };
                        assert_eq!(values["code"], number);
                        if change == Change::Eof {
                            break;
                        }
                        if matches!(
                            change,
                            Change::Reject
                                | Change::RejectMode
                                | Change::RejectContext
                                | Change::RejectRole
                        ) {
                            if change == Change::RejectContext {
                                roster["draw_all"] = json!(21);
                            }
                            if change == Change::RejectRole {
                                let mut value = role_data(&codec);
                                value["rid"] = json!(8);
                                stream
                                    .write_all(&frame(&codec, 10301, &value))
                                    .await
                                    .unwrap();
                            }
                            json!({"code":0,"msg":"","type":if change==Change::RejectMode {1-number}else{number},"list":[]})
                        } else {
                            let target_index = if change == Change::OutsideOriginal {
                                1
                            } else if change == Change::OutsideNew {
                                2
                            } else {
                                0
                            };
                            roster[if mode == Mode::Give {
                                "present_count"
                            } else {
                                "draw_count"
                            }] = json!(if change == Change::Partial { 1 } else { 0 });
                            roster["friend_list"][target_index][if mode == Mode::Give {
                                "is_present"
                            } else {
                                "is_draw"
                            }] = json!(if mode == Mode::Give { 1 } else { 2 });
                            if change == Change::PostIncoming {
                                roster["friend_list"][2]["is_draw"] = json!(1);
                            }
                            json!({"code":1,"msg":"","type":number,"list":[roster["friend_list"][target_index].clone()]})
                        }
                    }
                    13334 => {
                        writes.push(command);
                        assert_eq!(mode, Mode::Agree);
                        assert_eq!(values, json!({"role_ids":[{"rid":1,"srv_id":"fixture"}]}));
                        requests["friend_req_list"]
                            .as_array_mut()
                            .unwrap()
                            .retain(|row| row["rid"] != 1);
                        roster["friend_list"] =
                            json!([{"rid":1,"srv_id":"fixture","is_present":0,"is_draw":0}]);
                        json!({"role_ids":[{"rid":1,"srv_id":"fixture"}]})
                    }
                    _ => panic!("unexpected guarded friendship command {command}"),
                };
                if stream
                    .write_all(&frame(&codec, command, &value))
                    .await
                    .is_err()
                {
                    break;
                }
                if command == 1199 {
                    last_clock_at = Some(std::time::Instant::now());
                }
            }
            assert!(
                signature.is_none(),
                "a rejected friendship mutation emitted its signature"
            );
            (writes, queue_reached, resampled_clock)
        });
        let session = Arc::new(
            Session::connect(
                address,
                Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                &cancel,
            )
            .await
            .unwrap(),
        );
        let connection = Arc::clone(&session);
        let run_journal = journal.clone();
        let run_cancel = cancel.clone();
        let queued = Arc::clone(&session);
        let queued_cancel = cancel.clone();
        let result = tokio::task::spawn_blocking(move || {
            DURABLE_BOUNDARY.with(|slot| {
                *slot.borrow_mut() = Some((
                    prepared,
                    Box::new(move || {
                        start.send(()).unwrap();
                        wait_ready.recv().unwrap();
                    }),
                ))
            });
            if matches!(
                change,
                Change::QueueRid | Change::QueueDay | Change::CancelHandoff
            ) {
                HANDOFF_BOUNDARY.with(|slot| {
                    *slot.borrow_mut() = Some(Box::new(move || {
                        if change == Change::CancelHandoff {
                            queued_cancel.cancel();
                            return;
                        }
                        tokio::runtime::Handle::current().spawn(async move {
                            queued
                                .request(
                                    &Codec::new(crate::PROTOCOL).unwrap(),
                                    RequestSpec {
                                        command: 10905,
                                        expected: 10905,
                                        effect: Effect::ReadOnly,
                                        timeout: Duration::from_secs(6),
                                    },
                                    &json!({}),
                                    &queued_cancel,
                                )
                                .await
                                .unwrap();
                        });
                        wait_queue.recv().unwrap();
                    }))
                });
            }
            let result = tokio::runtime::Handle::current().block_on(async {
                Engine::new(&connection, &run_journal, &identity(), &run_cancel)
                    .unwrap()
                    .friends(
                        Options {
                            dry: false,
                            onekey: mode != Mode::Agree,
                            agree: mode == Mode::Agree,
                        },
                        &role(),
                    )
                    .await
            });
            DURABLE_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            HANDOFF_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            result
        })
        .await
        .unwrap();
        session.close().await;
        assert!(
            lock.join().unwrap(),
            "friendship actual SQLite wait was never reached: {change:?}: {}",
            result.detail
        );
        let (writes, queue_reached, resampled_clock) = server.await.unwrap();
        assert_eq!(
            resampled_clock,
            matches!(change, Change::MovingClock | Change::FrozenClock),
            "{mode:?}/{change:?} did not publish its real later native clock"
        );
        assert_eq!(foreign_rows(&path), foreign_before);
        if matches!(change, Change::QueueRid | Change::QueueDay) {
            assert!(queue_reached);
        }
        let rows = own_rows(&path);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].3, crate::spending::server_day(NOW).unwrap());
        let before: Value = serde_json::from_str(&rows[0].1).unwrap();
        let initial = state(native_roster(mode, change == Change::Partial))
            .unwrap()
            .0;
        assert_eq!(
            before[if mode == Mode::Agree {
                "friends"
            } else {
                "state"
            }],
            serde_json::to_value(initial).unwrap()
        );
        if mode == Mode::Agree {
            assert_eq!(before["requests"], json!([target(1)]));
        }
        assert_eq!(
            before["selected"],
            if change == Change::Partial {
                json!([target(1), target(2)])
            } else {
                json!([target(1)])
            }
        );
        assert_eq!(
            rows[0].2,
            if mode == Mode::Agree {
                "daily-agree".to_string()
            } else {
                format!(
                    "mode-{}-remaining-{}",
                    if mode == Mode::Give { 0 } else { 1 },
                    if change == Change::Partial { 2 } else { 1 }
                )
            }
        );
        GuardRun {
            result,
            writes,
            rows,
        }
    }
    fn assert_unsent(run: GuardRun, change: Change) {
        assert_eq!(
            run.result.kind,
            Kind::Failed,
            "{change:?}: {}",
            run.result.detail
        );
        assert_eq!(run.result.done, 0);
        assert!(run.writes.is_empty());
        assert_eq!(
            run.rows[0].0, "not_sent",
            "{change:?}: {}",
            run.result.detail
        );
        assert!(run
            .result
            .evidence
            .iter()
            .any(|row| row["notSent"] == true && row["attempted"] == false));
    }
    #[tokio::test]
    async fn friendship_real_sqlite_waits_pin_role_day_clock_and_original_native_predicates() {
        for mode in [Mode::Give, Mode::Draw, Mode::Agree] {
            for prepared in [false, true] {
                for change in [
                    Change::Rid,
                    Change::Server,
                    Change::Name,
                    Change::BadRole,
                    Change::TailRole,
                    Change::Day,
                    Change::ClockBack,
                    Change::BadClock,
                    Change::Cancel,
                ] {
                    assert_unsent(guarded_fixture(mode, prepared, change).await, change);
                }
                let changes = if mode == Mode::Agree {
                    vec![Change::RequestRemoved, Change::AlreadyFriend]
                } else {
                    vec![
                        Change::Quota,
                        Change::DrawAll,
                        Change::Roster,
                        Change::Present,
                        Change::Draw,
                    ]
                };
                for change in changes {
                    assert_unsent(guarded_fixture(mode, prepared, change).await, change);
                }
            }
        }
    }
    #[tokio::test]
    async fn friendship_stable_waits_incoming_gifts_and_unselected_request_arrivals_are_legitimate()
    {
        for prepared in [false, true] {
            for mode in [Mode::Give, Mode::Draw, Mode::Agree] {
                let run = guarded_fixture(mode, prepared, Change::Stable).await;
                assert_ne!(run.result.kind, Kind::Failed, "{}", run.result.detail);
                assert_eq!(run.result.done, 1);
                assert_eq!(run.rows[0].0, "confirmed");
            }
            for mode in [Mode::Give, Mode::Draw] {
                for change in [
                    Change::Incoming,
                    Change::PostIncoming,
                    Change::OutsideOriginal,
                ] {
                    let run = guarded_fixture(mode, prepared, change).await;
                    assert_ne!(
                        run.result.kind,
                        Kind::Failed,
                        "{mode:?}/{change:?}: {}",
                        run.result.detail
                    );
                    assert_eq!(run.result.done, 1);
                    assert_eq!(run.rows[0].0, "confirmed");
                }
            }
            let run = guarded_fixture(Mode::Agree, prepared, Change::RequestArrival).await;
            assert_eq!(run.result.kind, Kind::Pending);
            assert_eq!(run.result.done, 1);
            assert_eq!(run.result.remaining_rewards, 1);
        }
    }
    #[tokio::test]
    async fn incoming_before_wire_does_not_expand_original_draw_ack_boundary() {
        for prepared in [false, true] {
            let run = guarded_fixture(Mode::Draw, prepared, Change::OutsideNew).await;
            assert_eq!(run.result.kind, Kind::Failed);
            assert_eq!(run.result.done, 0);
            assert_eq!(run.writes, [13317]);
            assert_eq!(run.rows[0].0, "attempted");
        }
    }
    #[tokio::test]
    async fn friendship_no_id_rejections_need_matching_mode_scope_and_native_context() {
        for mode in [Mode::Give, Mode::Draw] {
            for change in [
                Change::Reject,
                Change::RejectMode,
                Change::RejectContext,
                Change::RejectRole,
                Change::Eof,
            ] {
                let run = guarded_fixture(mode, true, change).await;
                assert_eq!(run.result.kind, Kind::Failed);
                assert_eq!(run.result.done, 0);
                assert_eq!(run.writes, [13317]);
                assert_eq!(run.result.basic_write_unresolved(), change != Change::Reject);
                assert_eq!(
                    run.rows[0].0,
                    if change == Change::Reject {
                        "rejected"
                    } else {
                        "attempted"
                    }
                );
            }
            let partial = guarded_fixture(mode, true, Change::Partial).await;
            assert_eq!(partial.result.kind, Kind::Failed);
            assert_eq!(partial.result.done, 1);
            assert_eq!(partial.rows[0].0, "confirmed");
            assert_eq!(partial.writes, [13317]);
        }
    }
    #[tokio::test]
    async fn friendship_actor_queue_and_cancel_handoff_do_not_emit_gameplay_or_signatures() {
        for mode in [Mode::Give, Mode::Draw, Mode::Agree] {
            for change in [Change::QueueRid, Change::QueueDay, Change::CancelHandoff] {
                assert_unsent(guarded_fixture(mode, true, change).await, change);
            }
        }
    }
    #[tokio::test]
    async fn friendship_moving_clock_controls_and_failed_unsent_save_keep_exact_states() {
        for mode in [Mode::Give, Mode::Draw, Mode::Agree] {
            for prepared in [false, true] {
                let moving = guarded_fixture(mode, prepared, Change::MovingClock).await;
                assert_ne!(moving.result.kind, Kind::Failed, "{}", moving.result.detail);
                assert_eq!(moving.result.done, 1);
                assert_unsent(
                    guarded_fixture(mode, prepared, Change::FrozenClock).await,
                    Change::FrozenClock,
                );
            }
            let failed = guarded_fixture(mode, true, Change::CancelSaveFail).await;
            assert_eq!(failed.result.kind, Kind::Failed);
            assert!(failed.writes.is_empty());
            assert_eq!(failed.rows[0].0, "attempted");
        }
    }
    #[test]
    fn friendship_reserved_and_prepared_crashes_remain_fenced_after_restart_and_day_change() {
        for mode in [Mode::Give, Mode::Draw, Mode::Agree] {
            for prepared in [false, true] {
                for next_day in [false, true] {
                    let folder = tempfile::tempdir().unwrap();
                    let path = folder.path().join("friends.sqlite3");
                    let action = match mode {
                        Mode::Give => FreeAction::FriendGive(vec![target(1)]),
                        Mode::Draw => FreeAction::FriendDraw(vec![target(1)]),
                        Mode::Agree => FreeAction::FriendAgree(vec![target(1)]),
                    };
                    let cycle = match mode {
                        Mode::Give => "mode-0-remaining-1",
                        Mode::Draw => "mode-1-remaining-1",
                        Mode::Agree => "daily-agree",
                    };
                    let mut permit = Journal::new(&path)
                        .reserve(
                            &identity(),
                            action,
                            cycle,
                            NOW,
                            &json!({"original":"crash-before-proof"}),
                        )
                        .unwrap();
                    if prepared {
                        permit.prepare_send(NOW).unwrap();
                    }
                    drop(permit);
                    let before = std::fs::read(&path).unwrap();
                    let reopened = Journal::new(&path);
                    assert!(reopened.ensure_clear(&identity(), "friendenergy").is_err());
                    assert!(reopened
                        .reserve(
                            &identity(),
                            FreeAction::FriendGive(vec![target(9)]),
                            "new-cycle-cannot-clear-original",
                            NOW + if next_day { 86400 } else { 0 },
                            &json!({"replacement":"not-authorized"})
                        )
                        .is_err());
                    assert_eq!(std::fs::read(&path).unwrap(), before);
                    assert_eq!(
                        own_rows(&path)[0].0,
                        if prepared { "attempted" } else { "reserved" }
                    );
                }
            }
        }
    }
}
