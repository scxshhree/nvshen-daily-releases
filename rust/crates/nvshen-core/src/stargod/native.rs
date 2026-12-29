//! Native316 has a concrete retained Session implementation; bodies are constructed here.
use super::{admission::Admission, domain::*, runtime::Native316, Error, Result};
use crate::{
    codec::Codec,
    run_scope::{Constraints, RunScope},
    transport::{Effect, Packet, RequestSpec, Session},
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

pub(crate) struct Port<'a> {
    session: &'a Session,
    codec: &'a Codec,
    admission: Admission,
    scope: RunScope,
    constraints: Constraints,
    cancel: CancellationToken,
}
impl<'a> Port<'a> {
    pub(crate) fn from_original(
        session: &'a Session,
        codec: &'a Codec,
        admission: Admission,
        scope: RunScope,
        cancel: CancellationToken,
    ) -> Result<Self> {
        admission.current()?;
        if session.scope_nonce() != admission.nonce() {
            return Err(Error::Custody);
        }
        let expected = Codec::new(include_str!("protocols316.json")).map_err(|_| Error::Rules)?;
        for command in [31600, 31604, 31607, 31626] {
            let key = command.to_string();
            if codec.schema.send.get(&key) != expected.schema.send.get(&key)
                || codec.schema.recv.get(&key) != expected.schema.recv.get(&key)
            {
                return Err(Error::Rules);
            }
        }
        let constraints = Constraints::role_day();
        // integration.patch adds this field to the existing sole-actor guard.
        constraints
            .hold_stargod(admission.clone())
            .map_err(|_| Error::Custody)?;
        Ok(Self {
            session,
            codec,
            admission,
            scope,
            constraints,
            cancel,
        })
    }
    fn packet(&self, packet: &Packet, command: u16) -> Result<Value> {
        if packet.command != command || !packet.tail.is_empty() {
            return Err(Error::Mismatch);
        }
        let decoded = self
            .codec
            .decode(command, &packet.body)
            .map_err(|_| Error::Mismatch)?;
        if !decoded.tail.is_empty() || packet.data.as_ref() != Some(&decoded.data) {
            return Err(Error::Mismatch);
        }
        Ok(decoded.data)
    }
    async fn read(&self, command: u16, body: Value) -> Result<Packet> {
        self.current()?;
        if !matches!(command, 11000 | 31600 | 31604 | 31626 | 20030) {
            return Err(Error::Rules);
        }
        let packet = self
            .session
            .request(
                self.codec,
                RequestSpec {
                    command,
                    expected: command,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(6),
                },
                &body,
                &self.cancel,
            )
            .await
            .map_err(|_| Error::Unconfirmed)?;
        self.current()?;
        self.packet(&packet, command)?;
        Ok(packet)
    }
    async fn partners(&self) -> Result<Vec<Partner>> {
        let before = self.session.cached().await;
        self.current()?;
        let floor = before.last().map_or(0, |packet| packet.sequence);
        let first = self.read(11000, json!({})).await?;
        // Original 11000 is grouped/upserted. num is CAPACITY, never an owned-row count.
        let started = tokio::time::Instant::now();
        let mut last = first.sequence;
        let mut changed = started;
        let packets = loop {
            tokio::select! {biased;_=self.cancel.cancelled()=>return Err(Error::Cancelled),_=tokio::time::sleep(Duration::from_millis(50))=>{}}
            self.current()?;
            let cache = self.session.cached().await;
            if cache
                .first()
                .is_some_and(|p| p.sequence > floor.saturating_add(1))
            {
                return Err(Error::Unconfirmed);
            }
            let latest = cache
                .iter()
                .filter(|p| p.sequence > floor && p.command == 11000)
                .map(|p| p.sequence)
                .max()
                .ok_or(Error::Unconfirmed)?;
            if latest != last {
                last = latest;
                changed = tokio::time::Instant::now();
            }
            if changed.elapsed() >= Duration::from_millis(250) {
                break cache;
            }
            if started.elapsed() > Duration::from_secs(6) {
                return Err(Error::Unconfirmed);
            }
        };
        let mut rows = BTreeMap::new();
        let mut header = None;
        for packet in packets
            .iter()
            .filter(|p| p.sequence > floor && p.command == 11000)
        {
            let value = self.packet(packet, 11000)?;
            let current = (number(&value, "num")?, number(&value, "buy_num")?);
            if header.replace(current).is_some_and(|old| old != current) {
                return Err(Error::Mismatch);
            }
            let mut seen = BTreeSet::new();
            for row in value["partners"].as_array().ok_or(Error::Mismatch)? {
                let partner = Partner {
                    partner_id: u32::try_from(number(row, "partner_id")?)
                        .map_err(|_| Error::Mismatch)?,
                    star: u8::try_from(number(row, "star")?).map_err(|_| Error::Mismatch)?,
                    power: number(row, "power")?,
                };
                if partner.partner_id == 0 || !seen.insert(partner.partner_id) {
                    return Err(Error::Mismatch);
                }
                if rows
                    .insert(partner.partner_id, partner.clone())
                    .is_some_and(|old| old != partner)
                {
                    return Err(Error::Stale);
                }
            }
        }
        Ok(rows.into_values().collect())
    }
}
fn number(value: &Value, key: &str) -> Result<u64> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .ok_or(Error::Mismatch)
}
impl Native316 for Port<'_> {
    fn current(&self) -> Result<()> {
        if self.cancel.is_cancelled()
            || !self.session.is_connected()
            || self.session.scope_nonce() != self.admission.nonce()
        {
            return Err(Error::Cancelled);
        }
        self.admission.current()
    }
    fn identity(&self) -> &Identity {
        self.admission.identity()
    }
    async fn snapshot(&mut self) -> Result<Snapshot> {
        let partners = self.partners().await?;
        let library_packet = self.read(31600, json!({})).await?;
        let library_value = self.packet(&library_packet, 31600)?;
        let library: Vec<LibraryRow> =
            serde_json::from_value(library_value["list"].clone()).map_err(|_| Error::Mismatch)?;
        let packet = self.read(31604, json!({})).await?;
        let equipment: Equipment =
            serde_json::from_value(self.packet(&packet, 31604)?).map_err(|_| Error::Mismatch)?;
        equipment.layout()?;
        self.admission.expect_equipment(packet.sequence)?;
        Ok(Snapshot {
            identity: self.identity().clone(),
            partners,
            library,
            equipment,
        })
    }
    async fn equipment(&mut self) -> Result<Layout> {
        let packet = self.read(31604, json!({})).await?;
        let equipment: Equipment =
            serde_json::from_value(self.packet(&packet, 31604)?).map_err(|_| Error::Mismatch)?;
        let layout = equipment.layout()?;
        self.admission.expect_equipment(packet.sequence)?;
        Ok(layout)
    }
    async fn detail(&mut self, partner: u32, expected: &Layout) -> Result<()> {
        let identity = self.identity().clone();
        let packet = self
            .read(
                31626,
                json!({"rid":identity.0,"srv_id":identity.1,"partner_id":partner}),
            )
            .await?;
        let value = self.packet(&packet, 31626)?;
        if number(&value, "rid")? != u64::from(identity.0)
            || value["srv_id"].as_str() != Some(identity.1.as_str())
            || number(&value, "partner_id")? != u64::from(partner)
        {
            return Err(Error::Mismatch);
        }
        let parts = expected.get(&partner).cloned().unwrap_or_default();
        for (field, slots) in [
            ("fishing_list", &parts.ordinary),
            ("fishing_ext_list", &parts.extension),
        ] {
            let mut actual = BTreeMap::new();
            for row in value[field].as_array().ok_or(Error::Mismatch)? {
                let slot = u8::try_from(number(row, "slot_id")?).map_err(|_| Error::Mismatch)?;
                let fish = u32::try_from(number(row, "fish_id")?).map_err(|_| Error::Mismatch)?;
                if !(1..=16).contains(&slot) || fish == 0 || actual.insert(slot, fish).is_some() {
                    return Err(Error::Mismatch);
                }
            }
            if &actual != slots {
                return Err(Error::Mismatch);
            }
        }
        Ok(())
    }
    async fn combat_idle(&mut self) -> Result<()> {
        let packet = self.read(20030, json!({})).await?;
        if number(&self.packet(&packet, 20030)?, "is_in_combat")? != 0 {
            return Err(Error::Combat);
        }
        Ok(())
    }
    async fn wear(&mut self, operation: Operation) -> Result<()> {
        self.current()?;
        let [pid, slot, fish] = operation;
        if pid == 0 || !(1..=8).contains(&slot) || fish > u32::from(u16::MAX) {
            return Err(Error::Selection);
        }
        self.admission.arm(operation)?;
        let result = async {
            let guard = self
                .session
                .prepare_mutation_guard(&self.scope, &self.constraints, &self.cancel)
                .await
                .map_err(|_| Error::Custody)?;
            self.current()?;
            let packet = self
                .session
                .request_guarded(
                    self.codec,
                    RequestSpec {
                        command: 31607,
                        expected: 31607,
                        effect: Effect::Mutation,
                        timeout: Duration::from_secs(6),
                    },
                    &json!({"partner_id":pid,"fish_id":fish,"slot_id":slot}),
                    &guard,
                    &self.cancel,
                )
                .await
                .map_err(|_| Error::Unconfirmed)?;
            self.current()?;
            let value = self.packet(&packet, 31607)?;
            if number(&value, "code")? != 1
                || number(&value, "fish_id")? != u64::from(fish)
                || number(&value, "slot_id")? != u64::from(slot)
            {
                return Err(Error::Unconfirmed);
            }
            Ok(())
        }
        .await;
        // No automatic replay, including queue-acceptance/partial-send uncertainty.
        let disarm = self.admission.disarm();
        result.and(disarm)
    }
}
