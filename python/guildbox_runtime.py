"""Verified mixed guild rewards and the shared dispatch reward operation."""

from guildwar_runtime import run_guildwar_box
from task_registry import TaskResult


def _object(value):
    if not isinstance(value, dict) or value.get("_dec_err") or value.get("_trailing"):
        raise ValueError("回包缺失或不完整")
    return value


def _integer(value, low=0, high=0xffffffff):
    if type(value) is not int or not low <= value <= high:
        raise ValueError("数值缺失或无效")
    return value


def order_snapshot(value):
    value = _object(value)
    _integer(value.get("free_times"), 0, 255)
    _integer(value.get("coin_times"))
    if not isinstance(value.get("order_list"), list):
        raise ValueError("派遣订单列表缺失")
    result = {}
    for row in value["order_list"]:
        row = _object(row)
        oid = _integer(row.get("order_id"), 1)
        _integer(row.get("order_bid"), 1)
        _integer(row.get("status"), 1, 3)
        _integer(row.get("end_time"))
        if oid in result or not isinstance(row.get("assign_ids"), list):
            raise ValueError("派遣订单重复或伙伴列表缺失")
        partners = set()
        for assigned in row["assign_ids"]:
            pid = _integer(_object(assigned).get("partner_id"), 1)
            if pid in partners:
                raise ValueError("派遣伙伴重复")
            partners.add(pid)
        result[oid] = dict(row)
    return result


def dispatch_claim_state(codec, reply):
    from copy import deepcopy
    from query_runtime import validate_fields
    validate_fields(codec.recv["23800"], reply)
    order_snapshot(reply)
    value = deepcopy(reply)
    value["order_list"].sort(key=lambda row: row["order_id"])
    for row in value["order_list"]:
        row["assign_ids"].sort(key=lambda partner: partner["partner_id"])
    return value


def dispatch_claim_ready(state):
    return sorted(row["order_id"] for row in state["order_list"] if row["status"] == 3)


def dispatch_claim_expected(before, claimed, settled_at=None):
    from copy import deepcopy
    eligible = set(dispatch_claim_ready(before))
    if settled_at is not None:
        _integer(settled_at, 1)
        eligible.update(row["order_id"] for row in before["order_list"]
                        if row["status"] == 2 and 0 < row["end_time"] <= settled_at)
    if (not claimed or len(set(claimed)) != len(claimed)
            or not set(claimed) <= eligible):
        raise ValueError("派遣领奖编号不在当前完成订单中")
    after = deepcopy(before)
    after["order_list"] = [row for row in after["order_list"] if row["order_id"] not in claimed]
    return after


def run_dispatch_claim(r, log=None, dry=False, stop=None):
    from datetime import datetime, timedelta, timezone
    from daily_rewards_runtime import _PinnedClaimSession
    from query_runtime import validate_fields
    summary = {"voyage": 0, "readyOrders": 0, "claimedOrders": []}
    session = _PinnedClaimSession(r, stop, "派遣奖励")
    day = datetime.now(timezone(timedelta(hours=8))).date()

    def check():
        session.check()
        if datetime.now(timezone(timedelta(hours=8))).date() != day:
            raise RuntimeError("派遣奖励已跨日，未继续领取")

    def snapshot():
        check()
        value = dispatch_claim_state(codec, session.query(23800))
        check()
        return value

    try:
        if type(dry) is not bool:
            raise ValueError("派遣领奖预览开关无效")
        codec = session.reader.client.codec
        before = snapshot()
        summary["lastState"] = before
        ready = dispatch_claim_ready(before)
        summary["readyOrders"] = len(ready)
        if ready and not dry:
            check()
            gate = getattr(session.reader.client, "_budget_gate", None)
            prepared = None
            if gate is not None:
                try:
                    from dispatch_runtime import load_rules
                    role = gate.account["primary_role"]
                    if any(session.bot.role.get(key) != role.get(key) for key in ("rid", "srv_id")):
                        raise ValueError("统计角色不匹配")
                    prepared = gate.dispatch_prepare(
                        [row for row in before["order_list"] if row["order_id"] in ready],
                        load_rules()["orders"])
                except Exception as error:
                    summary["statisticsWarning"] = "派遣统计未记录：" + type(error).__name__
                    if log:
                        log(summary["statisticsWarning"])
            server_clock = getattr(session.reader.client, "now", None)
            requested_at = server_clock() if callable(server_clock) else None
            reply = session.query(23806)
            record = session.records[-1]
            record["before"] = before
            validate_fields(codec.recv["23806"], reply)
            if reply["flag"] != 1:
                raise ValueError("派遣领奖未获确认，未重发")
            claimed = [row["order_id"] for row in reply["order_list"]]
            if not set(claimed) & set(ready):
                raise ValueError("派遣领奖回包未包含本次已完成订单，未继续领取")
            # The server may settle expired status2 orders in the same acknowledged batch.
            expected = dispatch_claim_expected(before, claimed, requested_at)
            after = snapshot()
            record["after"] = after
            summary["lastState"] = after
            if after != expected:
                raise ValueError("派遣领奖后订单或刷新计数不符，未重发")
            summary["voyage"] = len(claimed)
            summary["claimedOrders"] = sorted(claimed)
            record["claimedOrders"] = sorted(claimed)
            record["confirmed"] = True
            if prepared is not None:
                try:
                    gate.dispatch_confirm(prepared, claimed)
                except Exception as error:
                    summary["statisticsWarning"] = "派遣统计待核实：" + type(error).__name__
                    if log:
                        log(summary["statisticsWarning"])
            if not set(ready) <= set(claimed):
                raise ValueError("派遣奖励仅部分确认，未继续领取或重发")
        return TaskResult(True, summary["voyage"], f"派遣奖励确认 {summary['voyage']} 单",
                          [dict(summary)] + session.records, idle=not dry and summary["voyage"] == 0,
                          skipped=dry)
    except Exception as error:
        detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        return TaskResult(False, summary["voyage"], detail, [dict(summary)] + session.records)


def boss_snapshot(value):
    value = _object(value)
    for key in ("fid", "max_id", "count", "ref_time", "buff_end_time"):
        _integer(value.get(key))
    _integer(value.get("buy_count"), 0, 65535)
    _integer(value.get("buff_lev"), 0, 65535)
    for key, amount in (("info", "hp"), ("combat_info", "dps")):
        if not isinstance(value.get(key), list):
            raise ValueError("公會副本状态列表缺失")
        seen = set()
        for row in value[key]:
            bid = _integer(_object(row).get("boss_id"), 1)
            _integer(row.get(amount))
            if bid in seen:
                raise ValueError("公會副本状态重复")
            seen.add(bid)
    return dict(value)


def _same_boss(before, after):
    return all(before[key] == after[key] for key in ("fid", "ref_time"))


def run_guildbox(r, role, params=None, log=None, stop=None):
    summary = {"war": 0, "voyage": 0, "buff": 0, "bought": 0}
    acts = []
    log = log or (lambda _: None)
    stop = stop or (lambda: False)

    def outcome(ok, detail, dry=False):
        count = sum(summary[key] for key in ("war", "voyage", "buff", "bought"))
        return TaskResult(ok, count, detail, [dict(summary)] + acts,
                          idle=ok and count == 0 and not dry, skipped=ok and dry)

    def query(command, values=None):
        if stop():
            raise RuntimeError("已取消，未继续发包")
        reply = r.send(command, values or {}, secs=6)
        acts.append({"cmd": command, "reply": reply})
        if stop():
            raise RuntimeError("已取消；已发操作未复查")
        return _object(reply)

    try:
        ps = {} if params is None else params
        if not isinstance(ps, dict):
            raise ValueError("公會寶箱参数无效")
        for key in ("claim_war", "claim_voyage", "add_buff", "buy_count", "dry_run"):
            if key in ps and type(ps[key]) is not bool:
                raise ValueError("领奖、增益、购买和预览必须为布尔值")
        dry = ps.get("dry_run", False)
        war = run_guildwar_box(r, role, ps.get("claim_war", True), dry, stop)
        summary["war"] = war.done
        acts.extend(war.replies)
        if not war.ok:
            return outcome(False, war.detail)
        info = boss_snapshot(query(21300))
        if ps.get("add_buff", False) and not dry:
            accepted = query(21305)
            if _integer(accepted.get("code"), 0, 255) != 1:
                raise ValueError("公會增益未获确认，未重发")
            fresh = boss_snapshot(query(21300))
            if (not _same_boss(info, fresh) or fresh["buff_lev"] <= info["buff_lev"]
                    or fresh["buff_end_time"] <= _integer(r.cli.now(), 1)):
                raise ValueError("公會增益等级和有效期未独立确认")
            summary["buff"] = 1
            info = fresh
        if ps.get("buy_count", False) and not dry and info["count"] == 0:
            accepted = query(21312, {"type": 0})
            if (_integer(accepted.get("code"), 0, 255) != 1
                    or _integer(accepted.get("type"), 0, 1) != 0
                    or _integer(accepted.get("count")) != 1
                    or _integer(accepted.get("buy_count")) != info["buy_count"] + 1):
                raise ValueError("公會副本次数购买未获确认，未重发")
            fresh = boss_snapshot(query(21300))
            if (not _same_boss(info, fresh) or fresh["count"] != 1
                    or fresh["buy_count"] != info["buy_count"] + 1):
                raise ValueError("购买后的公會副本次数未独立确认")
            summary["bought"] = 1
        voyage = run_dispatch_claim(r, log, dry or not ps.get("claim_voyage", True), stop)
        summary["voyage"] = voyage.done
        acts.extend(voyage.replies)
        if not voyage.ok:
            return outcome(False, voyage.detail)
        return outcome(True, f"确认公會戰宝箱 {summary['war']} 个、派遣奖励 {summary['voyage']} 单；"
                       f"增益 {summary['buff']} 次、购买 {summary['bought']} 次", dry)
    except Exception as error:
        detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        log("  公會寶箱停止：" + detail)
        return outcome(False, detail)
