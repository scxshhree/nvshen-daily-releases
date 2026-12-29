"""Native replay interactions, with bounded free actions and fresh confirmation."""

from query_runtime import QueryReader, validate_fields
from task_registry import TaskResult

# VideoData.data_const / VedioConst.ReqVedioDataNum.
DAILY_LIKES = 3
COLLECTION_LIMIT = 30
PAGE_SIZE = 30
MAX_PAGES = 3


def validate(codec, command, value):
    fields = codec.recv.get(str(command))
    if not isinstance(fields, list) or not fields:
        raise ValueError("錄像館协议结构缺失")
    validate_fields(fields, value)
    return value


def daily_count(codec, value):
    value = validate(codec, 19906, value)
    if value["like"] > DAILY_LIKES:
        raise ValueError("錄像館今日点赞数超出原生每日上限")
    return value["like"]


def identity(row):
    server = row["a_srv_id"]
    if row["combat_type"] == 31:
        routes = [item for item in row["ext"] if item["key"] == 1]
        if len(routes) != 1:
            raise ValueError("錄像館跨服冠军录像路由未确认")
        server = routes[0]["str"] or server
    if row["id"] <= 0 or not server or row["combat_type"] <= 0:
        raise ValueError("錄像館录像身份不完整")
    return row["id"], server, row["combat_type"]


def replay_rows(codec, command, value, *, start=1):
    value = validate(codec, command, value)
    expected_type = 1 if command == 19902 else 99
    if value["type"] != expected_type:
        raise ValueError("錄像館返回了其它页面")
    if command == 19902 and (
            value["cond_type"] != 0 or value["start"] != start
            or value["num"] != PAGE_SIZE or len(value["replay_list"]) > PAGE_SIZE
            or value["len"] < start - 1 + len(value["replay_list"])):
        raise ValueError("錄像館分页或筛选条件不匹配")
    rows = {}
    for row in value["replay_list"]:
        key = identity(row)
        if key in rows or row["flag"] not in (0, 1) or row["is_collect"] not in (0, 1):
            raise ValueError("錄像館录像重复或互动状态无效")
        if command == 19901 and row["is_collect"] != 1:
            raise ValueError("錄像館收藏列表含未收藏条目")
        rows[key] = row
    if command == 19901 and len(rows) > COLLECTION_LIMIT:
        raise ValueError("錄像館收藏数超出原生上限")
    return rows


class ReplaySession:
    def __init__(self, reader, stop):
        self.reader = QueryReader(reader, stop)
        self.bot = self.reader.bot
        self.role = tuple((getattr(self.bot, "role", {}) or {}).get(key)
                          for key in ("rid", "srv_id", "name"))
        self.records = []
        self.day = None

    def check(self):
        self.reader.check()
        if (getattr(self.reader.client, "_transport_err", None)
                or self.role != tuple((getattr(self.bot, "role", {}) or {}).get(key)
                                      for key in ("rid", "srv_id", "name"))):
            raise RuntimeError("錄像館连接异常或角色已变化，未继续操作")
        now = self.reader.client.now()
        if type(now) is not int or now < 0:
            raise ValueError("錄像館服务器时间未确认")
        day = (now + 8 * 3600) // 86400
        if self.day is not None and day != self.day:
            raise RuntimeError("錄像館日重置已跨日，未使用旧次数继续操作")
        self.day = day

    def query(self, command, values=None):
        self.check()
        record = {"cmd": command, "vals": dict(values or {}), "reply": None, "confirmed": False}
        self.records.append(record)
        reply = self.reader.send(command, values or {}, secs=6)
        record["reply"] = reply
        self.check()
        return validate(self.reader.client.codec, command, reply)


def run_replays(reader, params=None, log=None, stop=None):
    session = ReplaySession(reader, stop)
    log = log or (lambda _: None)
    summary = {"kind": "replayInteractions", "likes": 0, "collections": 0,
               "dailyBefore": None, "dailyAfter": None}

    def result(ok, detail, **flags):
        return TaskResult(ok, summary["likes"] + summary["collections"],
                          detail, [summary] + session.records, **flags)

    try:
        ps = {} if params is None else params
        if not isinstance(ps, dict) or any(
                key in ps and type(ps[key]) is not bool for key in ("like", "collect", "dry_run")):
            raise ValueError("錄像館开关必须为明确的布尔值")
        maximum = ps.get("max_like", DAILY_LIKES)
        if type(maximum) is not int or not 0 <= maximum <= 20:
            raise ValueError("錄像館本轮点赞上限无效")
        like, collect, dry = ps.get("like", True), ps.get("collect", False), ps.get("dry_run", False)
        session.check()
        if not like and not collect:
            return result(True, "錄像館互动已关闭；未查询或操作", idle=True)
        codec = session.reader.client.codec
        current = daily_count(codec, session.query(19906))
        summary["dailyBefore"] = summary["dailyAfter"] = current
        budget = min(maximum, DAILY_LIKES - current) if like else 0
        if not budget and not collect:
            return result(True, f"錄像館今日点赞 {current}/{DAILY_LIKES}；未重复提交",
                          skipped=dry, idle=not dry)
        seen, first, exhausted = set(), None, False
        for page in range(MAX_PAGES):
            start = 1 + page * PAGE_SIZE
            hall = session.query(19902, {
                "type": 1, "cond_type": 0, "start": start, "num": PAGE_SIZE})
            rows = replay_rows(codec, 19902, hall, start=start)
            if not rows and start - 1 < hall["len"]:
                raise ValueError("錄像館尚有录像但本次页面为空，未当作全部完成")
            if first is None and rows:
                first = next(iter(rows.values()))
            for key, row in rows.items():
                if key in seen:
                    continue
                seen.add(key)
                if dry or not budget or row["flag"] != 0:
                    continue
                ident, server, combat = key
                reply = session.query(19903, {"id": ident, "srv_id": server, "combat_type": combat})
                record = session.records[-1]
                record["beforeCount"] = current
                if reply["code"] != 1 or reply["id"] != ident:
                    raise ValueError("錄像館点赞被拒绝或录像不匹配，未重发")
                after = daily_count(codec, session.query(19906))
                record["afterCount"] = after
                if after != current + 1:
                    raise ValueError("錄像館点赞后今日次数未精确增加一，未继续")
                record["confirmed"] = True
                current, budget = after, budget - 1
                summary["likes"] += 1
                summary["dailyAfter"] = current
                log(f"  錄像館点赞已确认，今日 {current}/{DAILY_LIKES}")
            exhausted = start - 1 + len(rows) >= hall["len"]
            if dry or not budget or exhausted:
                break
        if budget and not exhausted and not dry:
            raise RuntimeError("錄像館本轮分页上限已到，仍有未检查录像；确认部分保留")
        if collect and not dry and first is not None:
            key = identity(first)
            before = replay_rows(codec, 19901, session.query(19901, {"type": 99}))
            if key not in before:
                if len(before) >= COLLECTION_LIMIT:
                    raise RuntimeError("錄像館收藏已满，未删除现有收藏或继续提交")
                ident, server, combat = key
                reply = session.query(19904, {
                    "id": ident, "srv_id": server, "combat_type": combat, "type": 1})
                record = session.records[-1]
                if reply["code"] != 1 or reply["id"] != ident or reply["type"] != 1:
                    raise ValueError("錄像館收藏被拒绝或录像不匹配，未重发")
                after = replay_rows(codec, 19901, session.query(19901, {"type": 99}))
                if set(after) != set(before) | {key}:
                    raise ValueError("錄像館收藏列表未独立确认或现有收藏变化，未继续")
                record["confirmed"] = True
                summary["collections"] = 1
        detail = (f"錄像館确认点赞 {summary['likes']} 次、收藏 {summary['collections']} 条；"
                  f"今日点赞 {current}/{DAILY_LIKES}")
        if budget:
            detail += "；当前页面没有更多未点赞录像"
        return result(True, detail, skipped=dry,
                      idle=not dry and not summary["likes"] and not summary["collections"])
    except Exception as error:
        detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        return result(False, detail)
