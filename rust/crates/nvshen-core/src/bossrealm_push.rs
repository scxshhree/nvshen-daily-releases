//! Original role and wallet pushes on one native socket, retained for BOSS receipt replay.
use crate::{
    assets::{SessionNonce, Snapshot}, codec::Codec, economic_resources::complete_native_packet,
    login::gateway::{valid_assets, valid_role_base, Role}, transport::Packet,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, sync::OnceLock};

const MAX_EVENTS: usize = 1024;
const MAX_BYTES: usize = 512 * 1024;
fn invalid() -> String { "BOSS role or wallet push history is incomplete".into() }
fn relevant(c: u16) -> bool { matches!(c, 10301 | 10302 | 10305) }
fn invalidates(c: u16) -> bool { matches!(c, 10102 | 10310 | 10342..=10344) }
fn same_identity(a: &Value, b: &Value) -> bool {
    ["rid", "srv_id", "name", "lev"].iter().all(|k| a[*k] == b[*k])
}
fn valid_full(role: &Value, assets: &Value) -> bool {
    valid_assets(assets) && role["lev"] == assets["lev"]
        && assets["lev"].as_u64().is_some_and(|x| x > 0)
        && ["gold","red_gold","coin"].iter().all(|k| assets[*k].as_u64().is_some())
}
fn valid_update(data: &Value) -> bool {
    static LABELS: OnceLock<BTreeMap<u8, String>> = OnceLock::new();
    let labels = LABELS.get_or_init(||
        serde_json::from_str(include_str!("../../../data/asset-labels.json")).expect("asset labels"));
    let Some(rows) = data["assets"].as_array() else { return false };
    let mut seen = [false; 256];
    rows.iter().all(|row| {
        let Some(id) = row["label"].as_u64().and_then(|i| u8::try_from(i).ok()) else { return false };
        !std::mem::replace(&mut seen[usize::from(id)], true) && labels.contains_key(&id)
            && row["val"].as_u64().is_some_and(|v| u32::try_from(v).is_ok())
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Event { sequence: u64, command: u16, body: Vec<u8> }
impl Event {
    fn from_packet(packet: &Packet) -> Self {
        Self { sequence: packet.sequence, command: packet.command, body: packet.body.to_vec() }
    }
    fn value(&self, codec: &Codec) -> Result<Value, String> {
        if self.sequence == 0 || !relevant(self.command) { return Err(invalid()); }
        let value = codec.decode(self.command, &self.body).map_err(|_| invalid())?;
        if !value.tail.is_empty() { return Err(invalid()); }
        Ok(value.data)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Witness { nonce: String, through: u64, events: Vec<Event> }

impl Witness {
    pub(crate) fn nonce_text(&self) -> &str { &self.nonce }
    pub(crate) fn replay(&self, codec: &Codec, role: &Role, through: u64) -> Result<(Value, Value), String> {
        let id = self.nonce.strip_prefix("SessionNonce(").and_then(|s| s.strip_suffix(')'))
            .and_then(|s| uuid::Uuid::parse_str(s).ok()).ok_or_else(invalid)?;
        if self.nonce != format!("SessionNonce({id})") || self.through != through
            || self.events.len() > MAX_EVENTS || self.events.len() < 2
            || self.events.iter().try_fold(0usize, |n, e| n.checked_add(e.body.len())).is_none_or(|n| n > MAX_BYTES)
            || self.events[0].command != 10301 || self.events[1].command != 10302 {
            return Err(invalid());
        }
        let mut base = self.events[0].value(codec)?;
        if !valid_role_base(&base) || base["rid"].as_u64() != Some(u64::from(role.rid))
            || base["srv_id"].as_str() != Some(&role.server_id) || base["name"].as_str() != Some(&role.name) {
            return Err(invalid());
        }
        let mut cursor = self.events[0].sequence;
        let mut assets = Snapshot::full(cursor, None);
        for event in &self.events[1..] {
            if event.sequence <= cursor || event.sequence > through { return Err(invalid()); }
            cursor = event.sequence;
            let value = event.value(codec)?;
            match event.command {
                10301 if valid_role_base(&value) && same_identity(&base, &value) => base = value,
                10302 if valid_full(&base, &value) => assets = Snapshot::full(cursor, Some(value)),
                10305 if valid_update(&value) => assets.apply(cursor, Some(&value)),
                _ => return Err(invalid()),
            }
            if assets.data.is_none() { return Err(invalid()); }
        }
        Ok((base, assets.data.ok_or_else(invalid)?))
    }

    pub(crate) fn agrees_with(&self, codec: &Codec, packets: &[Packet]) -> Result<(), String> {
        let (Some(first), Some(last)) = (packets.first(), packets.last()) else { return Err(invalid()) };
        if first.sequence == 0 || last.sequence > self.through
            || packets.windows(2).any(|p| p[0].sequence.checked_add(1) != Some(p[1].sequence)) {
            return Err(invalid());
        }
        let mut expected = self.events.iter().filter(|e| (first.sequence..=last.sequence).contains(&e.sequence));
        for p in packets {
            if invalidates(p.command) { return Err(invalid()); }
            if !relevant(p.command) { continue; }
            complete_native_packet(codec, p).map_err(|_| invalid())?;
            let e = expected.next().ok_or_else(invalid)?;
            if e.sequence != p.sequence || e.command != p.command || e.body.as_slice() != &*p.body {
                return Err(invalid());
            }
        }
        if expected.next().is_some() { return Err(invalid()); }
        Ok(())
    }

    pub(crate) fn continues(&self, before: &Self) -> Result<(), String> {
        if self.nonce != before.nonce || before.through > self.through || before.events.len() < 2
            || !self.events.starts_with(&before.events)
            || self.events[before.events.len()..].first().is_some_and(|e| e.sequence <= before.through) {
            return Err(invalid());
        }
        Ok(())
    }
}

pub(crate) struct Tracker {
    nonce: String, through: u64, events: Vec<Event>, bytes: usize, role: Option<Value>,
}
impl Tracker {
    pub(crate) fn new(nonce: SessionNonce) -> Self {
        Self { nonce: format!("{nonce:?}"), through: 0, events: Vec::new(), bytes: 0, role: None }
    }
    fn clear(&mut self) { self.events.clear(); self.bytes = 0; self.role = None; }
    pub(crate) fn observe(&mut self, codec: &Codec, packet: &Packet) {
        if self.through.checked_add(1) != Some(packet.sequence) {
            self.clear();
            self.through = self.through.max(packet.sequence);
            return;
        }
        self.through = packet.sequence;
        if invalidates(packet.command) { self.clear(); return; }
        if !relevant(packet.command) { return; }
        let Ok(value) = complete_native_packet(codec, packet) else { self.clear(); return };
        match packet.command {
            10301 if valid_role_base(value) => {
                // A new role/full pair may recover future work, never an earlier attempt.
                if self.events.len() < 2 || self.role.as_ref().is_none_or(|r| !same_identity(r, value)) {
                    self.clear();
                }
                self.role = Some(value.clone());
            }
            10302 if self.role.as_ref().is_some_and(|r| valid_full(r, value)) => {}
            10305 if self.events.len() >= 2 && valid_update(value) => {}
            _ => { self.clear(); return; }
        }
        if self.events.len() >= MAX_EVENTS || self.bytes.saturating_add(packet.body.len()) > MAX_BYTES {
            self.clear();
            return;
        }
        self.bytes += packet.body.len();
        self.events.push(Event::from_packet(packet));
    }
    pub(crate) fn witness(&self, role: &Role, through: u64) -> Result<Witness, String> {
        if through != self.through || self.events.len() < 2 || self.role.as_ref().is_none_or(|r|
            r["rid"].as_u64() != Some(u64::from(role.rid)) || r["srv_id"].as_str() != Some(&role.server_id)
            || r["name"].as_str() != Some(&role.name)) { return Err(invalid()); }
        Ok(Witness { nonce: self.nonce.clone(), through, events: self.events.clone() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn role() -> Role {
        Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 120 }
    }
    fn frame(seq: u64, cmd: u16, value: Value) -> Packet {
        let codec = Codec::bundled().unwrap();
        let body = crate::codec::encode_fields(&codec.schema.recv[&cmd.to_string()], &value, 0).unwrap();
        let decoded = codec.decode(cmd, &body).unwrap();
        Packet { sequence: seq, command: cmd, body: body.into(), data: Some(decoded.data), tail: decoded.tail.into() }
    }
    fn identity(seq: u64, r: &Role) -> Packet {
        frame(seq, 10301, json!({"rid":r.rid, "srv_id":r.server_id, "name":r.name, "lev":r.level}))
    }
    fn full(seq: u64, gold: u32) -> Packet {
        frame(seq, 10302, json!({"lev":120,"coin":1000,"gold":gold,"red_gold":40,"activity":5}))
    }
    fn delta(seq: u64, n: u32) -> Packet {
        frame(seq, 10305, json!({"assets":[{"label":3,"val":n}]}))
    }
    fn clock(seq: u64) -> Packet { frame(seq, 1199, json!({"time":123456})) }
    fn start() -> (Tracker, Witness) {
        let c = Codec::bundled().unwrap();
        let mut tracker = Tracker::new(SessionNonce::generate());
        tracker.observe(c, &identity(1, &role()));
        tracker.observe(c, &full(2, 500));
        let before = tracker.witness(&role(), 2).unwrap();
        (tracker, before)
    }
    #[test]
    fn original_pushes_replay_absolute_values_and_check_both_sides_of_overlap() {
        let c = Codec::bundled().unwrap();
        let (mut tracker, before) = start();
        let frames = vec![identity(3, &role()), delta(4, 450), clock(5), full(6, 525), clock(7)];
        for frame in &frames { tracker.observe(c, frame); }
        let end = tracker.witness(&role(), 7).unwrap();
        end.continues(&before).unwrap();
        let stored: Witness = serde_json::from_slice(&serde_json::to_vec(&end).unwrap()).unwrap();
        let (identity, wallet) = stored.replay(c, &role(), 7).unwrap();
        assert_eq!(identity["name"], "Fixture");
        assert_eq!((wallet["gold"].as_u64(),wallet["red_gold"].as_u64()), (Some(525),Some(40)));
        assert_eq!(stored.events.iter().map(|e| e.sequence).collect::<Vec<_>>(), [1,2,3,4,6]);
        stored.agrees_with(c, &frames).unwrap();
        stored.agrees_with(c, &frames[1..3]).unwrap();
        let mut hidden = frames.clone(); hidden[1] = clock(4);
        assert!(stored.agrees_with(c, &hidden).is_err());
        hidden[1] = delta(4, 451);
        assert!(stored.agrees_with(c, &hidden).is_err());
        hidden[1] = delta(4, 450); hidden.remove(2);
        assert!(stored.agrees_with(c, &hidden).is_err());
        assert!(stored.replay(c, &role(), 6).is_err());
        let mut foreign = role(); foreign.server_id = "ns_301".into();
        assert!(stored.replay(c, &foreign, 7).is_err());
    }
    #[test]
    fn invalidation_requires_a_new_role_full_pair_and_cannot_repair_an_open_attempt() {
        let c = Codec::bundled().unwrap();
        let mut renamed = role(); renamed.name = "Other".into();
        let mut blob = delta(3, 500); blob.tail = vec![1].into();
        let mut mismatched = delta(3, 500); mismatched.data = delta(3, 501).data;
        let interrupted = [
            blob, mismatched, frame(3,10344,json!({"old_lev":120,"lev":121})),
            frame(3,10102,json!({"code":1})), frame(3,10343,json!({})),
            identity(3, &renamed), frame(3,10302,json!({"lev":121})),
            frame(3,10305,json!({"assets":[{"label":3,"val":5},{"label":3,"val":6}]})),
            frame(3,10305,json!({"assets":[{"label":255,"val":5}]})),
            clock(4),
        ];
        for packet in interrupted {
            let (mut tracker, before) = start();
            let n = packet.sequence;
            tracker.observe(c, &packet);
            assert!(tracker.witness(&role(), n).is_err());
            tracker.observe(c, &full(n + 1, 500));
            assert!(tracker.witness(&role(), n + 1).is_err());
            tracker.observe(c, &identity(n + 2, &role()));
            tracker.observe(c, &full(n + 3, 500));
            let healed = tracker.witness(&role(), n + 3).unwrap();
            healed.replay(c, &role(), n + 3).unwrap();
            assert!(healed.continues(&before).is_err());
        }
        let (_, a) = start(); let (_, b) = start();
        assert!(a.continues(&b).is_err());
    }
    #[test]
    fn receipt_rejects_tampered_wallet_events_and_retroactive_insertions() {
        let c = Codec::bundled().unwrap();
        let (mut tracker, _) = start();
        tracker.observe(c, &clock(3));
        let before = tracker.witness(&role(), 3).unwrap();
        tracker.observe(c, &delta(4, 510));
        let after = tracker.witness(&role(), 4).unwrap();
        let mut backfill = after.clone(); backfill.events[2].sequence = 3;
        assert!(backfill.continues(&before).is_err());
        let mut tail = after.clone(); tail.events[2].body.push(0);
        assert!(tail.replay(c, &role(), 4).is_err());
        let mut changed = after; changed.events[1] = Event::from_packet(&full(2,501));
        assert!(changed.continues(&before).is_err());
        assert!(changed.agrees_with(c, &[full(2,500)]).is_err());
    }
}
