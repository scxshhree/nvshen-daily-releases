use super::*;
const GUESS_DISABLED: &str = "猜拳已关闭";
const CHEST_DISABLED: &str = "秘寶鑰匙宝箱已关闭，未消耗钥匙";
pub(super) const KEY_MISSING: &str = "秘寶鑰匙不足，未补购";
const LEGACY_SHORTAGE: &str = "秘寶鑰匙或原生消费资源不足，未补购";

// Keep the existing serialized reasons in receipts. A message alone never
// authorizes a floor transition; also check the room and saved switches.
#[derive(PartialEq, Eq)]
enum DeferredRoom {
    OptionalGuess,
    OptionalChest,
    Blocked,
}

fn classify(room: &Room, reason: &str, base: &Base, options: &Options) -> DeferredRoom {
    if room.status != 2 {
        return DeferredRoom::Blocked;
    }
    match Rules::bundled().and_then(|rules| rules.kind(room.event)) {
        Ok(3) if base.boss && options.bet == 0 && reason == GUESS_DISABLED => {
            DeferredRoom::OptionalGuess
        }
        Ok(4)
            if (reason == CHEST_DISABLED && !options.chests)
                || matches!(reason, KEY_MISSING | LEGACY_SHORTAGE) =>
        {
            DeferredRoom::OptionalChest
        }
        _ => DeferredRoom::Blocked,
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) enum Phase {
    SelectTeam,
    SelectHero,
    OpenRoom,
    DialogueDetail,
    DialogueChoice,
    QuestionDetail,
    QuestionAnswer,
    ShopBrowse,
    Fight,
    FreeEvent,
    ItemChest,
    Guess,
    Portal,
    RoundChest,
    MerchantBuy,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Progress {
    pub(crate) rooms: u16,
    pub(crate) floors: u8,
    pub(crate) fights: u16,
    pub(crate) events: u16,
    pub(crate) actions: u32,
    pub(crate) confirmed: Vec<String>,
    pub(crate) deferred: BTreeMap<String, String>,
    pub(crate) browsed: BTreeSet<(u8, u8)>,
    pub(crate) questions: BTreeSet<(u8, u8, u8, u32)>,
    pub(crate) max_question: Option<(u8, u8, u8)>,
    pub(crate) stop_after_loss: bool,
    // Old receipts used a mandatory shop browse. Keep their selection order
    // when verifying history, without carrying it into a new daily run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) skip_shop: bool,
}
impl Progress {
    pub(crate) fn initial() -> Self {
        Self {
            rooms: 0,
            floors: 0,
            fights: 0,
            events: 0,
            actions: 0,
            confirmed: vec![],
            deferred: BTreeMap::new(),
            browsed: BTreeSet::new(),
            questions: BTreeSet::new(),
            max_question: None,
            stop_after_loss: false,
            skip_shop: true,
        }
    }
    pub(crate) fn validate(&self, options: &Options) -> Result<()> {
        if self.rooms > options.max_rooms
            || self.actions as usize != self.confirmed.len()
            || self.actions > u32::from(options.max_rooms) * 24 + 256
            || self.confirmed.iter().collect::<BTreeSet<_>>().len() != self.confirmed.len()
            || self.fights > self.rooms
            || self.floors > 100
            || self.deferred.len() > 25500
            || self.browsed.len() > 25500
        {
            return Err(bad());
        }
        for raw in &self.confirmed {
            if uuid::Uuid::parse_str(raw)
                .map_or(true, |id| id.is_nil() || id.simple().to_string() != *raw)
            {
                return Err(bad());
            }
        }
        Ok(())
    }
    pub(crate) fn deferred(&self, base: &Base, room: &Room) -> bool {
        self.deferred
            .contains_key(&format!("{}:{}", base.floor, room.id))
    }
    pub(crate) fn defer(&mut self, base: &Base, room: &Room, reason: &str) -> Result<()> {
        if reason.is_empty()
            || reason.len() > 1024
            || self
                .deferred
                .insert(format!("{}:{}", base.floor, room.id), reason.into())
                .is_some()
        {
            return Err(bad());
        }
        Ok(())
    }
    pub(crate) fn blocked_portal(&self, base: &Base, rooms: &RoomList, options: &Options) -> bool {
        let prefix = format!("{}:", base.floor);
        self.deferred.iter().any(|(key, reason)| {
            let Some(id) = key.strip_prefix(&prefix) else {
                return false;
            };
            id.parse()
                .ok()
                .and_then(|id| rooms.find(id).ok())
                .is_none_or(|room| classify(room, reason, base, options) == DeferredRoom::Blocked)
        })
    }

    pub(super) fn optional_guess(&self, base: &Base, room: &Room, options: &Options) -> bool {
        self.deferred
            .get(&format!("{}:{}", base.floor, room.id))
            .is_some_and(|reason| {
                classify(room, reason, base, options) == DeferredRoom::OptionalGuess
            })
    }
    pub(crate) fn advance(
        &self,
        plan: &Plan,
        id: &str,
        room_completed: bool,
        fight_win: bool,
        loss: bool,
    ) -> Result<Self> {
        if uuid::Uuid::parse_str(id).map_or(true, |value| {
            value.is_nil() || value.simple().to_string() != id
        }) || self.confirmed.iter().any(|value| value == id)
        {
            return Err(bad());
        }
        let mut next = self.clone();
        next.confirmed.push(id.into());
        next.actions = next.actions.checked_add(1).ok_or_else(bad)?;
        if room_completed {
            next.rooms = next.rooms.checked_add(1).ok_or_else(bad)?;
            if plan.phase == Phase::Fight && fight_win {
                next.fights = next.fights.checked_add(1).ok_or_else(bad)?;
            } else {
                next.events = next.events.checked_add(1).ok_or_else(bad)?;
            }
        }
        if plan.phase == Phase::Portal {
            next.floors = next.floors.checked_add(1).ok_or_else(bad)?;
            let prefix = format!("{}:", plan.floor);
            next.deferred
                .retain(|key, reason| !key.starts_with(&prefix) || reason != GUESS_DISABLED);
        }
        if plan.phase == Phase::ShopBrowse {
            next.browsed.insert((plan.floor, plan.room));
        }
        if plan.phase == Phase::QuestionAnswer {
            let detail = plan.detail.as_ref().ok_or_else(bad)?;
            let max = uint(&detail.raw, "max")? as u8;
            let num = uint(&detail.raw, "num")? as u8;
            let bid = uint(&detail.raw, "bid")?;
            if bid == 0
                || !next.questions.insert((plan.floor, plan.room, num, bid))
                || next
                    .max_question
                    .is_some_and(|original| original != (plan.floor, plan.room, max))
            {
                return Err(bad());
            }
            next.max_question = if room_completed {
                None
            } else {
                Some((plan.floor, plan.room, max))
            };
        }
        if loss {
            next.stop_after_loss = true;
        }
        Ok(next)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    pub(crate) phase: Phase,
    pub(crate) start: u32,
    pub(crate) end: u32,
    pub(crate) floor: u8,
    pub(crate) room: u8,
    pub(crate) event: u32,
    pub(crate) body: Value,
    pub(crate) costs: BTreeMap<u32, u64>,
    pub(crate) awards: BTreeMap<u32, u64>,
    pub(crate) detail: Option<Detail>,
    pub(crate) progress: Progress,
}
impl Plan {
    pub(crate) fn values(&self) -> &Value {
        &self.body
    }
    pub(crate) fn command(&self) -> u16 {
        match self.phase {
            Phase::SelectTeam => 20605,
            Phase::SelectHero => 20610,
            Phase::OpenRoom => 20608,
            Phase::RoundChest => 20635,
            Phase::MerchantBuy => 20633,
            _ => 20620,
        }
    }
    pub(crate) fn result_push(&self, command: u16) -> bool {
        (self.phase == Phase::Guess && command == 20621)
            || (matches!((self.phase,command),(Phase::QuestionDetail,20623)|(Phase::DialogueDetail,20627))
                && self.costs.is_empty() && self.detail.is_none()
                && self.body == json!({"action":0,"room_id":self.room,"ext_list":[]}))
    }
    pub(crate) fn is_battle(&self) -> bool {
        self.phase == Phase::Fight
    }
    pub(crate) fn needs_detail(&self) -> Option<u16> {
        match self.phase {
            Phase::DialogueDetail => Some(20627),
            Phase::QuestionDetail | Phase::QuestionAnswer => Some(20623),
            Phase::ShopBrowse => Some(20631),
            Phase::DialogueChoice => Some(20628),
            Phase::Guess => Some(20621),
            Phase::ItemChest => Some(20630),
            Phase::FreeEvent
                if self.body["ext_list"]
                    .as_array()
                    .is_some_and(|rows| !rows.is_empty()) =>
            {
                Some(20630)
            }
            _ => None,
        }
    }
    pub(crate) fn costs_diamonds(&self) -> u64 {
        self.costs.get(&3).copied().unwrap_or(0)
    }
    pub(crate) fn category(&self) -> &'static str {
        if self.phase == Phase::MerchantBuy {
            "merchant"
        } else {
            "labyrinth"
        }
    }
    pub(crate) fn original_time(&self, now: i64) -> bool {
        now >= 0
            && i64::from(self.start) <= now
            && (self.end == 0 || now < i64::from(self.end))
            && (self.phase != Phase::MerchantBuy && self.costs.is_empty()
                || self.end == 0 && self.start == 0
                || self.end > 0 && now < i64::from(self.end) - 60)
    }
    fn base(base: &Base, progress: &Progress, phase: Phase) -> Self {
        Self {
            phase,
            start: base.start,
            end: base.end,
            floor: base.floor,
            room: 0,
            event: 0,
            body: json!({}),
            costs: BTreeMap::new(),
            awards: BTreeMap::new(),
            detail: None,
            progress: progress.clone(),
        }
    }
    pub(crate) fn claim(
        base: &Base,
        chests: &Chests,
        progress: &Progress,
        options: &Options,
    ) -> Result<Option<Self>> {
        if !options.writes() || !options.claim || progress.stop_after_loss {
            return Ok(None);
        }
        let Some(id) = chests.next() else {
            return Ok(None);
        };
        let mut plan = Self::base(base, progress, Phase::RoundChest);
        plan.body = json!({"id":id});
        plan.awards = Rules::bundled()?.chest(u32::from(id))?.1;
        Ok(Some(plan))
    }
    pub(crate) fn merchant(base: &Base, shop: &Shop, id: u32, progress: &Progress) -> Result<Self> {
        let target = shop.target(id)?;
        let mut plan = Self::base(base, progress, Phase::MerchantBuy);
        plan.body = json!({"id":id});
        let cost = u64::from(uint(target, "pay_val")?);
        if cost > 0 {
            plan.costs.insert(uint(target, "pay_type")?, cost);
        }
        plan.awards
            .insert(uint(target, "bid")?, u64::from(uint(target, "num")?));
        Ok(plan)
    }
}
pub(crate) fn selection(roster: &Value) -> Result<Value> {
    let mut ids = BTreeSet::new();
    let mut heroes = rows(roster, "partners")?.iter().collect::<Vec<_>>();
    for hero in &heroes {
        if uint(hero, "partner_id")? == 0
            || uint(hero, "bid")? == 0
            || !ids.insert(uint(hero, "partner_id")?)
        {
            return Err(bad());
        }
        for key in ["star", "lev", "power", "end_time"] {
            uint(hero, key)?;
        }
    }
    heroes.sort_by_key(|hero| {
        (
            std::cmp::Reverse(uint(hero, "star").unwrap()),
            std::cmp::Reverse(uint(hero, "power").unwrap()),
            std::cmp::Reverse(uint(hero, "lev").unwrap()),
            uint(hero, "partner_id").unwrap(),
        )
    });
    let mut species = BTreeSet::new();
    let mut chosen = Vec::new();
    for hero in heroes {
        if hero["end_time"] != 0 || !species.insert(uint(hero, "bid")?) {
            continue;
        }
        chosen.push(json!({"id":uint(hero,"partner_id")?}));
        if chosen.len() == 5 {
            break;
        }
    }
    if chosen.is_empty() {
        return Err("隕落迷宮没有可选择的非共鸣伙伴".into());
    }
    Ok(json!({"plist":chosen}))
}
pub(crate) enum Selection {
    Action(Plan),
    Deferred(u8, String),
    Finished,
}
pub(crate) fn choose(
    base: &Base,
    rooms: &RoomList,
    team: &Team,
    chests: &Chests,
    roster: &Value,
    options: &Options,
    progress: &Progress,
    detail: Option<&Detail>,
) -> Result<Selection> {
    progress.validate(options)?;
    if !options.writes() || progress.stop_after_loss {
        return Ok(Selection::Finished);
    }
    let claim_or_finish = || {
        Plan::claim(base, chests, progress, options)
            .map(|claim| claim.map_or(Selection::Finished, Selection::Action))
    };
    if !options.advance {
        return claim_or_finish();
    }
    let reset_empty = team.heroes.is_empty()
        && rooms.values.is_empty()
        && chests.kills == 0
        && chests.states.values().all(|status| *status == 0);
    let has_next_floor = base.next_floor()?;
    let final_clean = base.all
        && !has_next_floor
        && !rooms
            .values
            .iter()
            .any(|room| [1, 2].contains(&room.status));
    if final_clean && !reset_empty {
        return claim_or_finish();
    }
    if team.heroes.is_empty() {
        if !reset_empty {
            return Err("隕落迷宮无队伍但仍有原房间或领奖进度，未覆盖旧周期".into());
        }
        let mut plan = Plan::base(base, progress, Phase::SelectTeam);
        plan.body = selection(roster)?;
        return Ok(Selection::Action(plan));
    }
    if progress.rooms >= options.max_rooms {
        return claim_or_finish();
    }
    let room = rooms
        .values
        .iter()
        .filter(|room| {
            !progress.deferred(base, room)
                && !(progress.skip_shop && room.optional_shop())
                && !progress.browsed.contains(&(base.floor, room.id))
                && ([1, 2].contains(&room.status)
                    || room.status == 3 && room.portal() && has_next_floor)
        })
        .min_by_key(|room| (room.portal(), room.id));
    let Some(room) = room else { return claim_or_finish() };
    if room.portal() {
        if progress.blocked_portal(base, rooms, options) {
            return claim_or_finish();
        }
        // Old runs could already have claimed a chest before stopping here.
        if rooms
            .values
            .iter()
            .any(|r| progress.optional_guess(base, r, options))
        {
            if let Some(claim) = Plan::claim(base, chests, progress, options)? {
                return Ok(Selection::Action(claim));
            }
        }
    }
    plan_room(base, room, team, options, progress, detail)
}

fn plan_room(
    base: &Base,
    room: &Room,
    team: &Team,
    options: &Options,
    progress: &Progress,
    detail: Option<&Detail>,
) -> Result<Selection> {
    let mut plan = Plan::base(base, progress, Phase::OpenRoom);
    plan.room = room.id;
    plan.event = room.event;
    if room.status == 1 {
        plan.body = json!({"room_id":room.id});
        return Ok(Selection::Action(plan));
    }
    let rules = Rules::bundled()?;
    let kind = rules.kind(room.event)?;
    let mut action = 1;
    let mut ext = vec![];
    plan.phase = match kind {
        9 => {
            if room.status != 3 || !base.next_floor()? {
                return Ok(Selection::Finished);
            }
            Phase::Portal
        }
        3 | 4 if kind == 3 || !rows(rules.event(room.event)?, "cost")?.is_empty() => {
            if kind == 3 && options.bet == 0 {
                return Ok(Selection::Deferred(room.id, GUESS_DISABLED.into()));
            }
            if kind == 4 && !options.chests {
                return Ok(Selection::Deferred(room.id, CHEST_DISABLED.into()));
            }
            let (values, costs) = match rules.event_cost(room.event, options) {
                Ok(value) => value,
                Err(reason) if kind == 4 => return Ok(Selection::Deferred(room.id, reason)),
                Err(reason) => return Err(reason),
            };
            ext = values;
            plan.costs = costs;
            if kind == 3 {
                Phase::Guess
            } else {
                Phase::ItemChest
            }
        }
        6 | 13 => {
            if let Some(detail) = detail.filter(|detail| {
                detail.kind == DetailKind::Dialogue && detail.current(base, room).is_ok()
            }) {
                let Some(choice) = rules.npc_free(room.event, uint(&detail.raw, "id")?)? else {
                    return Ok(Selection::Deferred(
                        room.id,
                        "对话无免费选项，未消费".into(),
                    ));
                };
                ext.push(json!({"type":1,"val":choice}));
                plan.detail = Some(detail.clone());
                Phase::DialogueChoice
            } else {
                action = 0;
                Phase::DialogueDetail
            }
        }
        7 => {
            if !options.answer {
                return Ok(Selection::Deferred(room.id, "自动答题已关闭".into()));
            }
            if let Some(detail) = detail.filter(|detail| {
                detail.kind == DetailKind::Question && detail.current(base, room).is_ok()
            }) {
                let num = uint(&detail.raw, "num")? as u8;
                let bid = uint(&detail.raw, "bid")?;
                if bid == 0
                    || progress
                        .questions
                        .contains(&(base.floor, room.id, num, bid))
                    || progress.max_question.is_some_and(|original| {
                        original
                            != (
                                base.floor,
                                room.id,
                                uint(&detail.raw, "max").unwrap_or(0) as u8,
                            )
                    })
                {
                    return Err(bad());
                }
                ext.push(json!({"type":1,"val":rules.answer_choice(bid)?}));
                plan.detail = Some(detail.clone());
                Phase::QuestionAnswer
            } else {
                action = 0;
                Phase::QuestionDetail
            }
        }
        14 => {
            action = 0;
            Phase::ShopBrowse
        }
        2 | 5 | 17 | 18 | 19 => {
            let Some(hero) = team.fighter()? else {
                return Ok(Selection::Deferred(
                    room.id,
                    "本轮伙伴全部阵亡，未重置或购买药剂".into(),
                ));
            };
            if hero != team.current {
                plan.phase = Phase::SelectHero;
                plan.body = json!({"id":hero});
                return Ok(Selection::Action(plan));
            }
            Phase::Fight
        }
        1 | 10 | 20 | 4 | 12 => {
            if kind != 12 && !rows(rules.event(room.event)?, "cost")?.is_empty() {
                return Err("隕落迷宮事件有未授权消耗".into());
            }
            if [4, 12].contains(&kind) {
                ext.push(json!({"type":1,"val":0}));
            }
            plan.awards = reward_pairs(&rules.event(room.event)?["items"])?;
            Phase::FreeEvent
        }
        _ => {
            return Ok(Selection::Deferred(
                room.id,
                "事件需手动处理，未猜测或重发".into(),
            ))
        }
    };
    plan.body = json!({"room_id":room.id,"action":action,"ext_list":ext});
    Ok(Selection::Action(plan))
}
