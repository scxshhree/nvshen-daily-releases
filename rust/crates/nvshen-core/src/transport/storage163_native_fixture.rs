//! Synthetic native audit data for storage tests, never a live cleanup owner.
//! Child of recruit_cleanup_persisted. Every projection is replayed by real parsers.
use super::*;
use crate::codec::Field;

const NOW: u32 = 1_794_477_600;
const REVISION: &str = "storage163-native-fixture";
const NAME: &str = "Storage163 fixture";
const FIRST_ID: u32 = 71;
const CAPACITY: u32 = 11;

pub(crate) struct Audit {
    pub(crate) original_before: Value,
    pub(crate) proposal: Value,
    pub(crate) request: Value,
    pub(crate) clock: Packet,
    pub(crate) wallet: Packet,
    pub(crate) wire_facts: Value,
    pub(crate) ack_facts: Value,
    pub(crate) known_facts: Value,
}

fn defaults(fields: &[Field]) -> Value {
    fields.iter().map(|field| {
        let value = match field.kind.as_str() {
            "array" => json!([]),
            "string" => json!(""),
            _ => json!(0),
        };
        (field.name.clone(), value)
    }).collect()
}

fn data(codec: &Codec, command: u16, patch: Value) -> Value {
    let mut value = defaults(&codec.schema.recv[&command.to_string()]);
    value.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
    value
}

fn partner(codec: &Codec, command: u16, id: u32) -> Value {
    let fields = &codec.schema.recv[&command.to_string()].iter()
        .find(|field| field.name == "partners").unwrap().fields;
    let mut value = defaults(fields);
    value["partner_id"] = json!(id);
    if command != 11026 {
        value["bid"] = json!(10101);
        value["star"] = json!(1);
        value["lev"] = json!(1);
    }
    value
}

fn item(codec: &Codec) -> Value {
    let fields = &codec.schema.recv["10500"].iter()
        .find(|field| field.name == "item_list").unwrap().fields;
    let mut value = defaults(fields);
    value["id"] = json!(501);
    value["base_id"] = json!(20101);
    value["quantity"] = json!(5);
    value["pos"] = json!(501);
    value["bind"] = json!(1);
    value
}

fn item_update(value: Value) -> Value {
    let mut value = value.as_object().unwrap().clone();
    value.insert("storage".into(), json!(1));
    value.insert("gemstones".into(), json!([]));
    value.insert("holy_eqm_attr".into(), json!([]));
    Value::Object(value)
}

struct Builder {
    codec: &'static Codec,
    sequence: u64,
    signed_index: u32,
    serial: u64,
    rid: u32,
    server: String,
}

impl Builder {
    fn new(rid: u32, server: &str) -> Self {
        Self { codec: Codec::bundled().unwrap(), sequence: 100,
            signed_index: 0, serial: 0, rid, server: server.into() }
    }

    fn packet(&mut self, command: u16, patch: Value) -> Packet {
        let data = data(self.codec, command, patch);
        let body = crate::codec::encode_fields(
            &self.codec.schema.recv[&command.to_string()], &data, 0,
        ).unwrap();
        self.sequence += 1;
        let packet = Packet { sequence: self.sequence, command, body: body.into(),
            tail: Vec::new().into(), data: Some(data) };
        state::native(self.codec, &packet).unwrap();
        packet
    }

    fn wire(&mut self, command: u16, body: &[u8]) -> Vec<u8> {
        let mut wire = Vec::new();
        if crate::transport::needs_signature(command) {
            self.signed_index += 1;
            let signature = self.codec.encode(1197, &crate::transport::signing_fields(
                command, self.signed_index, NOW,
            )).unwrap();
            wire.extend(crate::codec::frame(1197, &signature).unwrap());
        }
        wire.extend(crate::codec::frame(command, body).unwrap());
        signed_wire(command, &json!(wire), body).unwrap();
        wire
    }

    fn query(&mut self, frames: &mut Vec<Packet>, sends: &mut Vec<Value>,
        command: u16, patch: Value, replies: Vec<(u16, Value)>) -> Value
    {
        let mut request = defaults(&self.codec.schema.send[&command.to_string()]);
        request.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
        let body = self.codec.encode(command, &request).unwrap();
        let floor = self.sequence;
        let wire = self.wire(command, &body);
        self.serial += 1;
        let send = json!({"command":command,"body":body,"wire":wire,
            "floor":floor,"serial":self.serial});
        sends.push(send.clone());
        frames.extend(replies.into_iter().map(|(reply, data)| self.packet(reply, data)));
        send
    }

    fn role(&self) -> Value {
        json!({"rid":self.rid,"srv_id":self.server,"name":NAME,"lev":80})
    }

    fn wallet(&self) -> Value {
        json!({"lev":80,"gold":10000,"red_gold":0,"coin":5000,"activity":1,
            "friend_point":200,"hero_exp":100,"recruit_hero":999,"recruithigh_hero":888})
    }

    fn observation(&mut self, removed: bool) -> Value {
        let mut frames = Vec::new();
        let mut sends = Vec::new();
        self.query(&mut frames, &mut sends, 1199, json!({}), vec![(1199,json!({"time":NOW}))]);
        self.query(&mut frames, &mut sends, 10300, json!({}),
            vec![(10301,self.role()),(10302,self.wallet())]);
        self.query(&mut frames, &mut sends, 10905, json!({}), vec![(10905,json!({"world_lev":80}))]);
        self.query(&mut frames, &mut sends, 13000, json!({}), vec![(13000,json!({"max_dun_id":10020}))]);
        self.query(&mut frames, &mut sends, 23200, json!({}), vec![(23200,json!({
            "recruit_list":([100,200,300].iter().map(|id| json!({"group_id":id,
                "draw_list":[{"times":1,"kv_list":[
                    {"key":4,"val":u8::from(*id==300),"str_val":""},
                    {"key":5,"val":0,"str_val":""}]}]})).collect::<Vec<_>>())
        }))]);
        self.query(&mut frames, &mut sends, 23204, json!({}), vec![(23204,json!({"recruit_group":[]}))]);
        let items = if removed { vec![item(self.codec)] } else { Vec::new() };
        self.query(&mut frames, &mut sends, 10500, json!({}), vec![
            (10500,json!({"volume":100,"item_list":items})),(10504,json!({"item_list":[]}))]);

        let mut passes = Vec::new();
        for _ in 0..2 {
            let mut windows = Vec::new();
            let mut details = Vec::new();
            let mut at = 0u64;
            let mut window = |domain: Domain, floor: u64, rows: &[Packet]| {
                let through = rows.last().unwrap().sequence;
                let value = json!({"domain":super::domain(domain),"floor":floor,"through":through,
                    "requestedAtMs":at,"lastAtMs":at+10,"untilMs":at+300,
                    "packets":rows.iter().map(fact).collect::<Vec<_>>()});
                at += 500;
                windows.push(value);
            };

            let floor = self.sequence;
            let start = frames.len();
            self.query(&mut frames, &mut sends, 10300, json!({}),
                vec![(10301,self.role()),(10302,self.wallet())]);
            self.query(&mut frames, &mut sends, 10905, json!({}), vec![(10905,json!({"world_lev":80}))]);
            window(Domain::Access, floor, &frames[start..]);

            let floor = self.sequence;
            let start = frames.len();
            let ids = (FIRST_ID..FIRST_ID+CAPACITY).filter(|id| !removed || *id!=FIRST_ID).collect::<Vec<_>>();
            let bases = ids.iter().map(|id|partner(self.codec,11025,*id)).collect::<Vec<_>>();
            self.query(&mut frames, &mut sends, 11025, json!({}),
                vec![(11025,json!({"num":CAPACITY,"partners":bases}))]);
            let detail_rows = ids.iter().map(|id|partner(self.codec,11026,*id)).collect::<Vec<_>>();
            let send = self.query(&mut frames, &mut sends, 11026,
                json!({"partner_ids":ids.iter().map(|id|json!({"partner_id":id})).collect::<Vec<_>>()}),
                vec![(11026,json!({"partners":detail_rows}))]);
            details.push(json!({"floor":send["floor"],"through":self.sequence,"body":send["body"]}));
            window(Domain::OwnedRoster, floor, &frames[start..]);

            let domains = [
                (Domain::MainArenaTeam,11213,json!({}),json!({"info":([0,1,28].iter().map(|mode|json!({
                    "type":mode,"formation_type":1,"pos_info":[],"hallows_id":0})).collect::<Vec<_>>())})),
                (Domain::EliteNormal,24920,json!({"type":1}),json!({"type":1,"formations":[]})),
                (Domain::EliteKing,24920,json!({"type":2}),json!({"type":2,"formations":[]})),
                (Domain::CrossDefense,25605,json!({"type":2}),json!({"type":2,"formations":[]})),
                (Domain::PeakDefense,27726,json!({}),json!({"formations":[]})),
                (Domain::Resonance,26425,json!({}),json!({"con_list":[],"res_list":[]})),
                (Domain::Love,10353,json!({}),json!({"partnerlist":[]})),
            ];
            for (domain, command, request, reply) in domains {
                let floor = self.sequence;
                let start = frames.len();
                self.query(&mut frames, &mut sends, command, request, vec![(command,reply)]);
                window(domain, floor, &frames[start..]);
            }
            passes.push(json!({"windows":windows,"details":details}));
        }
        let baseline = frames.iter().find(|packet|packet.command==10302).unwrap();
        let updates = frames.iter().filter(|packet|packet.sequence>baseline.sequence
            && matches!(packet.command,10302|10305)).map(fact).collect::<Vec<_>>();
        let bag = frames.iter().filter(|packet|matches!(packet.command,10500|10504)).map(fact).collect::<Vec<_>>();
        let value = json!({"schema":1,"rid":self.rid,"server":self.server,"name":NAME,
            "revision":REVISION,"cursor":self.sequence,"frames":frames.iter().map(fact).collect::<Vec<_>>(),
            "sends":sends,"passes":passes,"wallet":baseline.data,"walletBase":fact(baseline),
            "walletUpdates":updates,"bag":bag});
        parse_observation(&value,SessionNonce::generate()).unwrap();
        value
    }
}

/// Pure codec/selection/replay fixture. It performs no IO and returns data only.
pub(crate) fn audit(rid: u32, server: &str) -> Audit {
    let mut builder = Builder::new(rid,server);
    let initial = builder.observation(false);
    let parsed = parse_observation(&initial,SessionNonce::generate()).unwrap();
    let selection = facts::Selection::select(&parsed.snapshots[0],&parsed.snapshots[1],1).unwrap();
    assert_eq!(selection.ids,vec![FIRST_ID]);
    let request = selection.values();
    let body = builder.codec.encode(11076,&request).unwrap();
    let preview_floor = builder.sequence;
    let preview_wire = builder.wire(11075,&body);
    let preview_packet = builder.packet(11075,json!({"code":1,"msg":"synthetic preview",
        "list":[{"id":20101,"num":5}]}));
    let preview = facts::Preview::parse(builder.codec,&preview_packet,&body,&selection).unwrap();
    let rechecked = builder.observation(false);
    let parsed = parse_observation(&rechecked,SessionNonce::generate()).unwrap();
    selection.recheck(&parsed.snapshots[0],&parsed.snapshots[1]).unwrap();
    let clock = parsed.frames.iter().rev().find(|packet|packet.command==1199).unwrap().clone();
    let wallet = original(&parsed.frames,&rechecked["walletBase"]).unwrap().clone();
    let send_floor = builder.sequence;
    let delete_wire = builder.wire(11076,&body);
    let wire_facts = json!({"command":11076,"body":body,"wire":delete_wire,"floor":send_floor,"serial":2});
    let reward = builder.packet(10510,json!({"item_list":[item_update(item(builder.codec))]}));
    let ack = builder.packet(11076,json!({"code":1,"msg":"synthetic removed","list":[{"partner_id":FIRST_ID}]}));
    let ack_facts = json!({"packet":fact(&ack),"floor":send_floor,"serial":2,"wire":delete_wire,"written":true});
    let postread_floor = builder.sequence;
    let after = builder.observation(true);
    let post = parse_observation(&after,SessionNonce::generate()).unwrap();
    let mut history = vec![reward,ack.clone()];
    history.extend(post.frames.iter().cloned());
    let gross = facts::settle(facts::Settlement {codec:builder.codec,selection:&selection,preview:&preview,
        ack:&ack,request_body:&body,before:&parsed.snapshots[1],after:&post.snapshots[1],
        before_resources:facts::Resources {bag:&parsed.bag,wallet:&parsed.wallet},
        after_resources:facts::Resources {bag:&post.bag,wallet:&post.wallet},send_floor,postread_floor,
        through:post.cursor,history:&history,postread_packets:&post.frames}).unwrap();
    let known_facts = json!({"schema":1,"after":after,"history":history.iter().map(fact).collect::<Vec<_>>(),
        "sendFloor":send_floor,"postreadFloor":postread_floor,"through":post.cursor,"gross":gross.evidence(),
        "grossGoldDebit":0,"releasedSlots":1,"nativeRosterTotalKnown":false});
    let initial_parsed = parse_observation(&initial,SessionNonce::generate()).unwrap();
    let pool_full = initial_parsed.frames.iter().find(|packet|packet.command==23200).unwrap();
    let pool_updates = initial_parsed.frames.iter().filter(|packet|packet.sequence>pool_full.sequence
        && matches!(packet.command,23202|23204)).cloned().collect::<Vec<_>>();
    let boundary = crate::recruit_domain::ReadBoundary::from_actor_read(SessionNonce::generate(),
        initial_parsed.frames[0].sequence-1,initial_parsed.cursor,NOW).unwrap();
    let pool = crate::recruit_domain::RecruitObservation::from_native_read(
        builder.codec,pool_full,&pool_updates,boundary).unwrap();
    let options = json!({"high_times":1,"normal_times":0,"friend_times":0,"allow_gold":false,"dry_run":false});
    // These UUID strings are inert historical data, not generated execution scopes.
    let pending_intent = json!({"kind":"original-planner-pending-single",
        "planner":"SessionNonce(00000000-0000-4000-8000-000000000001)",
        "session":"SessionNonce(00000000-0000-4000-8000-000000000002)",
        "configuredCursor":0,"settledBefore":0,"pool":300,"fullSequence":pool.native_sources().0.sequence,
        "consumption":{"Free":{"remaining_before":1,"next_free_at":0}},"options":options,
        "sourcePool":pool.evidence(),"executionAuthority":false,"spendingAuthority":false});
    Audit {original_before:json!({"schema":1,"initial":initial,"rechecked":rechecked,
            "selection":selection.evidence(),"preview":{"packet":fact(&preview_packet),"body":body,
                "wire":preview_wire,"floor":preview_floor,"serial":1,"history":[fact(&preview_packet)]},
            "nativeRosterTotalKnown":false,"pendingIntent":pending_intent,"fundingPolicy":null}),
        proposal:selection.evidence(),request,clock,wallet,wire_facts,ack_facts,known_facts}
}

pub(crate) fn revision() -> &'static str { REVISION }
pub(crate) fn role_name() -> &'static str { NAME }
