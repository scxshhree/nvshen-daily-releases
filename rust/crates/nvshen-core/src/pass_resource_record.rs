//! Durable data projection only. Attach as a child of inventory::battlepass.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct PageRecord {
    command: u16,
    first: u64,
    last: u64,
    capacity: u32,
    open_times: u8,
    packets: usize,
    #[serde(deserialize_with = "canonical_u32_map")]
    instances: BTreeMap<u32, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct HistoryRecord {
    sequence: u64,
    command: u16,
    body_base64: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct ResourceRecord {
    pub(crate) nonce_sha256: String,
    observation: String,
    pub(crate) cursor: u64,
    pub(crate) epoch: u64,
    pages: Vec<PageRecord>,
    #[serde(deserialize_with = "canonical_u32_map")]
    pub(crate) bags: BTreeMap<u32, u64>,
    pub(crate) assets_cursor: u64,
    pub(crate) assets: FullAssets,
    #[serde(deserialize_with = "canonical_u32_map")]
    pub(crate) holiday: BTreeMap<u32, u64>,
    history: Vec<HistoryRecord>,
}

fn fail() -> String {
    "Stored pass resource evidence is invalid; original records retained".into()
}

fn canonical_u32_map<'de, D, T>(deserializer: D) -> std::result::Result<BTreeMap<u32, T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct NumericKeys<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for NumericKeys<T> {
        type Value = BTreeMap<u32, T>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("canonical positive u32 resource keys")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> std::result::Result<Self::Value, M::Error> {
            let mut output = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, T>()? {
                let id = key
                    .parse::<u32>()
                    .map_err(|_| serde::de::Error::custom("Invalid resource identifier"))?;
                if id == 0 || key != id.to_string() || output.insert(id, value).is_some() {
                    return Err(serde::de::Error::custom(
                        "Duplicate or noncanonical resource identifier",
                    ));
                }
            }
            Ok(output)
        }
    }
    // Internally tagged terminal receipts buffer native JSON object keys as strings.
    deserializer.deserialize_map(NumericKeys(std::marker::PhantomData))
}

impl ResourceRecord {
    pub(crate) fn capture(snapshot: &ResourceSnapshot) -> Self {
        Self {
            nonce_sha256: format!(
                "{:x}",
                Sha256::digest(format!("{:?}", snapshot.session_nonce).as_bytes(),)
            ),
            observation: snapshot.observation_id.simple().to_string(),
            cursor: snapshot.resource_cursor,
            epoch: snapshot.inventory_epoch,
            pages: snapshot
                .pages
                .iter()
                .map(|page| PageRecord {
                    command: page.command,
                    first: page.first_sequence,
                    last: page.last_sequence,
                    capacity: page.capacity,
                    open_times: page.open_times,
                    packets: page.packets,
                    instances: page.instances.clone(),
                })
                .collect(),
            bags: snapshot.bag_totals.clone(),
            assets_cursor: snapshot.assets_cursor,
            assets: snapshot.assets.clone(),
            holiday: snapshot.holiday.clone(),
            history: snapshot
                .holiday_history
                .iter()
                .map(|frame| HistoryRecord {
                    sequence: frame.sequence,
                    command: frame.command,
                    body_base64: STANDARD.encode(&frame.body),
                })
                .collect(),
        }
    }

    pub(crate) fn validate(&self, codec: &Codec) -> std::result::Result<(), String> {
        if self.nonce_sha256.len() != 64
            || !self
                .nonce_sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || self.observation.len() != 32
            || !self
                .observation
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || self.cursor == 0
            || self.assets_cursor == 0
            || self.assets_cursor > self.cursor
            || self.pages.len() != 4
            || self.history.is_empty()
            || self.history.len() > 4096
        {
            return Err(fail());
        }
        let mut totals = BTreeMap::new();
        let mut last = 0;
        for (index, page) in self.pages.iter().enumerate() {
            if page.command != 10500 + index as u16
                || page.first <= last
                || page.last < page.first
                || page.last > self.cursor
                || page.packets == 0
                || page.packets > 1024
                || page.instances.len() > 65535
                || page.first <= self.assets_cursor
                    && self.assets_cursor <= page.last
                    && page.first == page.last
            {
                return Err(fail());
            }
            last = page.last;
            for (&id, row) in &page.instances {
                let (actual, bid, amount) = item(row).map_err(|_| fail())?;
                if id != actual || id == 0 {
                    return Err(fail());
                }
                add_amount(&mut totals, bid, u64::from(amount)).map_err(|_| fail())?;
            }
        }
        if totals != self.bags {
            return Err(fail());
        }
        let mut previous = 0;
        let mut bytes = 0usize;
        let mut holiday = None::<BTreeMap<u32, u64>>;
        for frame in &self.history {
            if frame.body_base64.len() > 12 * 1024 * 1024 {
                return Err(fail());
            }
            let body = STANDARD.decode(&frame.body_base64).map_err(|_| fail())?;
            if STANDARD.encode(&body) != frame.body_base64 {
                return Err(fail());
            }
            bytes = bytes.checked_add(body.len()).ok_or_else(fail)?;
            if bytes > 8 * 1024 * 1024
                || frame.sequence <= previous
                || frame.sequence > self.cursor
                || frame.sequence == self.assets_cursor
                || ![10350, 10351].contains(&frame.command)
                || self
                    .pages
                    .iter()
                    .any(|page| frame.sequence == page.first || frame.sequence == page.last)
            {
                return Err(fail());
            }
            previous = frame.sequence;
            let decoded = codec.decode(frame.command, &body).map_err(|_| fail())?;
            if !decoded.tail.is_empty() {
                return Err(fail());
            }
            let packet: HolidayPacket = serde_json::from_value(decoded.data).map_err(|_| fail())?;
            if frame.command == 10350 {
                holiday = Some(BTreeMap::new());
            }
            let pool = holiday.as_mut().ok_or_else(fail)?;
            let mut seen = BTreeSet::new();
            for row in packet.holiday_assets {
                if row.id == 0 || !seen.insert(row.id) {
                    return Err(fail());
                }
                pool.insert(row.id, u64::from(row.val));
            }
        }
        if holiday.as_ref() != Some(&self.holiday)
            || self.cursor != last.max(self.assets_cursor).max(previous)
        {
            return Err(fail());
        }
        self.assets.total_diamonds().map_err(|_| fail())?;
        Ok(())
    }

    pub(crate) fn total(&self) -> std::result::Result<u64, String> {
        self.assets.total_diamonds().map_err(|_| fail())
    }

    pub(crate) fn follows(&self, before: &Self, wire: u64) -> std::result::Result<(), String> {
        if self.nonce_sha256 != before.nonce_sha256
            || before.cursor > wire
            || wire >= self.cursor
            || self.epoch < before.epoch
            || self.pages.iter().any(|page| page.first <= wire)
            || self.assets_cursor < before.assets_cursor
            || self.assets_cursor == before.assets_cursor && self.assets != before.assets
            || !self.history.starts_with(&before.history)
        {
            return Err(fail());
        }
        Ok(())
    }

    pub(crate) fn debit(
        &self,
        before: &Self,
        wire: u64,
        cost: u64,
    ) -> std::result::Result<(), String> {
        self.follows(before, wire)?;
        if cost == 0
            || self.assets_cursor <= wire
            || before.total()?.checked_sub(cost) != Some(self.total()?)
        {
            return Err(fail());
        }
        Ok(())
    }

    pub(crate) fn delivery(
        &self,
        before: &Self,
        debit: Option<(&Self, u64)>,
        wire: u64,
        items: &BTreeMap<u32, u64>,
        fields: &AssetFields,
    ) -> std::result::Result<(), String> {
        self.follows(before, wire)?;
        let cost = if let Some((paid, cost)) = debit {
            self.follows(paid, wire)?;
            cost
        } else {
            0
        };
        let refund = items.get(&3).copied().unwrap_or(0);
        let minimum = before
            .total()?
            .checked_sub(cost)
            .and_then(|n| n.checked_add(refund))
            .ok_or_else(fail)?;
        if self.total()? < minimum
            || !nondecreasing(&before.bags, &self.bags)
            || !nondecreasing(&before.holiday, &self.holiday)
            || refund != 0 && self.assets_cursor <= wire
        {
            return Err(fail());
        }
        for (&bid, &amount) in items {
            if bid == 0 || amount == 0 {
                return Err(fail());
            }
            if bid == 3 {
                continue;
            }
            let value = |record: &Self, other: &Self| -> std::result::Result<u64, String> {
                if let Some(field) = fields.0.get(&bid) {
                    return record.assets.amount(field).map_err(|_| fail());
                }
                let pool = if record.holiday.contains_key(&bid) || other.holiday.contains_key(&bid)
                {
                    &record.holiday
                } else {
                    &record.bags
                };
                Ok(pool.get(&bid).copied().unwrap_or(0))
            };
            if value(self, before)? < value(before, self)?.checked_add(amount).ok_or_else(fail)?
                || fields.0.contains_key(&bid) && self.assets_cursor <= wire
            {
                return Err(fail());
            }
        }
        Ok(())
    }
}

pub(crate) fn expected_from_tracks(
    fields: AssetFields,
    tracks: &[(u32, bool, bool, BTreeMap<u32, u64>)],
) -> std::result::Result<ExpectedDelivery, String> {
    let mut selected = BTreeMap::new();
    let mut items = BTreeMap::new();
    for (reward, junior, senior, reward_items) in tracks {
        if *reward == 0
            || !*junior && !*senior
            || reward_items.is_empty()
            || selected
                .insert(
                    *reward,
                    MissingTracks {
                        junior: *junior,
                        senior: *senior,
                    },
                )
                .is_some()
        {
            return Err(fail());
        }
        for (&bid, &amount) in reward_items {
            if bid == 0 || amount == 0 {
                return Err(fail());
            }
            add_amount(&mut items, bid, amount).map_err(|_| fail())?;
        }
    }
    if selected.is_empty() {
        return Err(fail());
    }
    Ok(ExpectedDelivery {
        asset_fields: fields,
        items,
        tracks: selected,
    })
}
