//! Pure dispatch action drafts and native observations, never wire or spending permits.
use crate::{
    assets::{SessionNonce, Snapshot},
    codec::Codec,
    dispatch_plan::{
        rules::{RefreshExpectation, RefreshHint, Rules},
        selection::{self, Decision, OwnedRoster, Selection},
        Mode, Plan, Remaining,
    },
    economic_resources::complete_native_packet,
    free_rewards::dispatch_claim_native::{Order, State},
    login::gateway::Role,
    transport::Packet,
};
use serde_json::{json, Value};
use std::{collections::BTreeSet, sync::Arc};

#[path = "dispatch_execute_native.rs"]
mod native;
pub(crate) use native::{EnergyObservation, ListTransition};

type Result<T> = std::result::Result<T, String>;
const RECV: &[u16] = &[10301, 10302, 10305, 11000, 23800, 23801, 23802, 23804, 23805];
const SEND: &[u16] = &[11000, 23800, 23802, 23804, 23805];

pub(super) fn frame(codec: &Codec, packet: &Packet, command: u16) -> Result<Value> {
    if packet.command != command {
        return Err("Wrong native dispatch command".into());
    }
    let pinned = Codec::bundled().map_err(|error| error.to_string())?;
    for &command in RECV {
        let key = command.to_string();
        if serde_json::to_value(codec.schema.recv.get(&key)).ok()
            != serde_json::to_value(pinned.schema.recv.get(&key)).ok()
        {
            return Err("Native dispatch response schema changed".into());
        }
    }
    for &command in SEND {
        let key = command.to_string();
        if serde_json::to_value(codec.schema.send.get(&key)).ok()
            != serde_json::to_value(pinned.schema.send.get(&key)).ok()
        {
            return Err("Native dispatch request schema changed".into());
        }
    }
    complete_native_packet(codec, packet).cloned().map_err(|error| error.to_string())
}
pub(super) fn integer(value: &Value, key: &str) -> Result<u32> {
    value.get(key).and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| format!("Invalid native dispatch integer {key}"))
}
pub(super) fn same_packet(first: &Packet, second: &Packet) -> bool {
    first.sequence == second.sequence && first.command == second.command
        && first.body == second.body && first.data == second.data && first.tail == second.tail
}
fn validate_orders(state: &State, rules: &Rules) -> Result<()> {
    for order in &state.order_list {
        rules.order(order.order_bid)?;
        if order.status == 1 && !order.assign_ids.is_empty()
            || order.status != 1 && (order.assign_ids.is_empty() || order.end_time == 0)
        {
            return Err("Native dispatch status and assigned partner fields conflict".into());
        }
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) struct OrderList {
    nonce: SessionNonce,
    packet: Packet,
    state: State,
}
impl OrderList {
    pub(crate) fn validate(&self, rules: &Rules) -> Result<()> {
        validate_orders(&self.state, rules)
    }
    pub(crate) fn observe(codec: &Codec, nonce: SessionNonce, packet: &Packet) -> Result<Self> {
        let state = State::parse(frame(codec, packet, 23800)?)?;
        Ok(Self { nonce, packet: packet.clone(), state })
    }
    pub(crate) fn state(&self) -> &State { &self.state }
    pub(crate) fn sequence(&self) -> u64 { self.packet.sequence }
    pub(crate) fn nonce(&self) -> SessionNonce { self.nonce }
}

/// Structural packet observations. The future sole-actor adapter must establish custody.
#[derive(Clone)]
pub(crate) struct Context {
    nonce: SessionNonce,
    identity: String,
    role: Role,
    role_packet: Packet,
    assets_packet: Packet,
    roster_packet: Packet,
    activity_packet: Packet,
    assets: Snapshot,
    roster: OwnedRoster,
    orders: OrderList,
    activity: u8,
    vip: u16,
    now: i64,
    day: i64,
    oldest: u64,
}
impl Context {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn observe(
        codec: &Codec,
        nonce: SessionNonce,
        account: &str,
        channel: &str,
        expected: &Role,
        now: i64,
        role: &Packet,
        assets: &Packet,
        roster: &Packet,
        activity: &Packet,
        orders: &Packet,
        rules: &Rules,
    ) -> Result<Self> {
        let day = crate::spending::server_day(now).map_err(|error| error.to_string())?;
        let role_value = frame(codec, role, 10301)?;
        if integer(&role_value, "rid")? != expected.rid || expected.rid == 0
            || role_value.get("srv_id").and_then(Value::as_str) != Some(expected.server_id.as_str())
            || role_value.get("name").and_then(Value::as_str) != Some(expected.name.as_str())
            || !crate::login::directory::valid_server_id(&expected.server_id)
            || expected.name.trim().is_empty()
            || expected.name.len() > 512
        {
            return Err("Native dispatch role differs from the selected role".into());
        }
        let identity = crate::spending::identity(
            account, channel, expected.rid, &expected.server_id,
        ).map_err(|error| error.to_string())?;
        let level = u16::try_from(integer(&role_value, "lev")?)
            .map_err(|_| "Invalid native dispatch level")?;
        let vip = u16::try_from(integer(&role_value, "vip_lev")?)
            .map_err(|_| "Invalid native dispatch VIP")?;
        if level < 12 {
            return Err("Native dispatch opening level has not been reached".into());
        }
        let assets_value = frame(codec, assets, 10302)?;
        let snapshot = Snapshot::full(assets.sequence, Some(assets_value));
        let asset_value = snapshot.data.as_ref().ok_or("Complete dispatch assets are missing")?;
        for key in ["gold", "red_gold", "energy", "energy_max"] { integer(asset_value, key)?; }
        let roster_value = frame(codec, roster, 11000)?;
        let owned = OwnedRoster::from_current_owned(&roster_value, rules)?;
        let activity_value = frame(codec, activity, 23805)?;
        let activity_flag = u8::try_from(integer(&activity_value, "flag")?)
            .map_err(|_| "Invalid dispatch activity flag")?;
        rules.intelligence(activity_flag)?;
        let orders = OrderList::observe(codec, nonce, orders)?;
        validate_orders(orders.state(), rules)?;
        orders.state().check_maturation(now)?;
        // Earlier dispatches can outlive a partner. Only new teams require current ownership;
        // selection::next excludes all assigned IDs from the current roster.
        let sequences = [role.sequence, assets.sequence, roster.sequence, activity.sequence,
            orders.sequence()];
        if sequences.iter().any(|sequence| *sequence == 0)
            || sequences.iter().copied().collect::<BTreeSet<_>>().len() != sequences.len()
            || sequences[..4].iter().any(|sequence| *sequence >= orders.sequence())
        {
            return Err("Dispatch observation anchors are repeated or not followed by the list".into());
        }
        // Check that the current VIP exists even when the next action would use no diamonds.
        rules.refresh_hint(vip, orders.state().free_times, orders.state().coin_times, 0)?;
        Ok(Self {
            nonce,
            identity,
            role: Role { level, ..expected.clone() },
            role_packet: role.clone(),
            assets_packet: assets.clone(),
            roster_packet: roster.clone(),
            activity_packet: activity.clone(),
            assets: snapshot,
            roster: owned,
            orders,
            activity: activity_flag,
            vip,
            now,
            day,
            oldest: *sequences.iter().min().ok_or("Missing dispatch observation anchor")?,
        })
    }
    pub(crate) fn orders(&self) -> &OrderList { &self.orders }
    pub(crate) fn role(&self) -> &Role { &self.role }
    pub(crate) fn service_day(&self) -> i64 { self.day }
    pub(crate) fn native_time(&self) -> i64 { self.now }
    pub(crate) fn assets(&self) -> &Snapshot { &self.assets }
    pub(crate) fn activity(&self) -> u8 { self.activity }
    pub(crate) fn vip(&self) -> u16 { self.vip }
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind":"unadmitted-dispatch-native-context",
            "identity":self.identity,
            "role":self.role,"serviceDay":self.day,"nativeTime":self.now,
            "sequences":{"role":self.role_packet.sequence,"assets":self.assets_packet.sequence,
                "roster":self.roster_packet.sequence,"activity":self.activity_packet.sequence,
                "orders":self.orders.sequence()},
            "orders":self.orders.state,"activity":self.activity,"vip":self.vip,
            "actorCustodyEstablished":false,"grantsAdmission":false
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActionKind {
    Assignment,
    FreeRefresh,
    TicketRefresh,
    DiamondRefresh30,
}
impl ActionKind {
    pub(crate) fn command(self) -> u16 {
        if self == Self::Assignment { 23802 } else { 23804 }
    }
    pub(crate) fn configured_diamonds(self) -> u32 {
        if self == Self::DiamondRefresh30 { 30 } else { 0 }
    }
}

struct Origin {
    plan: Plan,
    remaining: Remaining,
    context: Context,
    kind: ActionKind,
    selection: Option<Selection>,
    refresh: Option<RefreshExpectation>,
    ticket_count_hint: u32,
}
#[derive(Clone)]
pub(crate) struct Draft {
    origin: Arc<Origin>,
}
pub(crate) enum Next {
    NoAction(Decision),
    RefreshBlocked(&'static str),
    Action(Draft),
}
impl Draft {
    pub(crate) fn remaining(&self) -> &Remaining {
        &self.origin.remaining
    }
    pub(crate) fn next(
        plan: &Plan,
        remaining: &Remaining,
        context: &Context,
        rules: &Rules,
        ticket_count_hint: u32,
    ) -> Result<Next> {
        if plan.options().dry {
            return Err("A dry plan uses pure selection only, not an execution draft".into());
        }
        if plan.evidence().get("identity").and_then(Value::as_str)
            != Some(context.identity.as_str())
        {
            return Err("The captured dispatch plan and native role binding differ".into());
        }
        let assets = context.assets.data.as_ref().ok_or("Dispatch asset baseline is missing")?;
        let intelligence = integer(assets, "energy")?;
        let decision = selection::next(
            plan, remaining, context.orders.state(), &context.roster, rules,
            intelligence, context.activity, &BTreeSet::new(),
        )?;
        let (kind, selection, refresh) = match decision {
            Decision::Assignment(selection) => (ActionKind::Assignment, Some(selection), None),
            Decision::NoEligible { refreshable_unaccepted: true } => {
                if !plan.phases().refresh || remaining.refreshes() == 0
                    || remaining.assignments() == 0 || plan.mode() == Mode::ClaimOnly
                {
                    return Ok(Next::RefreshBlocked("The saved plan has no remaining refresh phase"));
                }
                if intelligence < rules.intelligence(context.activity)? {
                    return Ok(Next::RefreshBlocked("Intelligence is insufficient for another order"));
                }
                let Some(hint) = rules.refresh_hint(
                    context.vip, context.orders.state().free_times,
                    context.orders.state().coin_times, ticket_count_hint,
                )? else {
                    return Ok(Next::RefreshBlocked("The current native refresh ceiling was reached"));
                };
                let kind = match hint {
                    RefreshHint::Free => ActionKind::FreeRefresh,
                    RefreshHint::Ticket => ActionKind::TicketRefresh,
                    RefreshHint::Diamonds(30) => {
                        let gold = integer(assets, "gold")?;
                        if !plan.paid_refresh_allowed() {
                            return Ok(Next::RefreshBlocked("Saved diamond refresh permission is off"));
                        }
                        if remaining.gold().is_some_and(|gold| gold < 30) {
                            return Ok(Next::RefreshBlocked("The captured cycle diamond budget is exhausted"));
                        }
                        if gold.checked_sub(30).is_none_or(|left| left < plan.spending().reserve) {
                            return Ok(Next::RefreshBlocked("A refresh would cross the saved diamond reserve"));
                        }
                        ActionKind::DiamondRefresh30
                    }
                    RefreshHint::Diamonds(_) => return Err("Pinned refresh price is not thirty".into()),
                };
                let expected = hint.expectation(
                    context.orders.state().free_times, context.orders.state().coin_times,
                )?;
                (kind, None, Some(expected))
            }
            other => return Ok(Next::NoAction(other)),
        };
        Ok(Next::Action(Self {
            origin: Arc::new(Origin {
                plan: plan.clone(), remaining: remaining.clone(), context: context.clone(),
                kind, selection, refresh, ticket_count_hint,
            }),
        }))
    }
    pub(crate) fn kind(&self) -> ActionKind { self.origin.kind }
    pub(crate) fn nonce(&self) -> SessionNonce { self.origin.context.nonce }
    pub(crate) fn configured_diamonds(&self) -> u32 { self.kind().configured_diamonds() }
    pub(crate) fn intelligence_cost(&self) -> u32 {
        self.origin.selection.as_ref().map_or(0, Selection::intelligence)
    }
    pub(crate) fn selection(&self) -> Option<&Selection> { self.origin.selection.as_ref() }
    pub(crate) fn context(&self) -> &Context { &self.origin.context }
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.origin, &other.origin)
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind":"unadmitted-dispatch-action-draft","command":self.kind().command(),
            "action":format!("{:?}",self.kind()),"plan":self.origin.plan.evidence(),
            "remaining":self.origin.remaining,"native":self.context().evidence(),
            "selection":self.selection().map(|selection|json!({
                "orderId":selection.order_id(),"orderBid":selection.order_bid(),
                "partnerIds":selection.partner_ids(),"intelligence":selection.intelligence(),
                "configuredExpectedAward":selection.expected_award()
            })),
            "ticketCountHint":self.origin.ticket_count_hint,
            "configuredDiamonds":self.configured_diamonds(),
            "ticketOwnershipProven":false,"financialAdmissionProven":false,
            "grantsWireAuthority":false
        })
    }
}

#[cfg(test)]
#[path = "dispatch_execute_tests.rs"]
pub(crate) mod tests;

#[path = "dispatch_bag.rs"]
pub(crate) mod bag;

#[path = "dispatch_receipt_native.rs"]
pub(crate) mod receipt_binding;

#[path = "dispatch_read_context.rs"]
mod actor_read_context;
