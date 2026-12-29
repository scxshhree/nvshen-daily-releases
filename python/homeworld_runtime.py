"""Homeworld state, suit rewards, accumulated income, and read-only visits."""

from task_registry import TaskResult


def _object(value):
    if (not isinstance(value, dict) or value.get("_dec_err")
            or value.get("_trailing")):
        raise ValueError("回包缺失或不完整")
    return value


def _uint(value, maximum=0xffffffff):
    if type(value) is not int or not 0 <= value <= maximum:
        raise ValueError("状态数值缺失或无效")
    return value


def _array(value, key):
    rows = value.get(key)
    if not isinstance(rows, list):
        raise ValueError("状态列表缺失或无效")
    for row in rows:
        _object(row)
    return rows


def suit_state(reply, config):
    state = {}
    for row in _array(_object(reply), "list"):
        sid = _uint(row.get("set_id"))
        if sid not in config or sid in state:
            raise ValueError("套装编号未知或重复")
        known = {tier["id"] for tier in config[sid]}
        claimed = set()
        for reward in _array(row, "reward"):
            rid = _uint(reward.get("id"))
            if rid not in known or rid in claimed:
                raise ValueError("套装已领奖励编号无效或重复")
            claimed.add(rid)
        collected = _array(row, "collect")
        for item in collected:
            if _uint(item.get("bid")) == 0:
                raise ValueError("套装收集物编号无效")
        state[sid] = {"count": len(collected), "claimed": claimed}
    return state


def _room(reply):
    reply = _object(reply)
    _uint(reply.get("floor"), 255)
    _uint(reply.get("acc_hook_time"))
    _uint(reply.get("soft"))
    _array(reply, "list")
    return reply


def run_homeworld(r, params=None, log=None, stop=None):
    from task_feature import SUIT_AWARD_CFG

    log = log or (lambda _: None)
    stop = stop or (lambda: False)
    acts = []
    summary = {"claimed": [], "coin": 0, "visited": False,
               "attempted": 0, "dry": False, "opened": None}

    def outcome(ok, detail, *, skipped=False):
        done = len(summary["claimed"]) + summary["coin"]
        return TaskResult(ok, done, detail, [dict(summary)] + acts,
                          idle=(ok and done == 0 and not skipped), skipped=skipped)

    def query(command, values=None):
        if stop():
            raise RuntimeError("已取消，未继续发包")
        reply = r.send(command, values or {}, secs=6)
        acts.append({"cmd": command, "reply": reply})
        if stop():
            raise RuntimeError("已取消；如操作已发出，其结果尚未复查")
        try:
            return _object(reply)
        except ValueError as error:
            raise ValueError(f"家園查询 {command}：{error}") from error

    def accepted(reply):
        if type(reply.get("code")) is not int or reply["code"] != 1:
            raise ValueError("操作被拒绝或结果未知，未继续执行")

    def suits():
        return suit_state(query(26013), SUIT_AWARD_CFG)

    def balance():
        if stop():
            raise RuntimeError("已取消，未继续读取资产")
        value = _uint(_object(r.assets(refresh=True)).get("home_coin"))
        if stop():
            raise RuntimeError("已取消，未继续执行")
        return value

    try:
        ps = {} if params is None else params
        if not isinstance(ps, dict):
            raise ValueError("家園参数无效")
        for key in ("claim", "claim_coin", "visit", "dry_run"):
            if key in ps and type(ps[key]) is not bool:
                raise ValueError("家園开关必须是明确的布尔值")
        claim = ps.get("claim", True)
        coin = ps.get("claim_coin", True)
        visit = ps.get("visit", False)
        dry = ps.get("dry_run", True)
        summary["dry"] = dry

        figure = query(26004)
        opened = _uint(figure.get("is_finish"), 1)
        selected = _uint(figure.get("use_id"))
        _uint(figure.get("max_soft"))
        for row in _array(figure, "list"):
            _uint(row.get("id"))
        summary["opened"] = bool(opened)
        state = suits()
        likes = _array(query(26019), "list")
        for row in likes:
            _uint(row.get("rid"))
            if not isinstance(row.get("srv_id"), str) or not row["srv_id"]:
                raise ValueError("点赞记录的区服无效")
        ranking = query(26020)
        _uint(ranking.get("my_rank"), 65535)
        _uint(ranking.get("my_score"))
        _array(ranking, "rank_list")

        plan = [(sid, tier) for sid, tiers in sorted(SUIT_AWARD_CFG.items())
                for tier in tiers if sid in state
                and state[sid]["count"] >= tier["num"]
                and tier["id"] not in state[sid]["claimed"]]
        summary["plannedSuitRewards"] = [tier["id"] for _, tier in plan] if claim else []
        log(f"  家園：{'已开放' if opened else '未开放'}，"
            f"套装可领奖励 {len(plan)} 档，今日已点赞 {len(likes)} 人")

        if claim and not dry:
            for sid, tier in plan:
                before = state.get(sid)
                if before is None or before["count"] < tier["num"]:
                    raise ValueError("套装状态已变化，未继续领取")
                rid = tier["id"]
                if rid in before["claimed"]:
                    continue
                summary["attempted"] += 1
                reply = query(26014, {"id": rid})
                accepted(reply)
                if type(reply.get("id")) is not int or reply["id"] != rid:
                    raise ValueError("套装领奖应答编号不匹配")
                after = suits()
                confirmed = after.get(sid)
                if (confirmed is None or rid not in confirmed["claimed"]
                        or not before["claimed"].issubset(confirmed["claimed"])):
                    raise ValueError("套装领奖已受理，但新状态未确认到账")
                state = after
                summary["claimed"].append(rid)
                log(f"  已独立确认领取套装奖励 {rid}")

        if not opened:
            return outcome(True, "家園未开放：需在【日常任務-進階歷練】"
                           "领取神秘奖励；套装奖励已检查", skipped=dry)
        if not selected:
            return outcome(False, "家園尚未选择初始形象，需在游戏内选择；未自动更改",
                           skipped=(len(summary["claimed"]) == 0))

        room = _room(query(26001, {"floor": 0}))
        if coin and not dry and room["acc_hook_time"] > 0:
            before_coin = balance()
            summary["attempted"] += 1
            accepted(query(26016))
            after_room = _room(query(26001, {"floor": 0}))
            after_coin = balance()
            if (after_room["floor"] != room["floor"]
                    or after_room["acc_hook_time"] >= room["acc_hook_time"]
                    or after_coin <= before_coin):
                raise ValueError("家園幣已受理，但资产增加和累计时长减少未同时确认")
            summary["coin"] = 1
            summary["coinIncrease"] = after_coin - before_coin
            log(f"  已独立确认领取家園幣 {summary['coinIncrease']}")

        if visit:
            targets = _array(query(26009), "list")
            for target in targets:
                if _uint(target.get("rid")) == 0:
                    raise ValueError("随机访问目标编号无效")
                if not isinstance(target.get("srv_id"), str) or not target["srv_id"]:
                    raise ValueError("随机访问目标区服无效")
            if targets and not dry:
                target = targets[0]
                reply = query(26003, {"rid": target["rid"],
                                     "srv_id": target["srv_id"], "floor": 0})
                accepted(reply)
                if (type(reply.get("rid")) is not int or reply["rid"] != target["rid"]
                        or reply.get("srv_id") != target["srv_id"]):
                    raise ValueError("访问返回的角色或房间不匹配")
                _uint(reply.get("floor"), 255)
                summary["visited"] = True

        return outcome(True, f"确认套装奖励 {len(summary['claimed'])} 档，"
                       f"领取家園幣 {summary['coin']} 次"
                       + ("；访问成功" if summary["visited"] else ""), skipped=dry)
    except Exception as error:
        detail = (str(error) if isinstance(error, (ValueError, RuntimeError))
                  else type(error).__name__ + "：结果未确认，未重试")
        log("  家園停止：" + detail)
        return outcome(False, detail)
