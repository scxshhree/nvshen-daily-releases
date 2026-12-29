//! Read-only inventory snapshots. Instance IDs are scoped to native bag pages.
use crate::{
    login::gateway::Role,
    transport::{Packet, Session},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy)]
pub struct Options {
    pub pages: u8,
    pub min_quantity: u32,
}
impl Options {
    pub fn from_saved(value: &Value) -> Result<Self, String> {
        let pages = value["pages"]
            .as_u64()
            .filter(|n| (1..=4).contains(n))
            .ok_or("背包查询页数必须为1至4")? as u8;
        let min_quantity = value["min_num"]
            .as_u64()
            .filter(|n| (1..=99999).contains(n))
            .ok_or("背包显示数量下限必须为1至99999")? as u32;
        Ok(Self {
            pages,
            min_quantity,
        })
    }
}
#[derive(Deserialize)]
struct Header {
    volume: u32,
    open_times: u8,
    item_list: Vec<Value>,
}
struct Merged {
    volume: u32,
    open_times: u8,
    items: BTreeMap<u32, Value>,
    packets: usize,
}
fn items(value: &Value) -> Result<&Vec<Value>, String> {
    value["item_list"]
        .as_array()
        .ok_or("背包条目列表不完整".into())
}
fn item(value: &Value) -> Result<(u32, u32, u32), String> {
    let uint = |key: &str, min| {
        value[key]
            .as_u64()
            .filter(|n| *n >= min && *n <= u64::from(u32::MAX))
            .map(|n| n as u32)
            .ok_or("背包条目身份或数量无效")
    };
    Ok((uint("id", 1)?, uint("base_id", 1)?, uint("quantity", 0)?))
}
fn merge(command: u16, frames: &[(u16, Value)]) -> Result<Merged, String> {
    let mut page = None;
    let extra = match command {
        10500 => Some(10504),
        10501 => Some(10505),
        _ => None,
    };
    for (code, value) in frames {
        if *code == command {
            if page.is_some() {
                return Err("背包基础页重复，未使用部分数据".into());
            }
            let header: Header =
                serde_json::from_value(value.clone()).map_err(|_| "背包页回包不完整")?;
            let mut rows = BTreeMap::new();
            for value in header.item_list {
                let (id, _, _) = item(&value)?;
                if rows.insert(id, value).is_some() {
                    return Err("背包基础页实例重复".into());
                }
            }
            page = Some(Merged {
                volume: header.volume,
                open_times: header.open_times,
                items: rows,
                packets: 1,
            });
        } else if Some(*code) == extra {
            let current = page.as_mut().ok_or("背包补充分包缺少本次基础页")?;
            if value.as_object().is_none_or(|row| row.len() != 1) {
                return Err("背包补充分包结构无效".into());
            }
            let mut seen = BTreeSet::new();
            for value in items(value)? {
                let (id, _, _) = item(value)?;
                if !seen.insert(id) {
                    return Err("背包补充分包实例重复".into());
                }
                if let Some(prior) = current.items.get(&id) {
                    if prior != value {
                        return Err("背包分包实例冲突，未混用数量".into());
                    }
                } else {
                    current.items.insert(id, value.clone());
                }
            }
            current.packets += 1;
        }
    }
    page.ok_or("本次没有背包基础页".into())
}
pub(crate) fn names() -> &'static BTreeMap<u32, String> {
    static NAMES: OnceLock<BTreeMap<u32, String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        serde_json::from_str(include_str!("../../../data/item-names.json"))
            .expect("public item names")
    })
}
pub fn item_name(bid: u32) -> String {
    names()
        .get(&bid)
        .cloned()
        .unwrap_or_else(|| format!("未收录道具（{bid}）"))
}
pub fn page_label(page: u8) -> &'static str {
    match page {
        1 => "背包",
        2 => "裝備",
        3 => "家園",
        4 => "寵物道具背包",
        _ => "未知",
    }
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub role: Role,
    pub generation: u64,
    pub observed_at: String,
    pub requested_pages: u8,
    pub min_quantity: u32,
    pub epoch: u64,
    pub pages: Vec<Page>,
    pub items: Vec<Stack>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub page: u8,
    pub label: &'static str,
    pub capacity: u32,
    pub open_times: u8,
    pub instances: usize,
    pub packets: usize,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stack {
    pub page: u8,
    pub base_id: u32,
    pub name: String,
    pub quantity: u64,
    pub instances: usize,
}
fn aggregate(page: u8, value: Merged, min_quantity: u32) -> Result<(Page, Vec<Stack>), String> {
    let mut rows: BTreeMap<u32, Stack> = BTreeMap::new();
    let count = value.items.len();
    for value in value.items.values() {
        let (_, bid, quantity) = item(value)?;
        let row = rows.entry(bid).or_insert_with(|| Stack {
            page,
            base_id: bid,
            name: item_name(bid),
            quantity: 0,
            instances: 0,
        });
        row.quantity = row
            .quantity
            .checked_add(u64::from(quantity))
            .ok_or("背包累计数量越界")?;
        row.instances += 1;
    }
    Ok((
        Page {
            page,
            label: page_label(page),
            capacity: value.volume,
            open_times: value.open_times,
            instances: count,
            packets: value.packets,
        },
        rows.into_values()
            .filter(|row| row.quantity >= u64::from(min_quantity))
            .collect(),
    ))
}
pub(crate) async fn query(
    session: &Session,
    role: Role,
    generation: u64,
    options: Options,
    cancel: &CancellationToken,
) -> Result<Snapshot, String> {
    if !(1..=4).contains(&options.pages) || !(1..=99999).contains(&options.min_quantity) {
        return Err("背包查询参数无效".into());
    }
    let mut result = Snapshot {
        role,
        generation,
        observed_at: String::new(),
        requested_pages: options.pages,
        min_quantity: options.min_quantity,
        epoch: session.inventory_epoch(),
        pages: vec![],
        items: vec![],
    };
    for page in 1..=options.pages {
        let (header, mut items) = query_page(session, page, options.min_quantity, cancel).await?;
        result.pages.push(header);
        result.items.append(&mut items);
    }
    if cancel.is_cancelled() || !session.is_connected() {
        return Err("背包查询连接已变化，未发布部分背包".into());
    }
    if result.epoch != session.inventory_epoch() {
        return Err("背包在读取期间发生变动，请重新查询；未发布混合快照".into());
    }
    result.observed_at = chrono::Utc::now().to_rfc3339();
    Ok(result)
}

async fn query_page(
    session: &Session,
    page: u8,
    min_quantity: u32,
    cancel: &CancellationToken,
) -> Result<(Page, Vec<Stack>), String> {
    crate::login::legacy_process::ensure_absent()?;
    if cancel.is_cancelled() || !session.is_connected() {
        return Err("背包查询已停止或连接中断".into());
    }
    let command = 10499 + u16::from(page);
    let packets = session
        .bag_page(command, cancel)
        .await
        .map_err(|cause| format!("{}读取失败：{cause}", page_label(page)))?;
    let frames = packets
        .into_iter()
        .map(|packet: Packet| {
            if !packet.tail.is_empty() {
                return Err("背包回包结构已变化".to_string());
            }
            Ok((packet.command, packet.data.ok_or("背包回包不完整")?))
        })
        .collect::<Result<Vec<_>, String>>()?;
    aggregate(page, merge(command, &frames)?, min_quantity)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn base(id: u32, bid: u32, quantity: u32) -> Value {
        json!({"volume":999,"open_times":0,"item_list":[{"id":id,"base_id":bid,"quantity":quantity}]})
    }
    #[test]
    fn python_multipart_merge_fixtures_match() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../data/bag-fixtures.json")).unwrap();
        for case in cases {
            let frames: Vec<(u16, Value)> = serde_json::from_value(case["frames"].clone()).unwrap();
            let merged = merge(10500, &frames);
            assert_eq!(merged.is_ok(), case["accepted"] == true, "{case}");
            if let Ok(merged) = merged {
                let mut normalized = case["normalized"]["item_list"].as_array().unwrap().clone();
                normalized.sort_by_key(|row| row["id"].as_u64());
                assert_eq!(merged.items.into_values().collect::<Vec<_>>(), normalized);
            }
        }
    }
    #[test]
    fn aggregate_deduplicates_instances_sums_stacks_and_uses_native_names() {
        let frames = vec![
            (10500, base(1, 10004, 2)),
            (
                10504,
                json!({"item_list":[
            {"id":1,"base_id":10004,"quantity":2},{"id":2,"base_id":10004,"quantity":3}]}),
            ),
        ];
        let (page, rows) = aggregate(1, merge(10500, &frames).unwrap(), 4).unwrap();
        assert_eq!(page.instances, 2);
        assert_eq!(page.packets, 2);
        assert_eq!(rows[0].quantity, 5);
        assert_eq!(rows[0].instances, 2);
        assert_eq!(rows[0].name, names()[&10004]);
        let (_, filtered) = aggregate(1, merge(10500, &frames).unwrap(), 6).unwrap();
        assert!(filtered.is_empty());
        let (_, unknown) = aggregate(
            1,
            merge(10500, &[(10500, base(1, u32::MAX, 2))]).unwrap(),
            1,
        )
        .unwrap();
        assert!(unknown[0].name.starts_with("未收录道具"));
    }
    #[test]
    fn saved_options_and_bad_headers_are_not_coerced() {
        for value in [
            json!({}),
            json!({"pages":true,"min_num":1}),
            json!({"pages":0,"min_num":1}),
            json!({"pages":5,"min_num":1}),
            json!({"pages":4,"min_num":0}),
            json!({"pages":4,"min_num":"1"}),
        ] {
            assert!(Options::from_saved(&value).is_err());
        }
        for value in [
            json!({}),
            json!({"volume":true,"open_times":0,"item_list":[]}),
            json!({"volume":0,"open_times":256,"item_list":[]}),
            json!({"volume":0,"open_times":0,"item_list":[{"id":true,"base_id":1,"quantity":1}]}),
        ] {
            assert!(merge(10500, &[(10500, value)]).is_err());
        }
        assert_eq!(page_label(2), "裝備");
        assert_eq!(page_label(3), "家園");
    }
    #[tokio::test]
    async fn full_and_scoped_queries_preserve_page_namespaces_and_never_publish_changed_bags() {
        use crate::codec::{self, Codec};
        use std::sync::Arc;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        for (scope, fault) in [
            (4, "none"),
            (1, "none"),
            (4, "conflict"),
            (4, "changed"),
            (4, "badLastPage"),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let codec = Codec::new(crate::PROTOCOL).unwrap();
                let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
                stream.read_exact(&mut preamble).await.unwrap();
                let mut commands = vec![];
                while let Ok(size) = stream.read_u32().await {
                    let mut bytes = vec![0; size as usize];
                    stream.read_exact(&mut bytes).await.unwrap();
                    let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                    if command == 1197 {
                        continue;
                    }
                    assert!((10500..=10503).contains(&command));
                    commands.push(command);
                    let body = codec::encode_fields(
                        &codec.schema.recv[&command.to_string()],
                        &base(1, 10004, 2),
                        0,
                    )
                    .unwrap();
                    let mut packet = codec::frame(command, &body).unwrap();
                    if fault == "badLastPage" && command == 10503 {
                        let len = u32::from_be_bytes(packet[..4].try_into().unwrap()) + 1;
                        packet[..4].copy_from_slice(&len.to_be_bytes());
                        packet.push(1);
                    }
                    if command == 10500 {
                        let extra = json!({"item_list":[{"id":if fault=="conflict" {1}else{2},"base_id":216001,"quantity":15}]});
                        let body =
                            codec::encode_fields(&codec.schema.recv["10504"], &extra, 0).unwrap();
                        packet.extend(codec::frame(10504, &body).unwrap());
                        if fault == "changed" {
                            let body =
                                codec::encode_fields(&codec.schema.recv["10510"], &json!({}), 0)
                                    .unwrap();
                            packet.extend(codec::frame(10510, &body).unwrap());
                        }
                    }
                    stream.write_all(&packet).await.unwrap();
                }
                commands
            });
            let cancel = CancellationToken::new();
            let session = Session::connect(
                address,
                Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                &cancel,
            )
            .await
            .unwrap();
            let role = Role {
                rid: 7,
                server_id: "ns_300".into(),
                name: "Fixture".into(),
                level: 67,
            };
            let result = query(
                &session,
                role,
                3,
                Options {
                    pages: scope,
                    min_quantity: 1,
                },
                &cancel,
            )
            .await;
            if fault == "none" {
                let snapshot = result.unwrap();
                assert_eq!(snapshot.pages.len(), usize::from(scope));
                assert_eq!(snapshot.requested_pages, scope);
                assert_eq!(
                    snapshot
                        .items
                        .iter()
                        .filter(|row| row.base_id == 10004)
                        .count(),
                    usize::from(scope)
                );
                assert_eq!(
                    snapshot
                        .items
                        .iter()
                        .find(|row| row.base_id == 216001)
                        .unwrap()
                        .quantity,
                    15
                );
                assert_eq!(snapshot.pages[0].packets, 2);
                assert_eq!(snapshot.generation, 3);
            } else {
                assert!(result.is_err(), "{fault}");
            }
            session.close().await;
            let commands = server.await.unwrap();
            assert_eq!(
                commands.len(),
                if fault == "conflict" {
                    1
                } else {
                    usize::from(scope)
                }
            );
        }
    }
}

// Append to inventory.rs after review. Public filtered inventory is unchanged.

#[cfg(test)]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeEquipmentAttribute {
    attr_id: u32,
    attr_val: u32,
}

#[cfg(test)]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeEquipmentExtra {
    extra_k: u32,
    extra_v: u32,
}

#[cfg(test)]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeEquipmentGemstone {
    lev: u32,
}

#[cfg(test)]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeEquipmentHolyAttribute {
    pos: u8,
    attr_id: u32,
    attr_val: u32,
}

#[cfg(test)]
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct NativeEquipmentInstance {
    id: u32,
    base_id: u32,
    bind: u8,
    quantity: u32,
    pos: u16,
    expire_type: u8,
    expire_time: u32,
    main_attr: Vec<NativeEquipmentAttribute>,
    enchant: u32,
    attr: Vec<NativeEquipmentAttribute>,
    extra_attr: Vec<NativeEquipmentAttribute>,
    score: u32,
    all_score: u32,
    extra: Vec<NativeEquipmentExtra>,
    gemstones: Vec<NativeEquipmentGemstone>,
    holy_eqm_attr: Vec<NativeEquipmentHolyAttribute>,
}

#[cfg(test)]
impl NativeEquipmentInstance {
    pub(crate) fn base_id(&self) -> u32 {
        self.base_id
    }

    pub(crate) fn quantity(&self) -> u32 {
        self.quantity
    }

    pub(crate) fn has_expiration_metadata(&self) -> bool {
        self.expire_type != 0 || self.expire_time != 0
    }

    pub(crate) fn same_metadata(&self, other: &Self) -> bool {
        let mut first = self.clone();
        let mut second = other.clone();
        first.quantity = 0;
        second.quantity = 0;
        first == second
    }
}

#[cfg(test)]
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeEquipmentBase {
    volume: u32,
    open_times: u8,
    item_list: Vec<NativeEquipmentInstance>,
}

#[cfg(test)]
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeEquipmentSupplement {
    item_list: Vec<NativeEquipmentInstance>,
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EquipmentHeader {
    volume: u32,
    open_times: u8,
}

#[cfg(test)]
impl EquipmentHeader {
    pub(crate) fn volume(&self) -> u32 {
        self.volume
    }

    pub(crate) fn open_times(&self) -> u8 {
        self.open_times
    }
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EquipmentPacketFact {
    command: u16,
    cursor: u64,
    body_sha256: String,
}

#[cfg(test)]
impl EquipmentPacketFact {
    pub(crate) fn command(&self) -> u16 {
        self.command
    }

    pub(crate) fn cursor(&self) -> u64 {
        self.cursor
    }

    pub(crate) fn body_sha256(&self) -> &str {
        &self.body_sha256
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EquipmentCompleteness {
    QuietWindowOnly,
}

#[cfg(test)]
#[derive(Debug)]
pub(crate) struct EquipmentInspection {
    nonce: crate::assets::SessionNonce,
    request_cursor: u64,
    end_cursor: u64,
    epoch: u64,
    observed_at: std::time::Instant,
    header: EquipmentHeader,
    packets: Vec<EquipmentPacketFact>,
    instances: BTreeMap<u32, NativeEquipmentInstance>,
    completeness: EquipmentCompleteness,
}

#[cfg(test)]
impl EquipmentInspection {
    pub(crate) fn nonce(&self) -> crate::assets::SessionNonce {
        self.nonce
    }

    pub(crate) fn request_cursor(&self) -> u64 {
        self.request_cursor
    }

    pub(crate) fn end_cursor(&self) -> u64 {
        self.end_cursor
    }

    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    pub(crate) fn observed_at(&self) -> std::time::Instant {
        self.observed_at
    }

    pub(crate) fn header(&self) -> &EquipmentHeader {
        &self.header
    }

    pub(crate) fn packets(&self) -> &[EquipmentPacketFact] {
        &self.packets
    }

    pub(crate) fn instances(&self) -> &BTreeMap<u32, NativeEquipmentInstance> {
        &self.instances
    }

    pub(crate) fn completeness(&self) -> EquipmentCompleteness {
        self.completeness
    }

    pub(crate) fn require_complete(&self) -> Result<(), crate::economic_resources::ResourceError> {
        Err(crate::economic_resources::ResourceError::CompletenessUnestablished)
    }

    /// This detects observed later drift, not the absence of future supplements.
    pub(crate) fn check_current(
        &self,
        nonce: crate::assets::SessionNonce,
        cursor: u64,
        epoch: u64,
        later: &[Packet],
    ) -> Result<(), crate::economic_resources::ResourceError> {
        use crate::economic_resources::ResourceError;
        if nonce != self.nonce || epoch != self.epoch || cursor < self.end_cursor {
            return Err(ResourceError::InventoryChanged);
        }
        let mut expected = self.end_cursor;
        for packet in later {
            if expected.checked_add(1) != Some(packet.sequence) || packet.sequence > cursor {
                return Err(ResourceError::IncompleteHistory);
            }
            expected = packet.sequence;
            if [10501, 10505, 10510, 10511, 10512].contains(&packet.command) {
                return Err(ResourceError::LateInventoryFrame);
            }
        }
        if expected != cursor {
            return Err(ResourceError::IncompleteHistory);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) struct EquipmentCollection {
    nonce: crate::assets::SessionNonce,
    request_cursor: u64,
    cursor: u64,
    start_epoch: u64,
    header: Option<EquipmentHeader>,
    packets: Vec<EquipmentPacketFact>,
    supplement_hashes: BTreeSet<String>,
    instances: BTreeMap<u32, NativeEquipmentInstance>,
    bytes: usize,
    failure: Option<crate::economic_resources::ResourceError>,
}

#[cfg(test)]
impl EquipmentCollection {
    const MAX_PACKETS: usize = 1024;
    const MAX_BYTES: usize = 8 * 1024 * 1024;

    pub(crate) fn begin(
        nonce: crate::assets::SessionNonce,
        request_cursor: u64,
        start_epoch: u64,
    ) -> Self {
        Self {
            nonce,
            request_cursor,
            cursor: request_cursor,
            start_epoch,
            header: None,
            packets: Vec::new(),
            supplement_hashes: BTreeSet::new(),
            instances: BTreeMap::new(),
            bytes: 0,
            failure: None,
        }
    }

    fn merge_instances(
        &mut self,
        rows: Vec<NativeEquipmentInstance>,
    ) -> Result<(), crate::economic_resources::ResourceError> {
        use crate::economic_resources::ResourceError;
        let mut seen = BTreeSet::new();
        for item in &rows {
            if item.id == 0 || item.base_id == 0 {
                return Err(ResourceError::MalformedBag);
            }
            if !seen.insert(item.id) {
                return Err(ResourceError::DuplicateInstance);
            }
            if self
                .instances
                .get(&item.id)
                .is_some_and(|prior| prior != item)
            {
                return Err(ResourceError::ConflictingInstance);
            }
        }
        for item in rows {
            self.instances.entry(item.id).or_insert(item);
        }
        Ok(())
    }

    fn push_inner(
        &mut self,
        codec: &crate::codec::Codec,
        packet: &Packet,
    ) -> Result<(), crate::economic_resources::ResourceError> {
        use crate::economic_resources::ResourceError;
        use sha2::{Digest, Sha256};
        if self.cursor.checked_add(1) != Some(packet.sequence) {
            return Err(ResourceError::SequenceChanged);
        }
        self.cursor = packet.sequence;
        if [10510, 10511, 10512].contains(&packet.command) {
            return Err(ResourceError::InventoryChanged);
        }
        if ![10501, 10505].contains(&packet.command) {
            return Ok(());
        }
        self.bytes = self
            .bytes
            .checked_add(packet.body.len())
            .ok_or(ResourceError::CollectionLimit)?;
        if self.bytes > Self::MAX_BYTES || self.packets.len() >= Self::MAX_PACKETS {
            return Err(ResourceError::CollectionLimit);
        }
        let value = crate::economic_resources::complete_native_packet(codec, packet)
            .map_err(|_| ResourceError::MalformedBag)?;
        let body_sha256 = format!("{:x}", Sha256::digest(&packet.body));
        if packet.command == 10501 {
            if self.header.is_some() {
                return Err(ResourceError::DuplicateBase);
            }
            let base: NativeEquipmentBase =
                serde_json::from_value(value.clone()).map_err(|_| ResourceError::MalformedBag)?;
            self.merge_instances(base.item_list)?;
            self.header = Some(EquipmentHeader {
                volume: base.volume,
                open_times: base.open_times,
            });
        } else {
            if self.header.is_none() {
                return Err(ResourceError::SupplementBeforeBase);
            }
            if !self.supplement_hashes.insert(body_sha256.clone()) {
                return Err(ResourceError::DuplicateSupplement);
            }
            let supplement: NativeEquipmentSupplement =
                serde_json::from_value(value.clone()).map_err(|_| ResourceError::MalformedBag)?;
            self.merge_instances(supplement.item_list)?;
        }
        self.packets.push(EquipmentPacketFact {
            command: packet.command,
            cursor: packet.sequence,
            body_sha256,
        });
        Ok(())
    }

    /// Must receive every packet in the actor read window, not a filtered cache.
    pub(crate) fn push(
        &mut self,
        codec: &crate::codec::Codec,
        packet: &Packet,
    ) -> Result<(), crate::economic_resources::ResourceError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        let result = self.push_inner(codec, packet);
        if let Err(error) = &result {
            self.failure = Some(error.clone());
        }
        result
    }

    pub(crate) fn finish(
        self,
        end_cursor: u64,
        end_epoch: u64,
        tcp_buffer_empty: bool,
        observed_at: std::time::Instant,
    ) -> Result<EquipmentInspection, crate::economic_resources::ResourceError> {
        use crate::economic_resources::ResourceError;
        if let Some(error) = self.failure {
            return Err(error);
        }
        if self.cursor != end_cursor || end_cursor <= self.request_cursor {
            return Err(ResourceError::InvalidWindow);
        }
        if self.start_epoch != end_epoch {
            return Err(ResourceError::InventoryChanged);
        }
        if !tcp_buffer_empty {
            return Err(ResourceError::PartialBuffer);
        }
        let header = self.header.ok_or(ResourceError::MissingBase)?;
        Ok(EquipmentInspection {
            nonce: self.nonce,
            request_cursor: self.request_cursor,
            end_cursor,
            epoch: end_epoch,
            observed_at,
            header,
            packets: self.packets,
            instances: self.instances,
            completeness: EquipmentCompleteness::QuietWindowOnly,
        })
    }
}

#[cfg(test)]
mod economic_equipment_collection_tests {
    use super::*;
    use crate::{codec::Codec, economic_resources::ResourceError};
    use serde_json::json;

    fn instance(id: u32, bid: u32, quantity: u32) -> Value {
        json!({
            "id":id, "base_id":bid, "bind":1, "quantity":quantity, "pos":12,
            "expire_type":0, "expire_time":0,
            "main_attr":[{"attr_id":4,"attr_val":9}], "enchant":7,
            "attr":[{"attr_id":2,"attr_val":5}],
            "extra_attr":[{"attr_id":8,"attr_val":3}],
            "score":51, "all_score":67, "extra":[{"extra_k":4,"extra_v":6}],
            "gemstones":[{"lev":3}],
            "holy_eqm_attr":[{"pos":1,"attr_id":6,"attr_val":10}]
        })
    }

    fn packet(codec: &Codec, sequence: u64, command: u16, value: Value) -> Packet {
        let body = crate::codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
            .unwrap();
        let decoded = codec.decode(command, &body).unwrap();
        Packet {
            sequence,
            command,
            body: body.into(),
            data: Some(decoded.data),
            tail: decoded.tail.into(),
        }
    }

    #[test]
    fn full_native_fields_supplement_duplicates_and_display_filter_independence() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let nonce = crate::assets::SessionNonce::generate();
        let raw = instance(1, 40101, 1);
        let supplement = instance(2, 40101, 2);
        let mut collector = EquipmentCollection::begin(nonce, 4, 3);
        collector
            .push(
                &codec,
                &packet(
                    &codec,
                    5,
                    10501,
                    json!({"volume":200,"open_times":1,"item_list":[raw.clone()]}),
                ),
            )
            .unwrap();
        collector
            .push(
                &codec,
                &packet(
                    &codec,
                    6,
                    10505,
                    json!({"item_list":[raw.clone(),supplement.clone()]}),
                ),
            )
            .unwrap();
        let inspection = collector
            .finish(6, 3, true, std::time::Instant::now())
            .unwrap();
        assert_eq!(inspection.nonce(), nonce);
        assert_eq!(inspection.request_cursor(), 4);
        assert_eq!(inspection.end_cursor(), 6);
        assert_eq!(inspection.header().volume(), 200);
        assert_eq!(inspection.header().open_times(), 1);
        assert_eq!(inspection.instances().len(), 2);
        assert_eq!(
            serde_json::to_value(&inspection.instances()[&1]).unwrap(),
            raw
        );
        assert_eq!(
            serde_json::to_value(&inspection.instances()[&2]).unwrap(),
            supplement
        );
        assert_eq!(inspection.packets()[1].command(), 10505);
        assert_eq!(inspection.packets()[1].cursor(), 6);
        assert_eq!(inspection.packets()[1].body_sha256().len(), 64);
        assert_eq!(
            inspection.completeness(),
            EquipmentCompleteness::QuietWindowOnly
        );
        assert_eq!(
            inspection.require_complete(),
            Err(ResourceError::CompletenessUnestablished)
        );
    }

    #[test]
    fn empty_base_is_inspectable_but_never_proof_of_complete_empty_inventory() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let mut collector =
            EquipmentCollection::begin(crate::assets::SessionNonce::generate(), 0, 0);
        collector
            .push(&codec, &packet(&codec, 1, 10501, json!({"item_list":[]})))
            .unwrap();
        let bag = collector
            .finish(1, 0, true, std::time::Instant::now())
            .unwrap();
        assert!(bag.instances().is_empty());
        assert!(bag.require_complete().is_err());
    }

    #[test]
    fn invalid_order_conflicts_and_duplicate_frames_are_sticky_failures() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        for fault in [
            "supplementFirst",
            "duplicateBase",
            "duplicateWithin",
            "conflictingSupplement",
            "duplicateSupplement",
            "sequenceGap",
        ] {
            let mut collector =
                EquipmentCollection::begin(crate::assets::SessionNonce::generate(), 0, 0);
            let base = packet(&codec, 1, 10501, json!({"item_list":[instance(1,40101,3)]}));
            if fault == "supplementFirst" {
                assert!(collector
                    .push(&codec, &packet(&codec, 1, 10505, json!({"item_list":[]})))
                    .is_err());
            } else {
                collector.push(&codec, &base).unwrap();
                let next = match fault {
                    "duplicateBase" => packet(&codec, 2, 10501, json!({"item_list":[]})),
                    "duplicateWithin" => packet(
                        &codec,
                        2,
                        10505,
                        json!({"item_list":[instance(2,40101,1),instance(2,40101,1)]}),
                    ),
                    "conflictingSupplement" => {
                        packet(&codec, 2, 10505, json!({"item_list":[instance(1,40101,2)]}))
                    }
                    "sequenceGap" => packet(&codec, 3, 10505, json!({"item_list":[]})),
                    _ => packet(&codec, 2, 10505, json!({"item_list":[instance(2,40101,1)]})),
                };
                if fault == "duplicateSupplement" {
                    collector.push(&codec, &next).unwrap();
                    let mut again = next;
                    again.sequence = 3;
                    assert!(collector.push(&codec, &again).is_err());
                } else {
                    assert!(collector.push(&codec, &next).is_err(), "{fault}");
                }
            }
            assert!(
                collector
                    .finish(3, 0, true, std::time::Instant::now())
                    .is_err(),
                "{fault}"
            );
        }
    }

    #[test]
    fn body_tail_partial_and_all_inventory_invalidations_refuse_partial_collection() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        for fault in [
            "tail",
            "dataMismatch",
            "truncated",
            "10510",
            "10511",
            "10512",
        ] {
            let mut collector =
                EquipmentCollection::begin(crate::assets::SessionNonce::generate(), 0, 0);
            collector
                .push(
                    &codec,
                    &packet(&codec, 1, 10501, json!({"item_list":[instance(1,40101,3)]})),
                )
                .unwrap();
            let mut bad = if let Ok(command) = fault.parse::<u16>() {
                packet(&codec, 2, command, json!({"item_list":[]}))
            } else {
                packet(&codec, 2, 10505, json!({"item_list":[instance(2,40101,1)]}))
            };
            match fault {
                "tail" => bad.tail = vec![1].into(),
                "dataMismatch" => bad.data.as_mut().unwrap()["item_list"][0]["quantity"] = json!(2),
                "truncated" => bad.body = vec![0].into(),
                _ => bad.data = None,
            }
            assert!(collector.push(&codec, &bad).is_err(), "{fault}");
            assert!(collector
                .finish(2, 0, true, std::time::Instant::now())
                .is_err());
        }
        for (end_cursor, end_epoch, empty) in [(2, 0, true), (1, 1, true), (1, 0, false)] {
            let mut collector =
                EquipmentCollection::begin(crate::assets::SessionNonce::generate(), 0, 0);
            collector
                .push(&codec, &packet(&codec, 1, 10501, json!({"item_list":[]})))
                .unwrap();
            assert!(collector
                .finish(end_cursor, end_epoch, empty, std::time::Instant::now())
                .is_err());
        }
    }

    #[test]
    fn late_supplement_and_evicted_actor_window_do_not_pass_current_check() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let nonce = crate::assets::SessionNonce::generate();
        let mut collector = EquipmentCollection::begin(nonce, 0, 0);
        collector
            .push(&codec, &packet(&codec, 1, 10501, json!({"item_list":[]})))
            .unwrap();
        let bag = collector
            .finish(1, 0, true, std::time::Instant::now())
            .unwrap();
        for command in [10501, 10505, 10510, 10511, 10512] {
            let late = packet(&codec, 2, command, json!({"item_list":[]}));
            assert_eq!(
                bag.check_current(nonce, 2, 0, &[late]),
                Err(ResourceError::LateInventoryFrame)
            );
        }
        assert_eq!(
            bag.check_current(nonce, 2, 0, &[]),
            Err(ResourceError::IncompleteHistory)
        );
        assert_eq!(
            bag.check_current(nonce, 1, 1, &[]),
            Err(ResourceError::InventoryChanged)
        );
        assert!(bag.check_current(nonce, 1, 0, &[]).is_ok());
        assert!(bag.require_complete().is_err());
    }

    #[test]
    fn missing_base_zero_identity_and_unbounded_collection_are_refused() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let nonce = crate::assets::SessionNonce::generate();
        let mut missing = EquipmentCollection::begin(nonce, 0, 0);
        missing
            .push(
                &codec,
                &packet(&codec, 1, 1199, json!({"time":1793710000u32})),
            )
            .unwrap();
        assert!(matches!(
            missing.finish(1, 0, true, std::time::Instant::now()),
            Err(ResourceError::MissingBase)
        ));
        for row in [instance(0, 40101, 3), instance(1, 0, 3)] {
            let mut invalid = EquipmentCollection::begin(nonce, 0, 0);
            assert_eq!(
                invalid.push(
                    &codec,
                    &packet(&codec, 1, 10501, json!({"item_list":[row]}))
                ),
                Err(ResourceError::MalformedBag)
            );
        }
        let mut bounded = EquipmentCollection::begin(nonce, 0, 0);
        bounded
            .push(&codec, &packet(&codec, 1, 10501, json!({"item_list":[]})))
            .unwrap();
        for sequence in 2..=EquipmentCollection::MAX_PACKETS as u64 {
            bounded
                .push(
                    &codec,
                    &packet(
                        &codec,
                        sequence,
                        10505,
                        json!({"item_list":[instance(sequence as u32,40101,1)]}),
                    ),
                )
                .unwrap();
        }
        assert_eq!(
            bounded.push(
                &codec,
                &packet(
                    &codec,
                    EquipmentCollection::MAX_PACKETS as u64 + 1,
                    10505,
                    json!({"item_list":[]}),
                ),
            ),
            Err(ResourceError::CollectionLimit)
        );
    }

    #[test]
    fn mandatory_fields_native_bounds_and_array_contents_are_not_coerced() {
        assert!(serde_json::from_value::<NativeEquipmentInstance>(
            json!({"id":1,"base_id":40101,"quantity":3})
        )
        .is_err());
        for (field, bad) in [
            ("bind", json!(256)),
            ("quantity", json!(true)),
            ("pos", json!(65536)),
            ("expire_time", json!(-1)),
            ("main_attr", json!([{"attr_id":1}])),
            ("extra", json!([{"extra_k":1,"extra_v":2,"unknown":0}])),
            ("gemstones", json!([{"lev":true}])),
            (
                "holy_eqm_attr",
                json!([{"pos":256,"attr_id":1,"attr_val":2}]),
            ),
        ] {
            let mut bad_row = instance(1, 40101, 3);
            bad_row[field] = bad;
            assert!(
                serde_json::from_value::<NativeEquipmentInstance>(bad_row).is_err(),
                "{field}"
            );
        }
    }
}

pub(crate) fn quickbattle_vouchers(
    codec: &crate::codec::Codec,
    packets: &[Packet],
) -> Result<crate::quickbattle::Vouchers, String> {
    let mut frames = Vec::new();
    let mut previous = 0u64;
    for packet in packets {
        if packet.sequence <= previous || ![10500, 10504].contains(&packet.command) {
            return Err("Native quick-battle bag packet order is invalid".into());
        }
        previous = packet.sequence;
        let value = crate::economic_resources::complete_native_packet(codec, packet)
            .map_err(|error| error.to_string())?;
        frames.push((packet.command, value.clone()));
    }
    let page = merge(10500, &frames)?;
    crate::quickbattle::Vouchers::from_rows(page.items.values())
}

#[path = "pass_resources.rs"]
pub(crate) mod battlepass;
