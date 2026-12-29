//! One server-selected daily composition; stored frames never grant live authority.
use crate::{
    assets::{CoinTracker, SessionNonce},
    codec::Codec,
    economic_options::{EquipmentOptions, ValidatedEquipmentRoots},
    economic_resources::{complete_native_packet, observe_exact_coin_decrease},
    login::gateway::Role,
    transport::Packet,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

pub(crate) const QUEST: u32 = 90024;
pub(crate) const COIN: u32 = 1056;
pub(crate) const ROOTS: [u32; 4] = [40102, 40202, 40302, 40402];
pub(crate) const MAX_FRAMES: usize = 128;
pub(crate) const MAX_BYTES: usize = 128 * 1024;
const RULES: &str = include_str!("../../../data/economic-rules.json");
const RULES_SHA: &str = "e34ece9491f87fdc83186669ed868b67453c9b9d70d572f7114a6041f9f81ac7";

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub(crate) enum Error {
    #[error("original equipment daily options or revision changed")]
    Options,
    #[error("native equipment daily frame is malformed")]
    Frame,
    #[error("native equipment daily objective is missing, repeated or changed")]
    Objective,
    #[error("native equipment daily role or service day changed")]
    Identity,
    #[error("native equipment daily preview or recipe is invalid")]
    Preview,
    #[error("native equipment daily history is incomplete")]
    History,
    #[error("native equipment daily cost is not one exact gross1056 debit")]
    Cost,
}

pub(crate) fn digest(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}

#[derive(Clone, Debug)]
pub(crate) struct Options {
    original: EquipmentOptions,
    roots: Vec<u32>,
    raw: Option<Value>,
    revision: String,
}
impl Options {
    pub(crate) fn parse(raw: Option<&Value>) -> Result<Self, Error> {Self::parse_mode(raw,false)}
    pub(crate) fn complete_daily_v8(raw:&Value)->Result<Self,Error>{
        if raw.get("dry_run")!=Some(&json!(false))||raw.get("base_id")!=Some(&json!(0))||raw.get("num")!=Some(&json!(1))||raw.get("times")!=Some(&json!(1))||raw.get("one_key")!=Some(&json!(false)){return Err(Error::Options);}
        // mk_equipmake passes only these five arguments. Other saved fields,
        // including a historical daily_only=false, remain opaque original data.
        Self::parse_mode(Some(raw),true)
    }
    fn parse_mode(raw:Option<&Value>,complete_daily:bool)->Result<Self,Error>{
        let contract = ValidatedEquipmentRoots::bundled().map_err(|_| Error::Options)?;
        let original = EquipmentOptions::parse(raw, &contract).map_err(|_| Error::Options)?;
        if !complete_daily && raw
            .and_then(|row| row.get("daily_only"))
            .is_some_and(|value| value != &json!(true))
        {
            return Err(Error::Options);
        }
        let base = raw
            .and_then(|row| row.get("base_id"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let roots = if original.is_idle_before_reads() {
            vec![]
        } else if base == 0 {
            ROOTS.to_vec()
        } else {
            vec![u32::try_from(base).map_err(|_| Error::Options)?]
        };
        let document: Value = serde_json::from_str(RULES).map_err(|_| Error::Options)?;
        if digest(RULES.as_bytes()) != RULES_SHA {
            return Err(Error::Options);
        }
        let revision = document["revision"]
            .as_str()
            .ok_or(Error::Options)?
            .to_owned();
        Ok(Self {
            original,
            roots,
            raw: raw.cloned(),
            revision,
        })
    }
    pub(crate) fn disabled(&self) -> bool {
        self.original.is_idle_before_reads()
    }
    pub(crate) fn dry_run(&self) -> bool {
        !self.original.requests_synthesis()
    }
    pub(crate) fn roots(&self) -> &[u32] {
        &self.roots
    }
    pub(crate) fn revision(&self) -> &str {
        &self.revision
    }
    pub(crate) fn raw(&self) -> Option<&Value> {
        self.raw.as_ref()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Frame {
    pub(crate) sequence: u64,
    pub(crate) command: u16,
    pub(crate) body: Vec<u8>,
}
impl Frame {
    pub(crate) fn capture(codec: &Codec, packet: &Packet) -> Result<Self, Error> {
        complete_native_packet(codec, packet).map_err(|_| Error::Frame)?;
        if packet.body.len() > MAX_BYTES {
            return Err(Error::History);
        }
        Ok(Self {
            sequence: packet.sequence,
            command: packet.command,
            body: packet.body.to_vec(),
        })
    }
    pub(crate) fn packet(&self, codec: &Codec, sequence: u64) -> Result<Packet, Error> {
        if self.sequence == 0 || self.body.len() > MAX_BYTES {
            return Err(Error::Frame);
        }
        let decoded = codec
            .decode(self.command, &self.body)
            .map_err(|_| Error::Frame)?;
        if !decoded.tail.is_empty() {
            return Err(Error::Frame);
        }
        Ok(Packet {
            sequence,
            command: self.command,
            body: self.body.clone().into(),
            data: Some(decoded.data),
            tail: vec![].into(),
        })
    }
    pub(crate) fn data(&self, codec: &Codec) -> Result<Value, Error> {
        self.packet(codec, self.sequence)?.data.ok_or(Error::Frame)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReadStamp {
    pub(crate) command: u16,
    pub(crate) expected: u16,
    pub(crate) issued_after: u64,
    pub(crate) reply: u64,
    pub(crate) root: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Extra {
    key: u8,
    value: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Progress {
    id: i16,
    finish: u8,
    target: u32,
    target_val: u32,
    value: u32,
    ext_data: Vec<Extra>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Objective {
    id: u32,
    finish: u8,
    accept_time: u32,
    progress: Vec<Progress>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuestList {
    quest_list: Vec<Objective>,
}
impl Objective {
    fn optional(value: &Value) -> Result<Option<Self>, Error> {
        let rows: QuestList =
            serde_json::from_value(value.clone()).map_err(|_| Error::Objective)?;
        let mut ids = BTreeSet::new();
        let mut selected = None;
        for row in rows.quest_list {
            if row.id == 0 || row.finish > 3 || !ids.insert(row.id) {
                return Err(Error::Objective);
            }
            let mut progress = BTreeSet::new();
            for entry in &row.progress {
                let mut extra = BTreeSet::new();
                if entry.finish > 1
                    || !progress.insert(entry.id)
                    || entry.ext_data.iter().any(|value| !extra.insert(value.key))
                {
                    return Err(Error::Objective);
                }
            }
            if row.id == QUEST {
                selected = Some(row);
            }
        }
        let Some(row) = selected else {
            return Ok(None);
        };
        if row.progress.len() != 1
            || row.progress[0].target != 0
            || row.progress[0].target_val != 1
            || !row.progress[0].ext_data.is_empty()
        {
            return Err(Error::Objective);
        }
        Ok(Some(row))
    }
    pub(crate) fn from_data(value: &Value) -> Result<Self, Error> {
        Self::optional(value)?.ok_or(Error::Objective)
    }
    pub(crate) fn pending(&self) -> bool {
        self.finish == 0 && self.progress[0].finish == 0 && self.progress[0].value == 0
    }
    pub(crate) fn already_ready(&self) -> bool {
        matches!(self.finish, 1 | 2) && self.progress[0].finish == 1 && self.progress[0].value == 1
    }
    fn ready_after(&self, original: &Self) -> bool {
        let mut expected = original.clone();
        expected.finish = 1;
        expected.progress[0].finish = 1;
        expected.progress[0].value = 1;
        original.pending() && *self == expected
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    id: u32,
    group: u8,
    #[serde(rename = "type")]
    kind: u8,
    material: u32,
    quantity: u32,
    coin: u32,
    next: u32,
    name: String,
    #[serde(rename = "materialName")]
    material_name: String,
}
pub(crate) struct Rules {
    recipes: BTreeMap<u32, Recipe>,
}
impl Rules {
    pub(crate) fn bundled() -> Result<Self, Error> {
        ValidatedEquipmentRoots::bundled().map_err(|_| Error::Preview)?;
        if digest(RULES.as_bytes()) != RULES_SHA {
            return Err(Error::Preview);
        }
        let document: Value = serde_json::from_str(RULES).map_err(|_| Error::Preview)?;
        let rows: Vec<Recipe> = serde_json::from_value(document["equipment"]["recipes"].clone())
            .map_err(|_| Error::Preview)?;
        if rows.len() != 64
            || document["equipment"]["roots"] != json!(ROOTS)
            || document["quests"][QUEST.to_string()]["lev"] != 30
        {
            return Err(Error::Preview);
        }
        let mut recipes = BTreeMap::new();
        for row in rows {
            if row.id == 0
                || !(1..=4).contains(&row.group)
                || !(1..=4).contains(&row.kind)
                || row.material == 0
                || row.quantity != 3
                || row.coin == 0
                || row.name.is_empty()
                || row.material_name.is_empty()
                || row.next == row.id
                || recipes.insert(row.id, row).is_some()
            {
                return Err(Error::Preview);
            }
        }
        for root in ROOTS {
            let row = recipes.get(&root).ok_or(Error::Preview)?;
            if row.material != root - 1 || row.coin != COIN || row.quantity != 3 {
                return Err(Error::Preview);
            }
        }
        Ok(Self { recipes })
    }
    pub(crate) fn preview(&self, root: u32, data: &Value) -> Result<bool, Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Capacity {
            bid: u32,
            num: u16,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Preview {
            #[serde(rename = "type")]
            kind: u8,
            coin: u32,
            list: Vec<Capacity>,
        }
        if !ROOTS.contains(&root) {
            return Err(Error::Preview);
        }
        let reply: Preview = serde_json::from_value(data.clone()).map_err(|_| Error::Preview)?;
        if reply.kind > 3 {
            return Err(Error::Preview);
        }
        let mut seen = BTreeSet::new();
        let mut total = 0_u64;
        let mut capacity = 0;
        for item in reply.list {
            let recipe = self.recipes.get(&item.bid).ok_or(Error::Preview)?;
            if !seen.insert(item.bid) {
                return Err(Error::Preview);
            }
            total = total
                .checked_add(
                    u64::from(recipe.coin)
                        .checked_mul(u64::from(item.num))
                        .ok_or(Error::Preview)?,
                )
                .ok_or(Error::Preview)?;
            if item.bid == root {
                capacity = item.num;
            }
        }
        if reply.kind == 0
            && (u64::from(reply.coin) > total || !seen.is_empty() && !seen.contains(&root))
        {
            return Err(Error::Preview);
        }
        Ok(reply.kind == 0 && capacity > 0)
    }
}

fn bounded(frames: &[Frame]) -> Result<(), Error> {
    if frames.is_empty()
        || frames.len() > MAX_FRAMES
        || frames
            .iter()
            .try_fold(0_usize, |total, frame| total.checked_add(frame.body.len()))
            .is_none_or(|bytes| bytes > MAX_BYTES)
        || frames
            .windows(2)
            .any(|pair| pair[0].sequence.checked_add(1) != Some(pair[1].sequence))
    {
        return Err(Error::History);
    }
    Ok(())
}

fn owned<'a>(
    frames: &'a [Frame],
    reads: &[ReadStamp],
    index: usize,
    command: u16,
    expected: u16,
) -> Result<&'a Frame, Error> {
    let read = reads.get(index).ok_or(Error::History)?;
    if read.command != command
        || read.expected != expected
        || read.issued_after >= read.reply
        || index > 0 && read.issued_after < reads[index - 1].reply
        || command != 11079 && read.root.is_some()
    {
        return Err(Error::History);
    }
    let reply = frames
        .iter()
        .find(|frame| frame.sequence == read.reply)
        .ok_or(Error::History)?;
    if reply.command != expected
        || frames.iter().any(|frame| {
            frame.sequence > read.issued_after
                && frame.sequence < read.reply
                && frame.command == expected
        })
    {
        return Err(Error::History);
    }
    Ok(reply)
}

fn wallet(data: &Value) -> Result<(u32, u32, u32), Error> {
    let value = |name| {
        data[name]
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .ok_or(Error::Cost)
    };
    if data["lev"].as_u64().is_none_or(|level| level < 30) {
        return Err(Error::Identity);
    }
    Ok((value("coin")?, value("gold")?, value("red_gold")?))
}

// Gateway Role deliberately uses different wire and UI names; durable rows need a stable round trip.
mod stored_role {
    use super::*;
    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Identity {
        rid: u32,
        server: String,
        name: String,
        level: u16,
    }
    pub(super) fn serialize<S: serde::Serializer>(role: &Role, out: S) -> Result<S::Ok, S::Error> {
        Identity {
            rid: role.rid,
            server: role.server_id.clone(),
            name: role.name.clone(),
            level: role.level,
        }
        .serialize(out)
    }
    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        input: D,
    ) -> Result<Role, D::Error> {
        let row = Identity::deserialize(input)?;
        Ok(Role {
            rid: row.rid,
            server_id: row.server,
            name: row.name,
            level: row.level,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredQuote {
    #[serde(with = "stored_role")]
    pub(crate) role: Role,
    pub(crate) day: i64,
    pub(crate) started: i64,
    pub(crate) time: i64,
    pub(crate) revision: String,
    pub(crate) settings: Option<String>,
    pub(crate) source: Option<String>,
    pub(crate) options: Option<Value>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub(crate) complete_daily_v8:Option<Value>,
    pub(crate) root: u32,
    pub(crate) start_cursor: u64,
    pub(crate) before_cursor: u64,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub(crate) inventory_v8:Option<InventoryWindow>,
    pub(crate) role_frame: Frame,
    pub(crate) frames: Vec<Frame>,
    pub(crate) reads: Vec<ReadStamp>,
}
impl StoredQuote {
    pub(crate) fn hash(&self) -> Result<String, Error> {
        Ok(digest(&serde_json::to_vec(self).map_err(|_| Error::Frame)?))
    }
    pub(crate) fn validate(&self, codec: &Codec) -> Result<Objective, Error> {
        bounded(&self.frames)?;
        let options=if self.complete_daily_v8.is_some(){Options::complete_daily_v8(self.options.as_ref().ok_or(Error::Options)?)?}else{Options::parse(self.options.as_ref())?};
        if let Some(recipe)=&self.complete_daily_v8{
            if recipe["schema"]!=1||recipe["task"]!="equipmake"||recipe["mode"]!="DAILY_V8"||recipe.as_object().is_none_or(|row|row.len()!=5){return Err(Error::Options);}
            let mut effective=match &recipe["original"]{Value::Null=>serde_json::Map::new(),Value::Object(row)=>row.clone(),_=>return Err(Error::Options)};for(key,value)in[("dry_run",json!(false)),("base_id",json!(0)),("num",json!(1)),("times",json!(1)),("one_key",json!(false))]{effective.insert(key.into(),value);}
            if recipe["effective"]!=Value::Object(effective)||self.options.as_ref()!=Some(&recipe["effective"]){return Err(Error::Options);}
        }

        let hex = |value: &str| {
            value.len() == 64
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        };
        if options.disabled()
            || options.dry_run()
            || options.revision() != self.revision
            || !hex(&self.revision)
            || self.settings.as_ref().is_some_and(|value| !hex(value))
            || self.source.as_ref().is_none_or(|value| !hex(value))
            || self.frames[0].sequence != self.start_cursor.checked_add(1).ok_or(Error::History)?
            || self
                .frames
                .last()
                .is_none_or(|frame| frame.sequence != self.before_cursor)
            || self.role_frame.command != 10301
            || self.role_frame.sequence > self.start_cursor
            || self.started > self.time
            || crate::spending::server_day(self.started).ok() != Some(self.day)
            || crate::spending::server_day(self.time).ok() != Some(self.day)
        {
            return Err(Error::Identity);
        }
        let actual: Role =
            serde_json::from_value(self.role_frame.data(codec)?).map_err(|_| Error::Identity)?;
        if actual.rid != self.role.rid
            || actual.server_id != self.role.server_id
            || actual.name != self.role.name
            || actual.level < 30
            || actual.rid == 0
            || actual.name.trim().is_empty()
            || !crate::login::directory::valid_server_id(&actual.server_id)
        {
            return Err(Error::Identity);
        }
        let daily =
            Objective::from_data(&owned(&self.frames, &self.reads, 0, 10400, 10400)?.data(codec)?)?;
        if !daily.pending() {
            return Err(Error::Objective);
        }
        let full = owned(&self.frames, &self.reads, 1, 10300, 10302)?;
        if wallet(&full.data(codec)?)?.0 < COIN {
            return Err(Error::Cost);
        }
        let clock = owned(&self.frames, &self.reads, 2, 1199, 1199)?;
        if clock.data(codec)?["time"].as_i64() != Some(self.time) {
            return Err(Error::Identity);
        }
        let prefix = self.reads.get(3..).ok_or(Error::Preview)?;
        let preview_roots=if let Some(inventory)=&self.inventory_v8{
            let mut roots=Vec::new();for root in options.roots(){if inventory.has_material(codec,*root)?{roots.push(*root);}}roots
        }else{options.roots().to_vec()};
        if prefix.is_empty() || prefix.len() > preview_roots.len() {
            return Err(Error::Preview);
        }
        let rules = Rules::bundled()?;
        for (index, read) in prefix.iter().enumerate() {
            let root = preview_roots[index];
            if read.root != Some(root) {
                return Err(Error::Preview);
            }
            let frame = owned(&self.frames, &self.reads, index + 3, 11079, 11079)?;
            if rules.preview(root, &frame.data(codec)?)? != (index + 1 == prefix.len())
                || index + 1 == prefix.len() && root != self.root
            {
                return Err(Error::Preview);
            }
        }
        if let Some(inventory) = &self.inventory_v8 {
            if inventory.end_cursor > self.before_cursor || !inventory.has_material(codec, self.root)? {
                return Err(Error::History);
            }
            inventory.retained_in(&self.frames)?;
        } else if self.complete_daily_v8.is_some() {
            return Err(Error::History);
        }
        let mut expected = BTreeSet::new();
        for read in &self.reads {
            expected.insert(read.reply);
        }
        if let Some(inventory)=&self.inventory_v8{for frame in &inventory.frames{expected.insert(frame.sequence);}}
        for frame in &self.frames {
            let data = frame.data(codec)?;
            if matches!(
                frame.command,
                10301
                    | 10302
                    | 10305
                    | 10400
                    | 10403
                    | 10409
                    | 10501
                    | 10505
                    | 10510
                    | 10511
                    | 10512
                    | 11079
                    | 11080
                    | 11081
                    | 1199
                    | 10102
            ) && !expected.contains(&frame.sequence)
            {
                return Err(Error::History);
            }
            if frame.command == 10400 && Objective::from_data(&data)? != daily {
                return Err(Error::Objective);
            }
        }
        Ok(daily)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredTerminal {
    pub(crate) wire_cursor: u64,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub(crate) inventory_v8:Option<InventoryWindow>,
    pub(crate) after_cursor: u64,
    pub(crate) ack: Frame,
    pub(crate) events: Vec<Frame>,
    pub(crate) reads: Vec<ReadStamp>,
}
impl StoredTerminal {
    pub(crate) fn validate(&self, quote: &StoredQuote) -> Result<Value, Error> {
        let codec = Codec::bundled().map_err(|_| Error::Frame)?;
        let daily = quote.validate(codec)?;
        bounded(&self.events)?;
        if self.events[0].sequence != quote.before_cursor.checked_add(1).ok_or(Error::History)?
            || self
                .events
                .last()
                .is_none_or(|frame| frame.sequence != self.after_cursor)
            || self.wire_cursor < quote.before_cursor
            || self.wire_cursor >= self.ack.sequence
            || self.ack.sequence >= self.after_cursor
            || self.ack.command != 11080
            || self
                .events
                .iter()
                .find(|frame| frame.sequence == self.ack.sequence)
                != Some(&self.ack)
            || self.reads.len() != 3
            || self.reads[0].issued_after < self.ack.sequence
            || self
                .events
                .iter()
                .filter(|frame| frame.command == 11080)
                .count()
                != 1
        {
            return Err(Error::History);
        }
        let ack = self.ack.data(&codec)?;
        if ack.as_object().is_none_or(|fields| fields.len() != 2)
            || ack["result"] != 1
            || ack["msg"].as_str().is_none()
        {
            return Err(Error::Frame);
        }
        let items=match(&quote.inventory_v8,&self.inventory_v8){
            (Some(before),Some(after))=>{
                if after.request_cursor<self.ack.sequence||after.end_cursor>=self.after_cursor{return Err(Error::History);}
                after.retained_in(&self.events)?;Some(before.confirmed_delta(&codec,after,quote.root)?)
            },(None,None)if quote.complete_daily_v8.is_none()=>None,_=>return Err(Error::History),
        };
        let post_daily = owned(&self.events, &self.reads, 0, 10400, 10400)?;
        if !Objective::from_data(&post_daily.data(&codec)?)?.ready_after(&daily) {
            return Err(Error::Objective);
        }
        let post_full = owned(&self.events, &self.reads, 1, 10300, 10302)?;
        let post_clock = owned(&self.events, &self.reads, 2, 1199, 1199)?;
        let post_time = post_clock.data(&codec)?["time"]
            .as_i64()
            .ok_or(Error::Identity)?;
        if post_time < quote.time || crate::spending::server_day(post_time).ok() != Some(quote.day)
        {
            return Err(Error::Identity);
        }
        let pre_full = owned(&quote.frames, &quote.reads, 1, 10300, 10302)?;
        let original_wallet = wallet(&pre_full.data(&codec)?)?;
        let final_wallet = wallet(&post_full.data(&codec)?)?;
        if (original_wallet.1, original_wallet.2) != (final_wallet.1, final_wallet.2) {
            return Err(Error::Cost);
        }
        let mut coins = CoinTracker::new(SessionNonce::generate());
        let mut sequence = 0_u64;
        for frame in std::iter::once(&quote.role_frame).chain(quote.frames.iter()) {
            sequence += 1;
            coins.remember(
                &codec,
                &frame.packet(&codec, sequence)?,
                std::time::Instant::now(),
            );
        }
        let before = coins.snapshot();
        let base = sequence;
        let mut wire = (self.wire_cursor == quote.before_cursor).then_some(base);
        let mut ack_sequence = None;
        let mut advanced = false;
        let mut clock_high_water = quote.time;
        for frame in &self.events {
            sequence += 1;
            let packet = frame.packet(&codec, sequence)?;
            let data = packet.data.as_ref().ok_or(Error::Frame)?;
            if frame.sequence <= self.wire_cursor
                && matches!(
                    frame.command,
                    10301
                        | 10302
                        | 10305
                        | 10400
                        | 10403
                        | 10409
                        | 10501
                        | 10505
                        | 10510
                        | 10511
                        | 10512
                        | 11079
                        | 11080
                        | 11081
                        | 1199
                        | 10102
                )
            {
                return Err(Error::History);
            }
            if matches!(frame.command, 10501 | 10505)
                && self.inventory_v8.as_ref().is_some_and(|window| !window.frames.contains(frame))
            {
                return Err(Error::History);
            }
            match frame.command {
                10301 | 11079 | 11081 => return Err(Error::Identity),
                10400 | 10403 | 10409 => {
                    if let Some(next) = Objective::optional(data)? {
                        if next.ready_after(&daily) {
                            advanced = true;
                        } else if next != daily || advanced {
                            return Err(Error::Objective);
                        }
                    } else if frame.command == 10400 {
                        return Err(Error::Objective);
                    }
                    if frame.command == 10400 && frame.sequence != post_daily.sequence {
                        return Err(Error::History);
                    }
                }
                10302 => {
                    let value = wallet(data)?;
                    if (value.1, value.2) != (original_wallet.1, original_wallet.2) {
                        return Err(Error::Cost);
                    }
                }
                10305 => {
                    let rows = data["assets"].as_array().ok_or(Error::Cost)?;
                    let mut seen = BTreeSet::new();
                    for row in rows {
                        let label = row["label"].as_u64().ok_or(Error::Cost)?;
                        let value = row["val"].as_u64().ok_or(Error::Cost)?;
                        if !seen.insert(label)
                            || label == 3 && value != u64::from(original_wallet.1)
                            || label == 4 && value != u64::from(original_wallet.2)
                        {
                            return Err(Error::Cost);
                        }
                    }
                }
                1199 => {
                    let time = data["time"].as_i64().ok_or(Error::Identity)?;
                    if frame.sequence != post_clock.sequence
                        || time < clock_high_water
                        || crate::spending::server_day(time).ok() != Some(quote.day)
                    {
                        return Err(Error::Identity);
                    }
                    clock_high_water = time;
                }
                10102 => {
                    let time = data["timestamp"].as_i64().ok_or(Error::Identity)?;
                    if data["code"] != 1
                        || time < clock_high_water
                        || crate::spending::server_day(time).ok() != Some(quote.day)
                    {
                        return Err(Error::Identity);
                    }
                    clock_high_water = time;
                }
                _ => {}
            }
            coins.remember(&codec, &packet, std::time::Instant::now());
            if frame.sequence == self.wire_cursor {
                wire = Some(sequence);
            }
            if frame.sequence == self.ack.sequence {
                ack_sequence = Some(sequence);
            }
        }
        let proof = observe_exact_coin_decrease(
            &before,
            &coins.snapshot(),
            wire.ok_or(Error::History)?,
            ack_sequence.ok_or(Error::History)?,
            COIN,
        )
        .map_err(|_| Error::Cost)?;
        let mut result=json!({
            "kind":"EquipmentDailyServerSelectedConfirmedV1",
            "confirmedCompositions":1,"dailyQuestId":QUEST,
            "dailyValueBefore":0,"dailyValueAfter":1,"dailyReady":true,
            "confirmedCoinDebit":proof.amount(),"coinBefore":proof.before(),"coinAfter":proof.after(),
            "allocationPolicy":"server-selected","confirmedItems":0,
            "inventoryCompleteness":"QuietWindowOnly",
            "materialInstanceAllocationConfirmed":false,"outputItemIncrementConfirmed":false,
            "anotherAttemptAuthorized":false,"root":quote.root,
        });
        if let Some(items)=items{result.as_object_mut().ok_or(Error::Frame)?.extend(items.as_object().ok_or(Error::Frame)?.clone());}Ok(result)
    }
}

#[cfg(test)]
#[path = "equipment_daily_selected_native_tests.rs"]
mod native_tests;

#[path="equipment_inventory_v8.rs"]
mod inventory_v8;
pub(crate) use inventory_v8::InventoryWindow;

#[cfg(test)]
#[path="equipment_v8_profile_tests.rs"]
mod complete_v8_tests;
