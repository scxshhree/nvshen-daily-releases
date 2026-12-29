//! Historical canonical packet evidence is replayed only as data, never a live owner.
use super::*;

pub(super) fn before_owned(before:&RecruitBefore)->Result<(Vec<Packet>,Vec<Packet>,Vec<SolicitedDetail>),Error> {
    let crate::recruit_domain::protection::RosterSources::Native(native)=&before.protection().roster_sources else {
        return Err(Error::before(Cause::InvalidPacket));
    };
    Ok((native.packets.iter().filter(|packet|packet.packet().command==11025).map(|packet|packet.packet().clone()).collect(),
        native.packets.iter().filter(|packet|packet.packet().command==11026).map(|packet|packet.packet().clone()).collect(),native.requests.clone()))
}
fn request(detail:&SolicitedDetail)->Value {json!({"floor":detail.request_floor,"through":detail.through_sequence,"body":detail.body.as_ref()})}
pub(super) fn before(owner:&ActionOwner)->Value {
    let before=&owner.0.before;let (base,detail,requests)=before_owned(before).expect("sealed native roster source");
    let (full,updates)=before.pools().native_sources();
    json!({"schema":1,"proposal":owner.proposal().evidence(),"request":owner.proposal().request_values(),
        "slotAdmission":owner.proposal().slot_admission(),"consumption":owner.proposal().consumption(),
        "wallet":before.resources().wallet(),"walletBase":fact(&before.0.resources.baseline),
        "role":before.0.frames.iter().rev().find(|row|row.packet.command==10301).map(|row|fact(&row.packet)),
        "walletUpdates":before.0.resources.updates.iter().map(fact).collect::<Vec<_>>(),
        "bag":before.resources().ordinary_bag().frames().iter().map(fact).collect::<Vec<_>>(),
        "pool":fact(full),"poolUpdates":updates.iter().map(fact).collect::<Vec<_>>(),
        "base":base.iter().map(fact).collect::<Vec<_>>(),"detail":detail.iter().map(fact).collect::<Vec<_>>(),
        "detailRequests":requests.iter().map(request).collect::<Vec<_>>(),
        "daily":before.0.frames.iter().find(|row|row.packet.command==10400).map(|row|fact(&row.packet)),
        "clock":fact(owner.clock_packet()),"cursor":before.0.cursor,"serverBefore":owner.timestamp(),"nativeRosterTotalKnown":false})
}
pub(super) fn settlement(owner:&ActionOwner,after:&actor::AfterRead,history:&[Packet],floor:u64)->Result<Value,Error> {
    Ok(json!({"schema":1,"requestBody":Codec::bundled().map_err(|_|Error::before(Cause::InvalidPacket))?
        .encode(23201,&owner.proposal().request_values()).map_err(|_|Error::before(Cause::InvalidPacket))?,
        "after":{"role":fact(&after.role),"bag":after.bag.frames().iter().map(fact).collect::<Vec<_>>(),"wallet":fact(&after.wallet),
            "pool":fact(&after.pools),"poolUpdates":after.pool_updates.iter().map(fact).collect::<Vec<_>>(),
            "base":after.base.iter().map(fact).collect::<Vec<_>>(),"detail":after.detail.iter().map(fact).collect::<Vec<_>>(),
            "detailRequests":after.requests.iter().map(request).collect::<Vec<_>>(),"clock":fact(&after.clock),
            "daily":after.daily.as_ref().map(fact)},
        "history":history.iter().map(fact).collect::<Vec<_>>(),"sendFloor":floor,"postreadFloor":after.postread_floor,
        "through":history.last().map(|packet|packet.sequence),"serverAfter":after.clock.data.as_ref().unwrap()["time"]}))
}

fn packet(value:&Value)->Result<Packet,String> {
    decode_recorded(value,false)
}
fn decode_recorded(value:&Value,history:bool)->Result<Packet,String> {
    let root=value.as_object().filter(|root|root.len()==5).ok_or("Invalid historical native packet")?;
    if ["sequence","command","body","tail","data"].iter().any(|key|!root.contains_key(*key)) {
        return Err("Historical native packet key set invalid".into());
    }
    let sequence=root["sequence"].as_u64().filter(|value|*value>0).ok_or("Invalid historical sequence")?;
    let command=root["command"].as_u64().and_then(|value|u16::try_from(value).ok()).ok_or("Invalid historical command")?;
    let body:Vec<u8>=serde_json::from_value(root["body"].clone()).map_err(|_|"Invalid historical body")?;
    let tail:Vec<u8>=serde_json::from_value(root["tail"].clone()).map_err(|_|"Invalid historical tail")?;
    if history && command==30600 {
        let decoded=Codec::bundled().map_err(|_|"Native codec unavailable")?.decode(command,&body).ok();
        if decoded.as_ref().map(|d|&d.data)!=root.get("data").filter(|v|!v.is_null()) ||
            decoded.as_ref().map(|d|d.tail.as_slice()).unwrap_or_default()!=tail.as_slice() {
            return Err("Unrelated equipment notice differs from its body".into());
        }
        return Ok(Packet{sequence,command,body:body.into(),tail:tail.into(),data:decoded.map(|d|d.data)});
    }
    let packet=Packet {sequence,command,body:body.into(),tail:tail.into(),data:Some(root["data"].clone())};
    state::native(Codec::bundled().map_err(|_|"Native codec unavailable")?,&packet).map_err(|_|"Historical packet is not complete canonical native")?;
    Ok(packet)
}
fn packets(value:&Value)->Result<Vec<Packet>,String> {
    value.as_array().filter(|rows|rows.len()<=MAX_FRAMES).ok_or("Historical packet array invalid")?.iter().map(packet).collect()
}
fn details(value:&Value)->Result<Vec<SolicitedDetail>,String> {
    value.as_array().filter(|rows|rows.len()<=MAX_FRAMES).ok_or("Historical detail array invalid")?.iter().map(|row| {
        Ok(SolicitedDetail {request_floor:row["floor"].as_u64().ok_or("Invalid detail floor")?,
            through_sequence:row["through"].as_u64().ok_or("Invalid detail through")?,
            body:serde_json::from_value::<Vec<u8>>(row["body"].clone()).map_err(|_|"Invalid detail body")?.into()})
    }).collect()
}
fn page(packets:&[Packet])->Result<Page,String> {
    let mut collection=crate::dispatch_execute::bag::PageCollection::new();
    for packet in packets {collection.push(Codec::bundled().map_err(|_|"Native codec unavailable")?,packet).map_err(|_|"Historical bag invalid")?;}
    collection.finish().map_err(|_|"Historical bag incomplete".into())
}

pub(crate) fn validate_persisted_draw(before:&Value,handoff:Option<&Value>,wire:Option<&Value>,ack:Option<&Value>,known:Option<&Value>,publication:Option<&Value>)
    ->Result<(),String> {
    let original=&before["original_before"];
    let body:Vec<u8>=serde_json::from_value(before["body"].clone()).map_err(|_|"Historical request body missing")?;
    let consumption:Consumption=serde_json::from_value(original["consumption"].clone()).map_err(|_|"Historical consumption missing")?;
    if Codec::bundled().map_err(|_|"Native codec unavailable")?.encode(23201,&original["request"])
        .map_err(|_|"Historical request invalid")?!=body {return Err("Historical native request mismatch".into());}
    let before_bag_packets=packets(&original["bag"])?;let before_bag=page(&before_bag_packets)?;
    let wallet_base=packet(&original["walletBase"])?;let wallet_updates=packets(&original["walletUpdates"])?;
    let before_role=packet(&original["role"])?;
    let original_clock=packet(&original["clock"])?;
    let native_before=original_clock.data.as_ref().and_then(|data|data["time"].as_u64())
        .ok_or("Historical original clock timestamp invalid")?;
    if original_clock.command!=1199 || before["clock"]["command"]!=1199
        || before["clock"]["sequence"].as_u64()!=Some(original_clock.sequence)
        || before["clock"]["body"]!=json!(original_clock.body.as_ref())
        || original_clock.data.as_ref()!=Some(&before["clock"]["data"])
        || before["timestamp"].as_u64()!=Some(native_before) || original["serverBefore"].as_u64()!=Some(native_before)
        || original["cursor"].as_u64().is_none_or(|cursor|original_clock.sequence>cursor) {
        return Err("Historical original1199/header timestamp linkage invalid".into());
    }
    let mut current=crate::assets::Snapshot::full(wallet_base.sequence,Some(state::native(
        Codec::bundled().map_err(|_|"Native codec unavailable")?,&wallet_base).map_err(|_|"Historical wallet invalid")?.clone()));
    let mut previous=wallet_base.sequence;
    for packet in &wallet_updates {
        if packet.sequence<=previous {return Err("Historical wallet update order invalid".into());}
        previous=packet.sequence;
        let value=state::native(Codec::bundled().map_err(|_|"Native codec unavailable")?,packet).map_err(|_|"Historical wallet update invalid")?;
        match packet.command {10302=>current=crate::assets::Snapshot::full(packet.sequence,Some(value.clone())),
            10305=>current.apply(packet.sequence,Some(value)),_=>return Err("Historical wallet source invalid".into())}
    }
    if current.data.as_ref()!=Some(&original["wallet"]) {return Err("Historical current wallet differs from original packets".into());}
    let pool=packet(&original["pool"])?;let pool_updates=packets(&original["poolUpdates"])?;
    let base=packets(&original["base"])?;let detail=packets(&original["detail"])?;let requests=details(&original["detailRequests"])?;
    if let Some(handoff)=handoff {
        if handoff["facts"]!=json!({"before1197":true}) {return Err("Historical handoff phase invalid".into());}
    }
    if let Some(wire)=wire {
        if handoff.is_none() {return Err("Historical wire lacks original handoff".into());}
        let facts=&wire["facts"];
        if facts["command"]!=23201 || facts["body"]!=json!(body)
            || facts["floor"].as_u64()!=original["cursor"].as_u64()
            || facts["serial"].as_u64()!=Some(1) {return Err("Historical original wire linkage invalid".into());}
        validate_wire(&facts["wire"],&body)?;
    }
    let mut original_ack=None;
    if let Some(ack)=ack {
        let wire=wire.ok_or("Historical ACK lacks wire entry")?;
        if ack["facts"]["floor"]!=wire["facts"]["floor"] || ack["facts"]["serial"]!=wire["facts"]["serial"]
            || ack["facts"]["wire"]!=wire["facts"]["wire"] {return Err("Historical ACK belongs to different outbound".into());}
        let packet=packet(&ack["facts"]["packet"])?;
        if packet.sequence<=wire["facts"]["floor"].as_u64().ok_or("Historical floor invalid")? {
            return Err("Historical ACK cursor invalid".into());
        }
        crate::recruit_domain::RecruitResult::from_native(Codec::bundled().map_err(|_|"Native codec unavailable")?,&packet)
            .map_err(|_|"Historical ACK invalid")?;
        original_ack=Some(packet);
    }
    if publication.is_some() && known.is_none() {return Err("Historical publication lacks known result".into());}
    if let (Some(known),Some(publication))=(known,publication) {
        if known["facts"]!=publication["facts"] {return Err("Historical publication changed original known result".into());}
    }
    if let Some(value)=known {
        let evidence=&value["facts"];let after=&evidence["after"];
        let server_after=evidence["serverAfter"].as_u64().and_then(|time|i64::try_from(time).ok())
            .ok_or("Historical final clock timestamp invalid")?;
        if u64::try_from(server_after).ok().is_none_or(|time|time<native_before)
            || crate::spending::server_day(server_after).map_err(|_|"Historical final server day invalid")?
                !=before["day"].as_i64().ok_or("Historical original day invalid")? {
            return Err("Historical final time left the original attempt day".into());
        }
        let after_bag_packets=packets(&after["bag"])?;
        let wallet=packet(&after["wallet"])?;let after_pool=packet(&after["pool"])?;let after_role=packet(&after["role"])?;
        let after_updates=packets(&after["poolUpdates"])?;let after_base=packets(&after["base"])?;
        let after_detail=packets(&after["detail"])?;let after_requests=details(&after["detailRequests"])?;
        let history=evidence["history"].as_array().filter(|rows|rows.len()<=MAX_FRAMES)
            .ok_or("Invalid draw history")?.iter().map(|v|decode_recorded(v,true)).collect::<Result<Vec<_>,_>>()?;
        validate_queries(original,evidence,&history,&body)?;
        let original_wire=wire.ok_or("Historical result lacks entered wire")?;
        let first=&evidence["queries"][0];
        if ["command","body","wire","floor","serial"].iter().any(|key|first[*key]!=original_wire["facts"][*key]) {
            return Err("Historical result query is not the original entered draw".into());
        }
        let original_ack=original_ack.as_ref().ok_or("Historical known result lacks original ACK")?;
        let matching=history.iter().filter(|packet|packet.command==23201).collect::<Vec<_>>();
        if matching.len()!=1 || matching[0].sequence!=original_ack.sequence || matching[0].body!=original_ack.body
            || matching[0].data!=original_ack.data {return Err("Historical settlement uses a different ACK".into());}
        let original_packets=history.iter().map(|packet|(packet.sequence,packet)).collect::<BTreeMap<_,_>>();
        let borrow=|packet:&Packet|->Result<Packet,String> {original_packets.get(&packet.sequence).filter(|original|
            original.command==packet.command && original.body==packet.body && original.data==packet.data)
            .map(|packet|(*packet).clone()).ok_or_else(||"Historical after packet not in original history".into())};
        let wallet=borrow(&wallet)?;let after_pool=borrow(&after_pool)?;let after_role=borrow(&after_role)?;
        let after_updates=after_updates.iter().map(borrow).collect::<Result<Vec<_>,_>>()?;
        let after_base=after_base.iter().map(borrow).collect::<Result<Vec<_>,_>>()?;
        let after_detail=after_detail.iter().map(borrow).collect::<Result<Vec<_>,_>>()?;
        let after_bag_packets=after_bag_packets.iter().map(borrow).collect::<Result<Vec<_>,_>>()?;
        let after_bag=page(&after_bag_packets)?;
        let facts=settlement::validate(settlement::DrawInput {codec:Codec::bundled().map_err(|_|"Native codec unavailable")?,request_body:&body,
            consumption:&consumption,before:settlement::BeforeResources {role:Some(&before_role),bag:&before_bag,wallet_base:&wallet_base,wallet_updates:&wallet_updates,
                wallet:&original["wallet"],pools:settlement::PoolRead {full:&pool,updates:&pool_updates},
                owned:settlement::OwnedRead {base:&base,detail:&detail,requests:&requests}},
            after:settlement::AfterResources {role:Some(&after_role),bag:&after_bag,wallet:&wallet,pools:settlement::PoolRead {full:&after_pool,updates:&after_updates},
                owned:settlement::OwnedRead {base:&after_base,detail:&after_detail,requests:&after_requests}},
            send_floor:evidence["sendFloor"].as_u64().ok_or("Historical send floor invalid")?,
            postread_floor:evidence["postreadFloor"].as_u64().ok_or("Historical post floor invalid")?,
            through:evidence["through"].as_u64().ok_or("Historical through invalid")?,
            server_before:original["serverBefore"].as_u64().and_then(|value|u32::try_from(value).ok()).ok_or("Historical before time invalid")?,
            server_after:evidence["serverAfter"].as_u64().and_then(|value|u32::try_from(value).ok()).ok_or("Historical after time invalid")?,history:&history})
            .map_err(|error|format!("Historical gross equations refused: {error:?}"))?;
        let amounts=facts.phase_amounts();
        if facts.evidence()!=evidence["gross"]
            || amounts.as_object().ok_or("Invalid canonical gross amounts")?.iter()
                .any(|(key,amount)|evidence.get(key)!=Some(amount))
            || !matches!(consumption,Consumption::CombinedDiamonds {..})
                && ["grossRedGoldDebit","grossRedGoldIncome","grossDiamondDebit","grossDiamondIncome"]
                    .iter().any(|key|evidence.get(*key).is_some()) {
            return Err("Historical gross result mismatch".into());
        }
        if !original["daily"].is_null() {
            let original_daily=packet(&original["daily"])?;
            let after_daily=packet(&after["daily"])?;
            let progress=crate::recruit_domain::DailyRecruitObservation::validate_historical_single_progress(
                Codec::bundled().map_err(|_|"Native codec unavailable")?,&original_daily,&after_daily)
                .map_err(|_|"Historical90003 independent progress invalid")?;
            if evidence["dailyProgress"]!=progress {return Err("Historical90003 progress differs".into());}
        }
    }
    Ok(())
}

fn validate_queries(original:&Value,evidence:&Value,history:&[Packet],draw_body:&[u8])->Result<(),String> {
    let codec=Codec::bundled().map_err(|_|"Native codec unavailable")?;
    let after=&evidence["after"];let requests=details(&after["detailRequests"])?;
    let mut expected=vec![(23201,draw_body.to_vec()),(1199,codec.encode(1199,&json!({})).map_err(|_|"Historical clock body invalid")?),
        (10300,codec.encode(10300,&json!({})).map_err(|_|"Historical initial body invalid")?),
        (23200,codec.encode(23200,&json!({})).map_err(|_|"Historical pool body invalid")?),
        (10500,codec.encode(10500,&json!({})).map_err(|_|"Historical bag body invalid")?),
        (11025,codec.encode(11025,&json!({})).map_err(|_|"Historical roster body invalid")?)];
    // Historical builds explicitly polled the group-update message.
    if evidence["queries"][4]["command"] == 23204 {
        expected.insert(4,(23204,codec.encode(23204,&json!({})).map_err(|_|"Historical group body invalid")?));
    }
    let detail_start=expected.len();
    for request in &requests {expected.push((11026,request.body.to_vec()));}
    if !original["daily"].is_null() {expected.push((10400,codec.encode(10400,&json!({})).map_err(|_|"Historical daily body invalid")?));}
    expected.push((1199,codec.encode(1199,&json!({})).map_err(|_|"Historical clock body invalid")?));
    let queries=evidence["queries"].as_array().filter(|rows|rows.len()==expected.len() && rows.len()<=MAX_FRAMES)
        .ok_or("Historical query chain length invalid")?;
    let through=evidence["through"].as_u64().ok_or("Historical through invalid")?;
    let mut previous_floor=None;let mut signed_index=None;
    for (index,(query,(command,body))) in queries.iter().zip(&expected).enumerate() {
        let keys=query.as_object().filter(|value|value.len()==6).ok_or("Historical query object invalid")?;
        if ["command","body","wire","floor","serial","written"].iter().any(|key|!keys.contains_key(*key))
            || query["command"].as_u64()!=Some(u64::from(*command)) || query["body"]!=json!(body)
            || query["serial"].as_u64()!=u64::try_from(index).ok().and_then(|index|index.checked_add(1))
            || query["written"]!=true {return Err("Historical original query changed".into());}
        let floor=query["floor"].as_u64().ok_or("Historical query floor invalid")?;
        let end=queries.get(index+1).map_or(Some(through),|query|query["floor"].as_u64())
            .filter(|end|*end>floor).ok_or("Historical query response window invalid")?;
        if previous_floor.is_some_and(|previous|floor<=previous) || end>through
            || index==0 && Some(floor)!=original["cursor"].as_u64()
            || index==1 && Some(floor)!=evidence["postreadFloor"].as_u64()
            || index>0 && !history.iter().any(|packet|packet.sequence==floor) {
            return Err("Historical query floor is not the original cursor".into());
        }
        previous_floor=Some(floor);
        if let Some((next,_))=validate_wire_for(&query["wire"],*command,body)? {
            if signed_index.is_some_and(|previous:u32|previous.checked_add(1)!=Some(next)) {
                return Err("Historical native signature index chain invalid".into());
            }
            signed_index=Some(next);
        }
        let window=history.iter().filter(|packet|packet.sequence>floor && packet.sequence<=end).collect::<Vec<_>>();
        let matches=|packets:&[Packet],responses:&[u16]|->Result<(),String> {
            let actual=window.iter().filter(|packet|responses.contains(&packet.command)).copied().collect::<Vec<_>>();
            if actual.len()!=packets.len() || actual.iter().zip(packets).any(|(actual,stored)|actual.sequence!=stored.sequence
                || actual.command!=stored.command || actual.body!=stored.body || actual.data!=stored.data) {
                return Err("Historical reply does not belong to its original query".into());
            }
            Ok(())
        };
        match *command {
            23201=>{if window.iter().filter(|packet|packet.command==23201).count()!=1 {return Err("Historical draw ACK window invalid".into());}},
            1199=>{
                let clocks=window.iter().filter(|packet|packet.command==1199).collect::<Vec<_>>();
                if clocks.len()!=1 {return Err("Historical clock query response invalid".into());}
                if index+1==queries.len() {
                    let clock=packet(&after["clock"])?;matches(&[clock.clone()],&[1199])?;
                    if clock.data.as_ref().and_then(|data|data["time"].as_u64())!=evidence["serverAfter"].as_u64() {
                        return Err("Historical final clock time differs".into());
                    }
                }
            },
            10300=>{
                let mut packets=vec![packet(&after["role"])?,packet(&after["wallet"])?];packets.sort_by_key(|packet|packet.sequence);
                matches(&packets,&[10301,10302])?;
            },
            23200=>matches(&[packet(&after["pool"])?],&[23200])?,
            23204=>matches(&packets(&after["poolUpdates"])?,&[23204])?,
            10500=>matches(&packets(&after["bag"])?,&[10500,10504])?,
            11025=>matches(&packets(&after["base"])?,&[11025])?,
            11026=>{
                let request=&requests[index-detail_start];
                if request.request_floor!=floor || request.through_sequence!=end {return Err("Historical detail query bounds differ".into());}
                let detail=packets(&after["detail"])?.into_iter().filter(|packet|packet.sequence>floor && packet.sequence<=end).collect::<Vec<_>>();
                matches(&detail,&[11026])?;
            },
            10400=>matches(&[packet(&after["daily"])?],&[10400])?,
            _=>return Err("Unexpected historical query".into()),
        }
    }
    let first=&queries[0];
    if first["floor"]!=evidence["sendFloor"] || first["body"]!=evidence["requestBody"] {
        return Err("Historical draw request differs from query chain".into());
    }
    Ok(())
}

fn validate_wire(value:&Value,body:&[u8])->Result<(),String> {
    validate_wire_for(value,23201,body).map(|_|())
}
fn validate_wire_for(value:&Value,command:u16,body:&[u8])->Result<Option<(u32,u32)>,String> {
    let bytes:Vec<u8>=serde_json::from_value(value.clone()).map_err(|_|"Historical wire bytes invalid")?;
    if !crate::transport::needs_signature(command) {
        if bytes!=crate::codec::frame(command,body).map_err(|_|"Historical native frame invalid")? {
            return Err("Historical unsigned native frame mismatch".into());
        }
        return Ok(None);
    }
    if bytes.len()<6 {return Err("Historical wire header missing".into());}
    let first=u32::from_be_bytes(bytes[..4].try_into().map_err(|_|"Historical wire header invalid")?) as usize;
    if first<2 {return Err("Historical signature frame is shorter than its command".into());}
    let offset=first.checked_add(4).filter(|offset|*offset<=bytes.len()).ok_or("Historical signature length invalid")?;
    if u16::from_be_bytes(bytes[4..6].try_into().map_err(|_|"Historical signature command invalid")?)!=1197 {
        return Err("Historical draw signature missing".into());
    }
    let codec=Codec::bundled().map_err(|_|"Native codec unavailable")?;let mut used=0;
    let signature=crate::codec::decode_fields(codec.schema.send.get("1197").ok_or("Historical signature schema missing")?,
        &bytes[6..offset],&mut used,0).map_err(|_|"Historical signature invalid")?;
    if used!=offset-6 {return Err("Historical signature has trailing bytes".into());}
    let index=signature["idx"].as_u64().and_then(|value|u32::try_from(value).ok()).ok_or("Historical signature index invalid")?;
    let time=signature["time"].as_u64().and_then(|value|u32::try_from(value).ok()).ok_or("Historical signature time invalid")?;
    if signature!=crate::transport::signing_fields(command,index,time)
        || bytes[offset..]!=crate::codec::frame(command,body).map_err(|_|"Historical native frame invalid")? {
        return Err("Historical signed draw frame mismatch".into());
    }
    Ok(Some((index,time)))
}
