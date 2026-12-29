//! Typed formation editor over one original saved account/session.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
pub(crate) mod admission;
pub(crate) mod native;
pub(crate) mod receipts;
#[cfg(test)]
mod tests;
pub type Result<T> = std::result::Result<T, String>;
pub(crate) fn bad() -> String {
    "阵容回包、队伍身份或当前保存来源未确认".into()
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    #[serde(rename = "arena")]
    Arena,
    #[serde(rename = "guildboss")]
    Guildboss,
    #[serde(rename = "startower")]
    Startower,
    #[serde(rename = "heaven")]
    Heaven,
    #[serde(rename = "heavenboss")]
    Heavenboss,
    #[serde(rename = "planes")]
    Planes,
    #[serde(rename = "labyrinth")]
    Labyrinth,
    #[serde(rename = "endless")]
    Endless,
    #[serde(rename = "drama")]
    Drama,
    #[serde(rename = "champion")]
    Champion,
    #[serde(rename = "godbattle")]
    Godbattle,
    #[serde(rename = "ladder")]
    Ladder,
    #[serde(rename = "expedit")]
    Expedit,
    #[serde(rename = "element_water")]
    ElementWater,
    #[serde(rename = "element_fire")]
    ElementFire,
    #[serde(rename = "element_wind")]
    ElementWind,
    #[serde(rename = "element_light")]
    ElementLight,
    #[serde(rename = "element_dark")]
    ElementDark,
    #[serde(rename = "sandybeach")]
    Sandybeach,
    #[serde(rename = "crossarena")]
    Crossarena,
    #[serde(rename = "crossarenadef")]
    Crossarenadef,
    #[serde(rename = "limitexercise")]
    Limitexercise,
    #[serde(rename = "personal")]
    Personal,
    #[serde(rename = "adventuremine")]
    Adventuremine,
    #[serde(rename = "termbegins")]
    Termbegins,
    #[serde(rename = "termbeginsboss")]
    Termbeginsboss,
    #[serde(rename = "guildsecret")]
    Guildsecret,
    #[serde(rename = "arenateam")]
    Arenateam,
    #[serde(rename = "monopoly_evt")]
    MonopolyEvt,
    #[serde(rename = "monopoly_boss")]
    MonopolyBoss,
    #[serde(rename = "yearmonster")]
    Yearmonster,
    #[serde(rename = "whiteday")]
    Whiteday,
    #[serde(rename = "endless_water")]
    EndlessWater,
    #[serde(rename = "endless_fire")]
    EndlessFire,
    #[serde(rename = "endless_wind")]
    EndlessWind,
    #[serde(rename = "endless_lightdark")]
    EndlessLightdark,
    #[serde(rename = "arenamany")]
    Arenamany,
    #[serde(rename = "practisetower")]
    Practisetower,
    #[serde(rename = "adventureact")]
    Adventureact,
    #[serde(rename = "elitematch")]
    Elitematch,
    #[serde(rename = "planesold")]
    Planesold,
    #[serde(rename = "peakchampiondef")]
    Peakchampiondef,
    #[serde(rename = "minerdef")]
    Minerdef,
    #[serde(rename = "heavenboss_c")]
    HeavenbossC,
    #[serde(rename = "heaven_c")]
    HeavenC,
    #[serde(rename = "eliteking")]
    Eliteking,
}
impl Mode {
    pub fn key(self) -> &'static str {
        match self {
            Self::Arena => "arena",
            Self::Guildboss => "guildboss",
            Self::Startower => "startower",
            Self::Heaven => "heaven",
            Self::Heavenboss => "heavenboss",
            Self::Planes => "planes",
            Self::Labyrinth => "labyrinth",
            Self::Endless => "endless",
            Self::Drama => "drama",
            Self::Champion => "champion",
            Self::Godbattle => "godbattle",
            Self::Ladder => "ladder",
            Self::Expedit => "expedit",
            Self::ElementWater => "element_water",
            Self::ElementFire => "element_fire",
            Self::ElementWind => "element_wind",
            Self::ElementLight => "element_light",
            Self::ElementDark => "element_dark",
            Self::Sandybeach => "sandybeach",
            Self::Crossarena => "crossarena",
            Self::Crossarenadef => "crossarenadef",
            Self::Limitexercise => "limitexercise",
            Self::Personal => "personal",
            Self::Adventuremine => "adventuremine",
            Self::Termbegins => "termbegins",
            Self::Termbeginsboss => "termbeginsboss",
            Self::Guildsecret => "guildsecret",
            Self::Arenateam => "arenateam",
            Self::MonopolyEvt => "monopoly_evt",
            Self::MonopolyBoss => "monopoly_boss",
            Self::Yearmonster => "yearmonster",
            Self::Whiteday => "whiteday",
            Self::EndlessWater => "endless_water",
            Self::EndlessFire => "endless_fire",
            Self::EndlessWind => "endless_wind",
            Self::EndlessLightdark => "endless_lightdark",
            Self::Arenamany => "arenamany",
            Self::Practisetower => "practisetower",
            Self::Adventureact => "adventureact",
            Self::Elitematch => "elitematch",
            Self::Planesold => "planesold",
            Self::Peakchampiondef => "peakchampiondef",
            Self::Minerdef => "minerdef",
            Self::HeavenbossC => "heavenboss_c",
            Self::HeavenC => "heaven_c",
            Self::Eliteking => "eliteking",
        }
    }
    pub(crate) fn spec(self) -> Value {
        rules()["modes"][self.key()].clone()
    }
    pub fn editable(self) -> bool {
        self.spec()["kind"] != "adventure"
    }
    pub(crate) fn flagged(self) -> bool {
        self.spec()["kind"] == "planes"
    }
    pub(crate) fn query(self) -> (u16, Value) {
        let s = self.spec();
        match s["kind"].as_str().unwrap() {
            "common" => (11211, json!({"type":s["type"]})),
            "heaven" => (25210, json!({"type":s["htype"]})),
            "planes" => (28612, json!({})),
            _ => (20604, json!({})),
        }
    }
    pub(crate) fn command(self) -> Result<u16> {
        match self.spec()["kind"].as_str() {
            Some("common") => Ok(11212),
            Some("heaven") => Ok(25211),
            Some("planes") => Ok(28611),
            _ => Err("隕落迷宮设置队伍会开启冒险，请在隕落迷宮入口操作".into()),
        }
    }
}
pub(crate) fn rules() -> &'static Value {
    static RULES: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    RULES.get_or_init(|| {
        serde_json::from_str(include_str!("formation/rules.json")).expect("formation rules")
    })
}
pub(crate) fn n(v: &Value, key: &str) -> Result<u32> {
    v.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(bad)
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Position {
    pub pos: u8,
    pub id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<u8>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Team {
    pub order: u8,
    pub formation: u8,
    pub hallows: u32,
    pub positions: Vec<Position>,
}
impl Team {
    pub(crate) fn validate(&self, mode: Mode) -> Result<()> {
        let max = mode.spec()["htype"].as_u64().unwrap_or(1);
        if self.order == 0 || u64::from(self.order) > max || self.positions.len() > 6 {
            return Err(bad());
        }
        let form = forms().into_iter().find(|f| f.id == self.formation);
        if self.formation != 0 && form.is_none()
            || self.formation == 0 && !self.positions.is_empty()
        {
            return Err(bad());
        }
        let mut positions = BTreeSet::new();
        let mut heroes = BTreeSet::new();
        for p in &self.positions {
            if p.id == 0
                || !positions.insert(p.pos)
                || !heroes.insert((p.flag.unwrap_or(0), p.id))
                || form.as_ref().is_none_or(|f| !f.positions.contains(&p.pos))
                || if mode.flagged() {
                    p.flag.is_none_or(|f| f > 1)
                } else {
                    p.flag.is_some()
                }
            {
                return Err(bad());
            }
        }
        if self.positions.windows(2).any(|p| p[0].pos >= p[1].pos) {
            return Err(bad());
        }
        Ok(())
    }
    pub(crate) fn wire(&self, mode: Mode) -> Value {
        json!({"order":self.order,"formation_type":self.formation,"hallows_id":self.hallows,"pos_info":self.positions.iter().map(|p|if mode.flagged(){json!({"pos":p.pos,"id":p.id,"flag":p.flag})}else{json!({"pos":p.pos,"id":p.id})}).collect::<Vec<_>>()})
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Party {
    pub id: u32,
    pub bid: u32,
    pub hp: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct State {
    pub mode: Mode,
    pub teams: Vec<Team>,
    pub party: Vec<Party>,
    pub round: u32,
    pub combat: u32,
}
impl State {
    pub(crate) fn parse(mode: Mode, v: &Value) -> Result<Self> {
        let spec = mode.spec();
        let mut teams = Vec::new();
        let mut party = Vec::new();
        let mut round = 0;
        let mut combat = 0;
        let team = |v: &Value, order: u8| -> Result<Team> {
            let mut positions = Vec::new();
            for p in v["pos_info"].as_array().ok_or_else(bad)? {
                positions.push(Position {
                    pos: u8::try_from(n(p, "pos")?).map_err(|_| bad())?,
                    id: n(p, "id")?,
                    flag: if mode.flagged() {
                        Some(u8::try_from(n(p, "flag")?).map_err(|_| bad())?)
                    } else {
                        None
                    },
                });
            }
            positions.sort_by_key(|p| p.pos);
            let t = Team {
                order,
                formation: u8::try_from(n(v, "formation_type")?).map_err(|_| bad())?,
                hallows: n(v, "hallows_id")?,
                positions,
            };
            t.validate(mode)?;
            Ok(t)
        };
        match spec["kind"].as_str() {
            Some("common") => {
                if v["type"] != spec["type"] {
                    return Err(bad());
                }
                teams.push(team(v, 1)?);
            }
            Some("heaven") => {
                if v["type"] != spec["htype"] {
                    return Err(bad());
                }
                for t in v["formations"].as_array().ok_or_else(bad)? {
                    teams.push(team(t, u8::try_from(n(t, "order")?).map_err(|_| bad())?)?);
                }
                teams.sort_by_key(|t| t.order);
                if teams.windows(2).any(|t| t[0].order == t[1].order)
                    || teams.len() > spec["htype"].as_u64().unwrap() as usize
                {
                    return Err(bad());
                }
            }
            Some("planes") => teams.push(team(v, 1)?),
            Some("adventure") => {
                round = n(v, "id")?;
                combat = n(v, "combat_num")?;
                let mut ids = BTreeSet::new();
                for hero in v["partners"].as_array().ok_or_else(bad)? {
                    let p = Party {
                        id: n(hero, "partner_id")?,
                        bid: n(hero, "bid")?,
                        hp: n(hero, "now_hp")?,
                    };
                    if p.id == 0 || p.bid == 0 || !ids.insert(p.id) {
                        return Err(bad());
                    }
                    party.push(p);
                }
            }
            _ => return Err(bad()),
        }
        Ok(Self {
            mode,
            teams,
            party,
            round,
            combat,
        })
    }
    pub(crate) fn target(&self, teams: &[Team]) -> Result<Self> {
        if !self.mode.editable() {
            return Err("隕落迷宮设置队伍会开启冒险，请在隕落迷宮入口操作".into());
        }
        if teams.len() != self.teams.len() || teams.is_empty() {
            return Err(bad());
        }
        let mut heroes = BTreeSet::new();
        for (old, new) in self.teams.iter().zip(teams) {
            new.validate(self.mode)?;
            if old.order != new.order || new.positions.is_empty() || new.formation == 0 {
                return Err(bad());
            }
            for p in &new.positions {
                if !heroes.insert((p.flag.unwrap_or(0), p.id)) {
                    return Err("同一伙伴不能出现在多支队伍".into());
                }
            }
        }
        Ok(Self {
            teams: teams.to_vec(),
            ..self.clone()
        })
    }
    pub(crate) fn body(&self) -> Result<Value> {
        self.mode.command()?;
        let spec = self.mode.spec();
        let rows = self
            .teams
            .iter()
            .map(|t| t.wire(self.mode))
            .collect::<Vec<_>>();
        if spec["kind"] == "heaven" {
            Ok(json!({"type":spec["htype"],"formations":rows}))
        } else {
            let mut v = rows.first().cloned().ok_or_else(bad)?;
            v.as_object_mut().ok_or_else(bad)?.remove("order");
            if spec["kind"] == "common" {
                v["type"] = spec["type"].clone();
            }
            Ok(v)
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Hero {
    pub id: u32,
    pub flag: u8,
    pub bid: u32,
    pub level: u16,
    pub star: u8,
    pub power: u32,
    pub name: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Form {
    pub id: u8,
    pub name: String,
    pub level: u16,
    pub positions: Vec<u8>,
}
pub fn forms() -> Vec<Form> {
    serde_json::from_value(rules()["forms"].clone()).expect("forms")
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Hallow {
    pub id: u32,
    pub step: u32,
    pub name: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Input {
    pub generation: u64,
    pub rid: u32,
    pub server_id: String,
    pub revision: Option<String>,
    pub mode: Mode,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Apply {
    pub input: Input,
    pub base: State,
    pub target: Vec<Team>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Editor {
    pub generation: u64,
    pub role: crate::login::gateway::Role,
    pub revision: Option<String>,
    pub state: State,
    pub heroes: Vec<Hero>,
    pub hallows: Vec<Hallow>,
    pub forms: Vec<Form>,
    pub level: u16,
    pub receipts: Vec<receipts::Record>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HallowRefresh {
    pub input: Input,
    pub hallows: Vec<Hallow>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    pub state: State,
    pub changed: bool,
    pub receipt: Option<String>,
    pub detail: String,
}
pub(crate) fn validate_owned(
    base: &State,
    target: &State,
    heroes: &[Hero],
    hallows: &[Hallow],
    level: u16,
) -> Result<()> {
    let owned = heroes
        .iter()
        .map(|h| ((h.flag, h.id), h))
        .collect::<BTreeMap<_, _>>();
    for (old, team) in base.teams.iter().zip(&target.teams) {
        let form = forms()
            .into_iter()
            .find(|f| f.id == team.formation)
            .ok_or_else(bad)?;
        if old.formation != team.formation && form.level > level {
            return Err("当前等级未解锁所选阵法".into());
        }
        if old.hallows != team.hallows
            && team.hallows != 0
            && !hallows.iter().any(|h| h.id == team.hallows)
        {
            return Err("所选星舰未激活".into());
        }
        let mut bids = BTreeSet::new();
        for p in &team.positions {
            let hero = owned
                .get(&(p.flag.unwrap_or(0), p.id))
                .ok_or("伙伴不属于本玩法当前可用列表")?;
            if !bids.insert(hero.bid) {
                return Err("同一队伍不能使用重复伙伴种类".into());
            }
        }
    }
    Ok(())
}
