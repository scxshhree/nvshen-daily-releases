"""Pinned, serial snapshots for the game-content window; no gameplay writes."""

from copy import deepcopy
from datetime import datetime
import json
import time
import uuid

import panel_bag as B
import panel_partner as P
import panel_role as R
import formation_runtime as F


SECTIONS = frozenset({"all", "partners", "bag", "growth", "partner_detail"})
ROSTER_QUERY_SECONDS = 20
ROSTER_MAX_AGE = 60

# HeroController's model updates invalidate a preview, even if the payload is malformed.
ROSTER_UPDATES = frozenset({
    10352, 10353, 11000, 11001, 11002, 11003, 11004, 11005, 11006, 11007,
    11009, 11010, 11011, 11012, 11015, 11017, 11019, 11025,
    11030, 11031, 11032, 11033, 11034, 11035, 11036, 11065, 11066,
    11076, 11090, 11091, 11093, 11094, 11096, 11097, 11098,
    25224, 26400, 26420, 26425, 26426, 26427, 26430, 26432,
    30600, 30601, 30602, 30603, 30604, 30605,
})
ROSTER_SAFE_SENDS = frozenset({
    1197, 1199, 10958, 10300, 10400, 10406, 10500, 10501, 10502, 10503,
    11026, 11211, 16601, 16602, 16603, 16605, 20300, 24100, 24810,
    25210, 28612, 28613, 20604,
})


class StaleRoster(ValueError):
    pass


class RosterSnapshot:
    """Immutable row payload with append-only transport evidence and a bounded lifetime."""

    def __init__(self, reader, rows):
        reader.check()
        self.bot, self.client = reader.bot, reader.cli
        self.socket = self.client.sock
        self.identity = self._identity(self.bot)
        self.frames = self.client.frames
        self.packets = self.client.pkts
        if not isinstance(self.frames, list) or not isinstance(self.packets, list):
            raise ValueError("伙伴快照缺少当前连接的收发记录")
        self.frame_count, self.packet_count = len(self.frames), len(self.packets)
        self.frame_anchor = self.frames[-1] if self.frames else None
        self.packet_anchor = self.packets[-1] if self.packets else None
        self._payload = json.dumps(rows, ensure_ascii=False, sort_keys=True)
        self._count = len(rows)
        self.created, self.stamp = time.monotonic(), time.time()
        self.version = uuid.uuid4().hex
        self.failure = None
        self.check(reader)

    @staticmethod
    def _identity(bot):
        return tuple((getattr(bot, "role", {}) or {}).get(key) for key in ("rid", "srv_id", "name"))

    @staticmethod
    def _history_current(values, original, count, anchor):
        return (values is original and len(values) >= count
                and (not count or values[count - 1] is anchor))

    def _refuse(self, text):
        self.failure = StaleRoster(text + "，请刷新伙伴列表")
        raise self.failure

    def check_source(self, bot):
        if self.failure is not None:
            raise self.failure
        if (bot is not self.bot or self._identity(bot) != self.identity
                or getattr(bot, "cli", None) is not self.client
                or self.client.sock is not self.socket or self.socket is None
                or getattr(self.client, "_transport_err", None)):
            self._refuse("伙伴快照不属于当前角色或连接")
        if not 0 <= time.monotonic() - self.created <= ROSTER_MAX_AGE:
            self._refuse("伙伴快照已过期")
        if getattr(self.client, "rx", b"") or getattr(self.client, "_partner_query_incomplete", False):
            self._refuse("当前连接仍有未收完整的数据")
        if (not self._history_current(self.client.frames, self.frames, self.frame_count, self.frame_anchor)
                or not self._history_current(self.client.pkts, self.packets, self.packet_count, self.packet_anchor)):
            self._refuse("伙伴快照的连接记录已变化")
        if any(command in ROSTER_UPDATES for command, _ in self.frames[self.frame_count:]):
            self._refuse("已收到伙伴变化")
        if any(direction == "TX" and command not in ROSTER_SAFE_SENDS
               for direction, command, _ in self.packets[self.packet_count:]):
            self._refuse("伙伴快照之后已执行其它操作")

    def check(self, reader):
        reader.check()
        self.check_source(reader.bot)
        if reader.cli is not self.client:
            self._refuse("伙伴快照的读取连接已变化")

    def rows(self, reader):
        self.check(reader)
        return json.loads(self._payload)

    def info(self):
        return {"version": self.version, "capturedAt": datetime.fromtimestamp(self.stamp).astimezone().isoformat(),
                "partners": self._count, "maximumAgeSeconds": ROSTER_MAX_AGE}


def _identity(values):
    if (not isinstance(values, dict) or type(values.get("partner_id")) is not int
            or values["partner_id"] <= 0 or type(values.get("bid")) is not int or values["bid"] <= 0):
        raise ValueError("所选伙伴身份未确认")
    return values["partner_id"], values["bid"]


def _assets(reader):
    from nvshen_bot import valid_asset_snapshot
    values = R.fetch_assets(reader)
    reader.check()
    if not valid_asset_snapshot(values):
        raise ValueError("游戏内容资源快照未完整确认")
    return values


def _bag_items(bags):
    from probe_bag_full import ItemDB, enrich
    # Use the shipped/local item catalog, never fetch configuration from the CDN.
    db = ItemDB(use_cdn=False, log=lambda _: None)
    items = []
    for key in B.BAG_ORDER:
        for row in bags[key]:
            items.append({"bid": row["base_id"], "quantity": row["quantity"],
                          "bag_key": key, "bag": B.BAG_TITLES[key], "raw": row["raw"]})
    enrich(items, db)
    return items


def growth_plan(partners, bag, assets, ident):
    """Reuse the existing cost calculation against this snapshot, without its I/O cache."""
    import probe_grow as G
    config = G.cfg()
    if not config.base or not config.lev or not config.brach or not config.star:
        raise ValueError("伙伴养成配置未完整加载，未猜测材料需求")
    selected = next((row for row in partners if row["partner_id"] == ident), None)
    if selected is None or selected["bid"] not in config.base:
        raise ValueError("所选伙伴不在养成配置中，未猜测材料需求")

    class SnapshotReader:
        def send(self, command, values, **kwargs):
            if command == 11025 and values == {}:
                return {"partners": [deepcopy(row["raw"]) for row in partners]}
            if command == 10500 and values == {}:
                return {"item_list": [deepcopy(row["raw"]) for row in bag]}
            raise ValueError("养成计算不能发送额外查询或操作")

        def assets(self):
            return dict(assets)

    source = SnapshotReader()
    G.invalidate(source)
    try:
        return G.grow_plan(source, ident, verbose=False)
    finally:
        G.invalidate(source)


def partner_detail(reader, ident):
    data = reader.send(11026, {"partner_ids": [{"partner_id": ident}]}, secs=6)
    if (not isinstance(data, dict) or any(not isinstance(key, str) or key.startswith("_") for key in data)
            or not isinstance(data.get("partners"), list) or len(data["partners"]) != 1):
        raise ValueError("伙伴详情回包缺失或范围不匹配")
    detail = data["partners"][0]
    if (not isinstance(detail, dict) or type(detail.get("partner_id")) is not int
            or detail["partner_id"] != ident
            or any(not isinstance(key, str) or key.startswith("_") for key in detail)):
        raise ValueError("伙伴详情身份不匹配")
    stats = ("atk", "def_p", "def_s", "hp", "speed", "hit_rate", "dodge_rate",
             "crit_rate", "crit_ratio", "hit_magic", "dodge_magic", "def")
    if (any(type(detail.get(key)) is not int or not 0 <= detail[key] <= 0xffffffff for key in stats)
            or any(not isinstance(detail.get(key), list) for key in ("eqms", "artifacts"))):
        raise ValueError("伙伴详情属性未完整确认")
    return detail


def _check_roster_refresh(reader, frames):
    # A later basic row supersedes an earlier attribute push for that same ID.
    # Pushes after the last row, deletions and unknown/malformed updates still fail.
    covered = set()
    for command, body in reversed(frames):
        if command not in ROSTER_UPDATES:
            continue
        if command not in (11000, 11025, 11002, 11007):
            raise StaleRoster("刷新期间收到伙伴变化，请重新刷新伙伴列表")
        try:
            value = body if isinstance(body, dict) else reader.cli.codec.decode(command, body)
            if not isinstance(value, dict) or any(key.startswith("_") for key in value):
                raise ValueError("invalid update")
            rows = (value.get("partners") if command in (11000, 11025) else
                    value.get("ref_partners") if command == 11007 else [value])
            if not isinstance(rows, list):
                raise ValueError("missing update rows")
            ids = []
            for row in rows:
                if (not isinstance(row, dict) or type(row.get("partner_id")) is not int
                        or not 0 < row["partner_id"] <= 0xffffffff
                        or any(not isinstance(key, str) or key.startswith("_") for key in row)):
                    raise ValueError("invalid update identity")
                ids.append(row["partner_id"])
            if len(ids) != len(set(ids)):
                raise ValueError("duplicate update identities")
            if command in (11000, 11025):
                covered.update(ids)
            elif not set(ids) <= covered:
                raise ValueError("update not superseded by a later basic row")
        except Exception as error:
            raise StaleRoster("刷新期间伙伴变化未被后续名单完整确认，请重新刷新伙伴列表") from error


def snapshot(reader, section, *, mode=None, selected=None, log=None, roster=None):
    if section not in SECTIONS:
        raise ValueError("游戏内容刷新范围未确认")
    if section == "all":
        F.mode_spec(mode)
    wanted = _identity(selected) if section in ("growth", "partner_detail") else None
    result = {}
    reader.check()
    light = section in ("growth", "partner_detail")
    if light:
        if not isinstance(roster, RosterSnapshot):
            raise StaleRoster("尚无已确认的伙伴快照，请刷新伙伴列表")
        partners = roster.rows(reader)
        found = [row for row in partners if (row["partner_id"], row["bid"]) == wanted]
        if len(found) != 1:
            raise ValueError("所选伙伴不在当前角色的完整名单快照中，请重新刷新")
        result["selected"] = found[0]
        result["detail"] = partner_detail(reader, wanted[0])
        result["detailReadAt"] = datetime.now().astimezone().isoformat()
        roster.check(reader)
    elif section in ("all", "partners"):
        start = len(reader.cli.frames)
        evidence = {}
        result["partners"] = P.fetch_partners(reader, log=log or (lambda _: None), evidence=evidence,
                                             secs=ROSTER_QUERY_SECONDS)
        result["partnerEvidence"] = evidence
        _check_roster_refresh(reader, reader.cli.frames[start:])
        roster = RosterSnapshot(reader, result["partners"])
        result["roster"] = roster
    if section in ("all", "bag", "growth"):
        result["assets"] = _assets(reader)
        names = B.load_item_names()
        keys = B.BAG_ORDER if section != "growth" else ("bag",)
        bags = {key: B.fetch_bag(reader, key, names=names) for key in keys}
        if section != "growth":
            result["bags"] = bags
            result["items"] = _bag_items(bags)
        else:
            result["plan"] = growth_plan(partners, bags["bag"], result["assets"], wanted[0])
            result["inventoryReadAt"] = datetime.now().astimezone().isoformat()
    if section == "all":
        result["formation"] = F.editor_snapshot(
            reader, mode, log, heroes=result["partners"])
    reader.check()
    if roster is not None and section != "bag":
        roster.check(reader)
        result["rosterInfo"] = roster.info()
    return result
