use super::*;
use crate::{codec::Field, dispatch_execute::bag::PageCollection};

fn defaults(fields: &[Field]) -> Value {
    fields.iter().map(|field| (field.name.clone(), match field.kind.as_str() {
        "array" => json!([]), "string" => json!(""), _ => json!(0),
    })).collect()
}

fn data(command: u16, patch: Value) -> Value {
    let codec = Codec::bundled().unwrap();
    let mut value = defaults(&codec.schema.recv[&command.to_string()]);
    value.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
    value
}

fn packet(sequence: u64, command: u16, value: Value) -> Packet {
    let codec = Codec::bundled().unwrap();
    let body = encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    let decoded = codec.decode(command, &body).unwrap();
    assert!(decoded.tail.is_empty());
    Packet { sequence, command, body: body.into(), data: Some(decoded.data), tail: decoded.tail.into() }
}

fn item(id: u32, base_id: u32, quantity: u32) -> Value {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv["10500"].iter().find(|f| f.name == "item_list").unwrap().fields;
    let mut row = defaults(fields);
    row["id"] = json!(id); row["base_id"] = json!(base_id);
    row["quantity"] = json!(quantity); row["pos"] = json!(id);
    row["bind"] = json!(1);
    row
}

fn update(row: Value) -> Value {
    let mut row = row.as_object().unwrap().clone();
    row.insert("storage".into(), json!(1));
    row.insert("gemstones".into(), json!([]));
    row.insert("holy_eqm_attr".into(), json!([]));
    Value::Object(row)
}

fn partner(command: u16, id: u32) -> Value {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv[&command.to_string()].iter().find(|f| f.name == "partners").unwrap().fields;
    let mut row = defaults(fields);
    row["partner_id"] = json!(id);
    if command != 11026 {
        row["bid"] = json!(10101); row["lev"] = json!(1); row["star"] = json!(1);
    }
    row
}

fn pool(id: u16, remaining: u32, next: u32) -> Value {
    json!({"group_id":id,"draw_list":[{"times":1,"kv_list":[
        {"key":4,"val":remaining,"str_val":""},{"key":5,"val":next,"str_val":""}]}]})
}

fn pool_full(free_pool: Option<u16>, after: bool) -> Value {
    let rows: Vec<_> = [100, 200, 300].into_iter().map(|id| {
        if Some(id) == free_pool { pool(id, u32::from(!after), if after { 100_600 } else { 0 }) }
        else { pool(id, 0, 0) }
    }).collect();
    json!({"recruit_list":rows,"is_share":0,"is_day_share":0,"must_five_num":0})
}

fn page(frame: &Packet) -> Page {
    let mut collection = PageCollection::new();
    collection.push(Codec::bundled().unwrap(), frame).unwrap();
    collection.finish().unwrap()
}

fn query(floor: u64, through: u64, ids: &[u32]) -> SolicitedDetail {
    SolicitedDetail { request_floor: floor, through_sequence: through,
        body: Codec::bundled().unwrap().encode(11026,
            &json!({"partner_ids":ids.iter().map(|id| json!({"partner_id":id})).collect::<Vec<_>>()})).unwrap().into() }
}

struct Case {
    consumption: Consumption,
    request: Vec<u8>,
    before_bag: Page,
    before_wallet_base: Packet,
    before_wallet: Value,
    before_pools: Packet,
    before_base: Vec<Packet>,
    before_detail: Vec<Packet>,
    before_queries: Vec<SolicitedDetail>,
    after_bag: Page,
    after_wallet: Packet,
    after_pools: Packet,
    after_base: Vec<Packet>,
    after_detail: Vec<Packet>,
    after_queries: Vec<SolicitedDetail>,
    history: Vec<Packet>,
    post_floor: u64,
}

impl Case {
    fn new(consumption: Consumption, has_partner: bool, collide: bool) -> Self {
        let codec = Codec::bundled().unwrap();
        let pool_id = match &consumption {
            Consumption::OwnedItem { base_id:10401, .. } => 100,
            Consumption::Friendship { .. } => 200,
            _ => 300,
        };
        let free_pool = matches!(consumption, Consumption::Free { .. }).then_some(pool_id);
        let request = codec.encode(23201, &json!({"group_id":pool_id,"times":1,
            "recruit_type":consumption.wire_type()})).unwrap();
        let mut before_items = vec![item(1,10401,2),item(2,10403,2),item(3,10409,7),item(4,20102,8)];
        let before_bag = page(&packet(1,10500,data(10500,json!({"volume":100,"item_list":before_items}))));
        let before_wallet_base = packet(2,10302,data(10302,json!({"lev":1,"coin":200,
            "gold":500,"red_gold":if matches!(consumption,Consumption::Diamonds{..}){0}else{50},
            "friend_point":300,"hero_exp":100,"recruit_hero":10})));
        let before_wallet = before_wallet_base.data.as_ref().unwrap().clone();
        let before_pools = packet(3,23200,pool_full(free_pool,false));
        let before_base = vec![packet(4,11025,data(11025,json!({"num":100,"partners":[partner(11025,10)]})))];
        let before_detail = vec![packet(5,11026,data(11026,json!({"partners":[partner(11026,10)]})))];
        let before_queries = vec![query(4,5,&[10])];
        let mut history = Vec::new();
        let push = |history: &mut Vec<Packet>, command, value| {
            let sequence = 11 + history.len() as u64;
            history.push(packet(sequence,command,value));
        };
        let mut rewards = vec![json!({"base_id":20101,"num":3})];
        if has_partner { rewards.push(json!({"base_id":24000,"num":1})); }
        else { rewards.push(json!({"base_id":24500,"num":5})); }
        let mut wallet = before_wallet.clone();
        let wallet_change = |history: &mut Vec<Packet>, wallet: &mut Value, id:u32, key:&str, amount:u32| {
            wallet[key] = json!(amount);
            push(history,10305,json!({"assets":[{"label":id,"val":amount}]}));
        };
        match &consumption {
            Consumption::OwnedItem { base_id, .. } => {
                let id = if *base_id == 10401 {1} else {2};
                before_items[id as usize - 1]["quantity"] = json!(1);
                push(&mut history,10512,json!({"item_list":[update(item(id,*base_id,1))]}));
                if collide {
                    before_items[id as usize - 1]["quantity"] = json!(2);
                    push(&mut history,10512,json!({"item_list":[update(item(id,*base_id,2))]}));
                    rewards.push(json!({"base_id":base_id,"num":1}));
                }
            }
            Consumption::Friendship { .. } => {
                wallet_change(&mut history,&mut wallet,14,"friend_point",200);
                if collide {
                    wallet_change(&mut history,&mut wallet,14,"friend_point",300);
                    rewards.push(json!({"base_id":14,"num":100}));
                }
            }
            Consumption::CombinedDiamonds { .. } => {
                wallet_change(&mut history,&mut wallet,3,"gold",330);
                wallet_change(&mut history,&mut wallet,4,"red_gold",0);
                if collide {
                    wallet_change(&mut history,&mut wallet,3,"gold",500);
                    wallet_change(&mut history,&mut wallet,4,"red_gold",50);
                    rewards.push(json!({"base_id":3,"num":170}));
                    rewards.push(json!({"base_id":4,"num":50}));
                }
            }
            Consumption::Diamonds { .. } => {
                wallet_change(&mut history,&mut wallet,3,"gold",280);
                if collide {
                    wallet_change(&mut history,&mut wallet,3,"gold",500);
                    rewards.push(json!({"base_id":3,"num":220}));
                }
            }
            _ => {}
        }
        let (gain, score) = match pool_id {100=>(1000,1),200=>(2000,2),_=>(5000,20)};
        wallet_change(&mut history,&mut wallet,22,"hero_exp",100+gain);
        wallet_change(&mut history,&mut wallet,23,"recruit_hero",10+score);
        let gained = item(21,20101,3);
        before_items.push(gained.clone());
        let mut additions = vec![update(gained)];
        if !has_partner {
            let chips = item(22,24500,5);
            before_items.push(chips.clone()); additions.push(update(chips));
        }
        push(&mut history,10510,json!({"item_list":additions}));
        if has_partner { push(&mut history,11001,json!({"partners":[partner(11001,777)]})); }
        if free_pool.is_some() { push(&mut history,23202,json!({"group_id":pool_id,"free_cd_end":100_600,"free_times":0})); }
        push(&mut history,23201,json!({"group_id":pool_id,"times":1,"flag":0,"rewards":rewards,
            "partner_bids":if has_partner {json!([{"partner_bid":10101,"init_star":1}])}else{json!([])},
            "partner_chips":if has_partner {json!([])}else{json!([{"partner_bid":10101,"chip_bid":24500,"chip_num":5}])},
            "must_five_num":0}));
        let post_floor = history.last().unwrap().sequence;
        push(&mut history,10500,data(10500,json!({"volume":100,"item_list":before_items})));
        let after_bag = page(history.last().unwrap());
        push(&mut history,10302,wallet);
        let after_wallet = history.last().unwrap().clone();
        push(&mut history,23200,pool_full(free_pool,true));
        let after_pools = history.last().unwrap().clone();
        let mut after_base_rows = vec![partner(11025,10)];
        let mut after_detail_rows = vec![partner(11026,10)];
        let mut ids = vec![10];
        if has_partner {
            after_base_rows.push(partner(11025,777));
            after_detail_rows.push(partner(11026,777)); ids.push(777);
        }
        push(&mut history,11025,data(11025,json!({"num":100,"partners":after_base_rows})));
        let after_base = vec![history.last().unwrap().clone()];
        push(&mut history,11026,data(11026,json!({"partners":after_detail_rows})));
        let after_detail = vec![history.last().unwrap().clone()];
        let after_queries = vec![query(after_base[0].sequence,after_detail[0].sequence,&ids)];
        Self { consumption,request,before_bag,before_wallet_base,before_wallet,before_pools,
            before_base,before_detail,before_queries,after_bag,after_wallet,after_pools,
            after_base,after_detail,after_queries,history,post_floor }
    }

    fn input(&self) -> DrawInput<'_> {
        DrawInput { codec:Codec::bundled().unwrap(),request_body:&self.request,consumption:&self.consumption,
            before:BeforeResources {role:None,bag:&self.before_bag,wallet_base:&self.before_wallet_base,wallet_updates:&[],
                wallet:&self.before_wallet,pools:PoolRead {full:&self.before_pools,updates:&[]},
                owned:OwnedRead {base:&self.before_base,detail:&self.before_detail,requests:&self.before_queries}},
            after:AfterResources {role:None,bag:&self.after_bag,wallet:&self.after_wallet,
                pools:PoolRead {full:&self.after_pools,updates:&[]},
                owned:OwnedRead {base:&self.after_base,detail:&self.after_detail,requests:&self.after_queries}},
            send_floor:10,postread_floor:self.post_floor,through:self.history.last().unwrap().sequence,
            server_before:100_000,server_after:100_001,history:&self.history }
    }

    fn replace(&mut self, sequence:u64, value:Value) {
        let index = self.history.iter().position(|p|p.sequence==sequence).unwrap();
        let command = self.history[index].command;
        let packet = packet(sequence,command,value);
        if self.after_wallet.sequence == sequence { self.after_wallet = packet.clone(); }
        if self.after_pools.sequence == sequence { self.after_pools = packet.clone(); }
        if self.after_base[0].sequence == sequence { self.after_base[0] = packet.clone(); }
        if self.after_detail[0].sequence == sequence { self.after_detail[0] = packet.clone(); }
        if self.after_bag.frames()[0].sequence == sequence { self.after_bag = page(&packet); }
        self.history[index] = packet;
    }
}

fn ticket() -> Consumption { Consumption::OwnedItem {base_id:10403,quantity:1} }

#[test]
fn recruit_gross_all_four_real_routes_use_native_codec_pages_and_exact_consumption() {
    for route in [ticket(),Consumption::OwnedItem{base_id:10401,quantity:1},
        Consumption::Friendship{asset_id:14,quantity:100},
        Consumption::Diamonds{asset_id:3,gold:220,red_gold:0},
        Consumption::Free{remaining_before:1,next_free_at:0}]
    {
        let case = Case::new(route.clone(),true,false);
        let facts = validate(case.input()).unwrap();
        assert_eq!(facts.new_owned_ids(),&BTreeSet::from([777]));
        assert_eq!(facts.rewards().get(&20101),Some(&3));
        assert_eq!(facts.history().len(),case.history.len());
        assert_eq!(facts.ack().sequence,case.post_floor);
        assert_eq!(facts.evidence()["grantsReplay"],false);
        match route {
            Consumption::Free{..} => assert_eq!(facts.free_quota_used(),1),
            Consumption::OwnedItem{base_id,..} => assert_eq!(facts.item_consumed(),Some((base_id,1))),
            Consumption::Friendship{..} => assert_eq!(facts.friendship_used(),100),
            Consumption::Diamonds{..} => assert_eq!(facts.diamonds_used(),220),
            _=>panic!("fixture route"),
        }
    }
}

#[test]
fn recruit_gross_chips_only_never_invents_a_new_owned_partner() {
    let case = Case::new(ticket(),false,false);
    let facts = validate(case.input()).unwrap();
    assert!(facts.new_owned_ids().is_empty());
    assert_eq!(facts.rewards().get(&24500),Some(&5));
    assert!(!facts.rewards().contains_key(&24000));
}

#[test]
fn recruit_gross_display_partner_items_are_matched_to_positive_instances_not_bag_stacks() {
    let case = Case::new(ticket(),true,false);
    let facts = validate(case.input()).unwrap();
    assert!(!facts.rewards().contains_key(&24000));
    assert_eq!(facts.new_owned_ids(),&BTreeSet::from([777]));
    assert_eq!(PARTNER_DISPLAY.len(),137);
    assert_eq!(PARTNER_DISPLAY.iter().map(|row|row.0).collect::<BTreeSet<_>>().len(),137);
    let mut case = case;
    let mut ack = case.history.iter().find(|p|p.command==23201).unwrap().data.clone().unwrap();
    ack["rewards"][1]["base_id"]=json!(24100);
    case.replace(case.post_floor,ack);
    assert_eq!(validate(case.input()).err(),Some(SettlementError::Partner));
}

#[test]
fn recruit_gross_chip_metadata_display_overlap_is_one_gain_and_wrong_amount_is_ambiguous() {
    let mut case = Case::new(ticket(),false,false);
    let facts = validate(case.input()).unwrap();
    assert_eq!(facts.rewards().get(&24500),Some(&5));
    let mut ack = case.history.iter().find(|p|p.command==23201).unwrap().data.clone().unwrap();
    ack["rewards"][1]["num"]=json!(4);
    case.replace(case.post_floor,ack);
    assert_eq!(validate(case.input()).err(),Some(SettlementError::Ack));
}

#[test]
fn recruit_gross_chip_conversion_can_show_original_partner_item_or_metadata_only() {
    for display in [true,false] {
        let mut case = Case::new(ticket(),false,false);
        let mut ack = case.history.iter().find(|p|p.command==23201).unwrap().data.clone().unwrap();
        if display { ack["rewards"][1]=json!({"base_id":24000,"num":1}); }
        else { ack["rewards"].as_array_mut().unwrap().remove(1); }
        case.replace(case.post_floor,ack);
        let facts = validate(case.input()).unwrap();
        assert_eq!(facts.rewards().get(&24500),Some(&5));
        assert!(facts.new_owned_ids().is_empty());
    }
}

#[test]
fn recruit_gross_same_item_friendship_and_diamond_rewards_require_ordered_gross_chain() {
    for route in [ticket(),Consumption::Friendship{asset_id:14,quantity:100},
        Consumption::Diamonds{asset_id:3,gold:220,red_gold:0}]
    {
        let case = Case::new(route,true,true);
        let facts = validate(case.input()).unwrap();
        assert_eq!(facts.gross_gold_income(),if matches!(case.consumption,Consumption::Diamonds{..}) {220}else{0});
        let mut missing = case;
        let first = missing.history[0].sequence;
        let second = missing.history[1].sequence;
        // Keep both packet identities/cursors, but make the actual resource
        // unchanged. A matching final net-zero snapshot is insufficient.
        if missing.history[0].command == 10512 {
            missing.replace(first,json!({"item_list":[update(item(2,10403,2))]}));
            missing.replace(second,json!({"item_list":[update(item(2,10403,2))]}));
        } else {
            let (label,value) = if matches!(missing.consumption,Consumption::Friendship{..}) {(14,300)}else{(3,500)};
            missing.replace(first,json!({"assets":[{"label":label,"val":value}]}));
            missing.replace(second,json!({"assets":[{"label":label,"val":value}]}));
        }
        assert!(validate(missing.input()).is_err());
    }
}

#[test]
fn recruit_gross_native_flag_is_not_a_success_or_rejection_code() {
    let mut case = Case::new(ticket(),true,false);
    let mut ack = case.history.iter().find(|p|p.command==23201).unwrap().data.clone().unwrap();
    ack["flag"] = json!(u32::MAX);
    case.replace(case.post_floor,ack);
    assert!(validate(case.input()).is_ok());
}

#[test]
fn recruit_gross_template_ack_without_positive_11001_is_not_owned_instance_proof() {
    let mut case = Case::new(ticket(),true,false);
    let sequence = case.history.iter().find(|p|p.command==11001).unwrap().sequence;
    case.replace(sequence,json!({"partners":[]}));
    assert_eq!(validate(case.input()).err(),Some(SettlementError::Partner));
}

#[test]
fn recruit_gross_new_owned_id_requires_matching_template_star_and_solicited_detail() {
    for fault in ["template","star","oldid","detail","request"] {
        let mut case = Case::new(ticket(),true,false);
        if fault == "request" { case.after_queries[0] = query(case.after_base[0].sequence,case.after_detail[0].sequence,&[10]); }
        else if fault == "detail" {
            let mut value = case.after_detail[0].data.clone().unwrap(); value["partners"][1]["atk"] = json!(1);
            case.replace(case.after_detail[0].sequence,value);
        } else {
            let original = case.history.iter().find(|p|p.command==11001).unwrap();
            let mut value = original.data.clone().unwrap(); let sequence = original.sequence;
            match fault {"template"=>value["partners"][0]["bid"]=json!(10102),
                "star"=>value["partners"][0]["star"]=json!(2),
                _=>value["partners"][0]["partner_id"]=json!(10)};
            case.replace(sequence,value);
        }
        assert!(validate(case.input()).is_err(),"{fault}");
    }
}

#[test]
fn recruit_gross_unknown_tip_foreign_acquisition_extra_ack_and_history_gap_stay_unsettled() {
    for command in [12741,11095,23201] {
        let mut case = Case::new(ticket(),true,false);
        let value = match command {12741=>data(12741,json!({"msg":"capacity"})),
            23201=>case.history.iter().find(|p|p.command==23201).unwrap().data.clone().unwrap(),
            _=>data(command,json!({}))};
        case.history[0] = packet(11,command,value);
        assert!(validate(case.input()).is_err(),"{command}");
    }
    let mut case = Case::new(ticket(),true,false);
    case.history[0].sequence = 12;
    assert_eq!(validate(case.input()).err(),Some(SettlementError::History));
}

#[test]
fn recruit_gross_identical_bytes_from_a_different_postread_packet_are_not_original_custody() {
    let mut case = Case::new(ticket(),true,false);
    case.after_wallet = packet(case.after_wallet.sequence,10302,case.after_wallet.data.clone().unwrap());
    assert_eq!(validate(case.input()).err(),Some(SettlementError::History));
}

#[test]
fn recruit_gross_fresh_missing_ticket_row_alone_is_never_authoritative_zero() {
    let mut case = Case::new(ticket(),true,false);
    let sequence = case.history.iter().find(|p|p.command==10512).unwrap().sequence;
    case.replace(sequence,json!({"item_list":[update(item(2,10403,2))]}));
    let frame = case.after_bag.frames()[0].clone();
    let mut value = frame.data.unwrap();
    value["item_list"].as_array_mut().unwrap().retain(|row| row["id"]!=2);
    case.replace(frame.sequence,value);
    assert_eq!(validate(case.input()).err(),Some(SettlementError::Inventory));
}

#[test]
fn recruit_gross_10511_removes_the_original_last_instance_and_10512_updates_not_removes() {
    let mut case = Case::new(ticket(),true,false);
    let mut baseline = case.before_bag.frames()[0].data.clone().unwrap();
    baseline["item_list"][1]["quantity"] = json!(1);
    case.before_bag = page(&packet(1,10500,baseline));
    let sequence = case.history.iter().find(|p|p.command==10512).unwrap().sequence;
    let index = case.history.iter().position(|p|p.sequence==sequence).unwrap();
    case.history[index] = packet(sequence,10511,json!({"item_list":[{"storage":1,"id":2,"pos":2}]}));
    let frame = case.after_bag.frames()[0].clone();
    let mut value = frame.data.unwrap();
    value["item_list"].as_array_mut().unwrap().retain(|row| row["id"]!=2);
    case.replace(frame.sequence,value);
    assert!(validate(case.input()).is_ok());
    case.history[index] = packet(sequence,10511,json!({"item_list":[{"storage":1,"id":2,"pos":3}]}));
    assert_eq!(validate(case.input()).err(),Some(SettlementError::Inventory));
}

#[test]
fn recruit_gross_metadata_expiry_unrelated_item_and_special10409_changes_are_rejected() {
    for fault in ["metadata","expiry","unrelated","special"] {
        let mut case = Case::new(ticket(),true,false);
        let sequence = case.history.iter().find(|p|p.command==10512).unwrap().sequence;
        let mut row = match fault {"unrelated"=>item(4,20102,7),"special"=>item(3,10409,6),_=>item(2,10403,1)};
        if fault=="metadata" {row["bind"]=json!(0);}
        if fault=="expiry" {row["expire_time"]=json!(100_000);}
        case.replace(sequence,json!({"item_list":[update(row)]}));
        assert!(validate(case.input()).is_err(),"{fault}");
    }
}

#[test]
fn recruit_gross_ordinary_addition_cannot_reuse_an_existing_instance_id() {
    let mut case = Case::new(ticket(),true,false);
    let sequence = case.history.iter().find(|p|p.command==10510).unwrap().sequence;
    case.replace(sequence,json!({"item_list":[update(item(4,20101,3))]}));
    assert_eq!(validate(case.input()).err(),Some(SettlementError::Inventory));
}

#[test]
fn recruit_gross_extra_wallet_debit_even_if_later_full_heals_is_rejected() {
    let mut case = Case::new(ticket(),true,false);
    let sequence = case.history.iter().find(|p|p.command==10305).unwrap().sequence;
    let value = json!({"assets":[{"label":22,"val":5100},{"label":3,"val":499}]});
    case.replace(sequence,value);
    assert_eq!(validate(case.input()).err(),Some(SettlementError::Wallet));
}

#[test]
fn recruit_gross_red_gold_is_not_a_substitute_for_exact220_gold() {
    let mut case = Case::new(Consumption::Diamonds{asset_id:3,gold:220,red_gold:0},true,false);
    let sequence = case.history[0].sequence;
    case.replace(sequence,json!({"assets":[{"label":4,"val":0},{"label":3,"val":330}]}));
    assert_eq!(validate(case.input()).err(),Some(SettlementError::Wallet));
}

#[test]
fn recruit_gross_paid_native_split_requires_zero_original_red_gold() {
    let mut case = Case::new(Consumption::Diamonds{asset_id:3,gold:220,red_gold:0},true,false);
    let mut value = case.before_wallet_base.data.clone().unwrap(); value["red_gold"]=json!(50);
    case.before_wallet_base=packet(2,10302,value.clone()); case.before_wallet=value;
    assert_eq!(validate(case.input()).err(),Some(SettlementError::Route));
}

#[test]
fn recruit_gross_type5_10409_and_wrong_route_amount_are_refused_without_fallback() {
    for route in [Consumption::SpecialItem{base_id:10409,quantity:1},
        Consumption::Diamonds{asset_id:3,gold:200,red_gold:0},
        Consumption::Friendship{asset_id:14,quantity:99},
        Consumption::OwnedItem{base_id:10401,quantity:2}]
    {
        let case = Case::new(route,true,false);
        assert_eq!(validate(case.input()).err(),Some(SettlementError::Route));
    }
}

#[test]
fn recruit_gross_free_quota_must_decrease_once_without_five_am_cycle_crossing() {
    let case = Case::new(Consumption::Free{remaining_before:1,next_free_at:0},true,false);
    assert!(validate(case.input()).is_ok());
    let mut input = case.input(); input.server_after=190_801;
    assert_eq!(validate(input).err(),Some(SettlementError::Pool));
    let mut case = case;
    let sequence = case.after_pools.sequence;
    let mut value = case.after_pools.data.clone().unwrap();
    value["recruit_list"][2]["draw_list"][0]["kv_list"][0]["val"] = json!(1);
    case.replace(sequence,value);
    assert_eq!(validate(case.input()).err(),Some(SettlementError::Pool));
}

#[test]
fn recruit_gross_free_cycle_is_five_am_in_the_existing_utc8_server_calendar() {
    let case = Case::new(Consumption::Free{remaining_before:1,next_free_at:0},true,false);
    let mut crossing = case.input();
    crossing.server_before=75_599; crossing.server_after=75_600;
    assert_eq!(validate(crossing).err(),Some(SettlementError::Pool));
    let mut same = case.input();
    same.server_before=75_600; same.server_after=75_601;
    assert!(validate(same).is_ok());
}

#[test]
fn recruit_gross_positive_native_free_quota_is_not_vetoed_by_a_future_next_time() {
    let mut case = Case::new(Consumption::Free{remaining_before:1,next_free_at:100_100},true,false);
    let mut before = case.before_pools.data.clone().unwrap();
    before["recruit_list"][2]["draw_list"][0]["kv_list"][1]["val"]=json!(100_100);
    case.before_pools=packet(3,23200,before);
    assert!(validate(case.input()).is_ok());
    let mut input=case.input(); input.server_after=100_100;
    assert_eq!(validate(input).err(),Some(SettlementError::Pool));
}

#[test]
fn recruit_gross_nonfree_friendship_pool_does_not_need_invented_free_quota_keys() {
    let mut case = Case::new(Consumption::Friendship{asset_id:14,quantity:100},true,false);
    let mut before = case.before_pools.data.clone().unwrap();
    before["recruit_list"][1]["draw_list"][0]["kv_list"] = json!([]);
    case.before_pools = packet(3,23200,before.clone());
    case.replace(case.after_pools.sequence,before);
    assert!(validate(case.input()).is_ok());
}

#[test]
fn recruit_gross_nonselected_known_owned_rows_and_capacity_cannot_change() {
    for fault in ["oldrow","capacity","missing"] {
        let mut case = Case::new(ticket(),true,false);
        let mut value = case.after_base[0].data.clone().unwrap();
        match fault {"oldrow"=>value["partners"][0]["is_lock"]=json!([{"lock_type":1,"is_lock":1}]),
            "capacity"=>value["num"]=json!(101),
            _=>{value["partners"].as_array_mut().unwrap().remove(0);}};
        case.replace(case.after_base[0].sequence,value);
        assert!(validate(case.input()).is_err(),"{fault}");
    }
}

#[test]
fn recruit_gross_native_body_data_tail_and_request_extensions_are_checked() {
    let mut case = Case::new(ticket(),true,false);
    let index = case.history.iter().position(|p|p.command==23201).unwrap();
    case.history[index].data.as_mut().unwrap()["flag"] = json!(8);
    assert_eq!(validate(case.input()).err(),Some(SettlementError::Ack));
    let mut case = Case::new(ticket(),true,false);
    case.history[index].tail = vec![0].into();
    assert_eq!(validate(case.input()).err(),Some(SettlementError::Ack));
    let mut case = Case::new(ticket(),true,false);
    case.request.push(0);
    assert_eq!(validate(case.input()).err(),Some(SettlementError::Request));
}

#[test]
fn recruit_gross_before_wallet_copy_cannot_substitute_for_its_native_sources() {
    let mut case = Case::new(ticket(),true,false);
    case.before_wallet["gold"]=json!(501);
    assert_eq!(validate(case.input()).err(),Some(SettlementError::Wallet));
}


fn combined()->Consumption {Consumption::CombinedDiamonds {asset_id:3,total:220}}

#[test]
fn recruit_mixed_gross_counts_each_currency_and_exact_ack_income_before_confirming_new_owned() {
    for collide in [false,true] {
        let case=Case::new(combined(),true,collide);
        let facts=validate(case.input()).unwrap();
        assert_eq!((facts.gross_gold_debit(),facts.gross_red_gold_debit()),(170,50));
        assert_eq!(facts.diamonds_used(),220);
        assert_eq!((facts.gross_gold_income(),facts.gross_red_gold_income()),if collide {(170,50)}else{(0,0)});
        assert_eq!(facts.ledger_income(),if collide {220}else{0});
        assert_eq!(facts.new_owned_ids(),&BTreeSet::from([777]));
        assert_eq!(facts.evidence()["combinedPayment"],facts.phase_amounts());
    }
}

#[test]
fn recruit_mixed_gross_refuses_same_total_wrong_ack_coin_missing_push_or_label15() {
    for mutation in 0..4 {
        let mut case=Case::new(combined(),true,true);
        match mutation {
            0=>{
                let mut ack=case.history.iter().find(|p|p.command==23201).unwrap().data.clone().unwrap();
                let rows=ack["rewards"].as_array_mut().unwrap();
                rows.iter_mut().find(|row|row["base_id"]==3).unwrap()["num"]=json!(169);
                rows.iter_mut().find(|row|row["base_id"]==4).unwrap()["num"]=json!(51);
                case.replace(case.post_floor,ack);
            },
            1=>{
                let p=case.history.iter().find(|p|p.command==10305&&p.data.as_ref().unwrap()["assets"][0]["label"]==4).unwrap();
                case.replace(p.sequence,json!({"assets":[{"label":4,"val":1}]}));
            },
            2=>{
                let p=case.history.iter().find(|p|p.command==10305&&p.data.as_ref().unwrap()["assets"][0]["label"]==4).unwrap();
                case.replace(p.sequence,json!({"assets":[{"label":15,"val":0}]}));
            },
            3=>{
                let p=case.history.iter().find(|p|p.command==10305&&p.data.as_ref().unwrap()["assets"][0]["label"]==4).unwrap();
                case.replace(p.sequence,json!({"assets":[]}));
            },
            _=>unreachable!(),
        }
        assert!(matches!(validate(case.input()).err(),Some(SettlementError::Wallet)),"mutation {mutation}");
    }
}

#[test]
fn recruit_mixed_gross_preserves_partner_detail_and_old_gold_only_history() {
    let mut case=Case::new(combined(),true,false);
    let sequence=case.after_detail[0].sequence;
    case.replace(sequence,data(11026,json!({"partners":[partner(11026,10)]})));
    assert!(matches!(validate(case.input()).err(),Some(SettlementError::Detail)));
    let old=Case::new(Consumption::Diamonds {asset_id:3,gold:220,red_gold:0},true,false);
    assert!(validate(old.input()).unwrap().evidence().get("combinedPayment").is_none());
}
