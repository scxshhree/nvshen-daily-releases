"""Earned pass rewards and explicitly enabled native diamond junior unlocks."""

from copy import deepcopy
import json
from pathlib import Path

from daily_rewards_runtime import _PinnedClaimSession, _options, _error, _typed_reward_reply
from paths import res_path
from task_registry import TaskResult

QUERIES = (24952, 29331, 29620, 25219)
CLAIMS = {24953: 24952, 29333: 29331, 29622: 29620, 25231: 25219}
NAMES = {24952: "王者之證", 29331: "招募戰令", 29620: "模因戰令", 25219: "祈禱進度獎勵"}


def load_rules():
    value = json.loads(Path(res_path("battlepass_cfg.json")).read_text(encoding="utf-8"))
    if value.get("schema") != 1:
        raise ValueError("战令奖励配置版本无效")
    rules = {}
    for name in ("elite", "fruit", "prayer"):
        groups = value.get(name)
        if not isinstance(groups, dict) or not groups:
            raise ValueError("战令奖励配置缺失")
        parsed = {}
        for key, row in groups.items():
            if not key.isdecimal() or int(key) <= 0:
                raise ValueError("战令配置身份无效")
            if name == "fruit":
                rows = {key: row}
            else:
                if not isinstance(row, dict) or not row:
                    raise ValueError("战令配置分组无效")
                rows = row
            tiers = {}
            for ident, threshold in rows.items():
                if (not ident.isdecimal() or not 0 < int(ident) <= 65535
                        or type(threshold) is not int or threshold <= 0):
                    raise ValueError("战令配置档位无效")
                tiers[int(ident)] = threshold
            parsed[int(key)] = tiers[int(key)] if name == "fruit" else tiers
        rules[name] = parsed
    from activity_shop_rewards import _config
    rules["holiday"] = {
        int(group): {row["reward_id"]: row["activity"] for row in rows}
        for group, rows in _config("battle_pass").items()}
    return rules


def _flags(value, fields):
    if any(value[field] not in (0, 1) for field in fields):
        raise ValueError("战令解锁或领取状态未知")


def state(codec, command, reply, rules=None):
    rules = load_rules() if rules is None else rules
    value = deepcopy(_typed_reward_reply(codec, command, reply))
    if command == 24952:
        _flags(value, ("rmb_status",))
        config = rules["elite"].get(value["period"])
        if config is None:
            if value["period"] == 0 and value["lev"] == 0 and not value["list"]:
                return value
            raise ValueError("王者之證当前期数配置缺失")
        if value["lev"] > max(config):
            raise ValueError("王者之證当前档位超出配置")
        rows = {}
        for row in value["list"]:
            _flags(row, ("award_status", "rmb_award_status"))
            if row["id"] not in config or row["id"] in rows:
                raise ValueError("王者之證奖励身份未知或重复")
            rows[row["id"]] = row
        value["list"] = [rows.get(ident, {"id": ident, "award_status": 0,
                                        "rmb_award_status": 0}) for ident in sorted(config)]
    elif command in (29620, 29331):
        _flags(value, ("junior_status", "senior_status"))
        if command == 29331:
            config = rules["holiday"].get(value["group_id"])
            if config is None:
                if value["group_id"] == 0 and not value["reward_list"]:
                    return value
                raise ValueError("招募戰令当前分组配置缺失")
        else:
            config = rules["fruit"]
        rows = {}
        for row in value["reward_list"]:
            _flags(row, ("status1", "status2"))
            if row["reward_id"] not in config or row["reward_id"] in rows:
                raise ValueError("模因戰令奖励身份未知或重复")
            rows[row["reward_id"]] = row
        value["reward_list"] = [rows.get(ident, {"reward_id": ident, "status1": 0,
                                               "status2": 0}) for ident in sorted(config)]
    elif command == 25219:
        seen = set()
        for row in value["recruit_list"]:
            group = row["group_id"]
            _flags(row, ("is_open",))
            if group not in rules["prayer"] or group in seen:
                raise ValueError("祈禱进度分组未知或重复")
            seen.add(group)
            claimed = [item["award_id"] for item in row["do_awards"]]
            if len(set(claimed)) != len(claimed) or any(
                    ident not in rules["prayer"][group] for ident in claimed):
                raise ValueError("祈禱已领奖档位未知或重复")
            row["do_awards"].sort(key=lambda item: item["award_id"])
        value["recruit_list"].sort(key=lambda row: row["group_id"])
    else:
        raise ValueError("不是战令奖励查询")
    return value


def ready(command, value, rules=None, now=None):
    rules = load_rules() if rules is None else rules
    if command == 24952:
        if not value["end_time"] or now is not None and value["end_time"] <= now:
            return []
        eligible = [row for row in value["list"] if row["id"] <= value["lev"] and (
            row["award_status"] == 0
            or value["rmb_status"] == 1 and row["rmb_award_status"] == 0)]
        return [(24953, {"id": 0})] if eligible else []
    if command in (29620, 29331):
        if value["end_time"] <= 0 or command == 29331 and value["group_id"] == 0:
            return []
        config = rules["fruit"] if command == 29620 else rules["holiday"][value["group_id"]]
        return [(29622 if command == 29620 else 29333,
                 dict({"reward_id": row["reward_id"]},
                      **({} if command == 29620 else {"group_id": value["group_id"]})))
                for row in value["reward_list"]
                if config[row["reward_id"]] <= value["activity"] and (
                    value["junior_status"] == 1 and row["status1"] == 0
                    or value["senior_status"] == 1 and row["status2"] == 0)]
    result = []
    for row in value["recruit_list"]:
        if row["is_open"] != 1:
            continue
        claimed = {item["award_id"] for item in row["do_awards"]}
        result.extend((25231, {"group_id": row["group_id"], "id": ident})
                      for ident, need in sorted(rules["prayer"][row["group_id"]].items())
                      if ident not in claimed and need <= row["all_award_count"])
    return result


def expected_after(command, before, values):
    result = deepcopy(before)
    if command == 24953:
        for row in result["list"]:
            if row["id"] <= result["lev"]:
                row["award_status"] = 1
                if result["rmb_status"] == 1:
                    row["rmb_award_status"] = 1
    elif command in (29622, 29333):
        row = next(row for row in result["reward_list"] if row["reward_id"] == values["reward_id"])
        if result["junior_status"] == 1:
            row["status1"] = 1
        if result["senior_status"] == 1:
            row["status2"] = 1
    else:
        row = next(row for row in result["recruit_list"] if row["group_id"] == values["group_id"])
        row["do_awards"].append({"award_id": values["id"]})
        row["do_awards"].sort(key=lambda item: item["award_id"])
        config = load_rules()["prayer"][values["group_id"]]
        cycle = max(config.values())
        if ({item["award_id"] for item in row["do_awards"]} == set(config)
                and row["all_award_count"] >= cycle):
            row["all_award_count"] -= cycle
            row["do_awards"] = []
    return result


def claim_identity(command, values, before):
    target = (command, json.dumps(values, sort_keys=True))
    if command == 25231:
        row = next((row for row in before["recruit_list"] if row["group_id"] == values["group_id"]), None)
        if row is None:
            raise ValueError("祈禱领取分组不属于当前目录")
        return target + (row["all_award_count"],)
    return target


def confirmed_after(command, before, after, values, elapsed=0):
    expected = expected_after(command, before, values)
    if command in (29622, 29333):
        # Native fruit_pass_view treats end_time as remaining seconds, not a timestamp.
        remaining = after["end_time"]
        if not 0 < remaining <= before["end_time"] or before["end_time"] - remaining > elapsed + 3:
            return False
        expected["end_time"] = remaining
    return after == expected and after != before


def run_battlepass(r, params=None, log=None, stop=None, *, queries=None):
    session = _PinnedClaimSession(r, stop, "战令奖励")
    summary = {"kind": "battlepass", "confirmedClaims": 0, "remainingClaims": 0,
               "confirmedUnlocks": 0}
    session.records.append(summary)
    log = log or (lambda _: None)
    done = 0
    try:
        ps = _options(params, ("claim", "dry_run", "unlock_profitable", "allow_meme_resources", "meme_only"))
        if queries is not None and (
                not isinstance(queries, tuple) or not queries
                or any(type(command) is not int or command not in QUERIES for command in queries)
                or len(set(queries)) != len(queries)
                or ps.get("meme_only", False) and queries != (29620,)):
            raise ValueError("战令入口查询范围无效，未发送请求")
        maximum = ps.get("max_claim", 50)
        max_cost = ps.get("max_unlock_cost", 200)
        if (type(maximum) is not int or not 0 <= maximum <= 50
                or type(max_cost) is not int or not 0 <= max_cost <= 10000):
            raise ValueError("战令本轮领取上限必须为0至50")
        preview = ps.get("dry_run", False) or not ps.get("claim", True) or maximum == 0
        checked_queries = queries if queries is not None else ((29620,) if ps.get("meme_only", False) else QUERIES)
        if not preview and any(command in (29331, 29620) for command in checked_queries):
            from pass_unlock import read_receipt
            pending = read_receipt(session.identity)["pending"]
            if pending is not None:
                summary["pendingReceipt"] = deepcopy(pending)
                summary["preexistingFence"] = True
                raise RuntimeError("初級戰令存在历史未确认操作，未购买或重领")
        rules, codec = load_rules(), session.reader.client.codec
        day = (session.reader.client.now() + 28800) // 86400

        def check():
            session.check()
            if (session.reader.client.now() + 28800) // 86400 != day:
                raise RuntimeError("战令任务跨日，未继续领取")

        def query(command, values=None):
            check()
            reply = session.query(command, values)
            check()
            return reply

        queries = queries if queries is not None else ((29620,) if ps.get("meme_only", False) else QUERIES)
        summary["checkedQueries"] = list(queries)

        def operate(command, claim_only):
            nonlocal done
            from pass_unlock import run_unlock
            child = run_unlock(session.reader.reader, command, {
                "execute": not preview, "max_claim": max(0, maximum - done),
                "max_unlock_cost": max_cost,
                "allow_meme_resources": ps.get("allow_meme_resources", False)},
                log, stop, claim_only=claim_only)
            session.records.append({"kind": "diamond-pass-operation", "ok": child.ok,
                                    "done": child.done, "detail": child.detail,
                                    "verification": child.replies})
            done += child.done
            summary["confirmedClaims"] = done
            summary["confirmedUnlocks"] += child.replies[0]["confirmedUnlocks"]
            return child

        for command in queries:
            before = state(codec, command, query(command), rules)
            for claim_only in (False, True):
                if command not in (29331, 29620):
                    continue
                managed_claim = bool(not preview and ready(
                    command, before, rules, session.reader.client.now()))
                if (not managed_claim if claim_only else
                        not ps.get("unlock_profitable", False) or before["junior_status"]):
                    continue
                child = operate(command, claim_only)
                if not child.ok:
                    return TaskResult(False, done, child.detail, session.records)
                if preview and not claim_only and child.replies[0].get("plan"):
                    owned = {values["reward_id"] for _, values in ready(
                        command, before, rules, session.reader.client.now())}
                    summary["remainingClaims"] += len(set(child.replies[0]["plan"]["rewardIds"]) - owned)
                before = state(codec, command, query(command), rules)
            while True:
                plan = ready(command, before, rules, session.reader.client.now())
                if not plan or preview or done >= maximum:
                    summary["remainingClaims"] += len(plan)
                    break
                if command in (29331, 29620):
                    child = operate(command, True)
                    if not child.ok:
                        return TaskResult(False, done, child.detail, session.records)
                    before = state(codec, command, query(command), rules)
                    if not child.done and ready(command, before, rules, session.reader.client.now()):
                        raise ValueError(f"{NAMES[command]}仍有可领奖励但未确认进展，未进入旧领取路径")
                    continue
                claim, values = plan[0]
                started = session.reader.client.now()
                reply = query(claim, values)
                record = session.records[-1]
                record["before"] = before
                _typed_reward_reply(codec, claim, reply)
                if reply["flag"] != 1:
                    raise ValueError(f"{NAMES[command]}领取被拒绝，未重发或继续后续项")
                after = state(codec, command, query(command), rules)
                record["after"] = after
                if not confirmed_after(claim, before, after, values,
                                       session.reader.client.now() - started):
                    raise ValueError(f"{NAMES[command]}领取后新状态未确认，未重发或继续")
                record["confirmed"] = True
                done += 1
                summary["confirmedClaims"] = done
                log(f"  {NAMES[command]}奖励已独立确认")
                before = after
            log(f"  {NAMES[command]}：本轮检查完成" + (
                "，不激活、不购买" if not ps.get("unlock_profitable", False) else ""))
        detail = (f"确认领取 {done} 次；钻石初级开通{summary['confirmedUnlocks']}项；不现金充值或祈禱"
                  if ps.get("unlock_profitable", False) else f"确认领取 {done} 次；不激活战令、不祈禱")
        if summary["remainingClaims"]:
            detail += f"；仍有 {summary['remainingClaims']} 次可领" + (
                "（仅查看）" if preview else "（本轮已达上限）")
        if ps.get("meme_only", False):
            detail = "僅模因戰令：" + detail
        return TaskResult(True, done, detail, session.records, skipped=preview,
                          idle=not preview and done == 0 and not summary["remainingClaims"])
    except Exception as error:
        return TaskResult(False, done, _error(error), session.records)
