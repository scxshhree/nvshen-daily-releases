"""Homepage formation reads, pinned previews and independently confirmed saves."""

from copy import deepcopy
from functools import lru_cache
from pathlib import Path
import re

import formation_data as FD
from task_registry import TaskResult


def _object(value):
    if (not isinstance(value, dict)
            or any(not isinstance(key, str) or key.startswith("_") for key in value)):
        raise ValueError("阵容回包缺失或不完整")
    return value


def _integer(value, low=0, high=0xffffffff):
    if type(value) is not int or not low <= value <= high:
        raise ValueError("阵容数值缺失或无效")
    return value


def mode_spec(mode):
    from probe_formation import MODES
    if not isinstance(mode, str) or mode not in MODES:
        raise ValueError("玩法未确认，未查询或保存阵容")
    return dict(MODES[mode])


def _team(value, order=1, flags=False):
    value = _object(value)
    ft = _integer(value.get("formation_type"), 0, 255)
    hallows = _integer(value.get("hallows_id"))
    positions = value.get("pos_info")
    if not isinstance(positions, list):
        raise ValueError("阵位列表未确认")
    formation = FD.by_type(ft)
    if ft and not formation:
        raise ValueError("阵法不在当前客户端配置中，未猜测替代阵法")
    if not formation and positions:
        raise ValueError("有出战伙伴但没有有效阵法")
    allowed = {row["order"] for row in formation["pos_list"]} if formation else set()
    seen, partners, rows = set(), set(), []
    for position in positions:
        position = _object(position)
        pos = _integer(position.get("pos"), 1, 6)
        pid = _integer(position.get("id"), 1)
        flag = _integer(position.get("flag"), 0, 1) if flags else 0
        if pos not in allowed or pos in seen or (flag, pid) in partners:
            raise ValueError("阵位越界或伙伴重复，未使用部分阵容")
        seen.add(pos)
        partners.add((flag, pid))
        row = {"pos": pos, "id": pid}
        if flags:
            row["flag"] = flag
        rows.append(row)
    return {"order": order, "formation_type": ft, "hallows_id": hallows,
            "pos_info": sorted(rows, key=lambda row: row["pos"])}


def query(reader, mode):
    spec = mode_spec(mode)
    kind = spec["kind"]
    if kind == "common":
        data = _object(reader.send(11211, {"type": spec["type"]}, secs=6))
        if _integer(data.get("type"), 0, 255) != spec["type"]:
            raise ValueError("回包不属于当前玩法，未显示其它阵容")
        teams = [_team(data)]
    elif kind == "heaven":
        data = _object(reader.send(25210, {"type": spec["htype"]}, secs=6))
        if (_integer(data.get("type"), 1, 2) != spec["htype"]
                or not isinstance(data.get("formations"), list)):
            raise ValueError("天界副本阵容类型或队伍列表未确认")
        teams, seen = [], set()
        for row in data["formations"]:
            row = _object(row)
            order = _integer(row.get("order"), 1, spec["htype"])
            if order in seen:
                raise ValueError("天界副本队伍重复")
            seen.add(order)
            teams.append(_team(row, order))
        teams.sort(key=lambda row: row["order"])
    elif kind == "planes":
        data = _object(reader.send(28612, secs=6))
        teams = [_team(data, flags=True)]
    elif kind == "adventure":
        data = _object(reader.send(20604, secs=6))
        _integer(data.get("id"))
        _integer(data.get("combat_num"))
        if not isinstance(data.get("partners"), list):
            raise ValueError("隕落迷宮出战列表未确认")
        seen = set()
        for row in data["partners"]:
            row = _object(row)
            pid = _integer(row.get("partner_id"), 1)
            if pid in seen:
                raise ValueError("隕落迷宮出战伙伴重复")
            seen.add(pid)
            for key in ("bid", "now_hp"):
                _integer(row.get(key), 1 if key == "bid" else 0)
        reader.check()
        return {"mode": mode, "label": spec["label"], "kind": kind, "teams": [],
                "party": [{"id": row["partner_id"], "bid": row["bid"], "now_hp": row["now_hp"]}
                          for row in data["partners"]],
                "round": data["id"], "combat_num": data["combat_num"]}
    else:
        raise ValueError("玩法阵容接口未定义")
    reader.check()
    return {"mode": mode, "label": spec["label"], "kind": kind, "teams": teams}


def roster(reader, kind, log=None):
    if kind != "planes":
        from panel_partner import fetch_partners
        return fetch_partners(reader, log=log or (lambda _: None))
    data = _object(reader.send(28613, secs=6))
    if not isinstance(data.get("partners"), list):
        raise ValueError("星際開拓可用伙伴列表未确认")
    result, seen = [], set()
    for row in data["partners"]:
        row = _object(row)
        flag = _integer(row.get("flag"), 0, 1)
        pid = _integer(row.get("partner_id"), 1)
        if (flag, pid) in seen:
            raise ValueError("星際開拓伙伴身份重复")
        seen.add((flag, pid))
        for key, low, high in (("bid", 1, 0xffffffff), ("lev", 0, 65535),
                               ("star", 0, 255), ("power", 0, 0xffffffff),
                               ("hp_per", 0, 100)):
            _integer(row.get(key), low, high)
        if row["hp_per"] > 0:
            result.append(dict(row))
    reader.check()
    return result


@lru_cache(maxsize=1)
def hallows_names():
    from paths import lua_config_path
    from unitdata import match_brace, split_top, lua_value
    source = Path(lua_config_path("hallows_data.lua"))
    if not source.exists():
        import json
        from paths import res_path
        raw = json.loads(Path(res_path("hallows_names.json")).read_text(encoding="utf-8"))
        return {int(k): v for k, v in raw.items()}
    text = source.read_text(encoding="utf-8")
    anchor = re.search(r"Config\.HallowsData\.data_base\s*=\s*\{", text)
    if anchor is None:
        raise ValueError("星舰名称配置缺失")
    body = text[anchor.end():match_brace(text, anchor.end() - 1)]
    result = {}
    for entry in split_top(body):
        match = re.fullmatch(r"\[(\d+)\]\s*=\s*\{(.*)\}", entry, re.S)
        if match is None:
            raise ValueError("星舰配置条目无效")
        fields = dict(field.split("=", 1) for field in split_top(match[2]))
        fields = {key.strip(): lua_value(value.strip()) for key, value in fields.items()}
        ident = _integer(fields.get("id"), 1)
        if ident != int(match[1]) or ident in result or not isinstance(fields.get("name"), str):
            raise ValueError("星舰配置身份无效")
        result[ident] = fields["name"]
    if not result:
        raise ValueError("星舰名称列表为空")
    return result


def active_hallows(reader):
    data = _object(reader.send(24100, secs=6))
    if not isinstance(data.get("hallows"), list):
        raise ValueError("已激活星舰列表未确认")
    names, result = hallows_names(), {}
    for row in data["hallows"]:
        row = _object(row)
        ident = _integer(row.get("id"), 1)
        step = _integer(row.get("step"))
        if ident in result:
            raise ValueError("星舰身份重复")
        result[ident] = {"id": ident, "step": step, "name": names.get(ident, f"星舰 {ident}")}
    reader.check()
    return list(result.values())


def editor_snapshot(reader, mode, log=None, *, heroes=None):
    current = query(reader, mode)
    if current["kind"] == "adventure":
        return {"current": current, "heroes": [], "hallows": []}
    if heroes is None or current["kind"] == "planes":
        heroes = roster(reader, current["kind"], log)
    hallows = active_hallows(reader)
    assets = _object(reader.assets())
    level = _integer(assets.get("lev"), 1, 65535)
    reader.check()
    return {"current": current, "heroes": heroes, "hallows": hallows, "level": level}


def preview(reader, mode, log=None):
    base = query(reader, mode)
    if base["kind"] == "adventure":
        raise ValueError("隕落迷宮设置队伍会开启冒险，请在隕落迷宮页面操作")
    if not base["teams"] or any(not row["formation_type"] for row in base["teams"]):
        raise ValueError("当前玩法尚未保存有效阵法，未猜测或替换阵法")
    heroes = roster(reader, base["kind"], log)
    used, target, selected = set(), [], []
    for team in base["teams"]:
        formation = FD.by_type(team["formation_type"])
        candidates, bids = [], set()
        for hero in sorted(heroes, key=FD.sort_key):
            identity = (hero.get("flag", 0), hero["partner_id"])
            if identity in used or hero["bid"] in bids:
                continue
            binding = hero.get("sp_bind", hero.get("raw", {}).get("sp_bind", 0))
            if any(binding == chosen["partner_id"] or
                   chosen.get("sp_bind", chosen.get("raw", {}).get("sp_bind", 0)) == hero["partner_id"]
                   for chosen in candidates):
                continue
            candidates.append(hero)
            used.add(identity)
            bids.add(hero["bid"])
            if len(candidates) == formation["slots"]:
                break
        if not candidates:
            raise ValueError("没有足够的可用伙伴生成各队预览，未清空任何队伍")
        positions = []
        for position, hero in zip(formation["pos_list"], candidates):
            row = {"pos": position["order"], "id": hero["partner_id"]}
            if base["kind"] == "planes":
                row["flag"] = hero["flag"]
            positions.append(row)
            selected.append({"order": team["order"], "id": hero["partner_id"],
                             "bid": hero["bid"], "power": hero["power"],
                             "name": hero.get("name", "")})
        target.append(dict(team, pos_info=positions))
    reader.check()
    return {"mode": mode, "base": base, "target": target, "selected": selected}


def validate_plan(plan, mode, *, allow_settings=False):
    spec = mode_spec(mode)
    plan = _object(plan)
    base = _object(plan.get("base"))
    if (plan.get("mode") != mode or base.get("mode") != mode
            or base.get("kind") != spec["kind"] or spec["kind"] == "adventure"):
        raise ValueError("预览不属于当前玩法，未保存")
    if (not isinstance(base.get("teams"), list) or not isinstance(plan.get("target"), list)
            or not 1 <= len(base["teams"]) == len(plan["target"]) <= (spec.get("htype", 1))):
        raise ValueError("预览队伍数量无效")
    orders, identities = set(), set()
    # Saving preserves formation and hallows; only the selected hero assignments change.
    for old, new in zip(base["teams"], plan["target"]):
        order = _integer(_object(old).get("order"), 1, spec.get("htype", 1))
        if order in orders:
            raise ValueError("预览队伍重复")
        orders.add(order)
        flags = spec["kind"] == "planes"
        if _team(old, order, flags) != old or _team(new, order, flags) != new:
            raise ValueError("预览阵容结构无效")
        preserved = ("order",) if allow_settings else ("order", "formation_type", "hallows_id")
        if any(new[key] != old[key] for key in preserved):
            raise ValueError("预览擅自改变阵法或星舰，未保存")
        if ((not new["formation_type"] or not new["pos_info"])
                and not (allow_settings and new == old)):
            raise ValueError("预览阵容为空，未保存")
        for row in new["pos_info"]:
            identity = (row.get("flag", 0), row["id"])
            if identity in identities:
                raise ValueError("同一伙伴不能出现在多支预览队伍")
            identities.add(identity)
    return deepcopy(plan)


def save(reader, mode, plan, log=None, *, allow_settings=False):
    records = []
    try:
        plan = validate_plan(plan, mode, allow_settings=allow_settings)
        current = query(reader, mode)
        if current != plan["base"]:
            raise ValueError("原阵容已变化，请重新查询并预览；未覆盖其它修改")
        if current["teams"] == plan["target"]:
            return TaskResult(True, 0, "预览与当前阵容一致，未重复保存", idle=True), current
        heroes = roster(reader, current["kind"], log)
        owned = {(row.get("flag", 0), row["partner_id"]): row for row in heroes}
        if any((row.get("flag", 0), row["id"]) not in owned
               for team in plan["target"] for row in team["pos_info"]):
            raise ValueError("预览伙伴已不在当前可用列表，请重新预览")
        for team in plan["target"]:
            bids = [owned[(row.get("flag", 0), row["id"])]["bid"] for row in team["pos_info"]]
            if len(bids) != len(set(bids)):
                raise ValueError("同一队伍包含重复伙伴种类，请重新预览")
        if allow_settings:
            changes = [(old, new) for old, new in zip(current["teams"], plan["target"])]
            if any(old["formation_type"] != new["formation_type"] for old, new in changes):
                level = _integer(_object(reader.assets()).get("lev"), 1, 65535)
                if any(FD.by_type(new["formation_type"])["need_lev"] > level for _, new in changes):
                    raise ValueError("当前等级未解锁所选阵法")
            if any(old["hallows_id"] != new["hallows_id"] for old, new in changes):
                active = {row["id"] for row in active_hallows(reader)}
                if any(new["hallows_id"] and new["hallows_id"] not in active
                       for old, new in changes if old["hallows_id"] != new["hallows_id"]):
                    raise ValueError("所选星舰未激活，未保存")
        if query(reader, mode) != plan["base"]:
            raise ValueError("保存前原阵容已变化，未覆盖")
        spec = mode_spec(mode)
        if current["kind"] == "common":
            command = 11212
            body = dict(plan["target"][0], type=spec["type"])
            body.pop("order")
        elif current["kind"] == "heaven":
            command, body = 25211, {"type": spec["htype"], "formations": plan["target"]}
        elif current["kind"] == "planes":
            command, body = 28611, dict(plan["target"][0])
            body.pop("order")
        else:
            raise ValueError("此玩法不能通过普通保存设置队伍")
        record = {"cmd": command, "mode": mode, "attempted": True,
                  "acknowledged": False, "confirmed": False}
        records.append(record)
        ack = _object(reader.send(command, body, secs=6))
        field = "flag" if command == 28611 else "code"
        if _integer(ack.get(field), 0, 255) != 1:
            raise ValueError("阵容保存被拒绝，未重发")
        if command == 11212 and _integer(ack.get("type"), 0, 255) != spec["type"]:
            raise ValueError("阵容保存应答不属于当前玩法，未重发")
        record["acknowledged"] = True
        after = query(reader, mode)
        if after != dict(plan["base"], teams=plan["target"]):
            raise ValueError("保存后的同玩法阵容未独立确认，未重发")
        record["confirmed"] = True
        return TaskResult(True, 1, "已独立确认阵容保存", records), after
    except Exception as error:
        detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        return TaskResult(False, 0, detail + "；请重新查询后再操作", records), None


def summary(snapshot):
    if snapshot["kind"] == "adventure":
        return f"{snapshot['label']}：当前出战 {len(snapshot['party'])} 人"
    teams = snapshot["teams"]
    if not teams:
        return f"{snapshot['label']}：未保存队伍"
    descriptions = []
    for team in teams:
        form = FD.by_type(team["formation_type"]) or {}
        descriptions.append(f"{form.get('name', '未配置阵法')} {len(team['pos_info'])} 人")
    return snapshot["label"] + "：" + "；".join(descriptions)
