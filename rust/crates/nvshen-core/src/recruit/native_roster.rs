//! Pure original-packet joins for the current 11025/solicited-11026 route.
use super::*;
use crate::codec::{decode_fields, encode_fields};
use std::sync::Arc;

// Source-matched local collection bound, not a claimed server limit:
// hero_model.lua sends when #list > 150, so its batch contains 151 IDs.
const MAX_DETAIL_IDS: usize = 151;

/// Actual encoded 11026 body and original receive interval retained by the sender.
/// These are pure facts, not proof that a runtime Actor sent the request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SolicitedDetail {
    pub(crate) request_floor: u64,
    pub(crate) through_sequence: u64,
    pub(crate) body: Arc<[u8]>,
}

#[derive(Clone, Debug)]
pub(crate) struct RawRosterPacket(Packet);

impl RawRosterPacket {
    pub(crate) fn packet(&self) -> &Packet {
        &self.0
    }
}

impl PartialEq for RawRosterPacket {
    fn eq(&self, other: &Self) -> bool {
        self.0.sequence == other.0.sequence
            && self.0.command == other.0.command
            && self.0.body == other.0.body
            && self.0.data == other.0.data
            && self.0.tail == other.0.tail
    }
}
impl Eq for RawRosterPacket {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RowSource {
    pub(crate) sequence: u64,
    pub(crate) row_index: usize,
    packet_index: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct JoinedOwnedRow {
    pub(crate) base: RowSource,
    pub(crate) detail: RowSource,
    pub(crate) request_index: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OwnedRowSource {
    Legacy { sequence: u64, row_index: usize },
    NativeJoined(JoinedOwnedRow),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RosterSources {
    Legacy(Vec<RawRosterPacket>),
    Native(NativeRosterObservation),
}

impl RosterSources {
    pub(super) fn legacy(packets: &[Packet]) -> Self {
        Self::Legacy(
            packets
                .iter()
                .filter(|p| p.command == 11000)
                .cloned()
                .map(RawRosterPacket)
                .collect(),
        )
    }
}

/// Preserves real packets and exact row locations; no fake 11000 body is built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NativeRosterObservation {
    pub(crate) capacity: u32,
    pub(crate) buy_count: u8,
    pub(crate) group_sequences: Vec<u64>,
    pub(crate) sort_types: Vec<u8>,
    pub(crate) packets: Vec<RawRosterPacket>,
    pub(crate) requests: Vec<SolicitedDetail>,
    pub(crate) rows: BTreeMap<u32, JoinedOwnedRow>,
}

pub(super) fn validate_schemas(codec: &Codec) -> Result<()> {
    let expected = Codec::bundled().map_err(|_| ProtectionError::NativePacket)?;
    for command in [11000, 11025, 11026] {
        let key = command.to_string();
        for (actual, canonical) in [
            (&codec.schema.send, &expected.schema.send),
            (&codec.schema.recv, &expected.schema.recv),
        ] {
            let actual = actual.get(&key).ok_or(ProtectionError::NativePacket)?;
            let canonical = canonical.get(&key).ok_or(ProtectionError::NativePacket)?;
            if actual != canonical
            {
                return Err(ProtectionError::NativePacket);
            }
        }
    }
    Ok(())
}

impl NativeRosterObservation {
    pub(super) fn parse(
        window: &ParsedWindow<'_>,
        requests: &[SolicitedDetail],
        bounds: &ObservationBounds,
    ) -> Result<Self> {
        let codec = Codec::bundled().map_err(|_| ProtectionError::NativePacket)?;
        let mut native = Self {
            capacity: 0,
            buy_count: 0,
            group_sequences: Vec::new(),
            sort_types: Vec::new(),
            packets: Vec::new(),
            requests: requests.to_vec(),
            rows: BTreeMap::new(),
        };
        let mut base_rows = BTreeMap::new();
        let mut detail_rows = BTreeMap::new();
        let mut header = None;
        let mut last_base = None;
        let mut saw_detail = false;
        for packet in window.packets {
            if !matches!(packet.command, 11025 | 11026) {
                continue;
            }
            let root = object(packet.data.as_ref().ok_or(ProtectionError::NativePacket)?)?;
            let packet_index = native.packets.len();
            native.packets.push(RawRosterPacket(packet.clone()));
            if packet.command == 11025 {
                if saw_detail {
                    return Err(ProtectionError::Malformed("base group after native detail"));
                }
                let cap = number(root, "num")?;
                let buy = small(root, "buy_num")?;
                if cap == 0 || header.is_some_and(|h| h != (cap, buy)) {
                    return Err(ProtectionError::ConflictingRoster);
                }
                header = Some((cap, buy));
                native.group_sequences.push(packet.sequence);
                native.sort_types.push(small(root, "sort_type")?);
                last_base = Some(packet.sequence);
                if native.group_sequences.len() > bounds.max_roster_groups {
                    return Err(ProtectionError::Bound);
                }
                for (row_index, row) in array(root, "partners")?.iter().enumerate() {
                    let id = positive(object(row)?, "partner_id")?;
                    let source = RowSource {
                        sequence: packet.sequence,
                        row_index,
                        packet_index,
                    };
                    if base_rows.insert(id, source).is_some() {
                        return Err(ProtectionError::Duplicate("owned instance"));
                    }
                    if base_rows.len() > bounds.max_owned_rows
                        || u64::try_from(base_rows.len()).map_err(|_| ProtectionError::Bound)?
                            > u64::from(cap)
                    {
                        return Err(ProtectionError::Bound);
                    }
                }
            } else {
                saw_detail = true;
                for (row_index, row) in array(root, "partners")?.iter().enumerate() {
                    let id = positive(object(row)?, "partner_id")?;
                    if !base_rows.contains_key(&id) {
                        return Err(ProtectionError::UnexpectedNativeDetail(id));
                    }
                    let source = RowSource {
                        sequence: packet.sequence,
                        row_index,
                        packet_index,
                    };
                    if detail_rows.insert(id, source).is_some() {
                        return Err(ProtectionError::Duplicate("native detail instance"));
                    }
                }
            }
        }
        (native.capacity, native.buy_count) =
            header.ok_or(ProtectionError::MissingDomain(Domain::OwnedRoster))?;
        if requests.len() > bounds.max_window_packets {
            return Err(ProtectionError::Bound);
        }
        let last_base = last_base.ok_or(ProtectionError::MissingDomain(Domain::OwnedRoster))?;
        let final_sequence = window
            .packets
            .last()
            .ok_or(ProtectionError::InvalidWindow)?
            .sequence;
        let mut previous_through = last_base;
        let mut all_requested = BTreeSet::new();
        let mut covered_detail_packets = BTreeSet::new();
        for (request_index, request) in requests.iter().enumerate() {
            if request.request_floor < previous_through
                || request.through_sequence <= request.request_floor
                || request.through_sequence > final_sequence
            {
                return Err(ProtectionError::Malformed("native detail request interval"));
            }
            previous_through = request.through_sequence;
            let ids = request_ids(&codec, &request.body)?;
            let mut returned = BTreeSet::new();
            let mut response_count = 0usize;
            for packet in &native.packets {
                let packet = packet.packet();
                if packet.command != 11026
                    || packet.sequence <= request.request_floor
                    || packet.sequence > request.through_sequence
                {
                    continue;
                }
                covered_detail_packets.insert(packet.sequence);
                response_count += 1;
                for row in array(
                    object(packet.data.as_ref().ok_or(ProtectionError::NativePacket)?)?,
                    "partners",
                )? {
                    let id = positive(object(row)?, "partner_id")?;
                    if !ids.contains(&id) {
                        return Err(ProtectionError::UnexpectedNativeDetail(id));
                    }
                    if !returned.insert(id) {
                        return Err(ProtectionError::Duplicate(
                            "native detail response instance",
                        ));
                    }
                }
            }
            if response_count == 0 {
                return Err(ProtectionError::Malformed(
                    "missing solicited native detail response",
                ));
            }
            if response_count != 1 {
                return Err(ProtectionError::Duplicate("native detail response"));
            }
            for id in ids {
                if !base_rows.contains_key(&id) {
                    return Err(ProtectionError::UnexpectedNativeDetail(id));
                }
                if !all_requested.insert(id) {
                    return Err(ProtectionError::Duplicate("native requested instance"));
                }
                let detail = detail_rows
                    .get(&id)
                    .ok_or(ProtectionError::MissingNativeDetail(id))?;
                if !returned.contains(&id) {
                    return Err(ProtectionError::MissingNativeDetail(id));
                }
                native.rows.insert(
                    id,
                    JoinedOwnedRow {
                        base: base_rows[&id].clone(),
                        detail: detail.clone(),
                        request_index,
                    },
                );
            }
        }
        for (id, _) in base_rows {
            if !native.rows.contains_key(&id) {
                return Err(ProtectionError::MissingNativeDetail(id));
            }
        }
        if native.packets.iter().any(|p| {
            p.packet().command == 11026 && !covered_detail_packets.contains(&p.packet().sequence)
        }) {
            return Err(ProtectionError::Malformed(
                "unsolicited native detail packet",
            ));
        }
        Ok(native)
    }

    pub(crate) fn rows_for(&self, instance_id: u32) -> Result<(&Value, &Value)> {
        let row = self
            .rows
            .get(&instance_id)
            .ok_or(ProtectionError::MissingNativeDetail(instance_id))?;
        Ok((self.row(&row.base)?, self.row(&row.detail)?))
    }

    fn row(&self, source: &RowSource) -> Result<&Value> {
        let packet = self
            .packets
            .get(source.packet_index)
            .ok_or(ProtectionError::NativePacket)?
            .packet();
        if packet.sequence != source.sequence {
            return Err(ProtectionError::NativePacket);
        }
        array(
            object(packet.data.as_ref().ok_or(ProtectionError::NativePacket)?)?,
            "partners",
        )?
        .get(source.row_index)
        .ok_or(ProtectionError::NativePacket)
    }
}

fn request_ids(codec: &Codec, body: &[u8]) -> Result<BTreeSet<u32>> {
    let fields = codec
        .schema
        .send
        .get("11026")
        .ok_or(ProtectionError::NativePacket)?;
    let mut position = 0;
    let value =
        decode_fields(fields, body, &mut position, 0).map_err(|_| ProtectionError::NativePacket)?;
    if position != body.len()
        || encode_fields(fields, &value, 0)
            .map_err(|_| ProtectionError::NativePacket)?
            .as_slice()
            != body
    {
        return Err(ProtectionError::NativePacket);
    }
    let rows = array(object(&value)?, "partner_ids")?;
    if rows.is_empty() || rows.len() > MAX_DETAIL_IDS {
        return Err(ProtectionError::Bound);
    }
    let mut ids = BTreeSet::new();
    for row in rows {
        let id = positive(object(row)?, "partner_id")?;
        if !ids.insert(id) {
            return Err(ProtectionError::Duplicate("native requested instance"));
        }
    }
    Ok(ids)
}

#[cfg(test)]
#[path = "native_roster_tests.rs"]
mod tests;
