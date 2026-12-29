"""Connection-pinned read-only queries shared by ordinary data panels."""


def validate_fields(fields, value):
    """Require the complete typed reply, including signed and 64-bit fields."""
    if not isinstance(value, dict) or set(value) != {field["name"] for field in fields}:
        raise ValueError("回包结构不完整")
    for field in fields:
        kind, item = field["type"], value[field["name"]]
        if kind in ("uint8", "uint16", "uint32", "uint64", "int8", "int16", "int32", "int64"):
            signed = kind.startswith("int")
            bits = int(kind[3:] if signed else kind[4:])
            lower, upper = (-(1 << (bits - 1)), 1 << (bits - 1)) if signed else (0, 1 << bits)
            if type(item) is not int or not lower <= item < upper:
                raise ValueError("整数类型或范围无效")
        elif kind == "string":
            if not isinstance(item, str) or len(item.encode("utf-8")) > 65535:
                raise ValueError("文本无效")
        elif kind == "array":
            if not isinstance(item, list) or len(item) > 65535:
                raise ValueError("列表无效")
            for row in item:
                validate_fields(field["fields"], row)
        else:
            raise ValueError("未知协议字段类型")


class QueryStopped(RuntimeError):
    pass


class QueryReader:
    NO_SOCKET = object()

    def __init__(self, reader, stop=None):
        self.reader = reader
        self.stop = stop or (lambda: False)
        self.client = getattr(reader, "cli", None)
        self.socket = getattr(self.client, "sock", self.NO_SOCKET)
        self.bot = getattr(reader, "bot", None)
        self.failure = None

    def check(self):
        if self.failure is not None:
            raise self.failure
        if self.stop():
            self.failure = QueryStopped("已停止查询，未继续读取或应用结果")
        elif (self.client is None or getattr(self.reader, "cli", None) is not self.client
              or getattr(self.client, "sock", self.NO_SOCKET) is not self.socket
              or self.socket is None
              or (self.bot is not None and getattr(self.bot, "cli", None) is not self.client)):
            self.failure = QueryStopped("查询连接已变化或断开，未混用数据")
        if self.failure is not None:
            raise self.failure

    @property
    def cli(self):
        self.check()
        return self.client

    def call(self, callback, *args, **kwargs):
        self.check()
        try:
            value = callback(*args, **kwargs)
        except Exception:
            self.check()
            raise
        self.check()
        return value

    def send(self, command, body=None, **kwargs):
        return self.call(self.reader.send, command, body or {}, **kwargs)

    def assets(self, **kwargs):
        return self.call(self.reader.assets, **kwargs)


def bag_snapshot_rows(value):
    """A valid empty snapshot differs from a missing/malformed page."""
    if (not isinstance(value, dict) or not value
            or any(not isinstance(key, str) or key.startswith("_") for key in value)
            or type(value.get("volume")) is not int or not 0 <= value["volume"] <= 0xffffffff
            or type(value.get("open_times")) is not int or not 0 <= value["open_times"] <= 255
            or not isinstance(value.get("item_list"), list)):
        raise ValueError("背包页回包缺失或不完整")
    seen = set()
    for item in value["item_list"]:
        if (not isinstance(item, dict)
                or any(type(item.get(key)) is not int or not minimum <= item[key] <= 0xffffffff
                       for key, minimum in (("id", 1), ("base_id", 1), ("quantity", 0)))
                or item["id"] in seen):
            raise ValueError("背包条目身份或数量无效")
        seen.add(item["id"])
    return value["item_list"]


def merge_bag_reply(command, frames):
    """Native 10504/10505 extend this request's 10500/10501 base by instance ID."""
    from copy import deepcopy
    supplements = {10500: 10504, 10501: 10505}
    base, items = None, {}
    for code, value in frames:
        if code == command:
            bag_snapshot_rows(value)
            if base is not None:
                raise ValueError("背包基础页重复，未使用部分数据")
            base = deepcopy(value)
            rows = value["item_list"]
        elif code == supplements.get(command):
            if base is None or not isinstance(value, dict) or set(value) != {"item_list"}:
                raise ValueError("背包补充分包缺少基础页或结构无效")
            rows = bag_snapshot_rows(dict(value, volume=base["volume"], open_times=base["open_times"]))
        else:
            continue
        for row in rows:
            previous = items.get(row["id"])
            if previous is not None and previous != row:
                raise ValueError("背包分包实例冲突，未混用数量")
            items[row["id"]] = deepcopy(row)
    if base is not None:
        base["item_list"] = list(items.values())
    return base


def partner_reply_groups(client, command, frames, fallback=None):
    """Decode only the supplied request window, never historic client frames."""
    groups = []
    for code, body in frames:
        if code != command:
            continue
        try:
            value = body if isinstance(body, dict) else client.codec.decode(code, body)
        except Exception as error:
            raise ValueError("伙伴分组回包无法解码") from error
        groups.append(value)
    return groups or ([fallback] if fallback is not None else None)


def merge_partner_groups(groups, *, strict=False):
    """Match HeroModel's ID upserts while rejecting invalid groups atomically."""
    if groups is None:
        return None
    if not isinstance(groups, list) or not groups:
        raise ValueError("伙伴列表回包未确认")
    header_limits = {"sort_type": 255, "num": 0xffffffff, "buy_num": 255}
    row_limits = {
        "partner_id": (1, 0xffffffff), "bid": (1, 0xffffffff),
        "lev": (0, 65535), "star": (0, 255), "power": (0, 0xffffffff),
        "break_lev": (0, 65535), "resonate_lev": (0, 0xffffffff),
        "resonate_break_lev": (0, 0xffffffff),
    }
    required = set(row_limits) if strict else {"partner_id", "bid"}
    combined = {}
    for value in groups:
        if (not isinstance(value, dict) or not value
                or any(not isinstance(key, str) or key.startswith("_") for key in value)
                or not isinstance(value.get("partners"), list)
                or any((strict or key in value)
                       and (type(value.get(key)) is not int or not 0 <= value[key] <= maximum)
                       for key, maximum in header_limits.items())):
            raise ValueError("伙伴列表回包未确认")
        seen = set()
        for row in value["partners"]:
            if (not isinstance(row, dict)
                    or any(not isinstance(key, str) or key.startswith("_") for key in row)
                    or not required <= set(row)
                    or any(key in row and (type(row[key]) is not int
                                           or not minimum <= row[key] <= maximum)
                           for key, (minimum, maximum) in row_limits.items())
                    or row["partner_id"] in seen):
                raise ValueError("伙伴身份或数值无效，未使用部分列表")
            seen.add(row["partner_id"])
            combined[row["partner_id"]] = dict(row)
    return dict(groups[-1], partners=list(combined.values()))


def dashboard_snapshot(reader, stop=None):
    """Read one validated activity overview without claiming rewards or retrying."""
    from activity_cadence import split
    from nvshen_bot import valid_asset_snapshot

    reader = reader if isinstance(reader, QueryReader) else QueryReader(reader, stop)
    catalog_epoch = getattr(reader.client, "_activity_catalog_epoch", 0)

    def rows(command, field, values=None):
        stage = {16601: "活动列表", 16605: "活动结束时间", 16602: "活动可领数量"}[command]
        value = reader.send(command, values or {}, secs=6)
        if value is None:
            raise ValueError(f"{stage}回包缺失")
        if (not isinstance(value, dict)
                or any(not isinstance(key, str) or key.startswith("_") for key in value)
                or not isinstance(value.get(field), list)):
            raise ValueError(f"{stage}回包结构不完整")
        seen = set()
        for row in value[field]:
            if (not isinstance(row, dict)
                    or any(not isinstance(key, str) or key.startswith("_") for key in row)
                    or type(row.get("bid")) is not int or not 0 < row["bid"] <= 0xffffffff
                    or row["bid"] in seen):
                raise ValueError(f"{stage}身份无效，未使用部分列表")
            seen.add(row["bid"])
        return value[field]

    assets = reader.assets(refresh=True, secs=0)
    if not valid_asset_snapshot(assets):
        raise ValueError("当前资源快照未确认，未刷新首页")
    activities = rows(16601, "holiday_list")
    for row in activities:
        if (not isinstance(row.get("title"), str)
                or any(type(row.get(key)) is not int or not 0 <= row[key] <= maximum
                       for key, maximum in (("camp_id", 0xffffffff), ("panel_type", 255),
                                            ("remain_sec", 0xffffffff), ("cli_type", 0xffffffff)))):
            raise ValueError("活动内容无效，未使用部分列表")
    ends = {}
    for offset in range(0, len(activities), 20):
        bids = [row["bid"] for row in activities[offset:offset + 20]]
        batch = rows(16605, "status", {"bid_list": [{"bid": bid} for bid in bids]})
        if ({row["bid"] for row in batch} != set(bids)
                or any(type(row.get("code")) is not int or not 0 <= row["code"] <= 255
                       or type(row.get("end_time")) is not int
                       or not 0 <= row["end_time"] <= 0xffffffff for row in batch)):
            raise ValueError("活动结束时间未完整确认，未猜测常驻状态")
        ends.update((row["bid"], row) for row in batch)
    rewards = rows(16602, "holiday_list")
    if any(type(row.get("can_get_num")) is not int or not 0 <= row["can_get_num"] <= 255
           for row in rewards):
        raise ValueError("活动可领数量无效")
    if any(row["can_get_num"] > 0 and row["bid"] not in ends for row in rewards):
        raise ValueError("活动可领列表与当前目录不一致，稍后重新发现")
    groups, _ = split(activities, ends=ends)
    reader.check()
    if catalog_epoch != getattr(reader.client, "_activity_catalog_epoch", 0):
        raise QueryStopped("活动目录在查询中更新，未应用混合批次")
    return {"assets": dict(assets), "groups": groups, "activities": activities,
            "ends": ends, "claimable": {row["bid"]: row["can_get_num"]
                                      for row in rewards if row["can_get_num"] > 0}}


def activity_detail_snapshot(reader, bid):
    from festival_runtime import BID, snapshot
    if type(bid) is int and bid == 991036:
        return seven_charge_snapshot(reader)
    if type(bid) is int and bid in NATIVE_ACTIVITY_ROUTES:
        return native_activity_snapshot(reader, bid)
    return snapshot(reader) if type(bid) is int and bid == BID else activity_aim_snapshot(reader, bid)


def is_seven_charge(event, detail=None):
    return (isinstance(event, dict) and event.get("bid") == 991036
            and event.get("panel_type") == 117 and event.get("cli_type") == 15
            and (detail is None or isinstance(detail, dict)
                 and detail.get("bid") == 991036 and detail.get("cli_type") == 15))


def seven_charge_snapshot(reader):
    from copy import deepcopy
    reader = reader if isinstance(reader, QueryReader) else QueryReader(reader)
    client = reader.client
    day = int(client.now() + 28800) // 86400

    def check():
        reader.check()
        if int(client.now() + 28800) // 86400 != day:
            raise QueryStopped("積天好禮服务器日期已变化，请刷新")

    check()
    catalog = reader.send(16601, {}, secs=6)
    check()
    validate_fields(client.codec.recv["16601"], catalog)
    events = catalog["holiday_list"]
    if len({row["bid"] for row in events}) != len(events):
        raise ValueError("活动目录身份重复，未查询積天好禮")
    event = next((row for row in events if row["bid"] == 991036), None)
    if (not is_seven_charge(event) or event["camp_id"] <= 0 or event["remain_sec"] <= 0):
        raise ValueError("積天好禮入口、批次或期限未确认")
    expiry = client.now() + event["remain_sec"]
    value = activity_aim_snapshot(reader, 991036)
    check()
    if not is_seven_charge(event, value) or value["remain_sec"] <= 0 or client.now() >= expiry:
        raise ValueError("積天好禮档位身份或期限已变化")
    return dict(value, route="seven-charge", event=deepcopy(event), serverDay=day,
                expiresAt=min(expiry, client.now() + value["remain_sec"]))


# Mainui entry overrides precede ActionPanelTypeView for these two activities.
NATIVE_ACTIVITY_ROUTES = {93208: (149, 40, 30300, "elite"),
                          997031: (167, 55, 29363, "exchange")}


def native_activity_snapshot(reader, bid, event=None):
    from copy import deepcopy
    if type(bid) is not int or bid not in NATIVE_ACTIVITY_ROUTES:
        raise ValueError("专用活动编号无效，未查询")
    reader = reader if isinstance(reader, QueryReader) else QueryReader(reader)
    client, bot = reader.client, reader.bot
    identity = tuple((getattr(bot, "role", {}) or {}).get(key)
                     for key in ("rid", "srv_id", "name"))
    day = int(client.now() + 28800) // 86400
    panel, cli_type, command, kind = NATIVE_ACTIVITY_ROUTES[bid]

    def check():
        reader.check()
        if (getattr(client, "_transport_err", None)
                or int(client.now() + 28800) // 86400 != day
                or identity != tuple((getattr(bot, "role", {}) or {}).get(key)
                                     for key in ("rid", "srv_id", "name"))):
            raise RuntimeError("专用活动会话、角色或服务器日期已变化")

    check()
    if event is None:
        catalog = reader.send(16601, {}, secs=6)
        check()
        validate_fields(client.codec.recv["16601"], catalog)
        entries = catalog["holiday_list"]
        ids = [row["bid"] for row in entries]
        if len(ids) != len(set(ids)) or any(value <= 0 for value in ids):
            raise ValueError("活动目录身份重复或无效")
        event = next((row for row in entries if row["bid"] == bid), None)
    if (not isinstance(event, dict) or type(event.get("bid")) is not int or event["bid"] != bid
            or type(event.get("panel_type")) is not int or event["panel_type"] != panel
            or type(event.get("cli_type")) is not int or event["cli_type"] != cli_type
            or type(event.get("camp_id")) is not int or event["camp_id"] <= 0
            or type(event.get("remain_sec")) is not int or event["remain_sec"] <= 0):
        raise ValueError("专用活动入口、批次或期限已变化，未使用旧页面接口")
    check()
    value = reader.send(command, {"bid": bid}, secs=6)
    check()
    validate_fields(client.codec.recv[str(command)], value)
    if kind == "elite":
        if value["camp_id"] != event["camp_id"] or not value["start_time"] <= client.now() < value["end_time"]:
            raise ValueError("精英招募当前批次或期限未确认")
    else:
        ids = [row["exchange_id"] for row in value["exchange_list"]]
        if (value["bid"] != bid or value["end_time"] <= 0
                or len(ids) != len(set(ids)) or any(ident <= 0 for ident in ids)
                or any(not row["src_bid"] or not row["src_num"] or not row["target_bid"]
                       or not row["target_num"] or row["limit"] and row["cnt"] > row["limit"]
                       for row in value["exchange_list"])):
            raise ValueError("限時兌換身份、材料或限购未确认")
    return {"route": "native-readonly", "nativeKind": kind, "bid": bid,
            "camp_id": event["camp_id"], "title": event.get("title", ""),
            "remain_sec": event["remain_sec"], "nativeQuery": command,
            "nativeState": deepcopy(value)}


def activity_aim_snapshot(reader, bid):
    if type(bid) is not int or not 0 < bid <= 0xffffffff:
        raise ValueError("活动编号无效，未查询")
    value = reader.send(16603, {"bid": bid}, secs=6)
    validate_activity_aims(value, bid)
    reader.check()
    return value


def activity_aim_statuses(bid, cli_type):
    # ActionSevenChargePanel uses 3 for paid make-up, never a free claim.
    return ((0, 1, 2, 3) if type(bid) is int and bid == 991036
            and type(cli_type) is int and cli_type == 15 else (0, 1, 2))


def validate_activity_aims(value, bid):
    """Apply the same typed detail contract before display and scoped claims."""
    if (not isinstance(value, dict) or value.get("bid") != bid
            or any(not isinstance(key, str) or key.startswith("_") for key in value)
            or any(type(value.get(key)) is not int or not 0 <= value[key] <= 0xffffffff
                   for key in ("bid", "cli_type", "remain_sec", "finish"))
            or not isinstance(value.get("aim_list"), list)):
        raise ValueError("活动档位回包未确认，未当作无可领奖励")
    seen = set()
    for row in value["aim_list"]:
        if (not isinstance(row, dict) or type(row.get("aim")) is not int
                or not 0 <= row["aim"] <= 0xffffffff or row["aim"] in seen
                or type(row.get("status")) is not int
                or row["status"] not in activity_aim_statuses(bid, value["cli_type"])
                or not isinstance(row.get("aim_str"), str)
                or not isinstance(row.get("item_list"), list)
                or any(not isinstance(key, str) or key.startswith("_") for key in row)
                or any(not isinstance(item, dict)
                       or type(item.get("bid")) is not int or not 0 < item["bid"] <= 0xffffffff
                       or type(item.get("num")) is not int or not 0 <= item["num"] <= 0xffffffff
                       for item in row["item_list"])):
            raise ValueError("活动档位内容无效，未使用部分列表")
        seen.add(row["aim"])
        arguments = row.get("aim_args", [])
        if (not isinstance(arguments, list)
                or any(not isinstance(item, dict)
                       or type(item.get("aim_args_key")) is not int
                       or not 0 <= item["aim_args_key"] <= 255
                       or type(item.get("aim_args_val")) is not int
                       or not 0 <= item["aim_args_val"] <= 0xffffffff
                       or not isinstance(item.get("aim_args_str"), str)
                       for item in arguments)
                or len({item["aim_args_key"] for item in arguments}) != len(arguments)):
            raise ValueError("活动条件参数无效，未显示推测金额")
    if value["aim_list"] and not any(row["aim_str"].strip() or row["item_list"]
                                    for row in value["aim_list"]):
        raise ValueError("活动未提供可显示的通用档位，进度未确认")


class PinnedTaskBot:
    """Run an existing task on one borrowed connection without global patches."""

    def __init__(self, bot, reader, log):
        self.bot, self.reader, self.log = bot, reader, log
        self._client = _PinnedTaskClient(reader)

    @property
    def cli(self):
        self.reader.check()
        return self._client

    def __getattr__(self, name):
        self.reader.check()
        return getattr(self.bot, name)

    def ask(self, command, values=None, want=None, secs=6):
        from task_runner import probe_cmd
        if want is None:
            frames = probe_cmd(self.cli, command, values, secs=secs)
        else:
            self.cli.send(command, values or {})
            frames = self.cli.pump(seconds=secs, until=lambda code: code in want)
        self.reader.check()
        if want is not None and any(
                not isinstance(data, dict) or any(
                    not isinstance(key, str) or key.startswith("_") for key in data)
                for code, data in frames if code in want):
            raise ValueError("固定连接查询回包含异常标记，未应用或重发")
        return frames if want is None else [(code, data) for code, data in frames if code in want]


class _PinnedTaskClient:
    def __init__(self, reader):
        self.reader = reader

    def __getattr__(self, name):
        self.reader.check()
        return getattr(self.reader.client, name)

    def send(self, *args, **kwargs):
        return self.reader.call(self.reader.client.send, *args, **kwargs)

    def pump(self, **kwargs):
        return self.reader.call(self.reader.client.pump, **kwargs)
