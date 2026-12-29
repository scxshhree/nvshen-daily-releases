//! One retained Session, fixed native contracts and read-only targets.
use super::*;
use crate::{
    codec::Codec,
    transport::{Effect, Packet, RequestSpec, Session},
};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
pub(crate) fn codec() -> Result<Codec> {
    let native = Codec::new(&rules()["protocols"].to_string()).map_err(|_| bad())?;
    let bundled = Codec::bundled().map_err(|_| bad())?;
    if rules()["schema"] != 1 || native.schema.send.len() != 10 || native.schema.recv.len() != 10 {
        return Err("公开原生配置不完整".into());
    }
    for command in [10315, 11061, 31626, 13314, 13300, 24309, 20201, 25601] {
        let key = command.to_string();
        if native.schema.send.get(&key) != bundled.schema.send.get(&key)
            || native.schema.recv.get(&key) != bundled.schema.recv.get(&key)
        {
            return Err("公开资料原生协议与当前客户端冲突".into());
        }
    }
    if native.schema.send.get("12900") != bundled.schema.send.get("12900") {
        return Err("公开排行榜请求协议冲突".into());
    }
    Ok(native)
}
pub(crate) struct Port<'a> {
    pub session: &'a Session,
    pub current: &'a Current,
    pub check: &'a (dyn Fn() -> Result<()> + Send + Sync),
    pub cancel: CancellationToken,
    name: &'a str,
    codec: Codec,
}
impl<'a> Port<'a> {
    pub(crate) fn new(
        session: &'a Session,
        current: &'a Current,
        check: &'a (dyn Fn() -> Result<()> + Send + Sync),
        cancel: CancellationToken,
        name: &'a str,
    ) -> Result<Self> {
        let value = Self {
            session,
            current,
            check,
            cancel,
            name,
            codec: codec()?,
        };
        (value.check)()?;
        Ok(value)
    }
    fn current(&self) -> Result<()> {
        if self.cancel.is_cancelled() || !self.session.is_connected() {
            return Err("公开查询原连接已结束".into());
        }
        (self.check)()
    }
    pub(crate) async fn identity(&self) -> Result<()> {
        self.current()?;
        let packet = self.session.latest_role().await.ok_or_else(bad)?;
        let codec = Codec::bundled().map_err(|_| bad())?;
        let decoded = codec.decode(10301, &packet.body).map_err(|_| bad())?;
        if packet.command != 10301
            || !packet.tail.is_empty()
            || !decoded.tail.is_empty()
            || packet.data.as_ref() != Some(&decoded.data)
            || n(&decoded.data, "rid")? != self.current.rid
            || text(&decoded.data, "srv_id")? != self.current.server_id
            || text(&decoded.data, "name")? != self.name
        {
            return Err("当前查询所属角色已变化，未采用其它角色回包".into());
        }
        Ok(())
    }
    fn decode(&self, packet: &Packet, command: u16) -> Result<Value> {
        if packet.command != command {
            return Err(bad());
        }
        let decoded = self
            .codec
            .decode(command, &packet.body)
            .map_err(|_| bad())?;
        if !decoded.tail.is_empty() {
            return Err("公开原生回包含未解释尾部，未使用部分数据".into());
        }
        // Original native profile_cfg explicitly owns 12900's corrected layout and
        // the additional current-role31500. The actor retains their exact raw body;
        // its older generic projection is not used as this window's source.
        if !matches!(command, 12900 | 31500)
            && (!packet.tail.is_empty() || packet.data.as_ref() != Some(&decoded.data))
        {
            return Err(bad());
        }
        Ok(decoded.data)
    }
    async fn read(&self, command: u16, body: Value) -> Result<Value> {
        if !matches!(
            command,
            10315 | 11061 | 31626 | 31500 | 13314 | 13300 | 24309 | 20201 | 25601 | 12900
        ) {
            return Err(bad());
        }
        if command == 31500 && body != json!({}) {
            return Err(bad());
        }
        self.identity().await?;
        let cached = self.session.cached().await;
        let floor = cached.last().map_or(0, |packet| packet.sequence);
        let packet = self
            .session
            .request(
                &self.codec,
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
            .map_err(|e| e.to_string())?;
        let first = self.decode(&packet, command)?;
        let start = tokio::time::Instant::now();
        let mut changed = start;
        let mut through = packet.sequence;
        loop {
            tokio::select! {biased;_=self.cancel.cancelled()=>return Err("公开查询已停止".into()),_=tokio::time::sleep(Duration::from_millis(30))=>{}}
            if !self.session.is_connected() {
                return Err("公开查询原连接已结束".into());
            }
            let all = self.session.cached().await;
            if all
                .first()
                .is_some_and(|p| p.sequence > floor.saturating_add(1))
            {
                return Err("公开查询读取窗口不完整".into());
            }
            let newest = all
                .iter()
                .filter(|p| p.sequence > floor && (p.command == command || p.command == 10301))
                .map(|p| p.sequence)
                .max()
                .unwrap_or(through);
            if newest != through {
                through = newest;
                changed = tokio::time::Instant::now();
            }
            for p in all
                .iter()
                .filter(|p| p.sequence > floor && p.command == command)
            {
                if self.decode(p, command)? != first {
                    return Err("同次公开查询收到不一致目标回包".into());
                }
            }
            if changed.elapsed() >= Duration::from_millis(250) {
                break;
            }
            if start.elapsed() >= Duration::from_secs(6) {
                return Err("公开查询分包未稳定".into());
            }
        }
        self.identity().await?;
        Ok(first)
    }
    async fn public(&self, target: &Target) -> Result<(Value, Vec<Partner>)> {
        target.validate()?;
        let value = self
            .read(10315, json!({"rid":target.rid,"srv_id":target.server}))
            .await?;
        if n(&value, "rid")? != target.rid
            || text(&value, "srv_id")? != target.server
            || text(&value, "name")?.is_empty()
        {
            return Err("未找到与RID及区服匹配的公开玩家".into());
        }
        let partners = partners(&value)?;
        Ok((value, partners))
    }
    pub(crate) async fn profile(&self, target: &Target) -> Result<Profile> {
        let (raw, partners) = self.public(target).await?;
        let mut totems = None;
        let mut totem_level = None;
        let mut totem_status = "公开资料未提供对方图腾信息".to_owned();
        if target.rid == self.current.rid && target.server == self.current.server_id {
            match self.read(31500, json!({})).await {
                Ok(value) => {
                    totems = Some(parse_totems(&value)?);
                    totem_level = Some(n(&value, "level")?);
                    totem_status = "当前角色图腾".into();
                }
                Err(_) => {
                    self.identity().await?;
                    totem_status = "当前角色图腾资料未返回".into();
                }
            }
        }
        let detail = match partners.first() {
            Some(hero) => Some(self.detail(target, hero).await?),
            None => None,
        };
        Ok(Profile {
            current: self.current.clone(),
            target: target.clone(),
            name: text(&raw, "name")?.into(),
            guild: text(&raw, "gname")?.into(),
            level: u16::try_from(n(&raw, "lev")?).map_err(|_| bad())?,
            power: decimal(raw.get("power").ok_or_else(bad)?)?,
            vip: if n(&raw, "is_show_vip")? == 1 {
                Some(n(&raw, "vip_lev")?)
            } else {
                None
            },
            partners,
            detail,
            totems,
            totem_level,
            totem_status,
        })
    }
    pub(crate) async fn partner(&self, target: &Target, id: u32) -> Result<Detail> {
        if id == 0 {
            return Err(bad());
        }
        let (_, partners) = self.public(target).await?;
        let partner = partners
            .iter()
            .find(|p| p.id == id)
            .ok_or("只能查询目标玩家公开展示的伙伴")?;
        self.detail(target, partner).await
    }
    async fn detail(&self, target: &Target, partner: &Partner) -> Result<Detail> {
        let hero = self
            .read(
                11061,
                json!({"r_rid":target.rid,"r_srvid":target.server,"partner_id":partner.id}),
            )
            .await?;
        if n(&hero, "r_rid")? != target.rid
            || text(&hero, "r_srvid")? != target.server
            || n(&hero, "partner_id")? != partner.id
            || n(&hero, "bid")? != partner.bid
        {
            return Err("伙伴详情RID、区服、实例或种类身份不符".into());
        }
        let attributes = attributes(&hero)?;
        let mut stars = None;
        let mut star_error = String::new();
        let result = self
            .read(
                31626,
                json!({"rid":target.rid,"srv_id":target.server,"partner_id":partner.id}),
            )
            .await;
        match result {
            Ok(value)
                if n(&value, "rid")? == target.rid
                    && text(&value, "srv_id")? == target.server
                    && n(&value, "partner_id")? == partner.id =>
            {
                let mut rows = Vec::new();
                for (key, extended) in [("fishing_list", false), ("fishing_ext_list", true)] {
                    for star in list(&value, key)? {
                        rows.push(Star {
                            slot: u8::try_from(n(star, "slot_id")?).map_err(|_| bad())?,
                            fish: u8::try_from(n(star, "fish_id")?).map_err(|_| bad())?,
                            name: star_name(u8::try_from(n(star, "fish_id")?).map_err(|_| bad())?),
                            star: u8::try_from(n(star, "star")?).map_err(|_| bad())?,
                            extended,
                        });
                    }
                }
                stars = Some(rows);
            }
            _ => {
                self.identity().await?;
                star_error = "此伙伴星神资料未返回或身份不符".into();
            }
        }
        Ok(Detail {
            target: target.clone(),
            partner_id: partner.id,
            bid: partner.bid,
            level: u16::try_from(n(&hero, "lev")?).map_err(|_| bad())?,
            star: u8::try_from(n(&hero, "star")?).map_err(|_| bad())?,
            power: decimal(hero.get("power").ok_or_else(bad)?)?,
            attributes,
            equipment: equipment(&hero)?,
            stars,
            star_error,
        })
    }
    pub(crate) async fn search(&self, query: &SearchQuery) -> Result<Search> {
        query.validate()?;
        let name = query.nickname.trim();
        let raw = self.read(13314, json!({"name":name})).await?;
        let initial = list(&raw, "role_list")?;
        let mut sources = vec![SourceStatus {
            name: "昵称搜索".into(),
            ok: true,
            returned: initial.len(),
            error: None,
        }];
        let mut found = BTreeMap::<Target, Candidate>::new();
        let mut seen = BTreeSet::new();
        for row in initial {
            let target = Target {
                rid: n(row, "rid")?,
                server: text(row, "srv_id")?.into(),
            };
            target.validate()?;
            if !seen.insert(target.clone()) {
                return Err("昵称搜索返回重复RID及区服".into());
            }
            if match_name(name, text(row, "name")?, query.fuzzy)? {
                add(&mut found, row, "昵称搜索", false)?;
            }
        }
        for (command, field, label) in [
            (13300, "friend_list", "好友列表"),
            (20201, "f_list", "竞技场对手"),
            (25601, "f_list", "跨服竞技对手"),
            (24309, "rank_list", "跨服天梯榜"),
        ] {
            let result = async {
                let value = self.read(command, json!({})).await?;
                let rows = list(&value, field)?;
                let mut candidates = Vec::new();
                for row in rows {
                    if n(row, "rid")? != 0
                        && !text(row, "srv_id")?.is_empty()
                        && match_name(name, text(row, "name")?, query.fuzzy)?
                    {
                        candidates.push(row.clone());
                    }
                }
                Ok::<_, String>((rows.len(), candidates))
            }
            .await;
            match result {
                Ok((returned, rows)) => {
                    for row in &rows {
                        add(&mut found, row, label, false)?;
                    }
                    sources.push(SourceStatus {
                        name: label.into(),
                        ok: true,
                        returned,
                        error: None,
                    });
                }
                Err(reason) => {
                    self.identity().await?;
                    sources.push(SourceStatus {
                        name: label.into(),
                        ok: false,
                        returned: 0,
                        error: Some(reason),
                    });
                }
            }
        }
        for (cluster, label) in [(0, "本服战力榜"), (1, "跨服战力榜")] {
            let request = json!({"type":rules()["powerRank"]["type"],"start":rules()["powerRank"]["start"],"num":rules()["powerRank"]["num"],"is_cluster":cluster});
            let result = async {
                let value = self.read(12900, request.clone()).await?;
                for key in ["type", "start", "is_cluster"] {
                    if value[key] != request[key] {
                        return Err("公开战力榜类型或分页身份不符".into());
                    }
                }
                let rows = list(&value, "rank_list")?;
                let mut candidates = Vec::new();
                for row in rows {
                    if n(row, "rid")? == 0 || text(row, "srv_id")?.is_empty() {
                        continue;
                    }
                    decimal(row.get("val1").ok_or_else(bad)?)?;
                    if match_name(name, text(row, "name")?, query.fuzzy)? {
                        candidates.push(row.clone());
                    }
                }
                Ok::<_, String>((rows.len(), candidates))
            }
            .await;
            match result {
                Ok((returned, rows)) => {
                    for row in &rows {
                        add(&mut found, row, label, true)?;
                    }
                    sources.push(SourceStatus {
                        name: label.into(),
                        ok: true,
                        returned,
                        error: None,
                    });
                }
                Err(reason) => {
                    self.identity().await?;
                    sources.push(SourceStatus {
                        name: label.into(),
                        ok: false,
                        returned: 0,
                        error: Some(reason),
                    });
                }
            }
        }
        let returned_count = found.len();
        let mut candidates = found
            .into_values()
            .filter(|r| {
                query
                    .server_filter
                    .as_ref()
                    .is_none_or(|s| s == &r.target.server)
            })
            .collect::<Vec<_>>();
        candidates.sort_by_key(|c| {
            (
                c.name != name,
                std::cmp::Reverse(c.level),
                c.target.server.clone(),
                c.target.rid,
            )
        });
        self.identity().await?;
        Ok(Search {
            current: self.current.clone(),
            nickname: name.into(),
            fuzzy: query.fuzzy,
            server_filter: query.server_filter.clone(),
            native_returned_count: initial.len(),
            returned_count,
            filtered_out: returned_count - candidates.len(),
            candidates,
            sources,
        })
    }
}
fn add(
    found: &mut BTreeMap<Target, Candidate>,
    row: &Value,
    source: &str,
    ranking: bool,
) -> Result<()> {
    let target = Target {
        rid: n(row, "rid")?,
        server: text(row, "srv_id")?.into(),
    };
    target.validate()?;
    let name = text(row, "name")?;
    if name.is_empty() {
        return Err(bad());
    }
    let power = decimal(
        row.get(if ranking { "val1" } else { "power" })
            .ok_or_else(bad)?,
    )?;
    let level = u16::try_from(n(row, "lev")?).map_err(|_| bad())?;
    let candidate = found.entry(target.clone()).or_insert_with(|| Candidate {
        target,
        name: name.into(),
        level,
        power,
        sources: vec![],
    });
    if !candidate.sources.iter().any(|s| s == source) {
        candidate.sources.push(source.into());
    }
    Ok(())
}
fn equipment(hero: &Value) -> Result<Vec<Equipment>> {
    let mut rows = Vec::new();
    for (key, label, poskey) in [
        ("eqms", "装备", Some("type")),
        ("artifacts", "神器", Some("artifact_pos")),
        ("holy_eqm", "神装", None),
    ] {
        for row in list(hero, key)? {
            let id = n(row, "id")?;
            let bid = n(row, "base_id")?;
            rows.push(Equipment {
                category: label.into(),
                position: poskey.map(|key| n(row, key)).transpose()?,
                id,
                bid,
                name: crate::inventory::item_name(bid),
            });
        }
    }
    Ok(rows)
}
fn parse_totems(value: &Value) -> Result<Vec<Totem>> {
    let mut positions = BTreeMap::new();
    for row in list(value, "army_deployment_list")? {
        let id = n(row, "army_id")?;
        let pos = n(row, "pos")?;
        if positions.insert(id, pos).is_some() {
            return Err(bad());
        }
    }
    let mut seen = BTreeSet::new();
    let mut rows = Vec::new();
    for row in list(value, "army_list")? {
        let id = n(row, "army_id")?;
        if id == 0 || !seen.insert(id) {
            return Err(bad());
        }
        rows.push(Totem {
            id,
            name: rules()["totems"][id.to_string()]["name"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("图腾{id}")),
            star: n(row, "star")?,
            position: positions.get(&id).copied(),
        });
    }
    Ok(rows)
}
