"""Story Boss sweeps, not tower sweeps, with native quotas and observed rewards."""

from collections import Counter
from contextlib import contextmanager, ExitStack
from copy import deepcopy
import hashlib
import json
import os
from pathlib import Path
import re

from daily_rewards_runtime import _PinnedClaimSession, _options, _typed_reward_reply, _error
from paths import APP_DIR, res_path
from query_runtime import bag_snapshot_rows
from task_registry import TaskResult


RECEIPT_DIR = Path(APP_DIR) / "story_sweep_receipts"


def receipt_path(role):
    identity = list(role[:2])
    if (len(identity) != 2 or type(identity[0]) is not int or identity[0] <= 0
            or not isinstance(identity[1], str) or not identity[1]):
        raise ValueError("副本掃蕩角色身份不完整")
    key = hashlib.sha256(json.dumps(identity).encode()).hexdigest()
    return RECEIPT_DIR / (key + ".json")


def validate_pending(value):
    if value is None:
        return
    if (not isinstance(value, dict) or set(value) != {
            "day", "dun_id", "num", "auto_num", "stage_auto_num", "origin", "evidence"}
            or any(type(value[key]) is not int or value[key] < 0
                   for key in ("day", "dun_id", "num", "auto_num", "stage_auto_num"))
            or value["dun_id"] == 0 or value["num"] != 1
            or value["origin"] not in ("reservedBeforeSend", "importedUnknown")
            or not isinstance(value["evidence"], dict)
            or any(not isinstance(key, str) or not isinstance(digest, str)
                   or not re.fullmatch(r"[a-f0-9]{64}", digest)
                   for key, digest in value["evidence"].items())
            or (value["origin"] == "importedUnknown") != bool(value["evidence"])):
        raise ValueError("副本掃蕩待核实收据无效，未发送")


def read_receipt(role):
    path = receipt_path(role)
    if not path.exists():
        return {"version": 1, "role": list(role[:2]), "pending": None}
    with path.open("rb") as source:
        raw = source.read(65537)
    if len(raw) > 65536:
        raise ValueError("副本掃蕩本地收据过大，未发送")
    value = json.loads(raw.decode("utf-8"))
    if (not isinstance(value, dict) or set(value) - {"administrativeDispositions"} != {"version", "role", "pending"}
            or type(value["version"]) is not int or value["version"] != 1
            or not isinstance(value["role"], list) or len(value["role"]) != 2
            or type(value["role"][0]) is not int or value["role"] != list(role[:2])):
        raise ValueError("副本掃蕩本地收据身份或结构无效，未发送")
    validate_pending(value["pending"])
    from historical_other_terminal import pending_archive
    pending_archive(value, validate_pending)
    return value


@contextmanager
def receipt(role):
    path = receipt_path(role)
    path.parent.mkdir(parents=True, exist_ok=True)
    lock = path.with_suffix(".lock")
    try:
        handle = lock.open("x", encoding="utf-8")
    except FileExistsError:
        raise RuntimeError("副本掃蕩已有执行或遗留锁，请先核实；未发送")
    try:
        saved = read_receipt(role)

        def write(pending):
            validate_pending(pending)
            updated = dict(saved, pending=deepcopy(pending))
            temporary = path.with_suffix(".tmp")
            with temporary.open("w", encoding="utf-8") as output:
                json.dump(updated, output, ensure_ascii=False, indent=2)
                output.flush()
                os.fsync(output.fileno())
            temporary.replace(path)
            saved.update(updated)

        yield saved, write
    finally:
        handle.close()
        lock.unlink()


def load_rules():
    from parse_proto_mate import parse
    text = Path(res_path("src_lua/config/dungeon_data.lua")).read_text(encoding="utf-8-sig")

    def table(name):
        match = re.search(r"Config\.DungeonData\." + name + r"\s*=\s*(?=\{)", text)
        if not match:
            raise ValueError("副本掃蕩原生配置缺失")
        return parse(text, match.end())[0]

    constants, raw = table("data_drama_const"), table("data_drama_dungeon_info_table")
    rules = {name: constants[key]["val"] for name, key in (
        ("free", "free_swap"), ("daily", "swap_time"),
        ("perStage", "swap_times_max"), ("ticket", "swap_item"))}
    if any(type(value) is not int or value < 0 for value in rules.values()) or not rules["ticket"]:
        raise ValueError("副本掃蕩限额或道具配置无效")
    stages = {}
    for ident, source in raw.items():
        value, _ = parse(source, 0)
        if len(value) != 20 or value[4] != ident or value[7] not in (0, 1):
            raise ValueError("副本掃蕩关卡配置结构改变")
        stages[ident] = {"name": value[0], "mode": value[1], "chapter": value[2],
                         "boss": value[7] == 1}
    if len(stages) != 680:
        raise ValueError("副本掃蕩关卡配置数量改变")
    return dict(rules, stages=stages)


def state(codec, reply, rules):
    value = deepcopy(_typed_reward_reply(codec, 13000, reply))
    if value["auto_num"] > rules["daily"] or value["auto_num_max"] > 255:
        raise ValueError("副本掃蕩今日计数无效")
    seen_modes, rows = set(), {}
    for mode in value["mode_list"]:
        if not mode["mode"] or mode["mode"] in seen_modes:
            raise ValueError("副本掃蕩难度重复或无效")
        seen_modes.add(mode["mode"])
        chapters = set()
        for chapter in mode["chapter_list"]:
            ident = chapter["chapter_id"]
            if not ident or ident in chapters or chapter["status"] not in (0, 1, 2, 3):
                raise ValueError("副本掃蕩章节状态重复或无效")
            chapters.add(ident)
            for row in chapter["dun_list"]:
                config = rules["stages"].get(row["dun_id"])
                if (config is None or config["mode"] != mode["mode"] or config["chapter"] != ident
                        or row["dun_id"] in rows or row["status"] not in (0, 1, 2, 3)
                        or row["auto_num"] > min(rules["perStage"], value["auto_num_max"])):
                    raise ValueError("副本掃蕩关卡身份、状态或计数无效")
                rows[row["dun_id"]] = row
    return value, rows


def choose(base, rows, rules, use_max):
    candidates = [row for ident, row in rows.items() if row["status"] == 3
                  and rules["stages"][ident]["boss"] and ident <= base["max_dun_id"]
                  and row["auto_num"] < min(rules["perStage"], base["auto_num_max"])
                  and (use_max or ident == base["dun_id"])]
    return max(candidates, key=lambda row: row["dun_id"]) if candidates else None


class Session(_PinnedClaimSession):
    def __init__(self, reader, stop):
        super().__init__(reader, stop, "副本掃蕩")
        self.codec = self.reader.client.codec
        now = self.reader.client.now()
        if type(now) is not int or now < 0:
            raise ValueError("副本掃蕩服务器时间未确认")
        self.day = (now + 28800) // 86400

    def check(self):
        super().check()
        now = self.reader.client.now()
        if type(now) is not int or now < 0 or (now + 28800) // 86400 != self.day:
            raise RuntimeError("副本掃蕩已跨日或时间无效，未继续")

    def request(self, command, values=None):
        reply = self.query(command, values)
        return deepcopy(_typed_reward_reply(self.codec, command, reply))

    def snapshot(self, rules):
        base, rows = state(self.codec, self.request(13000), rules)
        quick = self.request(13006)
        if any(quick[key] != base[key] for key in ("auto_num", "auto_num_max")):
            raise ValueError("副本掃蕩两个原生计数不一致，未发送")
        return base, rows, quick

    def resources(self):
        from task_feature import ASSET_NAME2ID
        from nvshen_bot import valid_asset_snapshot
        balances, seen = Counter(), set()
        for command in (10500, 10501, 10502, 10503):
            page = self.request(command)
            for row in bag_snapshot_rows(page):
                identity = command, row["id"]
                if identity in seen:
                    raise ValueError("副本掃蕩背包物品重复")
                seen.add(identity)
                balances[row["base_id"]] += row["quantity"]
        money = self.reader.assets(refresh=True, secs=6)
        self.check()
        if not valid_asset_snapshot(money):
            raise ValueError("副本掃蕩资源快照缺失")
        for name, bid in ASSET_NAME2ID.items():
            if name in money:
                balances[bid] = money[name]
        return balances, money


def run_sweep(reader, params=None, log=None, stop=None):
    summary = {"kind": "storySweep", "swept": 0, "free": 0, "tickets": 0, "unknownWrite": False}
    session, records, log = None, [], log or (lambda _: None)

    def result(ok, detail, preview=False):
        return TaskResult(ok, summary["swept"], detail,
                          [summary] + (session.records if session else records),
                          skipped=preview, idle=ok and not preview and not summary["swept"])
    def run(stack):
        nonlocal session
        ps = _options(params, ("dry_run", "use_max", "allow_tickets"))
        maximum = ps.get("times", 1)
        if type(maximum) is not int or not 0 <= maximum <= 99:
            raise ValueError("副本掃蕩次数必须为0至99的整数")
        if maximum == 0:
            return result(True, "副本掃蕩次数为零，未查询或操作", True)
        rules = load_rules()
        session = Session(reader, stop)
        session.check()
        preview = ps.get("dry_run", True)
        if preview:
            saved, write = read_receipt(session.identity), None
        else:
            saved, write = stack.enter_context(receipt(session.identity))
        if saved["pending"] is not None:
            summary.update(unknownWrite=True, pendingReceipt=deepcopy(saved["pending"]))
            if not preview:
                raise RuntimeError("副本掃蕩存在历史结果未知的请求，需先人工核实；未重发")
        base, rows, quick = session.snapshot(rules)
        target = choose(base, rows, rules, ps.get("use_max", True))
        summary.update(before=deepcopy(base), selected=deepcopy(target))
        if preview:
            note = "；有历史待核实请求，执行已锁定" if saved["pending"] else ""
            return result(True, "副本掃蕩仅预览；未扫蕩剧情关卡或通天塔" + note, True)
        if target is None:
            return result(True, "副本掃蕩没有符合条件的已通关Boss关卡；未挑战新关")
        for _ in range(maximum):
            session.check()
            fresh, current_rows, current_quick = session.snapshot(rules)
            if fresh != base or current_rows.get(target["dun_id"]) != target or current_quick != quick:
                raise ValueError("副本掃蕩关卡或次数已变化，未使用旧状态")
            global_left = min(rules["daily"], base["auto_num_max"]) - base["auto_num"]
            stage_left = min(rules["perStage"], base["auto_num_max"]) - target["auto_num"]
            if min(global_left, stage_left) <= 0:
                break
            free = base["auto_num"] < rules["free"]
            if not free and not ps.get("allow_tickets", False):
                break
            before, money = session.resources()
            if not free and before[rules["ticket"]] <= 0:
                break
            idle = session.request(20030)
            if idle["is_in_combat"] != 0:
                raise ValueError("副本掃蕩当前有战斗，未执行或退出")
            final_base, final_rows, final_quick = session.snapshot(rules)
            if (final_base != base or final_rows.get(target["dun_id"]) != target
                    or final_quick != quick):
                raise ValueError("副本掃蕩发包前状态变化，未使用旧状态")
            session.check()
            for terminal in saved.get("administrativeDispositions", []):
                original = terminal["original"]
                if (session.day < original["day"] or session.day == original["day"]
                        and original["dun_id"] == target["dun_id"]
                        and original["auto_num"] == base["auto_num"]
                        and original["stage_auto_num"] == target["auto_num"]):
                    raise RuntimeError("副本掃蕩原未知请求已人工终止，当前次数仍相同；未重发")
            write({"day": session.day, "dun_id": target["dun_id"], "num": 1,
                   "auto_num": base["auto_num"], "stage_auto_num": target["auto_num"],
                   "origin": "reservedBeforeSend", "evidence": {}})
            cursor = len(session.reader.client.frames)
            summary["unknownWrite"] = True
            ack = session.request(13005, {"dun_id": target["dun_id"], "num": 1})
            record = session.records[-1]
            if ack["code"] == 0 and ack["dun_id"] == target["dun_id"] and ack["num"] == 1:
                write(None)
                summary["unknownWrite"] = False
                raise ValueError("副本掃蕩被拒绝，未重发或改用其它玩法")
            if (ack["code"] != 1 or ack["dun_id"] != target["dun_id"]
                    or ack["num"] != 1 or not ack["items"]):
                raise ValueError("副本掃蕩受理身份或奖励缺失，未重发")
            expected = deepcopy(base)
            expected["auto_num"] += 1
            for mode in expected["mode_list"]:
                for chapter in mode["chapter_list"]:
                    for row in chapter["dun_list"]:
                        if row["dun_id"] == target["dun_id"]:
                            row["auto_num"] += 1
            after_base, after_rows, after_quick = session.snapshot(rules)
            if after_base != expected or any(
                    after_quick[key] != quick[key] + (key == "auto_num") for key in quick):
                raise ValueError("副本掃蕩次数或关卡未独立确认")
            after, new_money = session.resources()
            delta = Counter()
            for item in ack["items"]:
                if not item["bid"] or not item["num"]:
                    raise ValueError("副本掃蕩奖励条目无效")
                delta[item["bid"]] += item["num"]
            if not free:
                delta[rules["ticket"]] -= 1
            from task_feature import ASSET_NAME2ID
            fields = {bid: name for name, bid in ASSET_NAME2ID.items()}
            asset_awards = {bid for bid in delta if bid in fields}
            if asset_awards:
                pushes = [raw for cmd, raw in session.reader.client.frames[cursor:] if cmd == 10302]
                latest = pushes[-1] if pushes else None
                if isinstance(latest, bytes):
                    latest = session.codec.decode(10302, latest)
                _typed_reward_reply(session.codec, 10302, latest)
                if any(latest[fields[bid]] != new_money[fields[bid]] for bid in asset_awards):
                    raise ValueError("副本掃蕩奖励没有匹配本次新资源推送")
            if (any(after[bid] != before[bid] + amount for bid, amount in delta.items())
                    or after[rules["ticket"]] != before[rules["ticket"]] + delta[rules["ticket"]]
                    or any(new_money[key] != money[key] + delta[bid]
                           for key, bid in (("gold", 3), ("red_gold", 4)))):
                raise ValueError("副本掃蕩奖励到账或实际消耗未独立确认")
            record.update(confirmed=True, beforeBalances=dict(before), afterBalances=dict(after),
                          after=deepcopy(after_base), free=free)
            write(None)
            summary["unknownWrite"] = False
            summary["swept"] += 1
            summary["free" if free else "tickets"] += 1
            base, rows, quick = after_base, after_rows, after_quick
            target = rows[target["dun_id"]]
            summary["after"] = deepcopy(base)
            log(f"  副本掃蕩 {rules['stages'][target['dun_id']]['name']}："
                f"已确认{summary['swept']}次，免费{summary['free']}、扫荡券{summary['tickets']}")
        return result(True, f"副本掃蕩确认{summary['swept']}次；免费{summary['free']}、"
                      f"扫荡券{summary['tickets']}，未购买或使用钻石")
    try:
        with ExitStack() as stack:
            return run(stack)
    except Exception as error:
        return result(False, "副本掃蕩未完成：" + _error(error))
