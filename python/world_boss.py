"""Native holiday-boss attempts with pinned playback and independent reward proof."""

from collections import Counter
from contextlib import ExitStack, contextmanager
from copy import deepcopy
import json
from pathlib import Path

from daily_rewards_runtime import _PinnedClaimSession, _error, _options, _typed_reward_reply
from task_registry import Task, TaskResult

NAME = "限時世界 BOSS"
AGENT_TITLE = "\u7279\u5de5\u6311\u6230"
CMD_WB_INFO, CMD_WB_FIGHT, CMD_WB_RESULT, CMD_WB_BUY = 28800, 28801, 28802, 28803


def load_rules():
    from paths import res_path
    value = json.loads(Path(res_path("valentine_cfg.json")).read_text(encoding="utf-8"))
    if (value.get("schema") != 1 or value.get("bid") != 93050
            or value.get("panelType") != 150 or value.get("formationType") != 33
            or value.get("battleType") != 41 or not isinstance(value.get("camps"), dict)
            or not value["camps"] or value.get("buyCosts") != [[3, 200], [3, 200]]):
        raise ValueError("假面舞會原生配置缺失或无效")
    for camp, group in value["camps"].items():
        if not camp.isdecimal() or not isinstance(group, dict) or not group:
            raise ValueError("假面舞會活动配置无效")
        for ident, row in group.items():
            if (not ident.isdecimal() or not isinstance(row, dict)
                    or any(type(row.get(key)) is not int or row[key] <= 0
                           for key in ("id", "camp_id", "boss_id", "time"))
                    or row["id"] != int(ident) or row["camp_id"] != int(camp)
                    or row["time"] != 2 or type(row.get("buy_time")) is not int
                    or row["buy_time"] not in (0, 2) or not row.get("title_name")
                    or not isinstance(row.get("reward"), list) or not row["reward"]
                    or any(not isinstance(item, list) or len(item) != 2
                           or any(type(part) is not int or part <= 0 for part in item)
                           for item in row["reward"])):
                raise ValueError("假面舞會关卡、次数或奖励配置无效")
    return value


def load_boss_cfg():
    return load_rules()["camps"]


def load_buy_cost():
    return load_rules()["buyCosts"]


def family_limits(rules, title):
    limits = {(row["time"], row["buy_time"]) for camp in rules["camps"].values()
              for row in camp.values() if row["title_name"] == title}
    if len(limits) != 1:
        raise ValueError("当前世界 BOSS 没有唯一匹配的活动次数配置")
    free, paid = limits.pop()
    return {"time": free, "buy_time": paid, "title_name": title}


def catalog(codec, reply, rules, expected_title=None):
    rows = _typed_reward_reply(codec, 16601, reply)["holiday_list"]
    candidates = [row for row in rows
                  if row["bid"] == rules["bid"] or row["panel_type"] == rules["panelType"]]
    if not candidates:
        return None
    if len(candidates) != 1:
        raise ValueError("假面舞會活动入口重复，未猜测当前活动")
    row = candidates[0]
    if row["bid"] != rules["bid"] or row["panel_type"] != rules["panelType"]:
        raise ValueError("假面舞會活动入口与面板不符")
    if row["remain_sec"] == 0:
        return None
    if expected_title and row["title"] != expected_title:
        raise ValueError("Current activity title does not match the requested activity")
    if str(row["camp_id"]) not in rules["camps"]:
        if not row["camp_id"] or row["cli_type"] != 15:
            raise ValueError("当前世界 BOSS 不属于已支持的活动类型")
        family_limits(rules, row["title"])
    return deepcopy(row)


def state(codec, reply, entry, rules, *, initial=None):
    value = deepcopy(_typed_reward_reply(codec, CMD_WB_INFO, reply))
    # 28800.id is the selected base ID, not 16601.camp_id.
    group = rules["camps"].get(str(entry["camp_id"]))
    rule = (group.get(str(value["id"])) if group is not None else
            family_limits(rules, entry["title"]))
    if (not value["id"] or initial is not None and value["id"] != initial
            or rule is None or value["buy_time"] > rule["buy_time"]
            or value["time"] + value["buy_time"] > rule["time"] + rule["buy_time"]):
        raise ValueError("世界 BOSS 关卡或剩余次数未确认")
    return value, rule


@contextmanager
def attempt_budget(client, cost, gold):
    from spending import spending

    gate = getattr(client, "_budget_gate", None)
    previous = gate.policy if gate is not None else None
    try:
        if gate is not None:
            policy = deepcopy(gate.settings())
            other = gate.summary()["categories"]["other"]
            policy["categories"]["other"] = max(policy["categories"]["other"], other + cost)
            gate.policy = policy
        with spending(client, "other", cost, gold) as debit:
            yield debit
    finally:
        if gate is not None:
            gate.policy = previous


class Session(_PinnedClaimSession):
    def __init__(self, reader, stop):
        super().__init__(reader, stop, NAME)
        self.codec = self.reader.client.codec
        self.day = int(self.reader.client.now() + 28800) // 86400
        self.expiry = None

    def check(self):
        super().check()
        now = self.reader.client.now()
        if int(now + 28800) // 86400 != self.day:
            raise RuntimeError("假面舞會已跨日，未继续操作")
        if self.expiry is not None and now >= self.expiry:
            raise RuntimeError("假面舞會已到结束时间，未继续操作")

    def request(self, command, values=None):
        if command not in (16601, 28800, 28801, 28803, 11211, 20030, 10500):
            raise ValueError("假面舞會不发送结算推送、跳过或阵容保存")
        reply = self.query(command, values)
        _typed_reward_reply(self.codec, command, reply)
        return reply

    def resources(self):
        from nvshen_bot import valid_asset_snapshot
        from query_runtime import bag_snapshot_rows
        bag = self.request(10500)
        assets = self.reader.assets(refresh=True, secs=6)
        self.check()
        if not valid_asset_snapshot(assets) or not {"gold", "red_gold", "coin"} <= set(assets):
            raise ValueError("假面舞會当前资源未确认")
        items = Counter()
        for row in bag_snapshot_rows(bag):
            items[row["base_id"]] += row["quantity"]
        return items, assets

    def interrupted(self):
        self.check()
        return False


def _settlement(session, settled, cursor, rules):
    _typed_reward_reply(session.codec, 28802, settled)
    witnessed = found = False
    for code, raw in session.reader.client.frames[cursor:]:
        if code not in (20027, 20020, 20013, 20002, 20004, 28802):
            continue
        data = raw if isinstance(raw, dict) else session.codec.decode(code, raw)
        if code != 28802:
            if data.get("combat_type") == rules["battleType"]:
                witnessed = True
        elif data == settled:
            found = witnessed
            break
    if not found:
        raise ValueError("假面舞會结算没有本次类型41战斗帧关联，未重发")
    if any(row["base_id"] <= 0 or row["num"] <= 0 for row in settled["reward"]):
        raise ValueError("假面舞會结算奖励无效，未重发")
    return settled


def run_task(reader, params=None, log=None, stop=None):
    summary = {"kind": "valentine", "fights": 0, "buys": 0, "damage": 0,
               "rewards": [], "spentDiamonds": 0, "unknownWrite": False}
    session, log = None, log or (lambda _: None)
    title = NAME
    stack = ExitStack()
    completed = 0

    def result(ok, detail, preview=False):
        return TaskResult(ok, summary["fights"], detail,
                          [summary] + (session.records if session else []),
                          skipped=preview, idle=ok and not preview and summary["fights"] == 0)

    try:
        ps = _options(params, ("dry_run", "allow_buy", "skip_after_first"))
        maximum, buy_limit, budget = (ps.get("max_fights", 2), ps.get("max_buy", 0),
                                       ps.get("max_diamonds", 0))
        if (type(maximum) is not int or not 0 <= maximum <= 4
                or type(buy_limit) is not int or not 0 <= buy_limit <= 2
                or type(budget) is not int or not 0 <= budget <= 400):
            raise ValueError("假面舞會挑战次数或购买预算无效")
        if buy_limit and not (ps.get("allow_buy", False) and budget > 0):
            raise ValueError("假面舞會买次数需明确开启并设置鑽石预算")
        expected_title = ps.get("expected_title")
        if expected_title is not None and (not isinstance(expected_title, str) or not expected_title.strip()):
            raise ValueError("活动名称无效")
        rules, session = load_rules(), Session(reader, stop)
        entry = catalog(session.codec, session.request(16601), rules, expected_title)
        summary["catalogEntry"] = entry
        if entry is None:
            return result(True, title + "当前未开放，未挑战或购买")
        title = entry["title"]
        session.expiry = session.reader.client.now() + entry["remain_sec"]
        current, rule = state(session.codec, session.request(28800), entry, rules)
        stage = current["id"]
        daily_limit = rule["time"] + rule["buy_time"]
        completed = daily_limit - current["time"] - current["buy_time"]

        def info():
            return state(session.codec, session.request(28800), entry, rules, initial=stage)

        def fresh_entry():
            fresh = catalog(session.codec, session.request(16601), rules, expected_title)
            if (fresh is None or any(fresh[key] != entry[key]
                                     for key in ("bid", "camp_id", "panel_type", "cli_type", "title"))
                    or session.reader.client.now() + fresh["remain_sec"] > session.expiry + 3):
                raise ValueError("假面舞會活动身份或有效期变化，未继续")
            session.expiry = min(session.expiry, session.reader.client.now() + fresh["remain_sec"])

        summary.update(before=deepcopy(current), after=deepcopy(current), title=title,
                       dailyLimit=daily_limit, completedToday=completed, serverDay=session.day)
        if ps.get("expected_title") and rule["title_name"] != ps["expected_title"]:
            raise ValueError("Current boss does not match the requested activity")
        if ps.get("dry_run", False) or maximum == 0:
            return result(True, f"{title}仅查看：剩余{current['time']}次，"
                          f"可购买{current['buy_time']}次；未挑战或购买", True)
        receipt, owned = None, None

        def reserve(action, **evidence):
            nonlocal receipt
            if receipt is None:
                from exploration_shop import SpendReceipt
                receipt = stack.enter_context(SpendReceipt(
                    session.bot.role, "holiday-boss", session.day, allow_confirmed=True))
                if info()[0] != current or session.request(20030)["is_in_combat"] != 0:
                    raise ValueError("锁定后世界 BOSS 次数或战斗状态已变化")
            receipt.save("pending", action=action, before=current, camp=entry["camp_id"],
                         title=title, **evidence)
            summary["unknownWrite"] = True

        def confirmed(action, **evidence):
            receipt.save("confirmed", action=action, before=current, camp=entry["camp_id"],
                         title=title, **evidence)
            summary["unknownWrite"] = False

        for _ in range(maximum):
            session.check()
            if (not current["time"] and (not ps.get("allow_buy", False)
                    or summary["buys"] >= buy_limit or not current["buy_time"])):
                break
            if session.request(20030)["is_in_combat"] != 0:
                raise ValueError("当前仍在战斗，未进入假面舞會")
            saved = session.request(11211, {"type": rules["formationType"]})
            from formation_runtime import _team
            from panel_partner import fetch_partners
            team = _team(saved)
            if saved["type"] != rules["formationType"] or not team["pos_info"]:
                raise ValueError("假面舞會没有现有专属阵容，请先手动布阵")
            if owned is None:
                heroes = session.reader.call(fetch_partners, session.reader, log)
                owned = {hero["partner_id"]: hero for hero in heroes}
            bids = set()
            for row in team["pos_info"]:
                hero = owned.get(row["id"])
                if hero is None or hero["bid"] in bids or hero["power"] <= 0:
                    raise ValueError("假面舞會阵容伙伴未拥有、重复或无战力")
                bids.add(hero["bid"])
            if not current["time"]:
                if (not ps.get("allow_buy", False) or summary["buys"] >= buy_limit
                        or not current["buy_time"]):
                    break
                cost = rules["buyCosts"][0 if current["buy_time"] == rule["buy_time"] else 1][1]
                if summary["spentDiamonds"] + cost > budget:
                    break
                _, money = session.resources()
                if money["gold"] < cost or money["red_gold"] != 0:
                    raise ValueError("世界 BOSS 普通钻石不足或红钻支付顺序未确认，未购买")
                fresh_entry()
                if info()[0] != current or session.request(20030)["is_in_combat"] != 0:
                    raise ValueError("假面舞會购买前状态已变化或仍在战斗")
                with attempt_budget(session.reader.client, cost, money["gold"]) as debit:
                    reserve("buy", cost=cost, goldBefore=money["gold"], ledgerId=debit.ident)
                    cursor = len(session.reader.client.frames)
                    debit.sent()
                    ack = session.request(28803)
                    record = session.records[-1]
                    if ack["flag"] != 1:
                        if ack["flag"] == 0:
                            debit.confirm(0)
                            confirmed("buy-rejected", reply=ack)
                        raise ValueError("世界 BOSS 购买未获确认，未重发")
                    after, _ = info()
                    _, received = session.resources()
                    expected = dict(current, time=current["time"] + 1, buy_time=current["buy_time"] - 1)
                    pushes = [raw for code, raw in session.reader.client.frames[cursor:] if code == 10302]
                    latest = pushes[-1] if pushes else None
                    if isinstance(latest, bytes):
                        latest = session.codec.decode(10302, latest)
                    _typed_reward_reply(session.codec, 10302, latest)
                    if (after != expected or received["gold"] != money["gold"] - cost
                            or latest["gold"] != received["gold"]
                            or received["red_gold"] != money["red_gold"]):
                        raise ValueError("世界 BOSS 购买扣款或新增次数未独立确认，未重发")
                    debit.confirm(cost)
                    confirmed("buy", after=after, cost=cost, ledgerId=debit.ident)
                    record.update(confirmed=True, before=current, after=after, cost=cost)
                current = after
                summary["buys"] += 1
                summary["spentDiamonds"] += cost
                summary["unknownWrite"] = False
                summary["after"] = deepcopy(current)
            items, money = session.resources()
            fresh_entry()
            if (info()[0] != current or session.request(11211, {"type": rules["formationType"]}) != saved
                    or session.request(20030)["is_in_combat"] != 0):
                raise ValueError("假面舞會出战前次数、阵容或战斗状态已变化")
            body = {key: team[key] for key in ("formation_type", "pos_info", "hallows_id")}
            body["id"] = current["id"]
            reserve("fight", formation=body)
            cursor = len(session.reader.client.frames)
            ack = session.request(28801, body)
            record = session.records[-1]
            if ack["flag"] != 1:
                if ack["flag"] == 0:
                    confirmed("fight-rejected", reply=ack)
                raise ValueError("假面舞會挑战被拒绝，未重发")
            playback = {"skip_world_boss": True} if ps.get("skip_after_first") and completed else {}
            settled = session.reader.call(
                session.bot.fight, {28802}, after=cursor, combat_type=rules["battleType"],
                deadline=90, idle_timeout=20, stop=session.interrupted, tag=title, **playback)
            session.check()
            settled = _settlement(session, settled, cursor, rules)
            after, _ = info()
            after_items, received = session.resources()
            from task_feature import ASSET_NAME2ID
            asset_fields = {bid: name for name, bid in ASSET_NAME2ID.items()}
            awards = Counter()
            for row in settled["reward"]:
                awards[row["base_id"]] += row["num"]
            if any(bid in asset_fields for bid in awards):
                pushes = [raw for code, raw in session.reader.client.frames[cursor:] if code == 10302]
                newest = pushes[-1] if pushes else None
                if isinstance(newest, bytes):
                    newest = session.codec.decode(10302, newest)
                _typed_reward_reply(session.codec, 10302, newest)
                if any(newest.get(asset_fields[bid]) != received.get(asset_fields[bid])
                       for bid in awards if bid in asset_fields):
                    raise ValueError("假面舞會货币奖励读取与最新推送不符，未重发")
            for bid, amount in awards.items():
                field = asset_fields.get(bid)
                if field:
                    if field not in money or received.get(field, -1) < money[field] + amount:
                        raise ValueError("假面舞會货币奖励未独立到账，未重发")
                elif after_items[bid] < items[bid] + amount:
                    raise ValueError("假面舞會道具奖励未独立到账，未重发")
            if (after != dict(current, time=current["time"] - 1)
                    or received["gold"] < money["gold"]
                    or received["red_gold"] < money["red_gold"]
                    or session.request(20030)["is_in_combat"] != 0):
                raise ValueError("假面舞會次数扣除或战斗结束未独立确认，未重发")
            confirmed("fight", after=after, settlement=settled)
            record.update(confirmed=True, before=current, after=after, settlement=settled)
            summary["fights"] += 1
            completed += 1
            summary["completedToday"] = completed
            summary["damage"] += settled["all_dps"]
            summary["rewards"].append(settled["reward"])
            summary["unknownWrite"] = False
            current = after
            summary["after"] = deepcopy(current)
            log(f"  {title}今日已用{completed}/{daily_limit}次，本轮结算{summary['fights']}场")
        summary["remainingAttempts"] = current["time"]
        summary["remainingPurchases"] = current["buy_time"]
        return result(True, f"{title}今日{completed}/{daily_limit}场，本轮确认{summary['fights']}场；"
                      f"购买{summary['buys']}次，花{summary['spentDiamonds']}钻")
    except Exception as error:
        return result(False, title + "未完成：" + _error(error))
    finally:
        stack.close()


def run_valentine(r, log=None, dry=True, max_buy=0, **options):
    result = run_task(r, dict(options, dry_run=dry, max_buy=max_buy), log)
    summary = result.replies[0]
    return dict(summary, ok=result.ok, msg=result.detail, dps=summary["damage"],
                records=result.replies, skipped=result.skipped, idle=result.idle)


class ValentineBoss:
    def __init__(self, r, log=None):
        self.r, self.log = r, log

    def run(self, dry=True, max_buy=0, **options):
        return run_valentine(self.r, self.log, dry, max_buy, **options)


def _mk_valentine():
    def run(bot, ctx):
        import task_feature as TF
        return run_task(TF.make_r(bot, ctx.get("log")),
                        (ctx.get("params") or {}).get("valentine"),
                        ctx.get("log"), ctx.get("stop"))
    return Task("valentine", NAME, "活动", run, probe=16601,
                desc="使用当前活动和现有专属阵容，核对挑战结算、剩余次数和奖励到账",
                need_team=True, default=True)


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description=NAME)
    parser.add_argument("--cfg", action="store_true")
    args = parser.parse_args()
    if args.cfg:
        print(json.dumps(load_rules(), ensure_ascii=False, indent=2))
    else:
        parser.print_help()
