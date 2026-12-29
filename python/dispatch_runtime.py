"""Dispatch planning and mutation confirmation using bundled client rules."""

import json
from pathlib import Path

import paths
from guildbox_runtime import _object, _integer, order_snapshot, run_dispatch_claim


DIAMOND_IDS = {3}


def role_vip(r):
    """VIP belongs to the current role push, not the asset balance packet."""
    client = r.cli
    role = _object(getattr(getattr(r, "bot", None), "role", None))
    rid = _integer(role.get("rid"), 1)
    server = role.get("srv_id")
    if not isinstance(server, str) or not server:
        raise ValueError("当前角色区服未确认，未刷新派遣")
    for command, body in reversed(getattr(client, "frames", [])):
        if command != 10301:
            continue
        value = _object(body if isinstance(body, dict) else client.codec.decode(10301, body))
        if (r.cli is not client or type(value.get("rid")) is not int
                or value["rid"] != rid or value.get("srv_id") != server):
            raise ValueError("当前连接角色信息不符，未刷新派遣")
        return _integer(value.get("vip_lev"), 0, 65535)
    raise ValueError("当前连接缺少角色VIP信息，未刷新派遣")


def config_path():
    return Path(paths.RES_DIR) / "dispatch_cfg.json"


def load_rules():
    with config_path().open(encoding="utf-8") as stream:
        data = json.load(stream)
    if data.get("schema") != 1 or any(not isinstance(data.get(key), dict) or not data[key]
                                    for key in ("orders", "conditions", "partners", "refresh")):
        raise ValueError("派遣规则缺失或无效")
    for row in data["orders"].values():
        _integer(row.get("id"), 1)
        _integer(row.get("quality"), 0, 5)
        _integer(row.get("limit_num"), 1, 5)
        if not row.get("condition") or any(str(key) not in data["conditions"] for key in row["condition"]):
            raise ValueError("派遣订单条件配置缺失")
        if row.get("expend") != [[7, 2000]]:
            raise ValueError("派遣情报消耗变更，需要核对客户端")
    return data


def requirements(conditions, rules):
    result = []
    for key in conditions:
        rows = rules["conditions"].get(str(key))
        if not isinstance(rows, list) or not rows:
            raise ValueError("未知派遣条件，未按默认满足处理")
        for row in rows:
            if (not isinstance(row, list) or len(row) != 3
                    or row[0] not in ("partner_star", "partner_camp_type")):
                raise ValueError("派遣条件类型未支持")
            result.append((row[0], _integer(row[1], 1), _integer(row[2], 1, 5)))
    return result


def pick_team(partners, conditions, need, used=(), pmap=None, rules=None, prefer="power_asc"):
    """Bounded coverage DP lets one hero satisfy both star and camp requirements."""
    rules = rules or load_rules()
    if prefer not in ("power_asc", "power_desc", "star_asc"):
        raise ValueError("派遣伙伴偏好无效")
    need = _integer(need, 1, 5)
    required = requirements(conditions, rules)
    rows, seen = [], set()
    for row in partners:
        row = _object(row)
        pid = _integer(row.get("partner_id"), 1)
        if pid in seen:
            continue
        seen.add(pid)
        if pid in used:
            continue
        star = _integer(row.get("star"), 0, 255)
        camp = row.get("camp_type")
        if camp is None and pmap is not None:
            camp = pmap.get(row.get("bid"), {}).get("camp")
        if camp is None:
            camp = rules["partners"].get(str(row.get("bid")))
        camp = _integer(camp, 1, 5)
        power = _integer(row.get("power", 0))
        covered = tuple(int(star >= val if kind == "partner_star" else camp == val)
                        for kind, val, _ in required)
        score = power if prefer == "power_asc" else -power if prefer == "power_desc" else star
        rows.append((score, pid, covered))
    target = tuple(count for _, _, count in required)
    dp = {(0, (0,) * len(required)): (0, ())}
    for power, pid, covered in sorted(rows):
        for (size, counts), (score, ids) in list(dp.items()):
            if size == need:
                continue
            updated = tuple(min(limit, count + increment)
                            for count, increment, limit in zip(counts, covered, target))
            key, candidate = (size + 1, updated), (score + power, ids + (pid,))
            if key not in dp or candidate < dp[key]:
                dp[key] = candidate
    return list(dp.get((need, target), (0, ()))[1])


def id_set(value):
    if value in (None, ""):
        return set()
    if isinstance(value, str):
        value = value.replace("，", ",").replace(" ", ",").split(",")
        value = [int(item) for item in value if item]
    if not isinstance(value, (set, list, tuple)):
        raise ValueError("派遣订单筛选无效")
    return {_integer(item, 1) for item in value}


def run_dispatch(r, log=None, dry=False, quality_min=2, max_orders=3, max_rounds=8,
                 allow_refresh=True, want_ids=None, only_diamond=True, stop=None,
                 block_ids=None, claim_first=True, refresh_first=False, stop_on_coin=True,
                 auto_speedup=False, prefer="power_asc", gold_budget=None, unlimited=False):
    log = log or (lambda _: None)
    stop = stop or (lambda: False)
    from contextlib import ExitStack
    from spending import spending
    spending_stack = ExitStack()
    out = {"ok": False, "sent": 0, "refreshed": 0, "claimed": 0, "planned": 0,
           "gold": 0, "msg": "", "records": [], "idle": False, "unknown_write": False}

    def query(command, values=None):
        if stop():
            raise RuntimeError("已取消，未继续派遣")
        if command in (23802, 23804):
            out["unknown_write"] = True
        reply = r.send(command, values or {}, secs=6)
        out["records"].append({"cmd": command, "reply": reply})
        if stop():
            raise RuntimeError("已取消；已发操作未复查")
        return _object(reply)

    def snapshot():
        raw = query(23800)
        return raw, order_snapshot(raw)

    def assets():
        if stop():
            raise RuntimeError("已取消")
        value = _object(r.assets(refresh=True))
        _integer(value.get("energy"))
        return value

    try:
        for value in (dry, allow_refresh, only_diamond, claim_first, refresh_first,
                      stop_on_coin, auto_speedup, unlimited):
            if type(value) is not bool:
                raise ValueError("派遣开关必须为布尔值")
        budget, refresh_budget = _integer(max_orders, 0, 100), _integer(max_rounds, 0, 1000)
        if gold_budget is not None:
            _integer(gold_budget, 0, 100000)
        minimum = max(2, _integer(quality_min, 0, 5))
        want, blocked = id_set(want_ids), id_set(block_ids)
        rules = load_rules()
        if prefer not in ("power_asc", "power_desc", "star_asc"):
            raise ValueError("派遣伙伴偏好无效")
        if budget == 0:
            out.update(ok=True, idle=True, msg="派遣预算为零，未查询、领奖或派单")
            return out
        if auto_speedup:
            raise ValueError("自动加速会消耗鑽石；该独立确认路径尚未实现，未操作")
        raw = None
        if claim_first:
            claim = run_dispatch_claim(r, log, dry, stop)
            out["records"].extend(claim.replies)
            out["claimed"] = claim.done
            if not claim.ok:
                out["unknown_write"] = any(
                    row.get("cmd") == 23806 and not row.get("confirmed")
                    for row in claim.replies if isinstance(row, dict))
                raise ValueError(claim.detail)
            raw = next((row["reply"] for row in reversed(claim.replies)
                        if isinstance(row, dict) and row.get("cmd") == 23800), None)
        if raw is None:
            raw, current = snapshot()
        else:
            current = order_snapshot(raw)
        roster, activity, preview_used = None, None, set()
        force_refresh = False
        allow_refresh = allow_refresh or refresh_first
        while out["sent"] + out["planned"] < budget:
            if stop():
                raise RuntimeError("已取消，未继续派遣或刷新")
            candidates = []
            for row in current.values():
                if row["status"] != 1 or row["order_id"] in preview_used:
                    continue
                config = rules["orders"].get(str(row["order_bid"]))
                if config is None:
                    raise ValueError("待派订单缺少配置，未猜测奖励或条件")
                diamond = any(item in DIAMOND_IDS for item, _ in config["award"])
                if row["order_bid"] in blocked or (want and row["order_bid"] not in want):
                    continue
                if config["quality"] == 5 or (config["quality"] >= minimum and (diamond or not only_diamond)):
                    candidates.append((not diamond, -config["quality"], row["order_id"], row, config))
            if candidates and not force_refresh:
                planning_client = r.cli
                if activity is None:
                    activity = _integer(query(23805).get("flag"), 0, 1)
                cost = candidates[0][4]["expend"][0][1]
                if activity:
                    cost = cost * rules["constants"]["discount"] // 1000
                available = assets()
                if available["energy"] < cost:
                    out["msg"] = "派遣情报不足，未派单或刷新"
                    break
                if roster is None:
                    data = query(11000)
                    roster = data.get("partners")
                    if not isinstance(roster, list) or not roster:
                        raise ValueError("伙伴列表缺失，未重查或派单")
                raw, fresh = snapshot()
                if r.cli is not planning_client or fresh != current:
                    raise ValueError("派遣规划连接或订单已变化，未派单")
                used = {pid["partner_id"] for row in fresh.values() for pid in row["assign_ids"]}
                selected = None
                for _, _, _, target, config in sorted(candidates):
                    if stop():
                        raise RuntimeError("已取消，未继续规划或派单")
                    chosen = pick_team(roster, config["condition"], config["limit_num"],
                                       used, rules=rules, prefer=prefer)
                    if chosen:
                        selected = target, chosen
                        break
                if selected is None:
                    out["msg"] = "没有满足全部条件且空闲的伙伴，未派单或刷新"
                    break
                target, chosen = selected
                if dry:
                    out["planned"] += 1
                    preview_used.add(target["order_id"])
                    # Separate IDs prevent a preview from reusing an occupied partner.
                    roster = [row for row in roster if row["partner_id"] not in chosen]
                    current = fresh
                    continue
                client = r.cli
                if client is not planning_client:
                    raise ValueError("派单前连接已变化，未派单")
                out["pendingDispatch"] = {"target": dict(target), "partners": list(chosen),
                                          "at": r.cli.now()}
                accepted = query(23802, {"order_id": target["order_id"],
                                        "assign_ids": [{"partner_id": pid} for pid in chosen]})
                if r.cli is not client or _integer(accepted.get("flag"), 0, 255) != 1:
                    raise ValueError("派遣未获确认，未重试或刷新")
                raw, current = snapshot()
                confirmed = current.get(target["order_id"])
                if (r.cli is not client or confirmed is None or confirmed["order_bid"] != target["order_bid"]
                        or confirmed["status"] not in (2, 3)
                        or {row["partner_id"] for row in confirmed["assign_ids"]} != set(chosen)
                        or (confirmed["status"] == 2 and confirmed["end_time"] <= r.cli.now())):
                    raise ValueError("派遣受理后订单及伙伴未独立确认，未重发")
                out["sent"] += 1
                out["unknown_write"] = False
                out.pop("pendingDispatch", None)
                gate = getattr(client, "_budget_gate", None)
                if gate is not None:
                    try:
                        gate.dispatch_assigned(confirmed, rules["orders"])
                    except Exception as error:
                        out["statisticsWarning"] = "派遣统计未记录：" + type(error).__name__
                        log("  " + out["statisticsWarning"])
                log(f"  派遣已独立确认 {out['sent']} 单")
                continue
            if dry or not allow_refresh or out["refreshed"] >= refresh_budget:
                out["msg"] = "没有符合筛选的未接订单，未继续刷新" if not candidates else "仅预览，未刷新"
                break
            if activity is None:
                activity = _integer(query(23805).get("flag"), 0, 1)
            available = assets()
            minimum_cost = 2000 * rules["constants"]["discount"] // 1000 if activity else 2000
            if available["energy"] < minimum_cost:
                out["msg"] = "派遣情报不足，未继续刷新"
                break
            refresh_client = r.cli
            vip = role_vip(r)
            refresh = rules["refresh"].get(str(vip))
            if not refresh:
                raise ValueError("派遣刷新费用配置缺失")
            mode = "free"
            if raw["free_times"] >= refresh["free_times"]:
                bag = query(10500)
                items = bag.get("item_list")
                if not isinstance(items, list):
                    raise ValueError("刷新道具数量未确认")
                ticket, quantity = rules["constants"]["refresh_cost"][0]
                count = sum(_integer(row.get("quantity")) for row in items
                            if _object(row).get("base_id") == ticket)
                mode = "ticket" if count >= quantity else "gold"
                if mode == "gold" and (stop_on_coin or available.get("gold", 0) < refresh["expend"][0][1]):
                    out["msg"] = "免费刷新和道具不足，未花鑽石刷新"
                    break
                if (mode == "gold" and not unlimited and gold_budget is not None
                        and out["gold"] + refresh["expend"][0][1] > gold_budget):
                    out["msg"] = "本轮派遣钻刷预算已用完，等待下轮"
                    break
            before = dict(raw)
            preflight, rows = snapshot()
            if preflight != before or rows != current:
                raise ValueError("刷新前订单或已用刷新次数发生变化，未刷新")
            client = r.cli
            if client is not refresh_client:
                raise ValueError("刷新前连接已变化，未刷新派遣")
            amount = refresh["expend"][0][1] if mode == "gold" else 0
            before_money = assets() if amount else None
            debit = spending_stack.enter_context(spending(
                client, "dispatch", amount,
                _integer(before_money.get("gold")) if amount else 0, unlimited=unlimited))
            debit.sent()
            accepted = query(23804)
            if r.cli is not client or _integer(accepted.get("flag"), 0, 255) != 1:
                raise ValueError("刷新未获确认，未重发")
            raw, updated = snapshot()
            if mode == "free":
                confirmed = raw["free_times"] == before["free_times"] + 1 and raw["coin_times"] == before["coin_times"]
            elif mode == "gold":
                confirmed = raw["coin_times"] == before["coin_times"] + 1 and raw["free_times"] == before["free_times"]
            else:
                remaining = query(10500).get("item_list")
                if not isinstance(remaining, list):
                    raise ValueError("刷新道具扣除未确认")
                left = sum(_integer(row.get("quantity")) for row in remaining
                           if _object(row).get("base_id") == ticket)
                confirmed = count - left == quantity
            if not confirmed:
                raise ValueError("刷新受理后次数或道具扣除未独立确认，未重发")
            if amount and getattr(client, "_requires_budget", False):
                after_money = assets()
                if (before_money["gold"] - _integer(after_money.get("gold")) != amount
                        or before_money.get("red_gold") != after_money.get("red_gold")):
                    raise ValueError("派遣刷新实际钻石扣款未确认，保留预算占用")
            debit.confirm(amount)
            if any(updated.get(oid) != row for oid, row in current.items() if row["status"] in (2, 3)):
                raise ValueError("刷新后执行中订单发生变化，停止复查")
            out["refreshed"] += 1
            out["unknown_write"] = False
            if mode == "gold":
                out["gold"] += refresh["expend"][0][1]
            current = updated
            force_refresh = False
        out.update(ok=True, idle=out["sent"] == 0 and not dry)
        out["msg"] = out["msg"] or f"派遣确认 {out['sent']} 单；预览 {out['planned']} 单，刷新 {out['refreshed']} 次"
    except Exception as error:
        out["msg"] = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__ + "：派遣结果未确认"
        log("  派遣停止：" + out["msg"])
    finally:
        spending_stack.close()
    return out
