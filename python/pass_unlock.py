"""Native junior unlocks and owned pass rewards with durable resource accounting."""

from collections import Counter
from contextlib import contextmanager, ExitStack
from copy import deepcopy
import hashlib
import json
import os
from pathlib import Path
from uuid import uuid4

import battlepass_runtime as BP
from daily_rewards_runtime import _PinnedClaimSession, _options, _typed_reward_reply, _error
from nvshen_bot import valid_asset_snapshot
from paths import APP_DIR, res_path
from pyramid_free import holiday_assets
from query_runtime import bag_snapshot_rows
from task_registry import TaskResult

UNLOCKS = {29331: 29332, 29620: 29621}
RECEIPT_DIR = Path(APP_DIR) / "pass_unlock_receipts"


def load_config():
    value = json.loads(Path(res_path("battlepass_cfg.json")).read_text(encoding="utf-8"))["diamondUnlocks"]
    if not isinstance(value, dict) or set(value) != {"holiday", "meme", "assetFields"}:
        raise ValueError("初級戰令钻石价格与奖励配置缺失")
    for key, row in [("meme", value["meme"]), *value["holiday"].items()]:
        if (not isinstance(row, dict) or set(row) != {"cost", "rewards"}
                or not isinstance(row["cost"], list) or len(row["cost"]) != 2
                or row["cost"][0] != 3 or type(row["cost"][0]) is not int
                or type(row["cost"][1]) is not int or not 0 < row["cost"][1] <= 10000
                or not isinstance(row["rewards"], dict) or not row["rewards"]):
            raise ValueError("初級戰令只支持已核对的钻石价格")
        if key != "meme" and (not key.isdecimal() or int(key) <= 0):
            raise ValueError("初級戰令分组身份无效")
        for ident, tier in row["rewards"].items():
            if (not ident.isdecimal() or int(ident) <= 0 or not isinstance(tier, dict)
                    or set(tier) != {"need", "items", "seniorItems"} or type(tier["need"]) is not int
                    or tier["need"] <= 0 or any(not isinstance(tier[key], list) or not tier[key]
                                              for key in ("items", "seniorItems"))):
                raise ValueError("初級戰令档位配置无效")
            for item in tier["items"] + tier["seniorItems"]:
                if (not isinstance(item, list) or len(item) != 2
                        or any(type(number) is not int or number <= 0 for number in item)):
                    raise ValueError("初級戰令奖励物品无效")
    if (not isinstance(value["assetFields"], dict) or any(
            not key.isdecimal() or not isinstance(name, str) or not name
            for key, name in value["assetFields"].items())):
        raise ValueError("初級戰令资产映射无效")
    return value


def plan_unlock(command, before, maximum=50, max_cost=200, allow_meme=False, config=None,
                *, allow_gem_essence=False):
    if command not in UNLOCKS:
        raise ValueError("不是已核对的初級戰令")
    config = load_config() if config is None else config
    if before["junior_status"] or not before["end_time"]:
        return None
    rules = (config["holiday"].get(str(before["group_id"])) if command == 29331 else config["meme"])
    if rules is None:
        raise ValueError("初級戰令当前分组价格未核对")
    if any(row["status1"] for row in before["reward_list"]):
        raise ValueError("初級戰令锁定状态与已领奖记录冲突")
    ids = [int(ident) for ident, tier in rules["rewards"].items() if tier["need"] <= before["activity"]]
    items = Counter()
    for ident in ids:
        for bid, count in rules["rewards"][str(ident)]["items"]:
            items[bid] += count
    refund, cost = items.get(3, 0), rules["cost"][1]
    policy = ("immediate-diamond-return" if refund >= cost and (
        refund > cost or any(bid != 3 for bid in items)) else
        "user-authorized-meme-resources" if command == 29620 and allow_meme and items else
        "user-authorized-gem-essence" if command == 29331 and allow_gem_essence
        and before["group_id"] == 22 and cost == 100 and items == {204100100: 10000} else None)
    if not policy or not ids or len(ids) > maximum or cost > max_cost:
        return None
    if before["senior_status"] == 1:
        for row in before["reward_list"]:
            if row["reward_id"] in ids and row["status2"] == 0:
                for bid, count in rules["rewards"][str(row["reward_id"])]["seniorItems"]:
                    items[bid] += count
    return {"query": command, "unlock": UNLOCKS[command],
            "group": before.get("group_id", 0), "cost": cost, "rewardIds": sorted(ids),
            "items": dict(items), "diamondReturn": items.get(3, 0), "policy": policy}


def plan_claim(command, before, maximum=50, config=None):
    config = load_config() if config is None else config
    if (command not in UNLOCKS or not (before["junior_status"] or before["senior_status"])
            or not before["end_time"] or maximum == 0):
        return None
    rules = config["holiday"].get(str(before["group_id"])) if command == 29331 else config["meme"]
    if rules is None:
        raise ValueError("初級戰令当前分组奖励未核对")
    ids = [values["reward_id"] for _, values in BP.ready(command, before)][:maximum]
    if not ids:
        return None
    items = Counter()
    for ident in ids:
        row = next(row for row in before["reward_list"] if row["reward_id"] == ident)
        for status, flag, key in (("junior_status", "status1", "items"),
                                  ("senior_status", "status2", "seniorItems")):
            if before[status] == 1 and row[flag] == 0:
                for bid, count in rules["rewards"][str(ident)][key]:
                    items[bid] += count
    return {"query": command, "unlock": None, "group": before.get("group_id", 0),
            "cost": 0, "rewardIds": ids, "items": dict(items),
            "diamondReturn": items.get(3, 0),
            "policy": ("already-unlocked-earned-junior" if before["senior_status"] == 0 else
                       "already-unlocked-earned-tracks")}


def claimed_tracks(value):
    return {track: sorted(row["reward_id"] for row in value["reward_list"] if row[flag] == 1)
            for track, flag in (("junior", "status1"), ("senior", "status2"))}


def completed_tracks(role, previous, codec):
    if "tracks" in previous:
        return previous["tracks"]
    # Older receipts lack track identities. Only their original completed
    # delivery journal can distinguish a new senior reward from a rollback.
    matches = []
    directory = RECEIPT_DIR / "evidence" / receipt_path(role).stem
    for path in directory.glob("*.json"):
        try:
            with path.open("rb") as source:
                raw = source.read(1048577)
            if len(raw) > 1048576:
                continue
            journal = json.loads(raw)
            events, plan = journal["events"], journal["plan"]
            if (journal.get("version") != 1 or journal["role"] != list(role[:2])
                    or plan["query"] != previous["query"] or plan["group"] != previous["group"]
                    or events[-1]["kind"] != "completed"
                    or events[-1]["verifiedResourceDelivery"] is not True
                    or events[-2]["kind"] != "delivery-verified"
                    or events[-2]["verifiedResourceDelivery"] is not True):
                continue
            claims = [event for event in events if event["kind"] == "claim-verified"]
            if (not claims or claims[-1]["token"] != previous
                    or [event["token"]["reward_id"] for event in claims] != plan["rewardIds"]
                    or events[-1]["confirmedClaims"] != len(claims)):
                continue
            after = BP.state(codec, previous["query"], claims[-1]["state"])
            if (after.get("group_id", 0) != previous["group"]
                    or abs(claims[-1]["serverTime"] + after["end_time"] - previous["end_time"]) > 3):
                continue
            matches.append(claimed_tracks(after))
        except (OSError, ValueError, KeyError, TypeError, IndexError):
            continue
    return matches[0] if len(matches) == 1 else None


def receipt_path(role):
    if (len(role) < 2 or type(role[0]) is not int or role[0] <= 0
            or not isinstance(role[1], str) or not role[1]):
        raise ValueError("初級戰令角色身份无效")
    return RECEIPT_DIR / (hashlib.sha256(json.dumps(list(role[:2])).encode()).hexdigest() + ".json")


def _validate(value, role):
    if (not isinstance(value, dict) or set(value) - {"administrativeDispositions"} != {"version", "role", "pending", "completed"}
            or type(value["version"]) is not int or value["version"] != 1
            or value["role"] != list(role[:2]) or not isinstance(value["role"], list)
            or type(value["role"][0]) is not int or not isinstance(value["completed"], dict)):
        raise ValueError("初級戰令收据身份或结构无效")
    def period(row, completed=False):
        fields = {"query", "group", "end_time", "day", "stage", "reward_id"}
        if completed and isinstance(row, dict) and "tracks" in row:
            fields.add("tracks")
            tracks = row["tracks"]
            if (not isinstance(tracks, dict) or set(tracks) != {"junior", "senior"}
                    or any(not isinstance(ids, list)
                           or any(type(ident) is not int or not 0 < ident <= 65535 for ident in ids)
                           or ids != sorted(set(ids)) for ids in tracks.values())):
                return False
        return (isinstance(row, dict) and set(row) == fields
                and all(type(row[key]) is int and row[key] >= 0
                        for key in ("query", "group", "end_time", "day", "reward_id"))
                and row["query"] in UNLOCKS and row["end_time"] > 0
                and row["stage"] in ("activate", "claim")
                and (row["query"] == 29620 and row["group"] == 0
                     or row["query"] == 29331 and row["group"] > 0))
    if value["pending"] is not None and not period(value["pending"]):
        raise ValueError("初級戰令待核实记录无效")
    from historical_other_terminal import pending_archive
    pending_archive(value, period)
    for key, row in value["completed"].items():
        if key not in ("29331", "29620") or not period(row, completed=True) or str(row["query"]) != key:
            raise ValueError("初級戰令完成记录无效")
    return value


def read_receipt(role):
    path = receipt_path(role)
    if not path.exists():
        return {"version": 1, "role": list(role[:2]), "pending": None, "completed": {}}
    with path.open("rb") as source:
        raw = source.read(131073)
    if len(raw) > 131072:
        raise ValueError("初級戰令收据超过大小上限")
    return _validate(json.loads(raw.decode("utf-8")), role)


def pending_activation_accounting(role, entries, now):
    """Match a stopped activation to its original reservation without releasing its receipt."""
    from expired_game_receipts import receipt_lock

    path = receipt_path(role)
    if not path.is_file():
        return None
    matches = []
    try:
        with receipt_lock(path) as locked:
            if not locked:
                return None
            token = read_receipt(role)["pending"]
            if not token or token["stage"] != "activate" or token["reward_id"] != 0:
                return None
            for source in (path.parent / "evidence" / path.stem).glob("*.json"):
                raw = source.read_bytes()
                journal = json.loads(raw)
                if (journal.get("version") != 1 or journal.get("role") != list(role)
                        or not journal.get("events") or journal["events"][0].get("token") != token):
                    continue
                plan, events = journal["plan"], journal["events"]
                created = events[0]["serverTime"]
                expected_plan = plan_unlock(token["query"], journal["before"],
                                            allow_meme=True, allow_gem_essence=True)
                if (events[0]["kind"] != "reserved" or type(created) is not int
                        or (created + 28800) // 86400 != token["day"]
                        or created > now or abs(created + journal["before"]["end_time"] - token["end_time"]) > 3
                        or plan["query"] != token["query"] or plan["group"] != token["group"]
                        or journal["before"]["junior_status"] != 0
                        or plan != json.loads(json.dumps(expected_plan))):
                    continue
                for ident, day, cost, reserved_at in entries:
                    if ((ident, day, cost) == (journal.get("ledgerId"), token["day"], plan["cost"])
                            and abs(created - reserved_at) <= 5):
                        matches.append((ident, cost, hashlib.sha256(raw).hexdigest()))
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        return None
    return matches[0] if len(matches) == 1 else None


def _write_evidence(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_suffix(".tmp")
    with temporary.open("w", encoding="utf-8") as output:
        json.dump(value, output, ensure_ascii=False, indent=2)
        output.flush()
        os.fsync(output.fileno())
    temporary.replace(path)


@contextmanager
def receipt(role):
    path = receipt_path(role)
    path.parent.mkdir(parents=True, exist_ok=True)
    lock = path.with_suffix(".lock")
    try:
        handle = lock.open("x", encoding="utf-8")
    except FileExistsError:
        raise RuntimeError("初級戰令已有执行或遗留锁，未购买")
    try:
        saved = read_receipt(role)
        def write(pending, completed=None):
            value = dict(saved, pending=deepcopy(pending),
                         completed=deepcopy(saved["completed"] if completed is None else completed))
            _validate(value, role)
            temporary = path.with_suffix(".tmp")
            with temporary.open("w", encoding="utf-8") as output:
                json.dump(value, output, ensure_ascii=False, indent=2)
                output.flush()
                os.fsync(output.fileno())
            temporary.replace(path)
            saved.update(value)
        yield saved, write
    finally:
        handle.close()
        lock.unlink()


def run_unlock(reader, command, params=None, log=None, stop=None, *, claim_only=False):
    log = log or (lambda _: None)
    summary = {"kind": "diamond-pass-unlock", "confirmedUnlocks": 0, "confirmedClaims": 0,
               "unknownWrite": False, "previewOnly": True, "cashPurchase": False}
    session = None
    def result(ok, text, preview=False):
        return TaskResult(ok, summary["confirmedClaims"], text,
                          [summary] + (session.records if session else []),
                          skipped=preview, idle=ok and not preview and not summary["confirmedClaims"])
    try:
        ps = _options(params, ("execute", "allow_meme_resources", "allow_gem_essence"))
        maximum, max_cost = ps.get("max_claim", 50), ps.get("max_unlock_cost", 200)
        if (type(maximum) is not int or not 0 <= maximum <= 50
                or type(max_cost) is not int or not 0 <= max_cost <= 10000
                or command not in UNLOCKS or stop is not None and not callable(stop)):
            raise ValueError("初級戰令执行设置无效")
        session = _PinnedClaimSession(reader, stop, "初級戰令")
        client, codec = session.reader.client, session.reader.client.codec
        now = client.now()
        if type(now) is not int or now < 0:
            raise ValueError("初級戰令服务器时间无效")
        day, deadline = (now + 28800) // 86400, [None]
        def check():
            session.check()
            current = client.now()
            if (type(current) is not int or current < 0 or (current + 28800) // 86400 != day
                    or deadline[0] is not None and current >= deadline[0]):
                raise RuntimeError("初級戰令跨日、过期或会话变化，未继续")
        def query(code, values=None):
            check()
            reply = _typed_reward_reply(codec, code, session.query(code, values))
            check()
            return deepcopy(reply)
        def state():
            return BP.state(codec, command, query(command))
        def snapshot(since=None):
            items = Counter()
            for code in (10500, 10501, 10502, 10503):
                for item in bag_snapshot_rows(query(code)):
                    items[item["base_id"]] += item["quantity"]
            check()
            pushes = [(index, raw) for index, (code, raw) in enumerate(client.frames) if code == 10302]
            if not pushes or since is not None and pushes[-1][0] < since:
                raise ValueError("初級戰令没有本次操作后的新资产推送")
            raw = pushes[-1][1]
            money = raw if isinstance(raw, dict) else codec.decode(10302, raw)
            if not valid_asset_snapshot(money):
                raise ValueError("初級戰令资产快照无效")
            return {"items": dict(items), "money": deepcopy(money), "holiday": holiday_assets(client)}
        def balance(resource):
            return resource["money"]["gold"] + resource["money"]["red_gold"]

        saved = read_receipt(session.identity)
        if saved["pending"] is not None:
            summary.update(unknownWrite=True, pendingReceipt=deepcopy(saved["pending"]))
            raise RuntimeError("初級戰令存在历史未确认操作，未购买或重领")
        before = state()
        config = load_config()
        def make_plan(value):
            return (plan_claim(command, value, maximum, config) if claim_only else
                    plan_unlock(command, value, maximum, max_cost,
                                ps.get("allow_meme_resources", False), config,
                                allow_gem_essence=ps.get("allow_gem_essence", False)))
        plan = make_plan(before)
        summary.update(before=before, plan=plan)
        preview = not ps.get("execute", False)
        if plan is None or preview:
            return result(True, BP.NAMES[command] + ("：仅预览，未开通" if preview else
                          "：已开通或不满足当前收益与预算条件，未购买"), preview)
        end = client.now() + before["end_time"]
        deadline[0] = end
        for terminal in saved.get("administrativeDispositions", []):
            original = terminal["original"]
            if original["query"] == command and end <= original["end_time"] + 3:
                raise RuntimeError("初級戰令原未知周期已人工终止，未重发；须读取更新周期")
        previous = saved["completed"].get(str(command))
        if previous and end <= previous["end_time"] + 3:
            if end < previous["end_time"] - 3 or previous["group"] != plan["group"]:
                raise RuntimeError("初級戰令本期已有确认记录，未重复购买")
            tracks = completed_tracks(session.identity, previous, codec)
            if not claim_only and (tracks is None or tracks["junior"]):
                raise RuntimeError("初級戰令本期已有确认记录，未重复购买")
            if tracks is None:
                if any(ident <= previous["reward_id"] for ident in plan["rewardIds"]):
                    raise RuntimeError("戰令旧收据缺少可核对的奖励轨道证据，未重复领取")
            elif any(not set(ids).issubset(claimed_tracks(before)[track])
                     for track, ids in tracks.items()):
                raise RuntimeError("戰令已确认奖励轨道状态回退，未重复领取")
        token = {"query": command, "group": plan["group"], "end_time": end, "day": day,
                 "stage": "activate", "reward_id": 0}
        summary["previewOnly"] = False
        with receipt(session.identity) as (locked, write), ExitStack() as stack:
            if locked != saved:
                raise RuntimeError("初級戰令本地记录已变化")
            initial = snapshot()
            summary["beforeResources"] = initial
            if balance(initial) < plan["cost"]:
                return result(True, BP.NAMES[command] + "：钻石不足，未购买")
            fresh = state()
            current_observed = client.now()
            fresh_plan = make_plan(fresh)
            expected = dict(before, end_time=fresh["end_time"])
            if (fresh != expected or fresh_plan != plan
                    or abs(client.now() + fresh["end_time"] - end) > 3):
                raise ValueError("初級戰令价格、档位或活动周期已变化")
            evidence_path = (RECEIPT_DIR / "evidence" / receipt_path(session.identity).stem
                             / (uuid4().hex + ".json"))
            evidence = {"version": 1, "role": list(session.identity[:2]),
                        "plan": deepcopy(plan), "before": deepcopy(fresh),
                        "beforeResources": deepcopy(initial), "events": []}

            def record(kind, **observations):
                event = dict(kind=kind, serverTime=client.now(), **deepcopy(observations))
                updated = dict(evidence, events=evidence["events"] + [event])
                _write_evidence(evidence_path, updated)
                evidence.update(updated)
                summary["evidenceFile"] = str(evidence_path.relative_to(RECEIPT_DIR))

            def reserve():
                # Persist the accounting baseline before the pending marker and wire send.
                record("reserved", token=token)
                write(token)

            check()
            if not claim_only:
                from spending import spending
                debit = stack.enter_context(spending(client, "pass", plan["cost"], balance(initial)))
                evidence["ledgerId"] = debit.ident
                reserve()
                summary["unknownWrite"] = True
                cursor = len(client.frames)
                debit.sent()
                ack = query(plan["unlock"], {"group_id": plan["group"]} if command == 29331 else {})
                record("activation-ack", reply=ack)
                if ack["flag"] != 1:
                    raise ValueError("初級戰令开通被拒绝，保留待核实且未重发")
                unlocked = state()
                current_observed = client.now()
                expected = dict(fresh, junior_status=1, end_time=unlocked["end_time"])
                if unlocked != expected or abs(client.now() + unlocked["end_time"] - end) > 3:
                    raise ValueError("初級戰令新解锁状态未确认，未重发")
                debited = snapshot(cursor)
                summary.update(unlocked=unlocked, debitedResources=debited)
                if balance(initial) - balance(debited) != plan["cost"]:
                    raise ValueError("初級戰令实际扣钻未匹配原生价格，停止后续操作")
                debit.confirm(plan["cost"])
                summary["confirmedUnlocks"] = 1
                record("activation-verified", state=unlocked, resources=debited)
                current = unlocked
            else:
                current = fresh
            for ident in plan["rewardIds"]:
                token.update(stage="claim", reward_id=ident)
                reserve()
                summary["unknownWrite"] = True
                code = 29333 if command == 29331 else 29622
                values = {"reward_id": ident}
                if command == 29331:
                    values["group_id"] = plan["group"]
                ack = query(code, values)
                record("claim-ack", token=token, reply=ack)
                if ack["flag"] != 1:
                    raise ValueError("初級戰令奖励未确认，保留待核实且未重领")
                after = state()
                after_observed = client.now()
                # Inventory verification can occur between the two countdown snapshots.
                if not BP.confirmed_after(code, current, after, values, after_observed - current_observed):
                    raise ValueError("初級戰令档位领取后状态未确认")
                summary["confirmedClaims"] += 1
                record("claim-verified", token=token, state=after)
                current = after
                current_observed = after_observed
            final = snapshot()
            summary.update(after=current, afterResources=final)
            if balance(final) < balance(initial) - plan["cost"] + plan["diamondReturn"]:
                raise ValueError("初級戰令钻石返还未确认")
            for kind in ("items", "holiday"):
                if any(final[kind].get(bid, 0) < count for bid, count in initial[kind].items()):
                    raise ValueError("初級戰令观察到非授权物品消耗")
            def amount(resource, bid):
                field = config["assetFields"].get(str(bid))
                if field:
                    if field not in resource["money"]:
                        raise ValueError("初級戰令奖励资产字段缺失")
                    return resource["money"][field]
                pool = "holiday" if bid in initial["holiday"] or bid in final["holiday"] else "items"
                return resource[pool].get(bid, 0)
            for bid, count in plan["items"].items():
                if bid != 3 and amount(final, bid) < amount(initial, bid) + count:
                    raise ValueError("初級戰令已达标资源到账未独立确认")
            completed = dict(locked["completed"], **{str(command): dict(token, tracks=claimed_tracks(current))})
            record("delivery-verified", resources=final,
                   confirmedClaims=summary["confirmedClaims"], verifiedResourceDelivery=True)
            if not claim_only:
                debit.reward(plan["diamondReturn"])
            write(None, completed)
            summary.update(unknownWrite=False, verifiedResourceDelivery=True)
            record("completed", confirmedClaims=summary["confirmedClaims"],
                   verifiedResourceDelivery=True)
        text = (f"{BP.NAMES[command]}：已开通，本轮仅领取" if claim_only else
                f"{BP.NAMES[command]}：初級开通扣{plan['cost']}钻，")
        text += f"已确认返还{plan['diamondReturn']}钻及{summary['confirmedClaims']}档已达标资源"
        log("  " + text)
        return result(True, text)
    except Exception as error:
        return result(False, "初級戰令未完成：" + _error(error))
