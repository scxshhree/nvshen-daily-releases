//! Historical data replay only; this module never returns live cleanup or slot authority.
use super::*;
#[path="cleanup145_wallet_sources.rs"]
mod wallet_sources145;
#[path="recruit_cleanup_history130.rs"]
mod intent_history;
use crate::recruit_domain::protection::DomainCoverage;

type StoredResult<T> = Result<T,String>;
#[cfg(test)]
#[path="storage163_native_fixture.rs"]
pub(super) mod storage163;
#[cfg(test)]
#[path="recruit_cleanup_alias271_tests.rs"]
mod alias271_tests;
#[cfg(test)]
#[path="recruit_cleanup_borrowed308_tests.rs"]
mod borrowed308_tests;
#[track_caller] fn err()->String {eprintln!("cleanup replay {}",std::panic::Location::caller());"Malformed or inconsistent original cleanup evidence".into()}
fn stored_bytes(value:&Value)->StoredResult<Vec<u8>> {
    serde::Deserialize::deserialize(value).map_err(|_|err())
}
fn obj(value:&Value,keys:&[&str])->StoredResult<()> {
    let root=value.as_object().ok_or_else(err)?;
    if root.len()!=keys.len() || keys.iter().any(|key|!root.contains_key(*key)) {return Err(err());}
    Ok(())
}
fn num(value:&Value,key:&str)->StoredResult<u64> {value.get(key).and_then(Value::as_u64).ok_or_else(err)}
fn small(value:&Value,key:&str)->StoredResult<u32> {u32::try_from(num(value,key)?).map_err(|_|err())}
fn list(value:&Value)->StoredResult<&[Value]> {
    value.as_array().map(Vec::as_slice).filter(|rows|rows.len()<=MAX_FRAMES).ok_or_else(err)
}
fn packet(value:&Value)->StoredResult<Packet> {
    obj(value,&["sequence","command","body","tail","data"])?;
    let sequence=num(value,"sequence")?;
    if sequence==0 {return Err(err());}
    let command=u16::try_from(num(value,"command")?).map_err(|_|err())?;
    let body=stored_bytes(&value["body"])?;
    let tail=stored_bytes(&value["tail"])?;
    if body.len()>MAX_BYTES || !tail.is_empty() {return Err(err());}
    let packet=Packet {sequence,command,body:body.into(),tail:tail.into(),data:Some(value["data"].clone())};
    state::native(Codec::bundled().map_err(|_|err())?,&packet).map_err(|_|err())?;
    Ok(packet)
}
fn packets(value:&Value)->StoredResult<Vec<Packet>> {list(value)?.iter().map(packet).collect()}
struct ValidatedFrames(Vec<Packet>);
impl ValidatedFrames {
    fn parse(value:&Value)->StoredResult<Self> {
        let frames=packets(value)?;
        if frames.is_empty() || frames.windows(2).any(|pair|pair[0].sequence.checked_add(1)!=Some(pair[1].sequence))
            || frames.iter().try_fold(0usize,|n,p|n.checked_add(p.body.len()).and_then(|n|n.checked_add(6))).is_none_or(|n|n>MAX_BYTES) {
            return Err(err());
        }
        Ok(Self(frames))
    }
}
impl std::ops::Deref for ValidatedFrames {
    type Target=[Packet];
    fn deref(&self)->&Self::Target {&self.0}
}
fn bytes_match(value:&Value,bytes:&[u8])->bool {
    value.as_array().is_some_and(|rows|rows.len()==bytes.len()
        && rows.iter().zip(bytes).all(|(row,byte)|row.as_u64()==Some(u64::from(*byte))))
}
fn original<'a>(history:&'a ValidatedFrames,value:&Value)->StoredResult<&'a Packet> {
    obj(value,&["sequence","command","body","tail","data"])?;
    let sequence=num(value,"sequence")?;
    let index=sequence.checked_sub(history.first().ok_or_else(err)?.sequence)
        .and_then(|offset|usize::try_from(offset).ok()).ok_or_else(err)?;
    let row=history.get(index).filter(|row|row.sequence==sequence).ok_or_else(err)?;
    if num(value,"command")?!=u64::from(row.command) || !bytes_match(&value["body"],&row.body)
        || !bytes_match(&value["tail"],&row.tail) || value.get("data")!=row.data.as_ref() {return Err(err());}
    Ok(row)
}
fn domain(domain:Domain)->u8 {match domain {Domain::Access=>0,Domain::OwnedRoster=>1,
    Domain::MainArenaTeam=>2,Domain::EliteNormal=>3,Domain::EliteKing=>4,Domain::CrossDefense=>5,
    Domain::PeakDefense=>6,Domain::Resonance=>7,Domain::Love=>8}}
fn parse_domain(tag:u64)->StoredResult<Domain> {match tag {0=>Ok(Domain::Access),1=>Ok(Domain::OwnedRoster),
    2=>Ok(Domain::MainArenaTeam),3=>Ok(Domain::EliteNormal),4=>Ok(Domain::EliteKing),5=>Ok(Domain::CrossDefense),
    6=>Ok(Domain::PeakDefense),7=>Ok(Domain::Resonance),8=>Ok(Domain::Love),_=>Err(err())}}
fn detail(detail:&SolicitedDetail)->Value {json!({"floor":detail.request_floor,"through":detail.through_sequence,
    "body":detail.body.as_ref()})}
fn observation(before:&RecruitBefore)->StoredResult<Value> {
    let pass=|pass:&Pass|->Value {json!({"windows":pass.windows.iter().map(|window|json!({
        "domain":domain(window.domain),"floor":window.boundary.request_floor,
        "through":window.boundary.through_sequence,"requestedAtMs":window.boundary.requested_at_ms,
        "lastAtMs":window.boundary.last_packet_at_ms,"untilMs":window.boundary.observed_until_ms,
        "packets":window.packets.iter().map(fact).collect::<Vec<_>>()})).collect::<Vec<_>>(),
        "details":pass.details.iter().map(detail).collect::<Vec<_>>()})};
    Ok(json!({"schema":1,"rid":before.role().rid,"server":before.role().server_id,"name":before.role().name,
        "revision":before.0.admission.revision().map_err(|_|err())?,"cursor":before.0.cursor,
        "frames":before.0.frames.iter().map(|row|fact(&row.packet)).collect::<Vec<_>>(),
        "sends":before.0.sends.iter().map(|send|json!({"command":send.read.command(),"body":send.body.as_ref(),
            "wire":send.wire.as_ref(),"floor":send.floor,"serial":send.serial})).collect::<Vec<_>>(),
        "passes":[pass(&before.0.passes[0]),pass(&before.0.passes[1])],
        "wallet":before.resources().wallet(),"walletBase":fact(&before.0.resources.baseline),
        "walletUpdates":before.0.resources.updates.iter().map(fact).collect::<Vec<_>>(),
        "bag":before.resources().ordinary_bag().frames().iter().map(fact).collect::<Vec<_>>() }))
}
pub(super) fn before(owner:&CleanupOwner)->StoredResult<Value> {
    #[cfg(test)]
    let _deep_before_snapshot=owner.cost_span("snapshot.cleanup-before");
    let preview=owner.0.preview.get().ok_or_else(err)?;
    let rechecked=owner.0.rechecked.get().ok_or_else(err)?;
    Ok(json!({"schema":1,"initial":observation(&owner.0.initial)?,"rechecked":observation(rechecked)?,
        "pendingIntent":owner.0.intent.evidence(),"fundingPolicy":owner.0.funding_policy.as_ref().map(|policy|policy.evidence()),
        "selection":owner.selection_evidence(),"preview":{"packet":fact(&preview.preview.packet),
            "body":preview.outbound.body.as_ref(),"wire":preview.outbound.wire.as_ref(),
            "floor":preview.outbound.floor,"serial":preview.outbound.serial,
            "history":preview.history.iter().map(fact).collect::<Vec<_>>()},"nativeRosterTotalKnown":false}))
}
pub(super) fn known(owner:&CleanupOwner,history:&[Packet],postread_floor:u64,gross:Value)->StoredResult<Value> {
    let post=owner.0.post.get().ok_or_else(err)?;
    let floor=history.first().and_then(|packet|packet.sequence.checked_sub(1)).ok_or_else(err)?;
    Ok(json!({"schema":1,"after":observation(post)?,"history":history.iter().map(fact).collect::<Vec<_>>(),
        "sendFloor":floor,"postreadFloor":postread_floor,"through":post.0.cursor,"gross":gross,
        "grossGoldDebit":0,"releasedSlots":owner.0.selection.ids.len(),"nativeRosterTotalKnown":false}))
}

struct ParsedObservation {
    frames:ValidatedFrames,snapshots:[ProtectionSnapshot;2],bag:Page,wallet:Value,cursor:u64,
    first_index:u32,last_index:u32,
}
fn parse_observation(value:&Value,nonce:SessionNonce)->StoredResult<ParsedObservation> {
    #[cfg(test)]
    let _deep_observation=crate::transport::recruit_native_read::cleanup::cost_subspan("sql.cleanup-observation-replay");
    obj(value,&["schema","rid","server","name","revision","cursor","frames","sends","passes",
        "wallet","walletBase","walletUpdates","bag"])?;
    if num(value,"schema")?!=1 {return Err(err());}
    let rid=small(value,"rid")?;
    let server=value["server"].as_str().ok_or_else(err)?;
    let name=value["name"].as_str().ok_or_else(err)?;
    let revision=value["revision"].as_str().ok_or_else(err)?;
    let identity=ActorIdentity::new(rid,server,nonce,revision).map_err(|_|err())?;
    let frames=ValidatedFrames::parse(&value["frames"])?;
    let cursor=num(value,"cursor")?;
    if frames.last().map(|packet|packet.sequence)!=Some(cursor) {return Err(err());}
    let sends=list(&value["sends"])?;
    if sends.is_empty() {return Err(err());}
    let codec=Codec::bundled().map_err(|_|err())?;
    let mut prior_floor=None;
    let mut prior_serial=None;
    let mut first_index=None;
    let mut last_index=None;
    for (index,send) in sends.iter().enumerate() {
        obj(send,&["command","body","wire","floor","serial"])?;
        let command=u16::try_from(num(send,"command")?).map_err(|_|err())?;
        if !matches!(command,1199|10300|10905|13000|23200|23204|10400|10500|11025|11026|11213|24920|25605|27726|26425|10353) {
            return Err(err());
        }
        let body=stored_bytes(&send["body"])?;
        validate_request(codec,command,&body)?;
        if let Some((index,_))=signed_wire(command,&send["wire"],&body)? {
            if last_index.is_some_and(|old:u32|old.checked_add(1)!=Some(index)) {return Err(err());}
            first_index.get_or_insert(index);last_index=Some(index);
        }
        let floor=num(send,"floor")?;let serial=num(send,"serial")?;
        if serial==0 || prior_serial.is_some_and(|old:u64|old.checked_add(1)!=Some(serial))
            || prior_floor.is_some_and(|old|old>=floor) {return Err(err());}
        prior_floor=Some(floor);prior_serial=Some(serial);
        if index==0 && frames.first().map(|packet|packet.sequence)!=floor.checked_add(1) {return Err(err());}
        let through=sends.get(index+1).map(|next|num(next,"floor")).transpose()?.unwrap_or(cursor);
        let interval=frames.iter().filter(|packet|packet.sequence>floor && packet.sequence<=through).collect::<Vec<_>>();
        let accepts=|reply:u16|match command {10300=>matches!(reply,10301|10302),10500=>matches!(reply,10500|10504),_=>reply==command};
        let expected=if command==10300 {vec![10301,10302]}else{vec![command]};
        if expected.iter().any(|expected|!interval.iter().any(|packet|packet.command==*expected)) {return Err(err());}
        for packet in interval {
            if packet.command==10301 {
                let data=state::native(codec,packet).map_err(|_|err())?;
                if command!=10300 || data["rid"].as_u64()!=Some(u64::from(rid))
                    || data["srv_id"].as_str()!=Some(server) || data["name"].as_str()!=Some(name) {return Err(err());}
            }
            if packet.command==11007 && frames.iter().find(|p|p.command==11025)
                .is_some_and(|first|packet.sequence<first.sequence) {
                continue;
            }
            if !accepts(packet.command) && (crate::recruit_domain::protection::invalidates_protection(packet.command)
                || matches!(packet.command,10500|10504|10510|10511|10512|10400|13000|23200|23204|11075|11076|23201|11095|23212|16607)) {
                return Err(err());
            }
        }
    }
    let passes=list(&value["passes"])?;
    if passes.len()!=2 {return Err(err());}
    let mut snapshots=Vec::new();
    for pass in passes {
        obj(pass,&["windows","details"])?;
        let mut windows=Vec::new();
        for window in list(&pass["windows"])? {
            obj(window,&["domain","floor","through","requestedAtMs","lastAtMs","untilMs","packets"])?;
            let packets=list(&window["packets"])?.iter().map(|packet|original(&frames,packet).cloned()).collect::<StoredResult<Vec<_>>>()?;
            windows.push(ObservedWindow {domain:parse_domain(num(window,"domain")?)?,actor:identity.clone(),
                boundary:WindowBoundary {request_floor:num(window,"floor")?,through_sequence:num(window,"through")?,
                    requested_at_ms:num(window,"requestedAtMs")?,last_packet_at_ms:num(window,"lastAtMs")?,
                    observed_until_ms:num(window,"untilMs")?,buffered_bytes:0,end:WindowEnd::ObservedQuiet},packets});
        }
        let mut details=Vec::new();
        for row in list(&pass["details"])? {
            obj(row,&["floor","through","body"])?;
            let body=stored_bytes(&row["body"])?;
            let floor=num(row,"floor")?;
            if !sends.iter().any(|send|send["command"]==11026 && send["floor"]==floor && send["body"]==row["body"]) {
                return Err(err());
            }
            details.push(SolicitedDetail {request_floor:floor,through_sequence:num(row,"through")?,body:body.into()});
        }
        let first=windows.first().ok_or_else(err)?;let last=windows.last().ok_or_else(err)?;
        let original=ActorCursor {actor:identity.clone(),sequence:first.boundary.request_floor,
            observed_at_ms:first.boundary.requested_at_ms};
        let current=ActorCursor {actor:identity.clone(),sequence:last.boundary.through_sequence,
            observed_at_ms:last.boundary.observed_until_ms};
        let snapshot=ProtectionSnapshot::observe_native_roster(codec,&ProtectionContract::bundled().map_err(|_|err())?,
            &original,&current,&windows,&details).map_err(|_|err())?;
        if snapshot.coverage.values().any(|coverage|matches!(coverage,DomainCoverage::Observed {from_sequence,through_sequence}
            if from_sequence>=through_sequence)) {return Err(err());}
        snapshots.push(snapshot);
    }
    let snapshots:[ProtectionSnapshot;2]=snapshots.try_into().map_err(|_|err())?;
    for push in frames.iter().filter(|p|p.command==11007) {
        let data=state::native(codec,push).map_err(|_|err())?;
        let mut seen=std::collections::BTreeSet::new();
        for change in list(&data["ref_partners"])? {
            let id=u32::try_from(num(change,"partner_id")?).map_err(|_|err())?;
            if id==0 || !seen.insert(id) || !snapshots[0].owned.contains_key(&id) {
                return Err(err());
            }
        }
    }
    if snapshots[0].capacity!=snapshots[1].capacity || snapshots[0].buy_count!=snapshots[1].buy_count
        || snapshots[0].owned.keys().ne(snapshots[1].owned.keys()) || snapshots[0].reasons!=snapshots[1].reasons {
        return Err(err());
    }
    for &id in snapshots[0].owned.keys() {
        if !facts::same_row(&snapshots[0],&snapshots[1],id).map_err(|_|err())? {
            return Err(err());
        }
    }
    let wallet=wallet_sources145::replay(value,&frames)?;
    let mut collection=crate::dispatch_execute::bag::PageCollection::new();
    for row in list(&value["bag"])? {collection.push(codec,original(&frames,row)?).map_err(|_|err())?;}
    let bag=collection.finish().map_err(|_|err())?;
    Ok(ParsedObservation {frames,snapshots,bag,wallet,cursor,
        first_index:first_index.ok_or_else(err)?,last_index:last_index.ok_or_else(err)?})
}

fn validate_request(codec:&Codec,command:u16,body:&[u8])->StoredResult<()> {
    let fields=codec.schema.send.get(&command.to_string()).ok_or_else(err)?;
    let mut used=0;
    let value=crate::codec::decode_fields(fields,body,&mut used,0).map_err(|_|err())?;
    if used!=body.len() || crate::codec::encode_fields(fields,&value,0).map_err(|_|err())?!=body {return Err(err());}
    Ok(())
}
#[cfg(all(test,windows))]
pub(super) fn validate_wire(command:u16,value:&Value,body:&[u8])->StoredResult<()> {
    signed_wire(command,value,body).map(|_|())
}
pub(super) fn valid_cleanup_age(time:u32,sampled:i64)->bool {
    (0..9).contains(&i64::from(time).saturating_sub(sampled))
}
pub(super) fn current_cleanup_packet(wire:&[u8],body:&[u8],sampled:i64)->bool {
    matches!(signed_wire(11076,&json!(wire),body),Ok(Some((_,time))) if valid_cleanup_age(time,sampled))
}
fn signed_wire(command:u16,value:&Value,body:&[u8])->StoredResult<Option<(u32,u32)>> {
    let bytes=stored_bytes(value)?;
    if !crate::transport::needs_signature(command) {
        return if bytes==crate::codec::frame(command,body).map_err(|_|err())? {Ok(None)}else{Err(err())};
    }
    let first=bytes.get(..4).ok_or_else(err)?;
    let length=usize::try_from(u32::from_be_bytes(first.try_into().map_err(|_|err())?)).map_err(|_|err())?;
    if length<2 {return Err(err());}
    let offset=length.checked_add(4).filter(|offset|*offset<=bytes.len()).ok_or_else(err)?;
    let command_bytes=bytes.get(4..6).ok_or_else(err)?;
    if u16::from_be_bytes(command_bytes.try_into().map_err(|_|err())?)!=1197 {return Err(err());}
    let codec=Codec::bundled().map_err(|_|err())?;let mut used=0;
    let signature=crate::codec::decode_fields(codec.schema.send.get("1197").ok_or_else(err)?,
        bytes.get(6..offset).ok_or_else(err)?,&mut used,0).map_err(|_|err())?;
    let expected=crate::codec::frame(command,body).map_err(|_|err())?;
    let index=small(&signature,"idx")?;let time=small(&signature,"time")?;
    if used!=offset-6 || index==0 || time==0 || signature!=crate::transport::signing_fields(command,index,time)
        || bytes.get(offset..).ok_or_else(err)?!=expected.as_slice() {
        return Err(err());
    }
    Ok(Some((index,time)))
}
fn continuous(history:&[Packet],floor:u64,through:u64)->StoredResult<()> {
    let mut cursor=floor;
    for packet in history {if cursor.checked_add(1)!=Some(packet.sequence) {return Err(err());}cursor=packet.sequence;}
    if cursor!=through {return Err(err());}Ok(())
}
fn clock_chain(frames:&[Packet],day:i64,previous:&mut Option<i64>)->StoredResult<()> {
    for packet in frames {
        let key=match packet.command {1199=>"time",10102=>"timestamp",_=>continue};
        let time=packet.data.as_ref().and_then(|data|data.get(key)).and_then(Value::as_i64)
            .filter(|time|*time>0&&*time<=i64::from(u32::MAX)).ok_or_else(err)?;
        if previous.is_some_and(|old|time<old) || crate::spending::server_day(time).map_err(|_|err())?!=day {
            return Err(err());
        }
        *previous=Some(time);
    }
    Ok(())
}
fn header_packet(header:&Value,packet:&Packet)->StoredResult<()> {
    if header["command"].as_u64()!=Some(u64::from(packet.command)) || header["sequence"].as_u64()!=Some(packet.sequence)
        || header["body"]!=json!(packet.body.as_ref()) || header["data"]!=packet.data.clone().ok_or_else(err)?
        || header["body_sha256"].as_str()!=Some(hash(&packet.body).as_str()) {return Err(err());}
    Ok(())
}

pub(crate) fn validate_persisted_cleanup(before:&Value,handoff:Option<&Value>,wire:Option<&Value>,
    ack:Option<&Value>,known:Option<&Value>,publication:Option<&Value>)->StoredResult<()> {
    validate_persisted_cleanup_record(before,&before["original_before"],handoff,wire,ack,known,publication)
}

// Same complete historical validator, with the original immutable native record
// borrowed for this call. It returns no live owner, send or spending authority.
pub(crate) fn validate_persisted_cleanup_record(before:&Value,record:&Value,handoff:Option<&Value>,wire:Option<&Value>,
    ack:Option<&Value>,known:Option<&Value>,publication:Option<&Value>)->StoredResult<()> {
    #[cfg(test)]
    let _deep_cleanup_replay=crate::transport::recruit_native_read::cleanup::cost_subspan("sql.cleanup-persisted-replay");
    let codec=Codec::bundled().map_err(|_|err())?;
    obj(record,&["schema","initial","rechecked","selection","preview","nativeRosterTotalKnown","pendingIntent","fundingPolicy"])?;
    if record["schema"]!=1 || record["nativeRosterTotalKnown"]!=false || before["amount"]!=0
        || !before["policy"].is_null() || before["command"]!=11076 || before["family"]!="cleanup" {return Err(err());}
    let nonce=SessionNonce::generate();
    let initial=parse_observation(&record["initial"],nonce)?;
    let rechecked=parse_observation(&record["rechecked"],nonce)?;
    intent_history::validate_record(before,record,&initial,&rechecked)?;
    let day=before["day"].as_i64().ok_or_else(err)?;
    let mut clock=None;
    clock_chain(&initial.frames,day,&mut clock)?;
    clock_chain(&rechecked.frames,day,&mut clock)?;
    let clock_packet=rechecked.frames.iter().rev().find(|packet|packet.command==1199).ok_or_else(err)?;
    header_packet(&before["clock"],clock_packet)?;
    header_packet(&before["wallet"],original(&rechecked.frames,&record["rechecked"]["walletBase"])?)?;
    if before["timestamp"]!=clock_packet.data.as_ref().ok_or_else(err)?["time"]
        || before["source"]["account"]!=before["account"] || before["source"]["channel"]!=before["channel"]
        || before["source"]["role"]["rid"]!=before["rid"] || before["source"]["role"]["server"]!=before["server"]
        || before["source"]["settingsRevision"]!=record["rechecked"]["revision"]
        || record["initial"]["revision"]!=record["rechecked"]["revision"] {return Err(err());}
    for read in [&record["initial"],&record["rechecked"]] {
        if read["rid"]!=before["rid"] || read["server"]!=before["server"] {return Err(err());}
    }
    let count=record["selection"]["requiredDeficit"].as_u64().filter(|n|(1..=3).contains(n)).ok_or_else(err)? as u32;
    let selection=facts::Selection::select(&initial.snapshots[0],&initial.snapshots[1],count).map_err(|_|err())?;
    selection.recheck(&rechecked.snapshots[0],&rechecked.snapshots[1]).map_err(|_|err())?;
    for &id in initial.snapshots[1].owned.keys() {
        if !facts::same_row(&initial.snapshots[1],&rechecked.snapshots[1],id).map_err(|_|err())?
            || initial.snapshots[1].reasons.get(&id)!=rechecked.snapshots[1].reasons.get(&id) {return Err(err());}
    }
    if selection.evidence()!=record["selection"] || before["proposal"]!=record["selection"]
        || before["request"]!=selection.values() {return Err(err());}
    let body=stored_bytes(&before["body"])?;
    if facts::request(codec,11076,&body).map_err(|_|err())?!=selection.ids {return Err(err());}
    let preview=&record["preview"];
    obj(preview,&["packet","body","wire","floor","serial","history"])?;
    let preview_body=stored_bytes(&preview["body"])?;
    if preview_body!=body || num(preview,"floor")?!=initial.cursor || num(preview,"serial")?!=1 {return Err(err());}
    let (preview_index,preview_time)=signed_wire(11075,&preview["wire"],&preview_body)?.ok_or_else(err)?;
    if initial.last_index.checked_add(1)!=Some(preview_index)
        || preview_index.checked_add(1)!=Some(rechecked.first_index) {return Err(err());}
    let preview_packet=packet(&preview["packet"])?;
    let preview_history=packets(&preview["history"])?;
    continuous(&preview_history,initial.cursor,preview_history.last().ok_or_else(err)?.sequence)?;
    let mut preview_clock=None;
    clock_chain(&initial.frames,day,&mut preview_clock)?;
    let initial_time=preview_clock.ok_or_else(err)?;
    // The read-only preview is followed by two fresh roster scans. Its
    // original collection expires at 15s; the deletion itself still uses 9s.
    let preview_age = i64::from(preview_time) - initial_time;
    if !(0..15).contains(&preview_age) { return Err(err()); }
    clock_chain(&preview_history,day,&mut preview_clock)?;
    clock_chain(&rechecked.frames,day,&mut preview_clock)?;
    if preview_clock!=clock {return Err(err());}
    if preview_history.iter().any(|packet|packet.command!=11075
        && (crate::recruit_domain::protection::invalidates_protection(packet.command)
            || matches!(packet.command,10302|10500|10504|10510|10511|10512|23200|23201|23204|11076|11095|23212|16607))) {
        return Err(err());
    }
    if preview_history.iter().filter(|packet|packet.command==11075).count()!=1
        || !preview_history.iter().any(|packet|packet.sequence==preview_packet.sequence && packet.body==preview_packet.body)
        || rechecked.frames.first().is_none_or(|packet|packet.sequence<=preview_history.last().map_or(0,|packet|packet.sequence)) {
        return Err(err());
    }
    let preview=facts::Preview::parse(codec,&preview_packet,&preview_body,&selection).map_err(|_|err())?;
    if let Some(handoff)=handoff {if handoff["facts"]!=json!({"before1197":true}) {return Err(err());}}
    if let Some(wire)=wire {
        if handoff.is_none() {return Err(err());}
        let facts=&wire["facts"];
        if facts["command"]!=11076 || facts["body"]!=json!(body)
            || facts["floor"].as_u64()!=Some(rechecked.cursor) || facts["serial"]!=2 {return Err(err());}
        let (index,time)=signed_wire(11076,&facts["wire"],&body)?.ok_or_else(err)?;
        let native_time=before["timestamp"].as_i64().ok_or_else(err)?;
        if rechecked.last_index.checked_add(1)!=Some(index) {
            eprintln!("伙伴清理：发送序号与末次读取不连续");
            return Err(err());
        }
        let age=i64::from(time).saturating_sub(native_time);
        if !valid_cleanup_age(time,native_time) {
            eprintln!("伙伴清理：{}，距采样 {age} 秒",if age<0 {"时间倒退"} else {"采样已过期"});
            return Err(err());
        }
    }
    let mut original_ack=None;
    if let Some(ack)=ack {
        let wire=wire.ok_or_else(err)?;
        if ack["facts"]["written"]!=true {return Err(err());}
        if ack["facts"]["floor"]!=wire["facts"]["floor"] || ack["facts"]["serial"]!=wire["facts"]["serial"]
            || ack["facts"]["wire"]!=wire["facts"]["wire"] {return Err(err());}
        let packet=packet(&ack["facts"]["packet"])?;
        if packet.command!=11076 || packet.sequence<=rechecked.cursor {return Err(err());}
        original_ack=Some(packet);
    }
    if publication.is_some() && known.is_none() {return Err(err());}
    if let (Some(known),Some(publication))=(known,publication) {if known["facts"]!=publication["facts"] {return Err(err());}}
    if let Some(phase)=known {
        let evidence=&phase["facts"];
        obj(evidence,&["schema","after","history","sendFloor","postreadFloor","through","gross",
            "grossGoldDebit","releasedSlots","nativeRosterTotalKnown"])?;
        let after=parse_observation(&evidence["after"],nonce)?;
        let original_wire=wire.ok_or_else(err)?;
        let (delete_index,_)=signed_wire(11076,&original_wire["facts"]["wire"],&body)?.ok_or_else(err)?;
        if delete_index.checked_add(1)!=Some(after.first_index) {return Err(err());}
        if evidence["schema"]!=1 || evidence["grossGoldDebit"]!=0 || evidence["releasedSlots"]!=selection.ids.len()
            || evidence["nativeRosterTotalKnown"]!=false || evidence["after"]["rid"]!=before["rid"]
            || evidence["after"]["server"]!=before["server"] {return Err(err());}
        let history=packets(&evidence["history"])?;
        let mut result_clock=clock;
        clock_chain(&history,day,&mut result_clock)?;
        let borrow=|packet:&Packet|history.iter().find(|native|native.sequence==packet.sequence
            && native.command==packet.command && native.body==packet.body && native.data==packet.data)
            .cloned().ok_or_else(err);
        let post_frames=after.frames.iter().map(borrow).collect::<StoredResult<Vec<_>>>()?;
        let original_ack=original_ack.as_ref().ok_or_else(err)?;
        let ack=borrow(original_ack)?;
        let gross=facts::settle(facts::Settlement {codec,selection:&selection,preview:&preview,ack:&ack,
            request_body:&body,before:&rechecked.snapshots[1],after:&after.snapshots[1],
            before_resources:facts::Resources {bag:&rechecked.bag,wallet:&rechecked.wallet},
            after_resources:facts::Resources {bag:&after.bag,wallet:&after.wallet},send_floor:num(evidence,"sendFloor")?,
            postread_floor:num(evidence,"postreadFloor")?,through:num(evidence,"through")?,history:&history,postread_packets:&post_frames})
            .map_err(|_|err())?;
        if num(evidence,"sendFloor")?!=rechecked.cursor || num(evidence,"through")?!=after.cursor
            || gross.evidence()!=evidence["gross"] {return Err(err());}
        let before_time=rechecked.frames.iter().rev().find(|packet|packet.command==1199).ok_or_else(err)?;
        let after_time=after.frames.iter().rev().find(|packet|packet.command==1199).ok_or_else(err)?;
        let before_time=before_time.data.as_ref().and_then(|row|row["time"].as_i64()).ok_or_else(err)?;
        let after_time=after_time.data.as_ref().and_then(|row|row["time"].as_i64()).ok_or_else(err)?;
        if after_time<before_time || crate::spending::server_day(before_time).map_err(|_|err())?
            !=crate::spending::server_day(after_time).map_err(|_|err())? {return Err(err());}
    }
    Ok(())
}
