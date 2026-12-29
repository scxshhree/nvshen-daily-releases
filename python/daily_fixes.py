#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""daily_fixes"""
import json
import os
import sys
import time
from contextlib import contextmanager, ExitStack
from pathlib import Path
import hashlib

sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

try:
    from paths import APP_DIR as HERE
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

# ---- 爬塔 ----
CMD_TOWER_INFO = 11320
CMD_TOWER_BUY = 11321
CMD_TOWER_FIGHT = 11322
CMD_TOWER_SWEEP = 11324
CMD_TOWER_AWARD = 11328
TOWER_BUY_GOLD = 20          # ★ 实测：11321 扣 20 钻
TOWER_RECEIPT_DIR = Path(HERE) / "tower_receipts"

# ---- 装备合成 ----
CMD_EQM_PREVIEW = 11079
CMD_EQM_MAKE = 11080
CMD_EQM_ONEKEY = 11081
# 4 组的最高阶（partner_eqm_data.lua data_eqm_compose_id）
EQM_TOP_IDS = (40117, 40217, 40317, 40417)
# ★ 从最低阶开始试（便宜）
EQM_LOW_IDS = (40102, 40202, 40302, 40402,   # 第 1 阶
               40103, 40203, 40303, 40403,   # 第 2 阶
               40104, 40204, 40304, 40404)   # 第 3 阶

# ---- 派遣 ----
CMD_DISP_LIST = 23800
CMD_DISP_REFRESH = 23804
CMD_DISP_CLAIM = 23806

# ---- 快速作战 ----
CMD_FC_INFO = 13006
CMD_FC_FIGHT = 13004

# ---- 竞技场 + 盛典 ----
CMD_ARENA_INFO = 20200
CMD_ARENA_LIST = 20201
CMD_ARENA_FIGHT = 20203
CMD_ARENA_REVENGE = 20204
CMD_ARENA_REFRESH = 20206     # ★ 刷新对手列表 -> {'code':1,'msg':'刷新成功'}
CMD_ARENA_BUY = 20207         # ★ 购买挑戰次数 {num} -> {'code':1,'msg':'購買成功'}
CMD_ARENA_BUY_INFO = 20208    # {had_combat_num, num_list}
CMD_GBOSS_INFO = 21300         # 公會Boss 基礎信息
CMD_GBOSS_BUY = 21312          # ★ 買挑戰次數 {type:1} -20钻
CMD_GBOSS_FIGHT = 21308        # ★ 挑戰（用户授權：只在補 90013 时發 1 次）
CMD_GBOSS_SWEEP = 21317        # 掃蕩 {boss_id}（需先打 1 次）
CMD_HANGJI_INFO = 13017        # 掛機獎勵查詢 -> {hook_time, list:[{bid,num}]}
CMD_HANGJI_CLAIM = 13018       # ★ 掛機獎勵領取（給 bid=7 派遣情報）
IDLE_RECEIPT_DIR = Path(HERE) / "idle_reward_receipts"
CMD_GUILD_DONATE_INFO = 13523   # 捐獻情況
CMD_GUILD_DONATE = 13524        # ★ 公會捐獻 -> {type} 实测 type=1 成功
CMD_FEST_LIST = 24810
CMD_FEST_CLAIM = 24812
FEST_ARENA_ID = 13793

# ★ 原始 sleep（不被抢速缩放）—— 等战斗结算用
_REAL_SLEEP = time.sleep
DF_SELF = sys.modules[__name__]        # ★ 实测：竞技场胜场任务


def _send(r, cmd, body=None, secs=8.0):
    try:
        return r.send(cmd, body or {}, secs=secs) or {}
    except Exception:
        return {}


def _gold(r):
    try:
        return (r.assets(refresh=True) or {}).get("gold") or 0
    except Exception:
        return 0


# ======================================================================
# ① 爬塔扫荡
# ======================================================================

def _tower_receipt_path(role):
    identity = list(role[:2])
    if (len(identity) != 2 or type(identity[0]) is not int or identity[0] <= 0
            or not isinstance(identity[1], str) or not identity[1]):
        raise ValueError("通天塔角色身份缺失")
    return TOWER_RECEIPT_DIR / (hashlib.sha256(json.dumps(identity).encode()).hexdigest() + ".json")


def _tower_saved(role):
    path = _tower_receipt_path(role)
    if not path.exists():
        return {"version": 1, "role": list(role[:2]), "pending": None}
    with path.open("rb") as source:
        raw = source.read(65537)
    if len(raw) > 65536:
        raise ValueError("通天塔收据过大，未发送")
    value = json.loads(raw.decode("utf-8"))
    if (not isinstance(value, dict) or set(value) != {"version", "role", "pending"}
            or type(value["version"]) is not int or value["version"] != 1
            or not isinstance(value["role"], list) or len(value["role"]) != 2
            or type(value["role"][0]) is not int or value["role"] != list(role[:2])):
        raise ValueError("通天塔收据身份或结构无效，未发送")
    pending = value["pending"]
    if pending is not None and (
            not isinstance(pending, dict) or set(pending) != {"command", "day", "tower", "count", "buy_count"}
            or any(type(v) is not int or v < 0 for v in pending.values())
            or pending["command"] not in (11321, 11324) or not pending["tower"]
            or pending["count"] > 5 or pending["buy_count"] > 3):
        raise ValueError("通天塔待核实收据无效，未发送")
    return value


@contextmanager
def _tower_receipt(role):
    path = _tower_receipt_path(role)
    path.parent.mkdir(parents=True, exist_ok=True)
    lock = path.with_suffix(".lock")
    try:
        handle = lock.open("x", encoding="utf-8")
    except FileExistsError:
        raise RuntimeError("通天塔已有执行或遗留锁，请先核实；未发送")
    try:
        saved = _tower_saved(role)
        def write(pending):
            updated = dict(saved, pending=pending)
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


def tower_sweep(r, log=None, max_buy=1, dry=False, stop=None, times=3,
                daily_only=True, sweep_to=0, mode="sweep"):
    """Bounded sweeps with explicit purchase budget and independently read counters."""
    from copy import deepcopy
    from daily_rewards_runtime import _PinnedClaimSession, _typed_reward_reply
    from daily_runtime import daily_snapshot
    from nvshen_bot import valid_asset_snapshot
    from types import SimpleNamespace

    log = log or (lambda _: None)
    out = {"ok": False, "swept": 0, "bought": 0, "gold_used": 0,
           "unknownWrite": False, "records": [], "idle": False, "preview": False}
    session, stack = None, ExitStack()
    try:
        if (type(max_buy) is not int or not 0 <= max_buy <= 1 or type(dry) is not bool
                or type(daily_only) is not bool or type(times) is not int or not 0 <= times <= 3
                or type(sweep_to) is not int or not 0 <= sweep_to <= 2000
                or mode != "sweep"):
            raise ValueError("通天塔扫荡参数无效；只执行已通关层扫荡，不自动挑战新层")
        if times == 0:
            return dict(out, ok=True, preview=True, msg="通天塔次数为零，未查询或操作")
        session = _PinnedClaimSession(r, stop, "通天塔")
        session.check()
        if dry:
            saved, write = _tower_saved(session.identity), None
        else:
            saved, write = stack.enter_context(_tower_receipt(session.identity))
        if saved["pending"] is not None:
            out.update(unknownWrite=True, pendingReceipt=deepcopy(saved["pending"]))
            if not dry:
                raise RuntimeError("通天塔存在历史结果未知的请求，须先核实；未重发")
        now = session.reader.client.now()
        if type(now) is not int or now < 0:
            raise ValueError("通天塔服务器时间未确认")
        day = (now + 28800) // 86400

        def check():
            session.check()
            current = session.reader.client.now()
            if type(current) is not int or current < 0 or (current + 28800) // 86400 != day:
                raise RuntimeError("通天塔已跨日或时间无效，未继续")

        def query(command, values=None):
            check()
            reply = session.query(command, values)
            check()
            return deepcopy(_typed_reward_reply(session.reader.client.codec, command, reply))

        def state():
            value = query(CMD_TOWER_INFO)
            if value["result"] != 1 or value["count"] > 5 or value["buy_count"] > 3:
                raise ValueError("通天塔次数状态无效或查询被拒绝")
            ids = [row["id"] for row in value["award_list"]]
            if len(ids) != len(set(ids)) or any(not row["id"] or row["status"] not in (0, 1, 2)
                                              for row in value["award_list"]):
                raise ValueError("通天塔奖励状态不完整")
            value["award_list"].sort(key=lambda row: row["id"])
            return value

        def daily():
            check()
            reply = query(10400)
            row = daily_snapshot(SimpleNamespace(send=lambda *args, **kwargs: reply)).get(90012)
            check()
            if row is None:
                raise ValueError("通天塔日常进度缺失，未扫荡或购买")
            if row["finish"] in (1, 2):
                return row, 0
            progress = row["progress"]
            if len(progress) != 1 or progress[0]["target"] != 3 or not 0 <= progress[0]["value"] < 3:
                raise ValueError("通天塔日常计数不完整，未扫荡或购买")
            return row, 3 - progress[0]["value"]

        def money():
            value = session.reader.assets(refresh=True, secs=6)
            check()
            if not valid_asset_snapshot(value):
                raise ValueError("通天塔资产快照缺失")
            return value

        def reserve(command):
            check()
            write({"command": command, "day": day, "tower": target,
                   "count": info["count"], "buy_count": info["buy_count"]})
            out["unknownWrite"] = True

        def reject(before_money):
            after_money = money()
            if (state() != info or any(after_money[key] != before_money[key]
                                      for key in ("gold", "red_gold"))
                    or daily_only and daily()[0] != objective):
                raise ValueError("通天塔拒绝回包伴随状态变化，结果未知，未重发")
            write(None)
            out["unknownWrite"] = False

        info = state()
        objective, remaining = daily() if daily_only else (None, times)
        target = sweep_to or info["max_tower"]
        if target > info["max_tower"]:
            raise ValueError("通天塔目标尚未通关，未改成挑战")
        out.update(before=deepcopy(info), dailyBefore=deepcopy(objective), target=target)
        if dry:
            return dict(out, ok=True, preview=True, msg="通天塔仅预览；未扫荡、购买或挑战")
        if not target or not remaining:
            return dict(out, ok=True, idle=True, msg="通天塔日常已达标或没有可扫荡层，未重复操作")
        for _ in range(min(times, remaining)):
            check()
            fresh = state()
            if fresh != info:
                raise ValueError("通天塔次数或楼层变化，未沿用旧状态")
            if daily_only:
                current, left = daily()
                if current != objective:
                    raise ValueError("通天塔日常进度变化，未沿用旧状态")
                if not left:
                    break
            if info["count"] == 0 and (not max_buy or info["buy_count"] >= 1 or out["bought"] >= max_buy):
                break
            before_money = money()
            if query(20030)["is_in_combat"] != 0:
                raise ValueError("通天塔当前有战斗，未扫荡或退出")
            if state() != info:
                raise ValueError("通天塔发包前次数变化，未发送")
            if info["count"] == 0:
                if before_money["gold"] < TOWER_BUY_GOLD:
                    break
                cursor = len(session.reader.client.frames)
                if before_money["red_gold"]:
                    raise ValueError("通天塔当前含紅鑽，支付顺序未实证；未购买")
                from spending import spending
                debit = stack.enter_context(spending(
                    session.reader.client, "tower", TOWER_BUY_GOLD, before_money["gold"]))
                reserve(CMD_TOWER_BUY)
                debit.sent()
                reply = query(CMD_TOWER_BUY)
                if reply["result"] == 0:
                    reject(before_money)
                    debit.confirm(0)
                    raise ValueError("通天塔购买被拒绝，未重发或继续")
                expected = dict(info, count=1, buy_count=info["buy_count"] + 1)
                after = state()
                after_money = money()
                pushes = [raw for command, raw in session.reader.client.frames[cursor:] if command == 10302]
                last = pushes[-1] if pushes else None
                if isinstance(last, bytes):
                    last = session.reader.client.codec.decode(10302, last)
                _typed_reward_reply(session.reader.client.codec, 10302, last)
                if (reply["result"] != 1 or reply["count"] != 1
                        or reply["buy_count"] != expected["buy_count"] or after != expected
                        or after_money["gold"] != before_money["gold"] - TOWER_BUY_GOLD
                        or after_money["red_gold"] != before_money["red_gold"]
                        or last["gold"] != after_money["gold"] or last["red_gold"] != after_money["red_gold"]):
                    raise ValueError("通天塔购买次数或20钻扣款未独立确认，未重发")
                debit.confirm(TOWER_BUY_GOLD)
                write(None)
                out["bought"] += 1
                out["gold_used"] += TOWER_BUY_GOLD
                out["unknownWrite"] = False
                out["records"].append({"phase": "purchaseConfirmed", "after": deepcopy(after)})
                info, before_money = after, after_money
                check()
            # Never let a zero-count sweep implicitly buy another attempt.
            if info["count"] <= 0 or state() != info:
                raise ValueError("通天塔扫荡前无已确认次数，未发送")
            reserve(CMD_TOWER_SWEEP)
            reply = query(CMD_TOWER_SWEEP, {"tower": target})
            if reply["result"] == 0:
                reject(before_money)
                raise ValueError("通天塔扫荡被拒绝，未重发或继续购买")
            expected = dict(info, count=info["count"] - 1)
            after = state()
            after_money = money()
            if (reply["result"] != 1 or reply["count"] != expected["count"]
                    or reply["buy_count"] != info["buy_count"] or after != expected
                    or after_money["gold"] != before_money["gold"]
                    or after_money["red_gold"] != before_money["red_gold"]):
                raise ValueError("通天塔扫荡次数或资源未独立确认，未重发")
            if daily_only:
                current, left = daily()
                old_value = objective["progress"][0]["value"]
                if (len(current["progress"]) != 1 or current["progress"][0]["value"] != old_value + 1
                        or current["progress"][0]["target"] != 3):
                    raise ValueError("通天塔日常进度未独立确认，未重发")
                objective = current
            write(None)
            out["unknownWrite"] = False
            out["swept"] += 1
            info = after
            out["after"] = deepcopy(info)
            out["records"].append({"phase": "sweepConfirmed", "after": deepcopy(info),
                                   "daily": deepcopy(objective)})
            log(f"  通天塔第{target}层扫荡已确认{out['swept']}次，购买{out['bought']}次")
        out["ok"], out["idle"] = True, not out["swept"] and not out["bought"]
        out["msg"] = f"通天塔扫荡{out['swept']}次，购买{out['bought']}次，花{out['gold_used']}钻"
    except Exception as error:
        detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        out["msg"] = "通天塔未完成：" + detail
    finally:
        if session is not None:
            out["records"].extend(session.records)
        stack.close()
    return out


def _legacy_tower_sweep(r, log=None, max_buy=1, dry=False):
    """★ 爬塔扫荡（免费扫完 → 花 20 钻买次数继续扫）。

    Args:
        max_buy: 最多买几次（默认 **1**，即 20 钻）

    Returns:
        `{"ok":, "swept":, "bought":, "gold_used":, "msg":}`
    """
    log = log or (lambda s: None)
    out = {"ok": False, "swept": 0, "bought": 0, "gold_used": 0, "msg": ""}
    d = _send(r, CMD_TOWER_INFO)
    if not d:
        out["msg"] = "11320 无回包"
        log("  " + out["msg"])
        return out
    top = int(d.get("max_tower") or 0)
    cnt = int(d.get("count") or 0)
    log(f"  11320 max_tower={top} count={cnt} buy={d.get('buy_count')}")
    if top <= 0:
        out["ok"], out["idle"] = True, True
        out["msg"] = "没有可扫的层"
        log("  " + out["msg"])
        return out

    #   那個默認每次執行任務前都領一下，你不就有情報了？」
    #   派遣每單 2000 情報；掛機獎劵 bid=7 = 派遣情報（12h 實測 10291）。

    #
    #   ## 實測（扫蕩計入 90012）
    #   ```
    #   扫蕩前 90012: (0, 0, 3)
    #   11324 {tower:893} -> {result:1, count:1}
    #   11324 {tower:893} -> {result:1, count:0}
    #   扫蕩後 90012: (0, 2, 3)   ★ 扫蕩算進度！
    #   ```
    #
    #   ⇒ 不需要 11322 真打（20 秒/場），扫蕩（1秒/次）就夠了
    #   ⇒ 3 次 = 2 免谹 + 1 付費（20 钻）
    g0 = _gold(r)
    # ① 先用免费次数扫
    while cnt > 0:
        if dry:
            log(f"  (dry) 将扫 tower={top} count={cnt}")
            break
        rr = _send(r, CMD_TOWER_SWEEP, {"tower": top}, secs=9)
        if (rr or {}).get("result") == 1:
            out["swept"] += 1
            cnt = int(rr.get("count") or (cnt - 1))
            log(f"    扫荡 tower={top} -> 成功（剩 {cnt} 次）")
        else:
            log(f"    扫荡失败 {str(rr)[:70]}")
            break
        time.sleep(0.15)
    # ② 免费用完 ⇒ 买次数（20 钻/次）
    #
    #   ★★★ 2026-10-19 用户纠正：
    #   > 「为什么会扫荡五次啊，任务要求不是三次吗，
    #   >   2次免费+1次付费次数就行了啊」
    #
    #   旧行为：扫 2 次免费 + 买 3 次 = 共 5 次（花 60 钻）
    #   新行为：扫 2 次免费 + 买 **1** 次 = 共 **3 次**（花 20 钻）
    #   ⇒ `max_buy` 默认从 3 改成 **1**。
    while (cnt <= 0 and out["bought"] < max_buy
           and int(d.get("buy_count") or 0) + out["bought"] < 1):
        if dry:
            log(f"  (dry) 将买次数 x{max_buy - out['bought']}（{TOWER_BUY_GOLD}钻/次）")
            break
        rr = _send(r, CMD_TOWER_BUY, secs=9)
        if (rr or {}).get("result") == 1:
            out["bought"] += 1
            cnt = int(rr.get("count") or 1)
            out["gold_used"] += TOWER_BUY_GOLD
            log(f"    买次数 -> 成功（count={cnt} buy={rr.get('buy_count')}）")
            # 立刻扫掉
            rs2 = _send(r, CMD_TOWER_SWEEP, {"tower": top}, secs=9)
            if (rs2 or {}).get("result") == 1:
                out["swept"] += 1
                cnt = int(rs2.get("count") or 0)
                log(f"    扫荡 -> 成功（剩 {cnt} 次）")
            time.sleep(0.15)
        else:
            log(f"    买次数失败 {str(rr)[:70]}")
            break
    g1 = _gold(r)
    out["gold_used"] = max(out["gold_used"], (g0 or 0) - (g1 or 0))
    out["ok"] = out["swept"] > 0
    if out["swept"] == 0 and cnt <= 0 and (max_buy == 0 or int(d.get("buy_count") or 0) >= 1):
        out["ok"], out["idle"] = True, True
    out["msg"] = f"扫荡 {out['swept']} 次，买 {out['bought']} 次，花 {out['gold_used']} 钻"
    log("  ⇒ " + out["msg"])
    return out


# ======================================================================
# ② 装备一键合成
# ======================================================================

def _load_eqm_compose():
    """★★★★★ 讀裝備合成配置（`partner_eqm_data.lua`的 `data_eqm_compose_id`）。

    ## 配置原文
    ```lua
    [1] = {
      [1] = {id=40102, type=1, expend={{40101,3},{1,1056}}, next_id=40103},
      [2] = {id=40103, type=1, expend={{40102,3},{1,2323}}, next_id=40104},
      ...
    }
    ```
    ⇒ `id` = 產物 base_id
    ⇒ `expend={{m, n}, {1, coin}}` = 需 `m`×`n` 材料 + `coin` 金幣

    Returns:
        `[(prod_id, need_id, need_num, coin), ...]` 按金幣升序
    """
    import re as _re
    out = []
    try:
        base = os.path.dirname(os.path.abspath(__file__))
        for cand in (os.path.join(base, "src_lua", "config", "partner_eqm_data.lua"),
                     os.path.join(os.path.dirname(base), "src_lua", "config",
                                  "partner_eqm_data.lua")):
            if not os.path.isfile(cand):
                continue
            txt = open(cand, encoding="utf-8", errors="replace").read()
            c = _re.sub(r"\s+", " ", txt)
            i = c.find("data_eqm_compose_id = {")
            if i < 0:
                continue
            seg = c[i:i + 12000]
            for m in _re.finditer(
                    r"\{id=(\d+), type=\d+, expend=\{\{(\d+),(\d+)\},\{(\d+),(\d+)\}\}",
                    seg):
                out.append((int(m.group(1)), int(m.group(2)),
                            int(m.group(3)), int(m.group(5))))
            break
    except Exception:
        pass
    out.sort(key=lambda x: (x[3], x[0]))
    return out


def equip_compose(r, log=None, dry=False, ids=None, max_rounds=12,
                  only_one=True, stop=None):
    """Compatibility entry for one verified lowest-tier item, never a full chain."""
    from equipment_runtime import run_equipment
    return run_equipment(r, log=log, dry=dry, ids=ids, stop=stop,
                         max_previews=max_rounds, one_key=not only_one)


# ======================================================================
# ③ 派遣自刷新
# ======================================================================

def dispatch_refresh(r, log=None, want_ids=None, max_refresh=30,
                     max_orders=3, dry=False, until_gold_spend=None):
    """★★★ 派遣：没命中就刷新，**刷到没钻**。

    ## 2026-10-19 修复的严重 bug
    ```
    旧：plan → DP.dispatch_by_config(r, plan, log=log)
    ⇒ AttributeError（dispatch_pick 里 **没有** 这个函数）
    后果：刷新 8 次花 240 钻，但 **一单也没派出去**
    ```
    ⇒ 正确函数是 `DP.refresh_and_dispatch_loop`
      （它自带刷新 + 派单 + 选伙伴，不需要自己拼 plan）

    ## 刷新成本（`voyage_model.lua`）
    ```lua
    self.free_times = 0   -- 今日已經免費刷新次數
    self.coin_times = 0   -- 今日已經元寶刷新次數  <- 钻石，30 钻/次
    ```
    实测：免费次数用完后每刷 1 次扣 30 钻。

    ## 为什么值得刷（用户）
    > 「刷新到没情报用去，直接拿钻石刷就行，
    >   这玩意数学期望是正的（按我那套除了红只要蓝色以上的钻石接法）」
    蓝钻单 40~60 / 紫 120 / 金 300 / 红 600，刷一次才 30 钻。

    Args:
        max_refresh: 最多刷几轮
        until_gold_spend: 花多少钻后停（None = 不限）
    """
    log = log or (lambda s: None)
    out = {"ok": False, "refreshed": 0, "dispatched": 0, "gold_used": 0,
           "msg": ""}
    try:
        import dispatch_pick as DP
        if want_ids is None:
            want_ids, _info = DP.default_want_ids()
        block_ids = DP.default_block_ids()
    except Exception as e:
        out["msg"] = "dispatch_pick 不可用 " + type(e).__name__
        log("  " + out["msg"])
        return out
    g0 = _gold(r)
    # ★ 直接用官方循环（它会自己刷新 + 派单）
    try:
        # ★★★ 2026-10-19 用户明确：**钻石刷新已授权，期望值正**
        #

        #   > 「派遣没有符合条件的就刷新（前几次刷新免费，
        #   >   后面才要道具或者钻石），刷新到没情报用去，
        #   >   直接拿钻石刷就行，这玩意数学期望是正的」
        #
        #   旧：`stop_on_coin=True` ⇒ 免费次数用完就停
        #        实测：订单池 6 单全是低品质，刷 1 轮就停 ⇒ 90020 永远 0/3
        #   新：`stop_on_coin=False` ⇒ 一直刷到情报用完（情报 2000/单）
        res = DP.refresh_and_dispatch_loop(
            r, log=log, want_ids=sorted(want_ids), block_ids=block_ids,
            quality_min=0, max_orders=max_orders, max_rounds=max_refresh,
            stop_on_coin=False, dry=dry)
        out["dispatched"] = len(res.get("dispatched") or [])
        out["refreshed"] = int(res.get("rounds") or 0)
    except Exception as e:
        log("  refresh_and_dispatch_loop 失败 %s: %s"
            % (type(e).__name__, str(e)[:60]))
        out["msg"] = type(e).__name__
    g1 = _gold(r)
    out["gold_used"] = max(0, (g0 or 0) - (g1 or 0))
    out["ok"] = out["dispatched"] > 0
    out["msg"] = (f"刷新 {out['refreshed']} 轮（花 {out['gold_used']} 钻），"
                  f"派出 {out['dispatched']} 单")
    log("  ⇒ " + out["msg"])
    return out

# ======================================================================
# ④ 快速作战
# ======================================================================

def fast_combat(r, log=None, max_buy_gold=50, dry=False, max_times=10, stop=None):
    """Compatibility entry with a maximum of the first 50-diamond tier."""
    from daily_rewards_runtime import run_quick_battle
    result = run_quick_battle(r, {"times": max_times, "dry_run": dry,
                                  "stop_on_empty": True, "buy_50": max_buy_gold >= 50}, log, stop)
    return {"ok": result.ok, "done": result.done, "idle": result.idle,
            "skipped": result.skipped, "buy_gold": result.replies[0].get("paid", 0) * 50, "gold_delta": None,
            "msg": result.detail, "replies": result.replies}


# ======================================================================
# ⑤ 竞技场打满 5 胜 + 领盛典
# ======================================================================

def _fest_quest(r, qid):
    d = _send(r, CMD_FEST_LIST, secs=9)
    for x in (d.get("quest_list") or []):
        if x.get("id") == qid:
            pr = (x.get("progress") or [{}])[0]
            return (pr.get("value"), pr.get("target_val"), x.get("finish"))
    return None


def _idle_snapshot(value):
    from guildbox_runtime import _integer, _object
    value = _object(value)
    if set(value) != {"hook_time", "list"}:
        raise ValueError("掛機獎勵状态字段不完整")
    seconds = _integer(value.get("hook_time"))
    rows = value.get("list")
    if not isinstance(rows, list):
        raise ValueError("掛機獎勵列表缺失")
    rewards = {}
    for row in rows:
        row = _object(row)
        if set(row) != {"bid", "num"}:
            raise ValueError("掛機獎勵条目字段无效")
        bid = _integer(row.get("bid"), 1)
        amount = _integer(row.get("num"))
        if bid in rewards:
            raise ValueError("掛機獎勵条目重复")
        rewards[bid] = amount
    if seconds == 0 and any(rewards.values()):
        raise ValueError("掛機时间与奖励不一致")
    return seconds, rewards


def _idle_receipt_path(role):
    identity = list(role[:2])
    if (len(identity) != 2 or type(identity[0]) is not int or identity[0] <= 0
            or not isinstance(identity[1], str) or not identity[1]):
        raise ValueError("掛機獎勵角色身份缺失")
    return IDLE_RECEIPT_DIR / (hashlib.sha256(json.dumps(identity).encode()).hexdigest() + ".json")


def _idle_saved(role):
    path = _idle_receipt_path(role)
    if not path.exists():
        return {"version": 1, "role": list(role[:2]), "pending": None}
    with path.open("rb") as source:
        raw = source.read(65537)
    if len(raw) > 65536:
        raise ValueError("掛機獎勵收据过大，未领取")
    value = json.loads(raw.decode("utf-8"))
    if (not isinstance(value, dict) or set(value) != {"version", "role", "pending"}
            or type(value["version"]) is not int or value["version"] != 1
            or not isinstance(value["role"], list) or len(value["role"]) != 2
            or type(value["role"][0]) is not int or value["role"] != list(role[:2])):
        raise ValueError("掛機獎勵收据身份或结构无效，未领取")
    pending = value["pending"]
    if pending is not None:
        if (not isinstance(pending, dict) or set(pending) != {"command", "day", "pool"}
                or type(pending["command"]) is not int or pending["command"] != CMD_HANGJI_CLAIM
                or type(pending["day"]) is not int or pending["day"] < 0):
            raise ValueError("掛機獎勵待核实收据无效，未领取")
        seconds, rewards = _idle_snapshot(pending["pool"])
        if not seconds or not any(rewards.values()):
            raise ValueError("掛機獎勵待核实请求没有有效奖励池")
    return value


@contextmanager
def _idle_receipt(role):
    from copy import deepcopy
    path = _idle_receipt_path(role)
    path.parent.mkdir(parents=True, exist_ok=True)
    lock = path.with_suffix(".lock")
    try:
        handle = lock.open("x", encoding="utf-8")
    except FileExistsError:
        raise RuntimeError("掛機獎勵已有执行或遗留锁，请先核实，未领取")
    try:
        saved = _idle_saved(role)
        def write(pending):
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


def claim_idle(r, log=None, dry=False, stop=None, headroom=None):
    """Claim once, independently check the pool, and separate asset evidence."""
    from copy import deepcopy
    from daily_rewards_runtime import _PinnedClaimSession, _typed_reward_reply
    from guildbox_runtime import _integer, _object
    log = log or (lambda _: None)
    out = {"ok": False, "accepted": False, "confirmed": False, "idle": False,
           "got": {}, "expected": {}, "energy_gain": None,
           "energy_credit_verified": False, "assetEvidence": "not-observed",
           "unknownWrite": False, "msg": "", "replies": []}
    session, stack = None, ExitStack()

    def check():
        session.check()
        current = client.now()
        if type(current) is not int or current < 0 or (current + 28800) // 86400 != day:
            raise RuntimeError("掛機獎勵已跨日或时间无效，未继续领取")

    def query(command):
        check()
        value = session.query(command)
        check()
        return deepcopy(_typed_reward_reply(client.codec, command, value))

    try:
        if type(dry) is not bool or stop is not None and not callable(stop):
            raise ValueError("掛機獎勵预览或停止设置无效")
        if headroom is not None:
            _integer(headroom, 0, 100000)
        session = _PinnedClaimSession(r, stop, "掛機獎勵")
        out["replies"] = session.records
        session.check()
        client = session.reader.client
        now = client.now()
        if type(now) is not int or now < 0:
            raise ValueError("掛機獎勵服务器时间未确认")
        day = (now + 28800) // 86400
        if dry:
            saved, write = _idle_saved(session.identity), None
        else:
            saved, write = stack.enter_context(_idle_receipt(session.identity))
        if saved["pending"] is not None:
            out.update(unknownWrite=True, pendingReceipt=deepcopy(saved["pending"]))
            if not dry:
                raise RuntimeError("掛機獎勵存在历史结果未知的请求，请先核实，未重发")
        started = time.monotonic()
        before_pool = query(CMD_HANGJI_INFO)
        seconds, rewards = _idle_snapshot(before_pool)
        out["expected"] = rewards
        out["before"] = before_pool
        if not any(rewards.values()):
            out.update(ok=True, idle=True, msg="尚無可領獎勵")
            return out
        log(f"  掛機 {seconds/3600:.1f}h，待领情报 {rewards.get(7, 0)}")
        if dry:
            out.update(ok=True, msg="预览掛機獎勵，未领取")
            return out
        before = _energy(r)
        if headroom is not None:
            assets = _object(r.assets(refresh=True))
            energy = _integer(assets.get("energy"))
            capacity = _integer(assets.get("energy_max"), 1)
            if energy + rewards.get(7, 0) + headroom > capacity:
                out.update(ok=True, idle=True, deferred=True,
                           msg="情报空位不足，暂缓领取掛機獎勵，未消耗奖励池")
                log("  " + out["msg"])
                return out
        check()
        write({"command": CMD_HANGJI_CLAIM, "day": day, "pool": before_pool})
        out["unknownWrite"] = True
        check()
        # Only asset frames received after this boundary can prove a credit.
        boundary = len(getattr(client, "frames", []))
        accepted = query(CMD_HANGJI_CLAIM)
        if _integer(accepted.get("code"), 0, 255) != 1:
            raise ValueError("掛機獎勵领取被拒绝，未重发")
        out["accepted"] = True
        after_pool = query(CMD_HANGJI_INFO)
        after_seconds, after_rewards = _idle_snapshot(after_pool)
        out["after"] = after_pool
        elapsed = time.monotonic() - started
        if (after_seconds >= seconds or after_seconds > elapsed + 2
                or any(amount > rewards.get(bid, 0) for bid, amount in after_rewards.items())):
            raise ValueError("掛機獎勵已受理，但奖励池重置未确认，未重发")
        out["confirmed"] = True
        session.records[-2]["confirmed"] = True
        write(None)
        out["unknownWrite"] = False
        fresh = None
        for command, body in getattr(client, "frames", [])[boundary:]:
            if command == 10302:
                try:
                    value = body if isinstance(body, dict) else client.codec.decode(command, body)
                    fresh = _object(value)
                    if any(not isinstance(key, str) or key.startswith("_") for key in fresh):
                        raise ValueError("掛機獎勵资产推送无效")
                    out["assetEvidence"] = "valid"
                except Exception:
                    fresh = None
                    out["assetEvidence"] = "invalid"
        if fresh is not None and before is not None:
            try:
                after = _integer(fresh.get("energy"))
                out["energy_gain"] = after - before
                out["energy_credit_verified"] = (
                    rewards.get(7, 0) > 0 and out["energy_gain"] == rewards[7])
            except ValueError:
                out["assetEvidence"] = "invalid"
        check()
        out.update(ok=True, msg="掛機獎勵池重置已确认；情报到账未独立确认")
        if out["energy_credit_verified"]:
            out["msg"] = f"掛機獎勵池重置已确认；情报到账 +{out['energy_gain']}"
        log("  " + out["msg"])
    except Exception as error:
        out["msg"] = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        log("  掛機獎勵停止：" + out["msg"])
    finally:
        stack.close()
    return out


def _energy(r, retries=3):
    """Read the newest available asset frame without waiting on 10300."""
    try:
        data = r.assets(refresh=True) or {}
        if not isinstance(data, dict) or any(key.startswith("_") for key in data):
            return None
        value = data.get("energy")
        if type(value) is int and 0 <= value <= 0xffffffff:
            return value
    except Exception:
        pass
    return None


def mk_idle_reward():
    from task_registry import Task, TaskResult

    def run(bot, ctx):
        import task_feature as TF
        root = ctx.get("params")
        if root is None:
            root = {}
        if not isinstance(root, dict):
            return TaskResult(False, 0, "掛機獎勵设置必须为对象，未查询或领取")
        params = root.get("hangji")
        params = {} if params is None else params
        if (not isinstance(params, dict) or type(params.get("dry_run", False)) is not bool
                or ctx.get("stop") is not None and not callable(ctx["stop"])):
            return TaskResult(False, 0, "掛機獎勵设置无效，未查询或领取")
        result = claim_idle(TF.make_r(bot, ctx.get("log")), ctx.get("log"),
                            params.get("dry_run", False), ctx.get("stop"),
                            headroom=params.get("idle_headroom", 2000))
        summary = {key: value for key, value in result.items() if key != "replies"}
        return TaskResult(result["ok"], int(result["confirmed"]), result["msg"],
                          [summary] + result["replies"], idle=result["ok"] and result["idle"],
                          skipped=result["ok"] and params.get("dry_run", False))

    return Task("hangji", "掛機獎勵", "资源", run, probe=CMD_HANGJI_INFO,
                desc="查询累积 → 单次领取 → 新状态确认奖励池重置")


def ensure_energy(r, log=None, need=2000, dry=False):
    """★ 派遣前保證情報夠：不夠就先領掛機獎勵。"""
    log = log or (lambda s: None)
    e = _energy(r)
    log(f"  情報 {e}/{need}")
    if (e or 0) >= need:
        return {"ok": True, "energy": e, "claimed": False}
    log(f"  ⚠️ 情報不足（{e} < {need}）⇒ 先領掛機獎勵")
    c = claim_idle(r, log=log, dry=dry)
    e2 = _energy(r)
    return {"ok": (e2 or 0) >= need, "energy": e2,
            "claimed": bool(c.get("confirmed")), "gain": c.get("energy_gain")}


def guild_boss(r, log=None, dry=False, want=3, buy_limit=0, stop=None):
    from guildboss_runtime import run_guildboss
    return run_guildboss(r, log=log, dry=dry, want=want, buy_limit=buy_limit, stop=stop)


def _legacy_guild_boss(r, log=None, dry=False, want=3, buy_limit=1):
    """★★★★★★ 公會Boss（三段式：能扫就扫 / 不能扫就真打 / 不够就买1次）。

    ## ★★★★★★★ 2026-10-24 最終定案（13 個號全掃實測 + 用戶選擇）

    ### 實測三類號
    ```
    dps > 0（4 個）   ⇒ 直接連發掃蕩，5 秒完成 3/3
    dps = 0（9 個）   ⇒ 掃蕩全被拒，只能真打（40 秒/次）
                        且真打完 dps 仍是 0（服務端不寫）
    count = 2         ⇒ 最多真打 2 次 ⇒ 90013 到 2/3
    ```

    ### ★ 用戶選擇（2026-10-24）
    > 「dps=0 時真打 2 次 + 花 20 钻买 1 次凑 3/3」

    ### 策略
    ```
    ① dps > 0   ⇒ 直接連發掃蕩（不花钻）
    ② dps == 0  ⇒ 真打直到 count 用完
    ③ 不夠 3 次 ⇒ 21312 買 1 次（20 钻）再真打
    ```

    ### ★ 用戶對「為啥 dps=0」的指正
    > 「公会boos为啥会是0，难道公会副本的boos打完了？
    >   不是115活跃度哦，是公会副本就115个boos，打完就没了」

    ```
    21300 -> {fid:91, max_id:90, boss_id:9101, count:1,
              combat_info:[{boss_id:9101, dps:359782}]}
    ⇒ max_id = 已打完的 Boss 數（公會副本共 115 個）
    ⇒ 13 號實測 max_id 分布: 90 / 95 / 110
    ⇒ 最高才 110，還有 5 個沒打（遠沒打完）
    ⇒ dps=0 的真正原因：當前這個 Boss 在**本區沒人打出過有效傷害**
    ```

    ### ★ 協議
    ```
    21300 {}            -> {fid, max_id, count, buy_count, coldtime,
                            info:[{boss_id, hp}],
                            combat_info:[{boss_id, dps}]}
    21308 {boss_id, formation_type, pos_info, hallows_id}
                        -> {code:1}  真打（40 秒，不能跳過）
    21317 {boss_id}     -> {code:1, do_count, all_dps, award_list}  扫荡
    21312 {type:1}      -> {code:1, count}  买次数（20 钻）
    ```

    ### ★ 用戶原則
    ```
    只競速，永遠不發 21308  ⇒ 修正：只在補 90013 這一處發
    不買次數                ⇒ 修正：dps=0 時買 1 次（用戶同意）
    ```
    """
    log = log or (lambda s: None)
    out = {"ok": False, "bought": 0, "fought": 0, "swept": 0, "gold": 0, "msg": ""}
    g0 = _gold(r)
    d = _send(r, CMD_GBOSS_INFO, secs=9)
    if not d:
        out["msg"] = "21300 无回包"
        log("  " + out["msg"])
        return out
    cnt = int(d.get("count") or 0)
    info = d.get("info") or []
    ci = d.get("combat_info") or []
    boss_id = int((info[0] or {}).get("boss_id") or 0) if info else 0
    dps = int((ci[0] or {}).get("dps") or 0) if ci else 0
    max_id = int(d.get("max_id") or 0)
    log(f"  21300 count={cnt} buy={d.get('buy_count')} "
        f"boss_id={boss_id} dps={dps} max_id={max_id}/115")
    if not boss_id:
        out["msg"] = "无 boss_id"
        log("  " + out["msg"])
        return out
    _want = max(1, int(want))

    # ============================================================
    # ① dps > 0 ⇒ 直接连发扫荡
    # ============================================================
    if dps > 0:
        log(f"    dps={dps}>0 ⇒ 直接連發掃蕩（不花钻）")
        for i in range(_want + 2):
            if out["swept"] >= _want:
                break
            if dry:
                log(f"  (dry) 將掃蕩 {_want} 次")
                break
            rr = _send(r, CMD_GBOSS_SWEEP, {"boss_id": boss_id}, secs=12)
            if (rr or {}).get("code") == 1:
                out["swept"] += 1
                log(f"    21317 掃蕩 #{out['swept']} -> ★ do_count={rr.get('do_count')}")
            else:
                m = str((rr or {}).get("msg") or "")
                log(f"    21317 掃蕩 -> {m[:20]}")
                if "次數" in m or "次数" in m:
                    break
                time.sleep(0.4)
            time.sleep(0.4)

    # ============================================================
    # ② dps == 0 ⇒ 真打 1 次（解锁），等 dps 写入后转扫荡
    #
    #   ## ★★★★★★★ 2026-10-24 实测规律
    #   ```

    #     真打前: count=2 dps=0    90013 0/3
    #     真打 1 次: 90013 → 1/3
    #     1 分钟后: dps=176188   ★ 服务端异步写入！
    #   ```
    #   ⇒ **dps 由服务端异步写，真打后 1~3 分钟才有值**
    #   ⇒ 正确策略：真打 1 次 → poll 等 dps → 转扫荡补满
    else:
        log(f"    dps=0 ⇒ 真打 1 次解锁，等 dps 写入后转扫荡")
        # ---- ① 真打 1 次 ----
        _fought_once = False
        for _try in range(2):
            if dry:
                log(f"  (dry) 將真打")
                break
            if cnt <= 0:
                if out["bought"] >= max(0, int(buy_limit)):
                    log(f"    count=0 且已买 {out['bought']} 次 ⇒ 停")
                    break
                b = _send(r, CMD_GBOSS_BUY, {"type": 1}, secs=10)
                if (b or {}).get("code") == 1:
                    out["bought"] += 1
                    cnt = int(b.get("count") or 1)
                    log(f"    21312 買次數 -> ★ count={cnt}"
                        f"（{out['bought']}/{buy_limit}）")
                else:
                    log(f"    21312 買失敗 {str((b or {}).get('msg'))[:18]}")
                    break
                time.sleep(1.5)
            pos = _guild_boss_team(r, log)
            if not pos:
                log("    阵容为空 ⇒ 停")
                break
            cli = getattr(r, "cli", None)
            if cli is None:
                log("    无 cli ⇒ 停")
                break
            after = len(cli.frames)
            try:
                cli.send(CMD_GBOSS_FIGHT,
                         {"boss_id": boss_id, "formation_type": 1,
                          "pos_info": pos, "hallows_id": 0})
            except Exception:
                pass
            from daily_runtime import wait_battle
            settlement = wait_battle(cli, after, timeout=70, log=log, combat_type=9)
            res = None
            for c, body in cli.frames[after:]:
                if c == CMD_GBOSS_FIGHT:
                    res = body if isinstance(body, dict) else cli.codec.decode(c, body)
            ok = (res or {}).get("code") in (1, 256) and settlement is not None
            if settlement is None:
                out["msg"] = "公会Boss战斗结算未确认，未重发挑战"
                return out
            log(f"    21308 真打 boss={boss_id} 上阵{len(pos)} -> "
                f"{'★' if ok else str((res or {}).get('msg'))[:16]}")
            if ok:
                out["fought"] += 1
                cnt -= 1
                _fought_once = True
                break
            m = str((res or {}).get("msg") or "")
            if "進行中" in m or "进行中" in m or "戰鬥中" in m or "战斗中" in m:
                log(f"    戰鬥鎖未釋放，等 20 秒重試")
                time.sleep(20)
                continue
            break

        # ---- ② ★★★ 實測：**dps 由「掃蕩請求」觸發計算，不是時間** ----
        #
        #   實測對比：
        #   ```


        #   ```
        #   ⇒ 策略：真打後**立即嘗試掃蕩**，被拒就等一下再試
        if _fought_once and not dry:
            log(f"    嘗試掃蕩觸發 dps 計算…")
            _poll = 0
            _dps_n = 0
            while _poll < 12:
                time.sleep(8)
                _poll += 1
                # ★ 先嘗試掃蕩（觸發）
                _tw = _send(r, CMD_GBOSS_SWEEP, {"boss_id": boss_id}, secs=12)
                _tw_ok = (_tw or {}).get("code") == 1
                _di = _send(r, CMD_GBOSS_INFO, secs=9)
                _ci = (_di or {}).get("combat_info") or []
                _dps_n = int((_ci[0] or {}).get("dps") or 0) if _ci else 0
                _twm = "" if _tw_ok else str((_tw or {}).get("msg") or "")[:14]
                log(f"      {_poll*8}s dps={_dps_n} 掃蕩={'OK' if _tw_ok else _twm}")
                if _tw_ok:
                    out["swept"] += 1
                    log(f"      ★ 掃蕩成功 #1 do_count={_tw.get('do_count')}")
                    break
                if _dps_n > 0:
                    break
            # ---- ③ dps 有值 ⇒ 连发扫荡补满 ----
            if _dps_n > 0:
                log(f"    ★ dps={_dps_n} 写入 ⇒ 轉掃蕩補滿")
                for _i in range(_want + 3):
                    if out["fought"] + out["swept"] >= _want:
                        break
                    rr = _send(r, CMD_GBOSS_SWEEP, {"boss_id": boss_id}, secs=12)
                    if (rr or {}).get("code") == 1:
                        out["swept"] += 1
                        log(f"    21317 掃蕩 #{out['swept']} -> ★ "
                            f"do_count={rr.get('do_count')}")
                    else:
                        m = str((rr or {}).get("msg") or "")
                        log(f"    21317 掃蕩 -> {m[:20]}")
                        if "次數" in m or "次数" in m:
                            break
                    time.sleep(0.5)
            else:
                log(f"    dps 仍 0 ⇒ 只完成 {out['fought']} 次真打")

    g1 = _gold(r)
    out["gold"] = (g0 or 0) - (g1 or 0)
    out["ok"] = out["swept"] > 0 or out["fought"] > 0
    # ★★ 2026-10-24 實測：**掃蕩不扣钻**（gold +0），但消耗「購買次數」
    #   實測：掃蕩 #1 buy 2→3，#2 buy 3→4，#3「今日購買次數已用完」
    #   ⇒ 上限約 4 次（依 VIP）
    #   ⇒ 之前顯示「花 50 钻」是 `_gold()` 快取読數不準，不要相信
    out["msg"] = (f"公會Boss 打 {out['fought']} 次 "
                  f"掃蕩 {out['swept']} 次"
                  + (f" 買 {out['bought']} 次" if out["bought"] else ""))
    log("  ⇒ " + out["msg"])
    return out


def _guild_boss_team(r, log=None):
    """取公會Boss 上阵阵容（`pos_info` 只需 `pos`+`id`）。"""
    log = log or (lambda s: None)
    # ★★★ 2026-10-24：快取（11211 限流，第 2 次回空）
    _cached = getattr(r, "_gboss_team_cache", None)
    if _cached:
        return _cached
    # ★ 优先用 11211 拿游戏自己保存的阵容（和無盡試煉同招）
    try:
        d = _send(r, 11211, {"type": 7}, secs=9)   # 7 = Fun_Form.EndLess
        pi = d.get("pos_info") or []
        if pi:
            _out = [{"pos": p.get("pos"), "id": p.get("id")} for p in pi[:5]]
            try:
                r._gboss_team_cache = _out      # ★ 快取
            except Exception:
                pass
            return _out
    except Exception:
        pass
    # 降级：自己取伙伴
    try:
        import probe_dispatch as PD
        ps = (PD.Dispatch(r, lambda s: None).partners() or {})
        arr = sorted([v for v in ps.values() if isinstance(v, dict)],
                     key=lambda x: -(x.get("power") or 0))
        seen = set(); out = []
        for i, x in enumerate(arr):
            if x.get("bid") in seen: continue
            seen.add(x.get("bid"))
            out.append({"pos": len(out)+1, "id": x.get("partner_id") or 0})
            if len(out) >= 5: break
        if out:
            try:
                r._gboss_team_cache = out       # ★ 快取
            except Exception:
                pass
        return out
    except Exception:
        return []


def guild_donate(r, log=None, dry=False, stop=None):
    """★★★ 公會捐獻 → **90014**。

    ## ★★ 2026-10-19 重大纠正
    我之前一直把 `90014` 当「寶石秘境」，**完全错了**。
    `quest_data.lua` 原文：
    ```lua
    [90014] = {id=90014, name="公會捐獻", lev=6, desc="進行1次公會捐獻",
               progress={{cli_label="evt_guild_donate", target=0, target_val=1}}}
    ```
    ⇒ 是「公會捐獻」，和寶石秘境毫无关系。

    ## 协议（`game/guild/guild_controller.lua:113-114`）
    ```lua
    13523 {}          -- 玩家基礎捐獻信息 -> {donate_list, boxes, donate_exp, day_send_num, day_recv_num}
    13524 {type}      -- ★ 捐獻返回 -> {code, msg}
    ```
    实测：
    ```
    13524 type=0 -> {'code':0,'msg':'捐獻類型不存在'}
    13524 type=1 -> {'code':1}      ★ 成功
    90014 = (0,1,0) -> (1,1,1)      ★ 完成！
    ```
    """
    from donation_runtime import run_donation
    result = run_donation(r, {"do_donate": True, "claim": False, "dry_run": dry},
                          log, stop)
    return {"ok": result.ok, "msg": result.detail, "donated": result.done,
            "idle": result.idle, "replies": result.replies}


def fest_claim_all(r, log=None):
    """★ 领取盛典全部可领项（24812）。"""
    log = log or (lambda s: None)
    out = {"ok": False, "claimed": [], "gold": 0, "msg": ""}
    g0 = _gold(r)
    d = _send(r, CMD_FEST_LIST, secs=9)
    ql = d.get("quest_list") or []
    todo = [x.get("id") for x in ql if x.get("finish") == 1]
    log(f"  24810 盛典 {len(ql)} 项，可领 {len(todo)}")
    for qid in todo:
        rr = _send(r, CMD_FEST_CLAIM, {"id": qid}, secs=8)
        if (rr or {}).get("code") == 1:
            out["claimed"].append(qid)
            log(f"    ★ 领 {qid}")
        else:
            log(f"    领 {qid} 失败 {str(rr)[:60]}")
        time.sleep(0.15)
    g1 = _gold(r)
    out["gold"] = (g1 or 0) - (g0 or 0)
    out["ok"] = bool(out["claimed"])
    out["msg"] = f"领 {len(out['claimed'])} 项，+{out['gold']} 钻"
    log("  ⇒ " + out["msg"])
    return out


def arena_win5(r, log=None, target_wins=5, max_fights=12, dry=False,
               pick_lowest=True, max_buy=0, stop=None, target_fights=None,
               daily_only=False, pick=None, allow_skip=True, daily_five=False):
    """Compatibility entry: settled arena battles only; rewards are separate."""
    from arena_runtime import run_arena
    return run_arena(
        r, log=log, target_wins=target_wins, max_fights=max_fights, dry=dry,
        pick_lowest=pick_lowest, max_buy=max_buy, stop=stop,
        target_fights=target_fights, daily_only=daily_only, pick=pick,
        allow_skip=allow_skip, daily_five=daily_five)


if __name__ == "__main__":
    print(__doc__)
