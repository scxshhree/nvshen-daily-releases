//! Diagnostic-only stored rows composed from the real original typed constructors.
use super::*;
use crate::{
    free_rewards::dispatch_claim_native::receipt_terminal_fixture as native,
    login::gateway::Role,
    run_scope::{Constraints, NativeClock, RunScope},
    settings::dispatch_claim::{fixture_admission, Entry},
};

pub(crate) fn validate_existing(path: &Path, role: &str) -> Result<(), String> {
    Journal::new(path).database(|db| check_role(db, role, None))
}

pub(crate) struct TerminalFixture {
    id: String,
    identity: String,
    role_key: String,
    cycle: String,
    day: i64,
    before: String,
    after: String,
}

impl TerminalFixture {
    pub(crate) fn capture(root: &Path) -> Self {
        let role = Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Original claim terminal fixture".into(),
            level: 30,
        };
        let identity =
            crate::spending::identity("fixture", "gjx", role.rid, &role.server_id).unwrap();
        let role_key = crate::legacy_giftcode::role_digest(role.rid, &role.server_id).unwrap();
        let admission =
            fixture_admission(root, json!({"claim_only":true}), Entry::DispatchOnly).unwrap();
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let nonce = SessionNonce::generate();
        let (quote, settlement) = native::partial(nonce);
        let mut value: Value = codec.schema.recv["10301"]
            .iter()
            .map(|field| {
                let value = match field.kind.as_str() {
                    "string" => json!(""),
                    "array" => json!([]),
                    _ => json!(0),
                };
                (field.name.clone(), value)
            })
            .collect();
        value["rid"] = json!(role.rid);
        value["srv_id"] = json!(role.server_id);
        value["name"] = json!(role.name);
        value["lev"] = json!(role.level);
        let role_packet = native::packet(&codec, 10301, value, 1);
        let clock_packet = native::packet(&codec, 1199, json!({"time":native::NOW}), 2);
        let clock = NativeClock::from_packet(&codec, &clock_packet);
        let scope = RunScope::synthetic(&role, native::NOW, nonce).unwrap();
        let guard = scope
            .check(
                &codec,
                nonce,
                Some(&role_packet),
                Some(&clock),
                0,
                &Constraints::role_day(),
            )
            .unwrap();
        quote.state().check_maturation(guard.server_time()).unwrap();
        let finished = quote
            .state()
            .order_list
            .iter()
            .filter(|order| order.status == 3)
            .map(|order| (order.order_id, order.order_bid, order.end_time))
            .collect::<Vec<_>>();
        let cycle = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(&role_key, finished)).unwrap(),)
        );
        let before = proof(&json!({
            "kind":"dispatch-claim-original","quote":quote.evidence(),
            "role":{"rid":role.rid,"srv_id":role.server_id,"name":role.name},
            "identity":identity,"admission":admission.evidence(),"scope":guard.evidence(),
        }))
        .unwrap();
        let after = proof(settlement.proof()).unwrap();
        Self {
            id: uuid::Uuid::new_v4().simple().to_string(),
            identity,
            role_key,
            cycle,
            day: guard.service_day(),
            before,
            after,
        }
    }

    pub(crate) fn identity(&self) -> &str {
        &self.identity
    }
    pub(crate) fn role_key(&self) -> &str {
        &self.role_key
    }

    fn insert(&self, db: &Transaction<'_>, state: &str) -> Result<(), String> {
        let after = if state == "confirmed" {
            Some(self.after.as_str())
        } else {
            None
        };
        let now = chrono::Utc::now().timestamp();
        if db
            .execute(
                "INSERT INTO dispatch_claim_receipts_v1
             (id,role_key,identity,cycle,day,state,before_json,after_json,created,updated)
             VALUES (?,?,?,?,?,?,?,?,?,?)",
                params![
                    self.id,
                    self.role_key,
                    self.identity,
                    self.cycle,
                    self.day,
                    state,
                    self.before,
                    after,
                    now,
                    now
                ],
            )
            .map_err(|_| error())?
            != 1
        {
            return Err("The diagnostic original claim row was not inserted once".into());
        }
        Ok(())
    }

    pub(crate) fn insert_confirmed(&self, db: &Transaction<'_>) -> Result<(), String> {
        self.insert(db, "confirmed")
    }

    pub(super) fn attempted_origin(&self, journal: &Journal) -> ReceiptOrigin {
        journal
            .database(|db| {
                schema(db)?;
                self.insert(db, "attempted")
            })
            .unwrap();
        ReceiptOrigin {
            journal: journal.clone(),
            id: self.id.clone(),
            role_key: self.role_key.clone(),
            identity: self.identity.clone(),
            cycle: self.cycle.clone(),
            day: self.day,
            before: self.before.clone(),
        }
    }
}
