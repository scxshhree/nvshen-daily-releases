"""Connection-pinned inspection of published player and partner information."""

from copy import deepcopy
import json
from pathlib import Path
import re
import unicodedata

from paths import res_path
from query_runtime import QueryReader, QueryStopped, validate_fields

ATTRIBUTES = ("atk", "hp", "def", "speed", "crit_rate", "crit_ratio", "hit_magic",
              "dodge_magic", "tenacity", "hit_rate", "res", "dodge_rate", "cure",
              "be_cure", "dam", "dam_p", "dam_s", "res_p", "res_s")
READ_COMMANDS = (10315, 11061, 31626, 31500, 13314, 13300, 24309, 20201, 25601, 12900)


def nickname_key(name):
    name = unicodedata.normalize("NFKC", name).casefold().strip()
    name = re.sub(r"^\[s?\d+\]\s*", "", name)
    return "".join(character for character in name if character.isalnum())


def nickname_matches(fragment, name, fuzzy=True):
    left = unicodedata.normalize("NFKC", fragment).casefold().strip()
    right = unicodedata.normalize("NFKC", name).casefold().strip()
    if not fuzzy:
        return left == right
    plain = nickname_key(fragment)
    return left in right or bool(plain and plain in nickname_key(name))


def rules():
    value = json.loads(Path(res_path("public_profile_cfg.json")).read_text(encoding="utf-8"))
    if (value.get("schema") != 1 or not set(ATTRIBUTES) <= set(value.get("attributes", {}))
            or set(value.get("protocols", {}).get("send", {})) != set(map(str, READ_COMMANDS))):
        raise ValueError("公开资料原生配置缺失")
    return value


def target(rid, server):
    if type(rid) is not int or not 1 <= rid <= 0xffffffff:
        raise ValueError("玩家ID必须为有效正整数")
    if not isinstance(server, str) or not re.fullmatch(r"[A-Za-z][A-Za-z0-9_-]{0,63}", server):
        raise ValueError("请选择区服或填写完整区服标识")
    return rid, server


def resolve_server(text, servers):
    text = text.strip()
    matches = set()
    for ident, row in servers.items():
        name = str(row.get("srv_name") or row.get("name") or ident)
        label = name + " [" + ident + "]"
        digits = re.findall(r"\d+", name)
        if text in (ident, name, label) or (text.isdecimal() and digits == [text]):
            matches.add(ident)
    if len(matches) == 1:
        return matches.pop()
    if matches:
        raise ValueError("区服名称不唯一，请从列表选择")
    if re.fullmatch(r"[A-Za-z][A-Za-z0-9_-]{0,63}", text):
        return text
    raise ValueError("此区服不在当前渠道目录中，请从列表选择")


def attribute_rows(hero, native=None):
    native = native or rules()
    rows = []
    for key in ATTRIBUTES:
        value = hero.get(key)
        if type(value) is not int or not 0 <= value <= 0xffffffff:
            raise ValueError("伙伴属性缺失或无效")
        config = native["attributes"][key]
        text = ((str(value // 10) + (("." + str(value % 10)) if value % 10 else "") + "%")
                if config["percent"] else f"{value:,}")
        rows.append((config["name"], text, value))
    return rows


class PublicProfileSession:
    def __init__(self, reader, stop=None):
        self.reader = QueryReader(reader, stop)
        self.bot = self.reader.bot
        self.identity = deepcopy(getattr(self.bot, "role", {}))
        self.native = rules()
        self.codec = self.reader.client.codec
        for side, commands in self.native["protocols"].items():
            for command, fields in commands.items():
                existing = getattr(self.codec, side).get(command)
                # The retained native 12900 contract supersedes the stale saved decoder.
                if existing is not None and existing != fields and command != "12900":
                    raise ValueError("公开资料协议定义冲突")
                getattr(self.codec, side)[command] = deepcopy(fields)

    def check(self):
        self.reader.check()
        if (getattr(self.bot, "role", {}) != self.identity
                or getattr(self.reader.client, "_transport_err", None)):
            raise QueryStopped("查询角色或连接已变化，请重新查询")

    def query(self, command, values):
        self.check()
        if command not in READ_COMMANDS:
            raise ValueError("此窗口只允许公开资料查询")
        if command == 31500 and values:
            raise ValueError("图腾接口仅支持当前角色")
        value = self.reader.send(command, values, secs=6)
        self.check()
        validate_fields(self.codec.recv[str(command)], value)
        return deepcopy(value)

    def search_nickname(self, name, server=None, fuzzy=True):
        if (not isinstance(name, str) or not 1 <= len(name.strip()) <= 64
                or len(name.encode("utf-8")) > 192
                or any(not character.isprintable() for character in name)):
            raise ValueError("请输入有效玩家昵称")
        if type(fuzzy) is not bool:
            raise ValueError("模糊搜索开关无效")
        if server is not None:
            target(1, server)
        name = name.strip()
        raw = self.query(13314, {"name": name})
        seen, found = set(), {}
        sources = [{"name": "昵称搜索", "ok": True, "returned": len(raw["role_list"])}]

        def add(row, source):
            ident = target(row["rid"], row["srv_id"])
            if not row["name"]:
                raise ValueError("昵称搜索返回无效玩家身份")
            if ident not in found:
                found[ident] = {key: row[key] for key in ("rid", "srv_id", "name", "lev", "power")}
                found[ident]["sources"] = []
            if source not in found[ident]["sources"]:
                found[ident]["sources"].append(source)

        for row in raw["role_list"]:
            ident = target(row["rid"], row["srv_id"])
            if ident in seen:
                raise ValueError("昵称搜索返回重复玩家身份")
            seen.add(ident)
            if nickname_matches(name, row["name"], fuzzy):
                add(row, "昵称搜索")
        for command, field, label in ((13300, "friend_list", "好友列表"),
                                       (20201, "f_list", "竞技场对手"),
                                       (25601, "f_list", "跨服竞技对手"),
                                       (24309, "rank_list", "跨服天梯榜")):
            try:
                reply = self.query(command, {})
            except QueryStopped:
                raise
            except ValueError:
                self.check()
                sources.append({"name": label, "ok": False, "returned": 0})
                continue
            sources.append({"name": label, "ok": True, "returned": len(reply[field])})
            for row in reply[field]:
                # Robots without a server identity are not inspectable player accounts.
                if row["rid"] and row["srv_id"] and nickname_matches(name, row["name"], fuzzy):
                    add(row, label)
        for cluster, label in ((0, "本服战力榜"), (1, "跨服战力榜")):
            request = dict(self.native["powerRank"], is_cluster=cluster)
            try:
                reply = self.query(12900, request)
                if any(reply[key] != request[key] for key in ("type", "start", "is_cluster")):
                    raise ValueError("战力榜类型或分页身份不符")
                normalized = []
                for row in reply["rank_list"]:
                    if not row["rid"] or not row["srv_id"]:
                        continue
                    power = row["val1"]
                    if not power.isascii() or not power.isdecimal():
                        raise ValueError("战力榜数值无效")
                    normalized.append(dict(row, power=int(power)))
                sources.append({"name": label, "ok": True, "returned": len(reply["rank_list"])})
                for row in normalized:
                    if nickname_matches(name, row["name"], fuzzy):
                        add(row, label)
            except QueryStopped:
                raise
            except ValueError:
                self.check()
                sources.append({"name": label, "ok": False, "returned": 0})
        candidates = [row for row in found.values() if server is None or row["srv_id"] == server]
        candidates.sort(key=lambda row: (row["name"] != name, -row["lev"],
                                          row["srv_id"], row["rid"]))
        return {"nickname": name, "serverFilter": server,
                "nativeReturnedCount": len(raw["role_list"]),
                "returnedCount": len(found), "filteredOut": len(found) - len(candidates),
                "fuzzy": fuzzy, "candidates": candidates, "sources": sources}

    def profile(self, rid, server):
        rid, server = target(rid, server)
        raw = self.query(10315, {"rid": rid, "srv_id": server})
        if (raw["rid"], raw["srv_id"]) != (rid, server) or not raw["name"]:
            raise ValueError("未找到匹配的公开玩家资料")
        from panel_partner import load_partner_base
        base = load_partner_base()
        partners = {}
        for source in ("partner_list", "room_partner_list"):
            for item in raw[source]:
                pid = item["id"]
                if not pid or not item["bid"]:
                    raise ValueError("公开展示伙伴身份无效")
                if pid in partners and partners[pid]["bid"] != item["bid"]:
                    raise ValueError("公开展示伙伴身份冲突")
                partners.setdefault(pid, dict(item, partner_id=pid,
                    name=base.get(item["bid"], {}).get("name", "伙伴" + str(item["bid"]))))
        result = {"rid": rid, "server": server, "profile": raw,
                  "partners": list(partners.values()), "totems": None,
                  "totemStatus": "公开资料未提供对方图腾信息", "detail": None}
        if (rid, server) == (self.identity.get("rid"), self.identity.get("srv_id")):
            try:
                result["totems"] = self.query(31500, {})
                result["totemStatus"] = "当前角色图腾"
            except QueryStopped:
                raise
            except ValueError:
                result["totemStatus"] = "当前角色图腾资料未返回"
        if result["partners"]:
            result["detail"] = self.partner(result, result["partners"][0]["partner_id"])
        return result

    def partner(self, profile, pid):
        rid, server = target(profile["rid"], profile["server"])
        item = next((row for row in profile["partners"] if row["partner_id"] == pid), None)
        if item is None:
            raise ValueError("只能查询此玩家公开展示的伙伴")
        hero = self.query(11061, {"r_rid": rid, "r_srvid": server, "partner_id": pid})
        if ((hero["r_rid"], hero["r_srvid"], hero["partner_id"], hero["bid"])
                != (rid, server, pid, item["bid"])):
            raise ValueError("伙伴详情身份不匹配，未使用该回包")
        attributes = attribute_rows(hero, self.native)
        stars, star_error = None, ""
        try:
            stars = self.query(31626, {"rid": rid, "srv_id": server, "partner_id": pid})
            if (stars["rid"], stars["srv_id"], stars["partner_id"]) != (rid, server, pid):
                raise ValueError("星神详情身份不符")
        except QueryStopped:
            raise
        except ValueError:
            stars, star_error = None, "此伙伴星神资料未返回"
        return {"hero": hero, "attributes": attributes, "stars": stars, "starError": star_error}
