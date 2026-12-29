#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""任务执行层 —— 把现有 nvshen_bot / modes_new 的规划器包装成 Task 条目。

GUI 与 CLI 都用这一层。所有任务遵循同一条纪律：
**先查状态 → 规划 → 只对「确实可领」的项发包 → 记录回包**。

用法（编程）：
    from task_runner import build_tasks, Runner
    tasks = build_tasks()
    r = Runner(bot, log=print)
    res = r.run_task(tasks["sign"])
"""
import inspect
import json
import os
import sys
import time

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if not getattr(sys, "frozen", False):
    sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass

import nvshen_bot as NB
import modes_new as MN
import battle_modes as BM
from nvshen_bot import Codec, HERE
from task_registry import Task, TaskResult, RESOURCE_FIELDS


TRUE_CODES = getattr(NB, "TRUE_CODES", {1, 256})


# ============================================================
# 基础动作
# ============================================================
def ask(cli, cmd, vals=None, secs=4.0, want=None):
    """发一个包并等它的回包（自动带上回包集合）。"""
    from task_feature import _SINGLE_REPLY_COMMANDS
    if cmd in (10500, 10501, 10502, 10503) and (want is None or want == cmd):
        from task_feature import _ask
        return _ask(cli, cmd, vals, secs=secs, quiet=.2)

    cli.send(cmd, vals or {})
    target = want or cmd
    options = {"seconds": secs}
    if target in _SINGLE_REPLY_COMMANDS:
        options["until"] = lambda received: received == target
    res = cli.pump(**options)
    back = [d for c, d in res if c == target]
    return back[-1] if back else None


def verdict_of(d):
    """把回包判成 OK / 已领 / FAIL。"""
    if not d:
        return "无回包"
    if not isinstance(d, dict) or d.get("_dec_err"):
        return "回包无效"
    msg = str(d.get("msg") or "")
    if "已領取" in msg or "已领取" in msg or "已領" in msg:
        return "已领"
    if d.get("code") in TRUE_CODES or d.get("flag") == 1 or d.get("result") == 1:
        return "OK"
    if "code" not in d and "flag" not in d and "result" not in d:
        return "OK"
    return "FAIL"


def state(cli, cmd, secs=5.0):
    return ask(cli, cmd, {}, secs=secs)


def probe_cmd(cli, cmd, vals=None, secs=3.0):
    """发一个查询包，返回 (cmd, data) 列表（同一个包可能回多条）。"""
    try:
        cli.send(cmd, vals or {})
    except Exception:
        return []
    out = []
    options = {"seconds": secs}
    if cmd == 16603:
        options["until"] = lambda received: received == cmd
    for c, d in cli.pump(**options):
        out.append((c, d))
    return out


def _id_rows(data, field, key="id", minimum=1):
    if (not isinstance(data, dict) or data.get("_dec_err")
            or not isinstance(data.get(field), list)):
        raise ValueError(f"{field} 状态未确认")
    result = {}
    for row in data[field]:
        if (not isinstance(row, dict) or type(row.get(key)) is not int
                or row[key] < minimum or row[key] in result):
            raise ValueError(f"{field} 含无效或重复条目")
        result[row[key]] = row
    return result


# ============================================================
# 任务实现（薄包装，复用已有 planner）
# ============================================================
def _mk_simple(key, name, category, probe, planner, desc, need_team=False,
               default=True):
    """构造一个「探测 → 规划 → 执行」的通用任务。"""

    def run(bot, ctx):
        # ★★ 修正（真服测试抓到）：原来写 `cli = bot.cli` —— 把 cli
        #   **存成局部变量**，`ensure_alive()` 重连后（原地替换 bot.cli）
        #   这个局部变量还指着**旧 socket** ⇒ 任务继续抛
        #   `ConnectionAbortedError`。
        #   ⇒ 改成每次用时**动态取** `bot.cli`。
        log = ctx.get("log", print)
        d = state(bot.cli, probe)
        if not isinstance(d, dict) or not d or d.get("_dec_err"):
            return TaskResult(False, 0, f"没拿到 {probe} 回包")
        try:
            plan = planner(d)
        except Exception as e:
            return TaskResult(False, 0, f"规划失败 {type(e).__name__}: {e}")
        if not plan:
            return TaskResult(True, 0, "无可领", idle=True)
        done, reps = 0, []
        for cmd, vals, why in plan:
            if ctx.get("stop", lambda: False)():
                return TaskResult(False, done, "已停止；未执行剩余动作", reps)
            r = ask(bot.cli, cmd, vals)      # ★ 动态取
            v = verdict_of(r)
            reps.append({"cmd": cmd, "vals": vals, "why": why, "verdict": v,
                         "reply": r})
            if v == "OK":
                done += 1
            log(f"  {why} -> {cmd} {v}")
            time.sleep(0.3)
        failed = sum(1 for reply in reps if reply["verdict"] not in ("OK", "已领"))
        return TaskResult(not failed, done,
                          f"{len(plan)} 项动作，成功 {done}，失败 {failed}", reps,
                          idle=not failed and done == 0)

    return Task(key, name, category, run, probe=probe, desc=desc,
                need_team=need_team, default=default)


# 说明列显示「协议链」而不是重复任务名
PROTO_DESC = {
    "mail": "10800 → 10802 一键领取附件",
    "sign": "14100 查状态 → 14101 领取",
    "online": "10926 查在线时长 → 10927 逐档领取",
    "lucky": "16637 查进度 → 16640 领达标奖励 → 重新查询；不抽奖或刷新",
    "ts": "30400/30401/30416 探测 → 领星级奖与免费礼包",
    "dailytask": "30101 查任务 → 30103 提交可提交项",
    "dailyactivity": "30102 查活跃 → 30104 领档位",
    "actbox": "20300 查活跃度 → 20301 领宝箱",
    "7day": "21100 查7天状态 → 21101 领取",
    "yueka": "16705 查月卡 → 16706 领取",
    "mainquest": "10400 查日常任務 → 10406 提交",
    "feat": "16400 查成就 → 16402 领取",
    "7goal": "13604 查征戰日誌/魔盒秘密 → 13606 领取 → 重新查询",
    "7goallev": "13604/13607 查周期与已领档位 → 13608 领未领档位 → 重新查询",
    "vipgift": "24502 查询特權商城；不购买或领取",
    "fund": "24700 查基金 → 24702 领取",
    "dailygift": "21008 查每日礼 → 21009 领取",
}


def _mk_lucky_rewards():
    def run(bot, ctx):
        from daily_rewards_runtime import run_lucky_rewards
        from task_feature import make_r
        log = ctx.get("log", print)
        return run_lucky_rewards(make_r(bot, log), (ctx.get("params") or {}).get("lucky"),
                                 log, ctx.get("stop"))
    return Task("lucky", "幸運轉盤", "活动", run, probe=16637,
                desc=PROTO_DESC["lucky"], default=True)


def _mk_dailytask():
    """★ 活跃任务提交（现行协议）。

    老实现用 `30101`/`30103`（taskdaily 系统），但本服**已停用**：
        30101 -> 无回包
        30103 -> {"code":0,"msg":"活動已結束"}
    现行的是 `10400`（任务列表）+ `10406`（提交）。

    活跃任务 = quest_data.lua 的 900xx 组（13 条），
    每条提交后得 `commit_rewards` 里的 `{9, N}`（道具 9 = 活跃度）。
    """
    def run(bot, ctx):
        import daily_runtime as DR
        import task_feature as TF
        log = ctx.get("log", print)
        return DR.finish_daily(TF.make_r(bot, log), log=log, stop=ctx.get("stop"),
                               claim=False)["result"]

    return Task("dailytask", "活躍任務提交", "日常", run,
                desc="10400 查任务 → 10406 提交（900xx 组，给活跃度）",
                default=True)


def _mk_online():
    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        import task_feature as TF
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("online")
        return rewards.run_online(TF.make_r(bot, log), ps, log, ctx.get("stop"))

    return Task("online", "線上獎勵", "日常", run, probe=10926,
                desc="只领已达时长且未领取的奖励，逐档复查，不等待在线时长")


def _mk_dailygift():
    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        import task_feature as TF
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("dailygift")
        return rewards.run_daily_gift(TF.make_r(bot, log), ps, log, ctx.get("stop"))

    return Task("dailygift", "每日禮包", "日常", run, probe=21008,
                desc="查询免费每日礼 → 最多领取一次 → 重新查询确认；不购买礼包")


def _mk_login_rewards():
    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        import task_feature as TF
        log = ctx.get("log", print)
        return rewards.run_login_rewards(
            TF.make_r(bot, log), (ctx.get("params") or {}).get("7day"), log, ctx.get("stop"))

    return Task("7day", "七天登陸", "活动", run, probe=21100,
                desc="查询七/八天登陸 → 仅领可领天数 → 逐天重新查询确认")


def _mk_month_cards():
    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        import task_feature as TF
        log = ctx.get("log", print)
        return rewards.run_month_cards(
            TF.make_r(bot, log), (ctx.get("params") or {}).get("yueka"), log, ctx.get("stop"))

    return Task("yueka", "月卡", "活动", run, probe=16705,
                desc="只领现有月卡可领奖励 → 复查卡种、已领状态和天数；不充值购买")


def _mk_seven_goals(levels=False):
    key = "7goallev" if levels else "7goal"
    name = "征戰日誌/魔盒秘密" + ("等級獎勵" if levels else "任務")

    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        import task_feature as TF
        log = ctx.get("log", print)
        return rewards.run_seven_goals(
            TF.make_r(bot, log), (ctx.get("params") or {}).get(key), log, ctx.get("stop"),
            levels=levels)

    return Task(key, name, "活动", run, probe=13604, desc=PROTO_DESC[key])


def _mk_task_rewards(achievements=False):
    key, name = ("feat", "成就獎勵") if achievements else ("mainquest", "日常任務")

    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        import task_feature as TF
        log = ctx.get("log", print)
        return rewards.run_task_rewards(
            TF.make_r(bot, log), (ctx.get("params") or {}).get(key), log, ctx.get("stop"),
            achievements=achievements)

    return Task(key, name, "日常", run, probe=16400 if achievements else 10400,
                desc=PROTO_DESC[key] + "；只领可领项，逐项重新查询确认")


def _mk_sign():
    """A free sign-in counts only after a fresh status query confirms it."""
    def run(bot, ctx):
        stopped = ctx.get("stop") or (lambda: False)
        ps = (ctx.get("params") or {}).get("sign") or {}
        records = []
        client = bot.cli

        def query(command):
            if stopped() or bot.cli is not client:
                raise RuntimeError("每日簽到已停止或连接变化，未继续操作")
            value = ask(client, command)
            if stopped() or bot.cli is not client:
                raise RuntimeError("每日簽到已停止或连接变化，结果未复查")
            if not isinstance(value, dict) or value.get("_dec_err") or value.get("_trailing"):
                raise ValueError("每日簽到回包缺失或不完整，未重发")
            return value

        def snapshot(value):
            if (type(value.get("day")) is not int or not 0 <= value["day"] <= 255
                    or type(value.get("status")) is not int
                    or value["status"] not in (0, 1, 2)):
                raise ValueError("每日簽到状态无效，未领取")
            return value["day"], value["status"]

        try:
            if "dry_run" in ps and type(ps["dry_run"]) is not bool:
                raise ValueError("每日簽到预览开关无效")
            day, status = snapshot(query(14100))
            if status != 0:
                return TaskResult(True, 0, "今日已簽到，未重复领取", idle=True)
            if ps.get("dry_run", False):
                return TaskResult(True, 0, "今日可簽到；仅预览", skipped=True)
            record = {"cmd": 14101, "beforeDay": day, "beforeStatus": status,
                      "confirmed": False}
            records.append(record)
            reply = query(14101)
            if type(reply.get("code")) is not int or reply["code"] != 1:
                raise ValueError("每日簽到被拒绝或未确认，未重发")
            ack_day, ack_status = snapshot(reply)
            after_day, after_status = snapshot(query(14100))
            record.update(afterDay=after_day, afterStatus=after_status)
            if (after_status not in (1, 2) or ack_status != after_status
                    or ack_day != after_day or after_day != day + 1):
                raise ValueError("每日簽到已受理，但新状态未确认，未重发")
            record["confirmed"] = True
            return TaskResult(True, 1, "每日簽到奖励已独立确认", records)
        except Exception as error:
            detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
            return TaskResult(False, 0, detail, records)

    return Task("sign", "每日簽到", "日常", run, probe=14100,
                desc="查询 → 免费簽到一次 → 重新查询确认", default=True)


def _mk_mail():
    """Count attachment claims only after ID acknowledgement and state recheck."""
    def evidence(data, field, fields):
        if not isinstance(data, dict):
            return {"received": False}
        result = {"received": True}
        for key in ("_dec_err", "_len", "_trailing", "code"):
            if key in data:
                result[key] = data[key]
        rows = data.get(field)
        result["rowsValid"] = isinstance(rows, list)
        if isinstance(rows, list):
            result["rows"] = [{key: row.get(key) for key in fields}
                              if isinstance(row, dict) else {"invalidRow": True} for row in rows]
        return result

    def run(bot, ctx):
        stopped = ctx.get("stop") or (lambda: False)
        dry = bool(((ctx.get("params") or {}).get("mail") or {}).get("dry_run"))
        if stopped():
            return TaskResult(False, 0, "已停止；未查询或领取邮件")
        before = ask(bot.cli, 10800)
        try:
            rows = NB.mail_entries(before)
        except ValueError:
            return TaskResult(False, 0, "邮件列表状态无效；未领取")
        pending = {key for key, row in rows.items()
                   if row["status"] in (0, 1) and row["has_items"] == 1}
        if not pending:
            return TaskResult(True, 0, f"检查 {len(rows)} 封，无待领附件", idle=True)
        if dry:
            return TaskResult(True, 0, f"有 {len(pending)} 封待领附件；仅预览",
                              skipped=True)
        if stopped():
            return TaskResult(False, 0, "已停止；未领取邮件附件")
        reply = ask(bot.cli, 10802)
        after = ask(bot.cli, 10800)
        record = {"cmd": 10802, "pending": len(pending), "acknowledged": 0,
                  "confirmed": 0,
                  "beforeEvidence": evidence(before, "mail", ("id", "srv_id", "status", "has_items")),
                  "replyEvidence": evidence(reply, "ids", ("id", "srv_id", "read_time")),
                  "recheckEvidence": evidence(after, "mail", ("id", "srv_id", "status", "has_items"))}
        try:
            after_rows = NB.mail_entries(after)
            if (not isinstance(reply, dict) or reply.get("_dec_err") or reply.get("_trailing")
                    or not isinstance(reply.get("ids"), list)
                    or ("code" in reply and reply["code"] != 1)):
                raise ValueError("invalid claim acknowledgement")
            ids = set()
            for row in reply["ids"]:
                if (not isinstance(row, dict) or type(row.get("id")) is not int
                        or not 0 < row["id"] <= 0xffffffff
                        or not isinstance(row.get("srv_id"), str)
                        or not row["srv_id"] or (row["id"], row["srv_id"]) in ids):
                    raise ValueError("invalid acknowledgement identity")
                ids.add((row["id"], row["srv_id"]))
            acknowledged = pending & ids
            confirmed = {
                key for key in acknowledged if key in after_rows
                and after_rows[key]["status"] == 2
                and after_rows[key]["has_items"] == 0}
            record.update(acknowledged=len(acknowledged), confirmed=len(confirmed))
        except ValueError as error:
            record["confirmationError"] = str(error)
            return TaskResult(False, 0, "邮件领取回包或复查无效；未重发",
                              [record])
        ok = confirmed == pending
        detail = (f"待领 {len(pending)} 封，独立确认领取 {len(confirmed)} 封"
                  + ("" if ok else "；仍有结果未确认，未重发"))
        return TaskResult(ok, len(confirmed), detail, [record])

    return Task("mail", "郵件", "日常", run, probe=10800,
                desc="10800 查待领附件 → 10802 领取 → 10800 核验", default=True)


def _mk_actbox():
    """Use authoritative chest state and verify each of the four free claims."""
    def run(bot, ctx):
        import daily_runtime as DR
        import task_feature as TF
        log = ctx.get("log", print)
        return DR.finish_daily(TF.make_r(bot, log), log=log, stop=ctx.get("stop"),
                               submit=False)["result"]

    return Task("actbox", "活躍度寶箱", "资源", run,
                desc="20300 查已领 → 20301 领（25/50/75/100 四档）",
                default=True)


def _mk_fund():
    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        import task_feature as TF
        log = ctx.get("log", print)
        return rewards.run_funds(TF.make_r(bot, log), (ctx.get("params") or {}).get("fund"),
                                 log, ctx.get("stop"))

    return Task("fund", "成長基金", "活动", run, probe=24700,
                desc="24700/24701 查状态 → 仅领取可领基金并复查，不购买",
                default=True)


def _mk_privilege_market():
    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        import task_feature as TF
        log = ctx.get("log", print)
        return rewards.run_privilege_market(
            TF.make_r(bot, log), (ctx.get("params") or {}).get("vipgift"), log, ctx.get("stop"))

    return Task("vipgift", "特權商城", "活动", run, probe=24502,
                desc="仅查询特權商城商品状态；没有免费领取接口，不购买", default=True)


def _mk_helper10980():
    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        import task_feature as TF
        log = ctx.get("log", print)
        return rewards.run_helper(TF.make_r(bot, log),
                                  (ctx.get("params") or {}).get("helper"), log, ctx.get("stop"))

    return Task("helper", "小助手", "日常", run,
                desc="13个执行选项，核对11类原生结果；按保存选项执行，未知结果不重发", default=True)


def _mk_fastcombat():
    """★ 快速作战 `13004`（ROUND23 实测，用户指路）。

    ★ 命令纠正：
        13003  挑戰領主  {is_auto}
        **13004  快速戰鬥  无参数**     ← 就是这个
        13005  掃蕩關卡  {dun_id, num}  （之前误用）

    客户端：`BattlDramaQuickBattleWindow:send13004()`。
    配置（dungeon_data.lua）：每天首次免费，0 点重置次数。
    """
    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        import task_feature as TF
        log = ctx.get("log", print)
        return rewards.run_quick_battle(TF.make_r(bot, log),
                                        (ctx.get("params") or {}).get("fastcombat"), log, ctx.get("stop"))

    return Task("fastcombat", "快速作戰", "日常", run,
                desc="优先使用免费次数和道具，默认使用50钻档，不买更高价格档", default=True)


def _mk_recruit():
    """★ 招募（ROUND22 实测 + ROUND24 修正 recruit_type）。

    用户指定：**高级招募 1 次 + 普通招募 2 次**，免费优先。

    ```
    group_id 100 = 基礎招募（普通）      group_id 300 = 高級招募
    23201 {group_id, times, recruit_type}
    ```

    ★★ `recruit_type` 是 **Status**（不是 Partnersummon_Type）：
    ```lua
    NewPartnersummonConst.Status = {
        Free = 1,   -- 免費召喚   ← 每天只有 1 次（普招）/ 1 次（高招）
        Item = 2,   -- 道具召喚   ← 用招募券 ★ 第2次普招走这个
        Gold = 3,   -- 元寶召喚
    }
    NewPartnersummonConst.Partnersummon_Type = { Normal=1, Advanced=2, Friend=3 }
    ↑ 这是「卡池类型」，**不要**当 recruit_type 用
    ```

    实测：rt=1（免费）高招成功；普招第 2 次 rt=1 失败 → 应改 rt=2（用券）。
    账上普招券 95,655 张，充足。
    """
    # (group_id, 名称, 依次尝试的 recruit_type) —— 实际由参数动态生成
    def run(bot, ctx):
        cli, log = bot.cli, ctx.get("log", print)
        # ★ 参数来自「日常设置」
        ps = (ctx.get("params") or {}).get("recruit")
        ps = {} if ps is None else ps
        if (not isinstance(ps, dict)
                or any(type(ps.get(key, default)) is not int or not 0 <= ps.get(key, default) <= 10
                       for key, default in (("high_times", 1), ("normal_times", 2), ("friend_times", 0)))
                or any(type(ps.get(key, False)) is not bool for key in ("allow_gold", "dry_run"))):
            return TaskResult(False, 0, "招募预算无效，未抽卡或献祭")
        n_high = ps.get("high_times", 1)
        n_norm = ps.get("normal_times", 2)
        n_frd = ps.get("friend_times", 0)
        allow_gold = ps.get("allow_gold", False)
        dry_run = ps.get("dry_run", False)
        socket_missing = object()
        socket = getattr(cli, "sock", socket_missing)
        identity = tuple((getattr(bot, "role", {}) or {}).get(key) for key in ("rid", "srv_id", "name"))
        stopped = ctx.get("stop") or (lambda: False)

        def source_error():
            if (bot.cli is not cli or getattr(cli, "sock", socket_missing) is not socket
                    or socket is None or getattr(cli, "_transport_err", None)
                    or identity != tuple((getattr(bot, "role", {}) or {}).get(key)
                                         for key in ("rid", "srv_id", "name"))):
                return "招募连接或角色已变化，未继续抽卡或献祭"
            return ""

        def interruption():
            return "已停止招募，未继续抽卡或献祭" if stopped() else source_error()

        def request(command, values):
            reason = interruption()
            if reason:
                raise RuntimeError(reason)
            return session.send(command, values, secs=8)
        # ★★★ 2026-10-19 修正：recruit_type 取值实测结论
        #

        #   ```
        #   rt=1 -> 12741{"msg":"今日免費次數已用完"}
        #   rt=5 -> 12741{"msg":"召喚消耗有誤，無法召喚"}   （元宝路径未开通）
        #   rt=4 -> **成功** {group_id, times, flag:0, rewards:[...],
        #                       partner_bids:[{partner_bid:30301, init_star:3}]}
        #           ⇒ 90003 从 2/3 变 3/3 ★
        #   ```
        #   ⇒ **`rt=4` = 用招募券**，这才是正确路径。
        #
        #   ## 旧代码的 bug
        #   `<u65e7>rts = (1, 2)` —— 只试免费和“2”，从来没试过 4，
        #   所以一直拿不到 90003 的最后一次。
        #   正确顺序：**4（券）→ 1（免费）→ 2 →（allow_gold） 5（钻）**
        _RT_ORDER = (4,) + ((5,) if allow_gold else ())
        plan = ([(300, f"高级招募#{i+1}", _RT_ORDER)
                 for i in range(n_high)]
                + [(100, f"普通招募#{i+1}", _RT_ORDER)
                   for i in range(n_norm)]
                + [(200, f"友情招募#{i+1}", _RT_ORDER)
                   for i in range(n_frd)])
        if not plan:
            return TaskResult(True, 0, "参数设为 0 次", skipped=True)
        log(f"  计划: 高招{n_high} 普招{n_norm} 友情{n_frd}"
            f"{'（允许用钻）' if allow_gold else ''}")
        import task_feature as TF
        session = TF.make_r(bot, log)
        reason = interruption()
        if reason:
            return TaskResult(False, 0, reason)

        reps = []
        try:
            d = request(23200, {})
        except Exception as error:
            return TaskResult(False, 0, interruption() or "招募状态读取失败：" + type(error).__name__, reps)
        reason = interruption()
        if reason:
            return TaskResult(False, 0, reason, reps)
        reps.append({"cmd": 23200, "reply": d})
        if (not isinstance(d, dict)
                or any(not isinstance(key, str) or key.startswith("_") for key in d)
                or not isinstance(d.get("recruit_list"), list)):
            return TaskResult(False, 0, "招募状态未确认，未招募", reps)
        free = {}
        needed = {gid for gid, _, _ in plan}
        for it in d["recruit_list"]:
            if not isinstance(it, dict):
                return TaskResult(False, 0, "招募卡池状态格式无效，未招募", reps)
            gid = it.get("group_id")
            if gid not in needed:
                continue
            if type(gid) is not int or gid in free or not isinstance(it.get("draw_list"), list):
                return TaskResult(False, 0, "招募卡池状态重复或缺失，未招募", reps)
            singles = [row for row in it["draw_list"] if isinstance(row, dict)
                       and type(row.get("times")) is int and row["times"] == 1]
            if len(singles) != 1 or not isinstance(singles[0].get("kv_list"), list):
                return TaskResult(False, 0, "单次招募状态未确认，未招募", reps)
            available = [row for row in singles[0]["kv_list"] if isinstance(row, dict)
                         and type(row.get("key")) is int and row["key"] == 4]
            if (len(available) != 1 or type(available[0].get("val")) is not int
                    or not 0 <= available[0]["val"] <= 0xffffffff):
                return TaskResult(False, 0, "免费招募次数未确认，未招募", reps)
            free[gid] = available[0]["val"]
            log(f"    gid={gid} 免费={free[gid]}")
        if set(free) != needed:
            return TaskResult(False, 0, "招募卡池状态不完整，未招募", reps)
        # Validate the pool before a full roster can authorize destructive cleanup.
        try:
            import draw_guard as _DG
            _need = n_high + n_norm + n_frd
            _g = _DG.ensure_slots(session, log=log, need=_need, dry=dry_run,
                                  stop=lambda: bool(interruption()))
            reps.append({"slotGuard": _g})
            if not _g.get("ok"):
                return TaskResult(False, 0, f"槽位不足: {_g.get('msg')}", reps)
        except Exception as _e:
            return TaskResult(False, 0, "槽位检查失败，未招募：" + type(_e).__name__, reps)
        reason = interruption()
        if reason:
            return TaskResult(False, 0, reason, reps)
        if dry_run:
            return TaskResult(True, 0, f"只读：已确认槽位和招募状态，计划 {len(plan)} 次；未抽卡或献祭",
                              reps, skipped=True)
        done = 0
        for gid, name, rts in plan:
            ok = False
            rts = (1,) if free.get(gid, 0) > 0 else rts
            for rt in rts:
                reason = interruption()
                if reason:
                    return TaskResult(False, done, reason, reps)
                attempt = {"cmd": 23201, "gid": gid, "rt": rt, "requestAttempted": True, "reply": None}
                reps.append(attempt)
                try:
                    r = request(23201, {"group_id": gid, "times": 1, "recruit_type": rt})
                except Exception as error:
                    attempt["error"] = type(error).__name__
                    return TaskResult(False, done, interruption() or "招募发送结果未知，未重发", reps)
                attempt["reply"] = r
                reason = source_error()
                if reason:
                    return TaskResult(False, done, reason, reps)
                if not isinstance(r, dict) or not r or r.get("_dec_err") or r.get("_trailing"):
                    return TaskResult(False, done, "招募结果未知，未尝试其它类型或自动补发", reps)
                # ★ 成功判据：有 rewards / partner_bids（flag 恒为 0）
                good = (type(r.get("group_id")) is int and r["group_id"] == gid
                        and type(r.get("times")) is int and r["times"] == 1
                        and bool(r.get("rewards") or r.get("partner_bids")
                                 or r.get("partner_chips")))
                if good:
                    attempt["confirmed"] = True
                    pb = r.get("partner_bids") or []
                    log(f"  {name} (gid={gid} rt={rt}) -> 得 "
                        f"{[x.get('partner_bid') for x in pb]}")
                    ok = True
                    if rt == 1:
                        free[gid] -= 1
                    break
                if not isinstance(r.get("msg"), str) or not r["msg"].strip():
                    return TaskResult(False, done, "招募回包无有效结果，未追加抽卡或改用其它类型", reps)
                if r and r.get("msg"):
                    log(f"    {name} rt={rt} -> {r.get('msg')}")
                reason = interruption()
                if reason:
                    return TaskResult(False, done, reason, reps)
                time.sleep(0.8)
            if ok:
                done += 1
            else:
                log(f"  {name} 全部 rt 失败")
        reason = interruption()
        return TaskResult(not reason and done == len(plan), done,
                          reason or f"招募 {done}/{len(plan)} 次", reps)

    return Task("recruit", "招募", "日常", run,
                desc="23200 确认免费次数 → 23201 高招1+普招2；免费优先，用完走券；未知结果不补发", default=True)


def _mk_tower2():
    """★★★★ 通天塔（走 `daily_fixes.tower_sweep`：11324 掃蕩計入 90012）。

    ## ★ 用戶指定
    > 「通天塔直接走扫蕩就行了吧，這樣還快點」

    ## 實測
    ```
    11320 -> {max_tower, count, buy_count}
    11324 {tower} -> {result:1, count}   ★ 掃蕩計入 90012
    90012 通天塔 0/3 -> 3/3 （9 秒）
    ```
    """

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("tower")
        ps = {} if ps is None else ps
        if not isinstance(ps, dict):
            return TaskResult(False, 0, "通天塔参数必须为对象，未操作")
        dry = ps.get("dry_run", False)
        max_buy = ps.get("max_buy", 1)
        import daily_fixes as DF
        import task_feature as _TF
        r = _TF.make_r(bot, log)
        res = DF.tower_sweep(r, log=log, max_buy=max_buy, dry=dry, stop=ctx.get("stop"),
                             times=ps.get("times", 3), daily_only=ps.get("daily_only", True),
                             sweep_to=ps.get("sweep_to", 0), mode=ps.get("mode", "sweep"))
        return TaskResult(res.get("ok", False), res.get("swept", 0),
                          res.get("msg", ""), replies=[res], idle=res.get("idle", False),
                          skipped=res.get("preview", False))

    return Task("tower", "通天塔", "战斗", run, probe=11320,
                desc="扫荡已通关层，最多3次；日常达标不重复，免费优先且每天最多购买1次",
                need_team=False, default=True)


def _mk_arena2():
    """★★★★ 競技場（走 `daily_fixes.arena_win5`）。

    ## ★ 90005 要 3 場
    ```
    20208 {}  -> {had_combat_num, num_list}   ★ had_combat_num 在這，不在 20200
    arena_skip_count = 1                      ★ 打 1 場就能跳
    ```
    """

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("arena") or {}
        dry = bool(ps.get("dry_run", False))
        wins = max(0, int(ps.get("target_wins", 5)))
        fights = None if "target_wins" in ps else max(0, int(ps.get("times", 3)))
        maxf = max(0, int(ps.get("max_fights", 6)))
        max_buy = max(0, int(ps.get("max_buy", 0)))
        import daily_fixes as DF
        import task_feature as _TF
        r = _TF.make_r(bot, log)
        res = DF.arena_win5(
            r, log=log, target_wins=wins, target_fights=fights,
            max_fights=maxf, dry=dry, max_buy=max_buy, stop=ctx.get("stop"),
            daily_only=bool(ps.get("daily_only", True)), pick=ps.get("pick", "weakest"),
            allow_skip=bool(ps.get("is_auto", True)),
            daily_five=ps.get("daily_five", False))
        return TaskResult(
            res.get("ok", False), res.get("completed", 0), res.get("msg", ""),
            replies=[res], idle=bool(res.get("idle")), skipped=dry and res.get("ok", False))

    return Task("arena", "競技場", "战斗", run, probe=20208,
                desc="20208 had_combat_num → 20203 打（is_auto=1）\n"
                     "★ had_combat_num>=1 才能發跳過\n"
                     "★ 90005 要 3 場",
                need_team=False, default=True)


def _mk_guildboss():
    """★★★★ 公會Boss（走 `daily_fixes.guild_boss`：先 21308 打 1 次 ⇒ 再 21317 掃蕩）。

    ## ★★★★★ 2026-10-22 完整流程（實測）

    ```
    21300 {}                -> {count, buy_count, max_id, info:[{boss_id, hp}]}
    21308 {boss_id, ...}    -> {code:1}   ★ 真打 1 次（30 秒，解鎖掃蕩）
    21317 {boss_id}         -> {code:1}   ★ 掃蕩（必須先打 1 次 + 等戰鬥鎖釋放）
    21312 {type:1}          -> 買次数（-20钻，不買）
    ```

    ## 實測証據
    ```
    21317 {}        -> 「需挑戰 1 次後才可掃蕩」
    21308 {boss_id} -> {code:1}         ★ 打一次
    21317 {boss_id} -> 「需挑戰」（鎖還沒釋放，等 30 秒）
    21317 {boss_id} -> {code:1} ×2     ★ 掃 2 次成功
    90013 公會Boss    -> finish=1 3/3  ★
    ```

    ## ★ 用戶原則
    ```
    只競速，永遠不發 21308 ⇒ 修正：**只在補 90013 這一處發 21308**
    不買次数（浪費钻）
    ```
    """

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("guildboss") or {}
        dry = ps.get("dry_run", False)
        want = ps.get("want", 3)
        buy_limit = ps.get("buy_limit", 1)
        import daily_fixes as DF
        import task_feature as _TF
        r = _TF.make_r(bot, log)
        res = DF.guild_boss(r, log=log, dry=dry, want=want, buy_limit=buy_limit,
                            stop=ctx.get("stop"))
        return TaskResult(res.get("ok", False),
                          res.get("swept", 0) + res.get("fought", 0),
                          res.get("msg", ""), res.get("evidence", []),
                          idle=res.get("idle", False), skipped=res.get("dry", False)
                          and res.get("ok", False))

    return Task("guildboss", "公會Boss", "战斗", run, probe=21300,
                desc="先查日常；已达标不重复消耗。使用公會Boss保存阵容，"
                     "仅缺日常且尚未挑战时打一场，再逐次扫荡并复查进度；"
                     "默认每天最多补一次20钻扫荡，已买过不追加；未知操作不重发，支持停止。",
                need_team=False, default=True)


def _mk_dramabox():
    """副本通关奖励需要额外拉 13000 拿 max_dun_id。"""

    def run(bot, ctx):
        stopped = ctx.get("stop") or (lambda: False)
        dry = bool(((ctx.get("params") or {}).get("dramabox") or {}).get("dry_run"))
        if stopped():
            return TaskResult(False, 0, "已停止；未查询或领取通关奖励")
        d = state(bot.cli, 13008)
        try:
            _id_rows(d, "list")
            if stopped():
                return TaskResult(False, 0, "已停止；未查询副本进度")
            g = ask(bot.cli, 13000)
            if (not isinstance(g, dict) or g.get("_dec_err")
                    or type(g.get("max_dun_id")) is not int or g["max_dun_id"] < 0):
                raise ValueError("副本通关进度未确认；未领取")
            plan = NB.plan_drama_reward({**d, "_max_dun": g["max_dun_id"]})
        except ValueError as error:
            return TaskResult(False, 0, str(error))
        if not plan:
            return TaskResult(True, 0, "无可领", idle=True)
        if dry:
            return TaskResult(True, 0, f"待领 {len(plan)} 项通关奖励；仅预览", skipped=True)
        done, reps, errors = 0, [], []
        for cmd, vals, why in plan:
            if stopped():
                errors.append("已停止；未领取剩余奖励")
                break
            record = {"cmd": cmd, "id": vals["id"], "confirmed": False}
            reps.append(record)
            try:
                reply = ask(bot.cli, cmd, vals)
            except Exception as error:
                errors.append(f"领取请求异常 {type(error).__name__}；结果未知，未重发")
                break
            if not isinstance(reply, dict) or reply.get("_dec_err"):
                errors.append("领取结果未知；未重发或领取下一项")
                break
            if (type(reply.get("code")) is not int or reply["code"] != 1
                    or reply.get("id") != vals["id"]):
                errors.append(f"通关奖励 {vals['id']} 领取未被确认")
                break
            if stopped():
                errors.append("已停止；领取后的状态未复查")
                break
            try:
                after = _id_rows(state(bot.cli, 13008), "list")
            except Exception:
                errors.append("通关奖励领取后列表未确认")
                break
            if vals["id"] not in after:
                errors.append(f"通关奖励 {vals['id']} 未出现在已领列表，未重发")
                break
            record["confirmed"] = True
            done += 1
        detail = f"计划 {len(plan)} 项，独立确认领取 {done} 项"
        if errors:
            detail += "；" + "；".join(errors)
        return TaskResult(not errors, done, detail, reps)

    return Task("dramabox", "副本通關獎勵", "资源", run, probe=13008,
                desc="13008→13000→13009")


def _mk_actclaim():
    """活动领奖：要逐活动拉 16603 拿 finish 与可领档位。"""

    def run(bot, ctx):
        log = ctx.get("log", print)
        stopped = ctx.get("stop") or (lambda: False)
        params = ctx.get("params")
        params = {} if params is None else params
        if not isinstance(params, dict):
            return TaskResult(False, 0, "活动领奖设置必须为对象，未查询或领取")
        ps = params.get("actclaim")
        ps = {} if ps is None else ps
        if (not isinstance(ps, dict) or any(key in ps and type(ps[key]) is not bool
                for key in ("dry_run", "free_pyramid", "pyramid_only", "generic_only", "native_charge_only"))):
            return TaskResult(False, 0, "活动领奖开关必须为明确布尔值，未查询或领取")
        dry = ps.get("dry_run", False)
        if stopped():
            return TaskResult(False, 0, "已停止；未查询或领取活动奖励")
        scope = ps.get("bids")
        generic_only = ps.get("generic_only", False)
        native_charge_only = ps.get("native_charge_only", False)
        if native_charge_only and (
                scope != [991036] or generic_only or ps.get("pyramid_only", False)):
            return TaskResult(False, 0, "積天好禮单页领取范围无效")
        if (type(generic_only) is not bool
                or (generic_only and (not isinstance(scope, list) or len(scope) != 1))):
            return TaskResult(False, 0, "单活动通用领取范围无效")
        if scope is not None:
            if (not isinstance(scope, list)
                    or any(type(bid) is not int or not 0 < bid <= 0xffffffff for bid in scope)
                    or len(set(scope)) != len(scope)):
                return TaskResult(False, 0, "活动领取范围无效，未查询或领取")
            if not scope:
                return TaskResult(True, 0, "活动领取范围为空，未查询或领取", idle=True)
        if ps.get("pyramid_only", False):
            from pyramid_free import BID, run_free
            if generic_only or scope not in (None, [BID]):
                return TaskResult(False, 0, "首次免费祈願范围无效，未改领其它活动")
            import task_feature as TF
            return run_free(TF.make_r(bot, log), ps, log, stopped)
        from query_runtime import QueryReader, PinnedTaskBot, QueryStopped, is_seven_charge
        native_expiry = None
        if native_charge_only:
            source = bot.reader.client if isinstance(bot, PinnedTaskBot) else bot.cli
            day = int(source.now() + 28800) // 86400
            external_stop = stopped
            stopped = lambda: (external_stop() or int(source.now() + 28800) // 86400 != day
                               or native_expiry is not None and source.now() >= native_expiry)
        if not isinstance(bot, PinnedTaskBot):
            import task_feature as TF
            reader = QueryReader(TF.make_r(bot, log), stopped)
            bot = PinnedTaskBot(bot, reader, log)
        elif native_charge_only:
            bot = PinnedTaskBot(bot, QueryReader(bot.reader, stopped), log)
        try:
            raw = state(bot.cli, 16601)
            if not isinstance(raw, dict) or any(
                    not isinstance(key, str) or key.startswith("_") for key in raw):
                raise ValueError("活动列表未完整确认")
            bids = _id_rows(raw, "holiday_list", "bid")
            if stopped():
                return TaskResult(False, 0, "已停止；未继续查询活动")
            raw = state(bot.cli, 16602)
            if not isinstance(raw, dict) or any(
                    not isinstance(key, str) or key.startswith("_") for key in raw):
                raise ValueError("活动可领列表未完整确认")
            summary = _id_rows(raw, "holiday_list", "bid")
            if any(type(row.get("can_get_num")) is not int
                   or row["can_get_num"] < 0 for row in summary.values()):
                raise ValueError("活动未领奖励数量未确认")
            advertised = [bid for bid, row in summary.items() if row["can_get_num"] > 0]
            if any(bid not in bids for bid in advertised):
                raise ValueError("待领奖励活动不在当前活动列表；未领取")
            if scope is not None:
                if not set(scope) <= set(bids):
                    raise ValueError("所选活动不在当前活动列表；未改领其它活动")
                bids = {bid: bids[bid] for bid in scope}
                advertised = [bid for bid in advertised if bid in bids]
            if native_charge_only:
                event = bids[991036]
                if (not is_seven_charge(event) or type(event.get("camp_id")) is not int
                        or event["camp_id"] <= 0 or type(event.get("remain_sec")) is not int
                        or event["remain_sec"] <= 0):
                    raise ValueError("積天好禮单页入口、批次或期限未确认")
                native_expiry = source.now() + event["remain_sec"]
            expected = ctx.get("expected_activity_events")
            if expected is not None:
                from activity_categories_runtime import event_identity
                if (not isinstance(expected, list) or not expected
                        or {row["bid"]: event_identity(row) for row in expected}
                        != {bid: event_identity(row) for bid, row in bids.items()}):
                    raise ValueError("所选分类活动页面或批次已变化，未执行旧计划")
            else:
                ctx = dict(ctx, expected_activity_events=list(bids.values()))
            # 16602 omits some legitimate rewards; use it for order, never exclusion.
            candidates = advertised + [bid for bid in bids if bid not in advertised]
        except (ValueError, QueryStopped) as error:
            return TaskResult(False, 0, str(error))

        def detail(bid):
            nonlocal native_expiry
            replies = probe_cmd(bot.cli, 16603, {"bid": bid}, secs=2.5)
            matching = [data for cmd, data in replies if cmd == 16603
                        and isinstance(data, dict) and data.get("bid") == bid]
            if (not matching and not any(cmd == 16603 for cmd, _ in replies)
                    and ctx.get("expected_activity_events") is not None and not stopped()):
                # A missing read is safe to repeat once; claims are never retried.
                replies = probe_cmd(bot.cli, 16603, {"bid": bid}, secs=2.5)
                matching = [data for cmd, data in replies if cmd == 16603
                            and isinstance(data, dict) and data.get("bid") == bid]
            if not matching:
                raise ValueError(f"活动 {bid} 详情未确认")
            data = matching[-1]
            if any(not isinstance(key, str) or key.startswith("_") for key in data):
                raise ValueError(f"活动 {bid} 详情未完整确认")
            if generic_only or native_charge_only:
                from query_runtime import validate_activity_aims
                validate_activity_aims(data, bid)
            if native_charge_only:
                if not is_seven_charge(bids[bid], data) or data["remain_sec"] <= 0:
                    raise ValueError("積天好禮单页档位身份或期限已变化")
                native_expiry = min(native_expiry, source.now() + data["remain_sec"])
            from query_runtime import activity_aim_statuses
            statuses = (activity_aim_statuses(bid, data.get("cli_type"))
                        if bids[bid].get("panel_type") == 117 and bids[bid].get("cli_type") == 15
                        else (0, 1, 2))
            rows = _id_rows(data, "aim_list", "aim", minimum=0)
            if (type(data.get("finish")) is not int or data["finish"] < 0
                    or any(type(row.get("status")) is not int
                           or row["status"] not in statuses for row in rows.values())):
                raise ValueError(f"活动 {bid} 档位状态无效")
            return data, rows

        import activity_rewards as AR
        import activity_shop_rewards as AS

        done, records, errors, plans, manual_notes = 0, [], [], [], []
        try:
            themes = AR.resolve_theme_groups(bids)
            theme_bids = {row["holiday_id"] for row in themes}
        except Exception as error:
            return TaskResult(False, 0, f"主题活动映射未确认：{type(error).__name__}")
        routed = set()
        panels = {155: "starup", 159: "fixed_starup", 161: "self_select", 168: "diy"}
        identities = {(993107, 621): "monday", (993103, 546): "myth",
                      (993109, 551): "honor", (993108, 550): "victory",
                      (993059, 544): "battle_pass"}
        handlers = {
            "monday": AR.run_monday_gifts, "fixed_starup": AR.run_fixed_starup,
            "myth": AS.run_myth, "honor": AS.run_honor, "diy": AS.run_diy,
            "victory": AS.run_victory,
            "self_select": AS.run_self_select, "battle_pass": AS.run_battle_pass}
        for bid in candidates:
            if stopped():
                errors.append("已停止；未查询剩余活动")
                break
            route = bids[bid].get("panel_type")
            cli_type = bids[bid].get("cli_type")
            key = "ts" if bid in theme_bids else None
            if key is None and type(route) is int:
                key = panels.get(route)
            if key is None and type(cli_type) is int:
                key = identities.get((bid, cli_type))
            if generic_only and (key is not None or route != 16):
                errors.append(f"活动 {bid} 需要专用领取流程，未使用通用领取")
                break
            from festival_runtime import QUEST_ROUTES, run_festival
            if bid in QUEST_ROUTES:
                from query_runtime import QueryReader
                import task_feature
                result = run_festival(QueryReader(task_feature.make_r(bot, log), stopped),
                                      {"dry_run": dry, "expected_camp": bids[bid].get("camp_id")},
                                      log, activity_bid=bid)
                done += result.done
                records.append({"key": "festival", "bid": bid, "ok": result.ok,
                                "done": result.done, "operations": result.replies})
                if not result.ok:
                    errors.append(result.detail)
                continue
            if key:
                if key in routed:
                    continue
                routed.add(key)
                params = dict(ctx.get("params") or {})
                route_dry = dry
                if key in ("ts", "starup"):
                    options = params.get(key)
                    options = {} if options is None else options
                    if not isinstance(options, dict) or type(options.get("dry_run", False)) is not bool:
                        title = "升星免費獎勵" if key == "ts" else "升星計劃"
                        errors.append(f"{title}只查看设置无效，未领取")
                        continue
                    route_dry = dry or options.get("dry_run", False)
                    params[key] = dict(options, dry_run=route_dry)
                    if key == "starup":
                        params[key]["do"] = True
                nested = dict(ctx, params=params)
                if key == "ts":
                    result = AR.run_themes(bot, nested, events=bids)
                elif key == "starup":
                    result = AR.run_starup(bot, nested, setup=False)
                else:
                    result = handlers[key](bot, nested)
                done += result.done
                records.append({"key": key, "ok": result.ok, "done": result.done,
                                "detail": result.detail, "operations": result.replies,
                                "manualPending": bool(result.manual)})
                log("  " + result.detail)
                if result.ok and result.manual and not route_dry:
                    manual_notes.append(result.detail)
                elif not result.ok or (result.skipped and not route_dry):
                    errors.append(result.detail)
                continue
            from pyramid_free import BID as PYRAMID_BID, run_free
            if bid == PYRAMID_BID:
                import task_feature as TF
                result = run_free(TF.make_r(bot, log), ps, log, stopped, expected_event=bids[bid])
                done += result.done
                records.append({"key": "pyramid-first-free", "bid": bid, "ok": result.ok,
                                "done": result.done, "detail": result.detail,
                                "operations": result.replies})
                if not result.ok:
                    return TaskResult(False, done, result.detail, records)
                continue
            from query_runtime import NATIVE_ACTIVITY_ROUTES, native_activity_snapshot
            if bid in NATIVE_ACTIVITY_ROUTES:
                try:
                    import task_feature as TF
                    value = native_activity_snapshot(
                        QueryReader(TF.make_r(bot, log), stopped), bid, event=bids[bid])
                    records.append({"key": "native-readonly", "bid": bid,
                                    "cmd": value["nativeQuery"], "vals": {"bid": bid},
                                    "reply": value["nativeState"], "confirmed": False,
                                    "manual": True})
                    log(f"  {bids[bid]['title']}：状态已确认，伙伴选择或兑换保留手动")
                except Exception as error:
                    errors.append(f"{bids[bid].get('title', bid)}：{type(error).__name__}：" + str(error))
                continue
            try:
                data, rows = detail(bid)
            except Exception as error:
                errors.append(f"活动 {bid}：{type(error).__name__}：" + str(error))
                continue
            # This page's finish is today's recharge, not prior days' earned rewards.
            if (data["finish"] > 0 or bid == 991036 and data.get("cli_type") == 15
                    and bids[bid].get("panel_type") == 117 and bids[bid].get("cli_type") == 15):
                plans.extend((bid, aim) for aim, row in rows.items() if row["status"] == 1)
        for bid, aim in plans:
            if dry:
                break
            if stopped():
                errors.append("已停止；未领取剩余活动奖励")
                break
            record = {"cmd": 16604, "bid": bid, "aim": aim, "confirmed": False}
            records.append(record)
            try:
                reply = ask(bot.cli, 16604, {"bid": bid, "aim": aim, "arg": 0})
            except Exception as error:
                errors.append(f"活动领取请求异常 {type(error).__name__}；结果未知，未重发")
                break
            if not isinstance(reply, dict) or any(
                    not isinstance(key, str) or key.startswith("_") for key in reply):
                errors.append("活动领取结果未知，未重发或领取下一项")
                break
            if type(reply.get("code")) is not int or reply["code"] != 1:
                errors.append(f"活动 {bid} 档位 {aim} 领取被拒绝")
                break
            if stopped():
                errors.append("已停止；活动领取后的状态未复查")
                break
            try:
                _, rows = detail(bid)
                if rows.get(aim, {}).get("status") != 2:
                    raise ValueError(f"活动 {bid} 档位 {aim} 未确认已领，未重发")
            except Exception as error:
                errors.append(str(error))
                break
            record["confirmed"] = True
            done += 1
        text = (f"详查 {len(bids)} 个活动（概览提示 {len(advertised)} 个可领）；"
                f"常规待领 {len(plans)} 项，合计独立确认领取 {done} 项")
        if errors:
            text += "；" + "；".join(errors)
        if manual_notes:
            text += "；待手动：" + "；".join(manual_notes)
        log("  " + text)
        return TaskResult(not errors and not manual_notes, done, text, records, skipped=dry and not errors,
                          idle=not errors and not manual_notes and not dry and done == 0,
                          manual=bool(manual_notes) and not errors)

    return Task("actclaim", "活動未領獎勵", "活动", run, probe=16601,
                desc="16601 活动页面路由 → 通用奖励/升星计划/主题免费奖励 → 独立复查")


def _mk_theme_rewards():
    def run(bot, ctx):
        import activity_rewards
        return activity_rewards.run_themes(bot, ctx)

    return Task("ts", DISPLAY_NAME["ts"], "活动", run, probe=16601,
                desc="16601 当前主题组 → 30400/30401/30416 → 只领免费奖励并复查")


def _mk_new_chains():
    """modes_new 的 7 条链路合成一个任务（可单独执行）。"""

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = ((ctx.get("params") or {}).get("chains") or {})
        return MN.run_all_result(bot, stop=ctx.get("stop"),
                                 dry=bool(ps.get("dry_run")), log=log)

    return Task("chains", "多玩法合集",
                "战斗", run, probe=None,
                desc="modes_new.run_all 的 7 条链路", need_team=True)


def _mk_resources():
    """Use the same complete, connection-bound asset snapshot as task preflight."""

    def run(bot, ctx):
        from task_feature import make_r
        log = ctx.get("log", print)
        if ctx.get("stop", lambda: False)():
            return TaskResult(False, 0, "已取消，未读取资源")
        d = make_r(bot, log).assets(refresh=True)
        if not NB.valid_asset_snapshot(d):
            return TaskResult(False, 0, "资产推送缺失或不完整，未使用旧余额")
        ctx["resources"] = d
        shown = {k: d[k] for k, _ in RESOURCE_FIELDS if k in d}
        log(f"  资源 {len(shown)} 项："
            + ", ".join(f"{lbl}={d.get(k)}"
                        for k, lbl in RESOURCE_FIELDS[:6] if k in d))
        return TaskResult(True, len(shown), "资源已刷新",
                          [{"cmd": 10302, "reply": d}])

    return Task("resources", "資源面板", "资源", run, probe=10302,
                desc="拉 10302 的全部货币/资源", default=True)


def _mk_bag():
    """背包概览（10500-10503），统计与列出高价值道具。"""

    def run(bot, ctx):
        from query_runtime import bag_snapshot_rows
        cli, log = bot.cli, ctx.get("log", print)
        socket = getattr(cli, "sock", None)
        stopped = ctx.get("stop") or (lambda: False)
        ctx.pop("bag", None)
        items = {}
        replies = []

        def check():
            if stopped():
                raise RuntimeError("已停止背包查询，未继续读取")
            if bot.cli is not cli or getattr(cli, "sock", None) is not socket or socket is None:
                raise RuntimeError("背包查询连接已变化或断开，未混用数据")

        for cmd in (10500, 10501, 10502, 10503):
            record = {"cmd": cmd, "verified": False}
            try:
                check()
                replies.append(record)
                value = ask(cli, cmd, {}, secs=20.0)
                check()
                rows = bag_snapshot_rows(value)
                page_items, seen = {}, set()
                for item in rows:
                    seen.add(item["id"])
                    bid = item["base_id"]
                    page_items[bid] = page_items.get(bid, 0) + item["quantity"]
                for bid, quantity in page_items.items():
                    items[bid] = items.get(bid, 0) + quantity
                record.update(verified=True, rows=len(seen), reply=value)
            except Exception as error:
                record["error"] = (str(error) if isinstance(error, (ValueError, RuntimeError))
                                   else type(error).__name__)
                if (stopped() or bot.cli is not cli
                        or getattr(cli, "sock", None) is not socket or socket is None):
                    return TaskResult(False, len(items), record["error"], replies)
        pages = sum(row["verified"] for row in replies)
        ok = pages == 4
        if ok:
            ctx["bag"] = items
        detail = f"背包确认 {pages}/4 页，{len(items)} 种道具"
        if not ok:
            detail += "；缺页或坏数据未当作完整刷新"
        log("  " + detail)
        return TaskResult(ok, len(items), detail, replies, idle=ok and not items)

    return Task("bag", "背包", "资源", run, probe=10500,
                desc="10500-10503 全量背包")


# ============================================================
# 组装任务列表
# ============================================================
# 任务显示名（key -> 中文名）；没列到的用 desc
DISPLAY_NAME = {
    "mail": "郵件",
    "sign": "每日簽到",
    "online": "線上獎勵",
    "lucky": "幸運轉盤",
    "ts": "升星免費獎勵",
    "dailytask": "日常任务提交",
    "dailyactivity": "活动任务活跃奖励",
    "actbox": "活躍度寶箱",
    "7day": "七天登陸",
    "yueka": "月卡",
    "mainquest": "日常任務",
    "feat": "成就獎勵",
    "7goal": "征戰日誌/魔盒秘密任務",
    "7goallev": "征戰日誌/魔盒秘密等級獎勵",
    "vipgift": "特權禮包",
    "fund": "成長基金",
    "dailygift": "每日禮包",
}


def build_tasks():
    """返回 {key: Task}，顺序即界面顺序。"""
    tasks = []

    # --- 资源类 ---
    tasks.append(_mk_resources())
    tasks.append(_mk_bag())

    # --- 日常（复用 nvshen_bot.TASKS 的 planner） ---
    CATEGORY = {
        "mail": "日常", "sign": "日常", "online": "日常",
        "dailytask": "日常", "dailyactivity": "日常", "actbox": "资源",
        "7day": "活动", "yueka": "活动", "mainquest": "日常",
        "feat": "日常", "7goal": "活动", "7goallev": "活动",
        "vipgift": "活动", "fund": "活动", "dailygift": "日常",
        "lucky": "活动", "ts": "活动",
    }
    for name, probe, planner, desc in NB.TASKS:
        if name == "mail":
            tasks.append(_mk_mail())
            continue
        if name == "sign":
            tasks.append(_mk_sign())
            continue
        if name == "online":
            tasks.append(_mk_online())
            continue
        if name == "dailygift":
            tasks.append(_mk_dailygift())
            continue
        if name == "7day":
            tasks.append(_mk_login_rewards())
            continue
        if name == "yueka":
            tasks.append(_mk_month_cards())
            continue
        if name in ("7goal", "7goallev"):
            tasks.append(_mk_seven_goals(levels=name == "7goallev"))
            continue
        if name in ("mainquest", "feat"):
            tasks.append(_mk_task_rewards(achievements=name == "feat"))
            continue
        if name == "actclaim":
            tasks.append(_mk_actclaim())
            continue
        if name == "dramabox":
            tasks.append(_mk_dramabox())
            continue
        if name == "ts":
            tasks.append(_mk_theme_rewards())
            continue
        # ★ 这两个的老实现走已停用的 301xx 系统，换成现行协议
        if name == "dailytask":
            tasks.append(_mk_dailytask())
            continue
        if name == "actbox":
            tasks.append(_mk_actbox())
            continue
        if name == "fund":
            tasks.append(_mk_fund())
            continue
        if name == "lucky":
            tasks.append(_mk_lucky_rewards())
            continue
        if name == "vipgift":
            tasks.append(_mk_privilege_market())
            continue
        # dailyactivity（30102/30104）本服也已停用，跳过
        if name == "dailyactivity":
            continue
        disp = DISPLAY_NAME.get(name, desc)
        tasks.append(_mk_simple(name, disp, CATEGORY.get(name, "日常"),
                                probe, planner, desc))

    # --- 战斗 / 新链路 ---
    tasks.append(_mk_new_chains())

    # ★ 本轮（ROUND21-22）实测打通的新任务
    tasks.append(_mk_helper10980())
    tasks.append(_mk_fastcombat())
    tasks.append(_mk_recruit())
    tasks.append(_mk_guildboss())
    # ★★★★ 2026-10-22：限時世界 Boss 通用框架（world_boss.py）
    #   假面舞會 / 女神試煉 / 風靈之力 / 特工挑戰 / 幽冥引魂
    #   28800 查 → 28801 打 → 28802 結果 → 28803 買次數
    try:
        import world_boss as _WBD
        tasks.append(_WBD._mk_valentine())
    except Exception:
        pass
    # ★ 公会副本扫荡竞态（21317 单段塞 N 帧）
    try:
        import guild_race as GR
        tasks.append(GR._mk_guildrace())
    except Exception as _e:
        pass
    # ★★★ 万灵图谱（图腾）抽卡 + 星神殿
    #   协议从 **MuMu 模拟器抓包**实测得来（详见 `totem_stargod.py` 文档）：
    #     29352 (0x72a8) = 万灵图谱抽卡，body = {10, 2, 2}（三个 uint32）
    #     30904 (0x78b8) = 星神殿查询，空 body
    try:
        import totem_stargod as TS
        tasks.append(TS._mk_totem())
    except Exception as _e:
        pass
    # ★★★ 星神降临（升级星神）—— 修正于 2026-10-19
    #
    #   ## 旧实现为什么废弃
    #   `star_god_upgrade.py` 用 **30200** 当「星神殿升級/抽卡」，
    #   但真服实测 30200 回 `{'code':1,'msg':'','dun_id':0}`，
    #   `30201` 回 `'該活動對當前關卡暫未開放!'\`
    #   ⇒ **30200 是副本/關卡相關，不是星神降临**。
    #
    #   ## 正确协议（`stargod_controller.lua:20-24`，实测）
    #     30900 {}        -> {star_god_level, star_zf_level, unget_item_cnt}
    #     30901 {}        -> 开窗领取
    #     30902 {}        -> ★ 升级星神（空 body，材料辉光星石 206100100）
    #     30903 {id,num}  -> 升级星阵（材料星神祝福 206100101）
    #     30904 {}        -> 伙伴列表
    #   ⇒ `totem_stargod._mk_stargod()` 已按此重写（含材料需求表 + 循环升级）。
    try:
        tasks.append(TS._mk_stargod())
    except Exception as _e:
        pass
    # ★★★ 星神降臨（星願召喚抽卡，协议 29702）
    try:
        import wish_draw as WD
        tasks.append(WD._mk_wish())
    except Exception as _e:
        pass
    # ★★★ 无尽试炼（三要素：阵法1~6 + owner统一 + 阵营匹配&bid去重）
    try:
        import endless_trail2 as ET2
        tasks.append(ET2._mk_endless2())
    except Exception as _e:
        import sys as _s
        print(f"（totem_stargod 注册失败: {_e}）", file=_s.stderr)

    # ★ 酒吧约会（11023/11024 拿钻石）
    try:
        import date_task as DT
        tasks.append(DT._mk_date())
    except Exception as _e:
        pass
    # ★ 声明式功能任务（Boss秘境 / 派遣 / 挂机 / 宝石秘境 …）
    #   规格在 task_feature.FEATURE_SPECS 里，空列表时无副作用
    try:
        import task_feature as TF
        for t in TF.register_specs(TF.FEATURE_SPECS):
            if t.key == "hangji":
                import daily_fixes as DF
                tasks.append(DF.mk_idle_reward())
            else:
                tasks.append(t)
        # ★ 黑市自动购买（需要自定义逻辑，单独工厂）
        tasks.append(TF.mk_blackshop())
        # ★ 派遣（自定义派单）
        # ★★★★★ 2026-10-22：換成新實現（dispatch_run.py）
        #   舊 `TF.mk_dispatch()` 沒按 limit_num 派人、23802 格式也不對
        #   新：23800 列表 → 篩 quality>=2 鑽石單 → 23802 派遣
        #        ★ assign_ids 是 [{partner_id}] 數組
        #        ★ 數量必須 == limit_num（否則「派遣夥伴數超出上限」）
        #        ★ 23806 領獎不帶參數
        try:
            import dispatch_run as _DR
            tasks.append(_DR._mk_dispatch2())
        except Exception:
            tasks.append(TF.mk_dispatch())
        # ★ 星际开拓 / 陨落迷宫（试炼之门玩法）
        # ★★★ 2026-10-19：換成新實現（interstellar_run.py）
        #   舊 `TF.mk_interstellar()` 只發 28602/28603
        #   新：28613 武將(過濾 hp_per>0) → 28611 布陣
        #        → 28600 action=0 移動 / action=1 打（ext_list 含 type=10 跳過）
        try:
            import auto_play as _AP
            tasks.append(_AP._mk_interstellar3())
        except Exception:
            tasks.append(TF.mk_interstellar())
        # ★★★ 2026-10-19：換成新實現（labyrinth_run.py）
        #   舊 `TF.mk_labyrinth()` 只發 20620 且沒選夥伴
        #   新：20600 基礎 → 20605 選 5 夥伴([{id}])
        #        → 20602 房間 → 20608 進房
        #        → 20620 action=1 + ext_list=[{type:2,val:1},{type:3,val:1}] 跳過
        #        → 20634/20635 寶箱
        try:
            import auto_play as _AP2
            tasks.append(_AP2._mk_labyrinth3())
        except Exception:
            tasks.append(TF.mk_labyrinth())
        # ★ 四个秘境（子 agent 实测打通）
        tasks.append(TF.mk_gemrealm())
        tasks.append(TF.mk_heaven())
        # ★ 遺跡探索（48 章，25200-25231）
        tasks.append(TF.mk_heavenruins())
        # ★ 盛典活動（元宵冒險，24810-24812）
        tasks.append(TF.mk_festival())
        # ★★★ 2026-10-19：換成新實現（element_temple.py）
        #   舊 `TF.mk_element()` 只發 25000-25003 且用默認陣容
        #   ⇒ 實測永遠「不滿足上陣夥伴需求」
        #   新：按 camp 組陣容 + 每輪重讀 boss_id + 掃蕩補分
        try:
            import element_temple as _ET
            tasks.append(_ET._mk_element())
        except Exception:
            tasks.append(TF.mk_element())
        # ★★★ 2026-10-19：BOSS秘境（后端真名 BossSecretRealm）
        #   前端顯示「BOSS秘境」⇒ 配置 config_boss_secret_realm_data.lua
        #   协议 28215 基礎 / 28212 挑戰 / 28216 買次數
        try:
            import boss_secret_realm as _BSR
            tasks.append(_BSR._mk_bossrealm())
        except Exception:
            pass
        # The native retired expedition entry now routes to the existing
        # interstellar task; saved keys are normalized at batch boundaries.
        tasks.append(TF.mk_guildsecret())
        # ★ 试炼塔 / 试炼之境（COVERAGE.md 指出 battle_modes 已实现，只差接线）
        tasks.append(TF.mk_practise())
        tasks.append(TF.mk_trial())
        # ★ P0 缺口（COVERAGE.md 排序 + 我逐条复测：17/18 有回包）
        tasks.append(TF.mk_donate())       # 公会捐献（日程 1020）
        tasks.append(TF.mk_stonedun())     # 日常副本（COVERAGE P0-1 最简单）
        tasks.append(TF.mk_training())     # 训练营（P0-9）
        tasks.append(TF.mk_primus())       # 神殿/首席争霸（P0-8 证据最硬）
        tasks.append(TF.mk_hallows())      # 圣器/幻化任务（P1-4）
        tasks.append(TF.mk_pvp())          # PvP 总览（擂台/段位/天梯/联盟战）
        # ★ P1 缺口（probe_p1 agent 实测 8 系统全通）
        tasks.append(TF.mk_guildbox())     # 公会战宝箱/公会副本/公会航海
        tasks.append(TF.mk_homeworld())    # 家园（26004 开关→26013 套装→26016 币）
        tasks.append(TF.mk_guildwar())     # ★ 公会战（24200-24223 全 11 条 c2s 实测通）
        tasks.append(TF.mk_halidom())      # 徽章养成
        tasks.append(TF.mk_friendenergy()) # 好友体力（每日必做）
        tasks.append(TF.mk_homepet())      # 家园宠物
        # ★ P1/P2 剩余（probe_p2/probe_p3 实测）
        # Keep the legacy registration/default; both routes share confirmed rewards.
        try:
            import battle_pass as _BP
            tasks.append(_BP._mk_battlepass2())
        except Exception:
            tasks.append(TF.mk_battlepass())
        tasks.append(TF.mk_vediolike())    # 录像点赞
        tasks.append(TF.mk_shops())        # 商店合集（只读）
        tasks.append(TF.mk_yanfu())        # 阎浮宝树
        tasks.append(TF.mk_eliteclaim())   # 精英赛领奖
        # ★ 活动期系统（probe_p4 第二轮实测 3 条链路）
        tasks.append(TF.mk_starup())       # 升星计划（三步链）
        tasks.append(TF.mk_orderact())     # 新订单活动
        tasks.append(TF.mk_usegift())      # 使用自选礼包（★ 会消耗）
        # ★★ 活动体系：框架是底座，按刷新周期分门别类
        #    （不再有单独的「活动框架」任务）
        tasks.extend(TF.mk_activity_tasks())
        # ★★ 重置周期体系：非活动系统也按周期分类
        tasks.extend(TF.mk_reset_tasks())
        # ★★ 活跃度体系（用户要求专开一类）
        #    「活跃度宝箱跟完成的那些前置任务」
        tasks.append(TF.mk_actchain())     # ★ 一条龙（先攒后领）
        tasks.append(TF.mk_equipmake())    # 战争工厂合成装备（补 90024）
        tasks.append(TF.mk_actdaily())     # 只攒活跃
        tasks.append(TF.mk_actchest())     # 只领宝箱
        # ★★★ 2026-10-19 A 批次新增：兑换商店
        #   用户要求：「兑换商店 —— 这是最有价值的新增」
        #   「材料攒着没用，自动换成钻石/招募券」
        #   13403 拉货架 → 13407 买；16660 活动兑换 → 16661
        #   ★ 默认 dry_run=True（先用小号验证）
        if hasattr(TF, "mk_exchange"):
            tasks.append(TF.mk_exchange())

        # ★★★★★★★★★★ 2026-10-25 新增：戰令（鑽石檔）+ 商城買物
        #
        # 用戶要求：
        #   「还有这个戰令，記得自動買一下鑽石的，然後領，
        #     这个性價比最高了」
        #   「公會商店里面的5星隨機碎片，2级芯片，1级芯片」
        #   「高級芯核，買滿2次」
        #   「1级雙屬性寶石也要買滿」
        #   「除了每日的高招券是日常，其他都是周常，
        #     戰令周四刷新，商店買的周一刷新」
        #
        # ★ 區分：戰令周四 / 商店周一 / 高招券每日
        if hasattr(TF, "mk_mallbuy"):
            tasks.append(TF.mk_mallbuy())
            tasks.append(TF.mk_mallbuy_daily())
    except Exception as _e:
        pass

    # --- 战场类（单独条目，便于控制） ---
    def _mk_mode(key, name, cat, fn, desc):
        def run(bot, ctx):
            log = ctx.get("log", print)
            stop = ctx.get("stop") or (lambda: False)
            if stop():
                return TaskResult(False, 0, "已取消，未执行")
            ps = (ctx.get("params") or {}).get(key) or {}
            # ★ 阵容方案：GUI 选定的编号优先，否则用任务参数
            ft = ps.get("formation_type") or ctx.get("formation") or 0
            if ft:
                log(f"  阵容方案 #{ft}")
            try:
                # Resolve compatibility before invocation; never replay a mutation.
                signature = inspect.signature(fn)
                kwargs = {"ctx": ctx} if "ctx" in signature.parameters else {}
                if ft:
                    try:
                        signature.bind(bot, formation_type=ft, **kwargs)
                    except TypeError:
                        pass
                    else:
                        kwargs["formation_type"] = ft
                signature.bind(bot, **kwargs)
                n = fn(bot, **kwargs)
            except Exception as e:
                return TaskResult(False, 0, f"{type(e).__name__}: {e}")
            if isinstance(n, TaskResult):
                return n
            if type(n) is not int or n < 0:
                return TaskResult(False, 0, "未取得有效执行结果，不能确认完成")
            if n:
                return TaskResult(True, n, f"完成 {n} 项")
            return TaskResult(True, 0, "已完成（本轮无新增）", idle=True)
        return Task(key, name, cat, run, desc=desc, need_team=True,
                    default=False)

    # ★★★ 名字用权威表 `Config.DailyplayData.data_exerciseactivity`（C 端原文）
    #   [3] = {id=3, name="進擊之塔", activate={{'lev',30}}, ...}   ← 原「星命塔挑战」
    #   [2] = {id=2, name="無盡試煉", activate={{'lev',25}}, ...}   ← 原「无尽挑战」
    # ★★★★★ 2026-10-22：換成新實現（走 daily_fixes.tower_sweep / arena_win5）
    #   舊 `_mk_mode` 只發 BM.cmd_startower，沒走 11322/11324，所以 90012 不動
    tasks.append(_mk_tower2())
    tasks.append(_mk_arena2())
    tasks.append(_mk_mode("sweep", "副本掃蕩", "战斗", BM.cmd_sweep,
                          "只扫荡已通关剧情Boss；免费优先，扫荡券需明确开启，不使用钻石"))
    tasks.append(_mk_mode("endless", "無盡試煉", "战斗", BM.cmd_endless,
                          "默认仅确认日常参与，后续战斗由服务端进行"))

    # ★★★ 活動總領獎（用户要求集成到 GUI）
    #   三套一起：① 盛典活躍挑戰 24810→24812
    #            ② 簽到好禮 16602→16603→16604
    #            ③ 挂機獎勵 13017→13018
    try:
        import task_feature as _TF
        if hasattr(_TF, "mk_festivalclaim"):
            tasks.append(_TF.mk_festivalclaim())
        # ★ 跨服競技（周二/四/六，打满 5 次拿宝箱）
        if hasattr(_TF, "mk_crossarena"):
            tasks.append(_TF.mk_crossarena())
        # ★ 每日點金（16638，白拿金币）
        if hasattr(_TF, "mk_goldtouch"):
            tasks.append(_TF.mk_goldtouch())
        if hasattr(_TF, "mk_gapscan"):
            tasks.append(_TF.mk_gapscan())
        # ★ 跨服天梯（每周六0点-周日23点，含白名单）
        if hasattr(_TF, "mk_crossladder"):
            tasks.append(_TF.mk_crossladder())
        # ★ 禮包碼兌換（10945）
        if hasattr(_TF, "mk_giftcode"):
            tasks.append(_TF.mk_giftcode())
    except Exception:
        pass

    # ==================================================================
    # ★★★ A 批次：PVP 三玩法（组队竞技场 / 多人竞技 / 精英赛）
    #   引擎在 `pvp_modes.py`，三套流程骨架相同（查 → 拉对手 → 白名单 →
    #   打 → 领宝箱），差异只在命令号与字段名。

    #   ★ 写操作默认 dry_run=True（task_config 里三个任务的默认值）
    # ==================================================================
    try:
        import task_feature as _TF2
        for _k in ("mk_arenateam", "mk_arenamany", "mk_elitematch"):
            _f = getattr(_TF2, _k, None)
            if callable(_f):
                tasks.append(_f())
    except Exception as _e:
        import sys as _s2
        print(f"（PVP 三玩法注册失败: {_e}）", file=_s2.stderr)

    out = {}
    for t in tasks:
        out[t.key] = t
    return out


# ============================================================
# 执行器
# ============================================================
class Runner:
    """按任务逐个执行，支持「只跑勾选的」与中断。"""

    def __init__(self, bot, log=print, on_status=None, params=None,
                 formation=None):
        self.bot = bot
        self.log = log
        self.on_status = on_status      # callable(key, TaskResult)
        self.stop_flag = False
        # ★ params：任务参数（来自 task_config / 设置对话框）
        #   formation：用户指定的「阵容方案编号」（0 = 用默认）
        import task_config as _TC
        self.params = params if isinstance(params, dict) else _TC.load_params()
        self.formation = formation
        self.ctx = {"log": log, "resources": None, "bag": None,
                    "params": self.params, "formation": self.formation}

    def p(self, key):
        """取某任务的参数（带默认值）。"""
        import task_config as _TC
        return _TC.get(key, self.params)

    # ---------- ★ 自动重连（长跑时防「假无回包」）----------
    def ensure_alive(self):
        """检查连接；断了就重连（原地替换 `bot.cli`）。

        ★ 为什么需要：连续跑几十个任务时，服务端会掐断 TCP
          （`ConnectionAbortedError`），之后所有命令都「无回包」——
          极易误判成「命令号错」。本项目已踩 3 次坑。

        ★★ 加强（真服测试抓到）：
            原来只查 `TF.transport_ok()`（= 错误列表是否为空）。
            但**连接在进服时就已断**的情况下错误列表是空的 ⇒
            误判「健康」⇒ 第一个任务就失败
            （实测：`刷新资源面板 失败 没拿到 10302`，
             然后连挂 4 个 `ConnectionAbortedError`）。

            ⇒ 加**真实探测**：socket 还在吗？发一个心跳有回包吗？

        返回 True 表示连接可用。
        """
        # ---- ① 错误列表 ----
        try:
            import task_feature as TF
            if not TF.transport_ok():
                return self._do_reconnect("检测到断线记录")
        except Exception:
            pass

        # ---- ② socket 还在吗（便宜检查）----
        cli = getattr(self.bot, "cli", None)
        sock = getattr(cli, "sock", None) if cli is not None else None
        if cli is None or sock is None:
            return self._do_reconnect("socket 已关闭")

        # ---- ③ ★ 只在「空闲够久」时才发心跳（优化）----
        #
        # ★ 为什么（性能 + 避免限速）：
        #   原来每个任务前都发心跳 ⇒ 29 个任务白花 15 秒，
        #   而且**连发太密会被服务端限速**（实测连发 10 次就被踢）。
        #
        #   用 `cli.last_rx`（最后收到包的时刻）判断：
        #     · 刚有数据（< 8s）⇒ 连接显然活着，**跳过心跳**
        #     · 空闲 ≥ 8s     ⇒ 才发心跳探测
        #   ⇒ 连续跑任务时（每个任务都有收发）根本不发心跳。
        try:
            import time as _t
            last_rx = getattr(cli, "last_rx", None)
            if last_rx and (_t.time() - last_rx) < 8.0:
                return True          # 刚收到过数据，连接肯定活着
        except Exception:
            pass
        # ---- ③ 发一个心跳（**只发一次**，不连发）----
        #
        # ★★ 修正（实测踩坑）：原来「没回包就再发一次，还没有就重连」
        #    会导致**假阳性**：
        #      连续探测 12 次，第 8 次心跳无回包 → 误判断线 → 白重连 16 秒。
        #      但连接其实一直活着 —— 服务端只是对**高频心跳**不回应
        #      （每 0.5s 发一次，连发 8 次）。
        #
        #    ⇒ 改成：
        #      · **只发 1 次**心跳（不连发，减少被限速的概率）
        #      · 没回包**不直接重连**，只当「可疑」——
        #        真正的断线会在任务执行时抛 OSError，
        #        那时错误列表非空，下一次 ensure_alive 就会重连。
        #      · 只有「发送时抛 OSError」（socket 真坏了）才立刻重连。
        try:
            import nvshen_bot as NB
            hb = getattr(NB, "HEARTBEAT_CMD", 1199)
            cli.send(hb, {})
            got = cli.pump(seconds=2.0)
            if getattr(cli, "sock", None) is None:
                return self._do_reconnect("心跳接收期间连接关闭")
            try:
                import task_feature as TF
                if not TF.transport_ok():
                    return self._do_reconnect("心跳接收期间检测到通信异常")
            except ImportError:
                pass
            if not got:
                # ★ 不重连，只记一笔（避免假阳性白等 16 秒）
                self.log("  [探测] 心跳无回包（暂不重连，交给任务判定）")
        except OSError as e:
            self.log(f"  [探测] 心跳 OSError: {e}")
            return self._do_reconnect("心跳发送异常（OSError）")
        except Exception as e:
            # 探测本身出错不算断线，保守放行
            self.log(f"  [探测] 心跳探测异常（放行）: "
                     f"{type(e).__name__}: {e}")
        return True

    def _do_reconnect(self, why=""):
        """执行重连（被 ensure_alive 调用）。"""
        stopped = lambda: self.stop_flag or self.ctx.get("stop", lambda: False)()
        if stopped():
            return False
        self.log(f"[重连] {why}，正在重连…")
        # 尝试重连
        try:
            ol = getattr(self.bot, "ol", None)
            role = getattr(self.bot, "role", None)
            if not (ol and role):
                return False
            try:
                self.bot.cli.close()
            except Exception:
                pass
            # ★★ 关键修正（实测踩坑）：
            #   `ol.connect(role)` **复用 `ol._pending_cli`**（那个已经断掉的
            #   旧 socket）⇒ 重连后拿到的还是**死连接**，后续任务继续抛
            #   `ConnectionAbortedError`。
            #
            #   实测：一次断线后**连挂 4 个任务**（每日签到/邮件/在线/活跃宝箱）。
            #
            #   ⇒ 必须**先重新走一遍登录**（`fetch_roles` 会建新连接并
            #     刷新 `_pending_cli`），再 `connect`。
            nb = None
            # ★★★ 重试退避（真服实测抓到）：
            #   SDK 登录**有限流**（实测间隔 <25s 会失败，日志
            #   「登录失败（限流）」）。
            #   原来只试 1 次 ⇒ 一撞上限流就放弃 ⇒ 整个马拉松中止
            #   （实测：跑到第 24 个任务断线，`[重连] 失败`，后面全挂）。
            #   ⇒ 改成**最多试 4 次，间隔递增**（2s / 6s / 12s / 20s）。
            _delays = [2.0, 6.0, 12.0, 20.0]
            for _try in range(len(_delays) + 1):
                if stopped():
                    return False
                try:
                    roles = ol.fetch_roles(role.get("srv_id") or "ns_471")
                    if roles:
                        want = role.get("rid")
                        pick = next((x for x in roles
                                     if x.get("rid") == want
                                     and x.get("srv_id") == role.get("srv_id")),
                                    None)
                        if pick is None:
                            self.log("[重连] 原角色不在返回列表中；未进入其它角色")
                            return False
                        nb = ol.connect(pick)
                    if nb and getattr(nb, "cli", None):
                        if _try:
                            self.log(f"[重连] 第 {_try + 1} 次成功")
                        break
                except Exception as e:
                    self.log(f"[重连] 第 {_try + 1} 次失败 "
                             f"{type(e).__name__}: {e}")
                if _try < len(_delays):
                    _d = _delays[_try]
                    self.log(f"[重连] {_d:.0f}s 后重试（SDK 有限流）")
                    try:
                        import time as _tt
                        for _ in range(int(_d * 10)):
                            if stopped():
                                return False
                            _tt.sleep(0.1)
                    except Exception:
                        pass
            if not nb or not getattr(nb, "cli", None):
                self.log("[重连] 失败")
                return False
            # ★ 原地替换 cli（任务里持有的是 bot，会跟着变）
            self.bot.cli = nb.cli
            if getattr(nb, "assets", None):
                self.bot.assets = nb.assets
            if getattr(nb, "role", None):
                self.bot.role = nb.role
            # 清掉断线记录，让后续判定基于新连接
            try:
                import task_feature as TF
                del TF._TRANSPORT_ERRORS[:]
                del TF._ENCODE_ERRORS[:]
            except Exception:
                pass
            self.log("[重连] 成功")
            return True
        except Exception as e:
            self.log(f"[重连] 异常 {type(e).__name__}: {e}")
            return False

    def run_task(self, task):
        self.log(f"[任务] {task.name} …")
        try:
            if self.stop_flag or self.ctx.get("stop", lambda: False)():
                r = TaskResult(False, 0, "已停止", skipped=True)
            elif not self.ensure_alive():
                r = TaskResult(False, 0, "连接不可用；未执行该任务")
            else:
                r = task.run(self.bot, self.ctx)
        except Exception as e:
            r = TaskResult(False, 0, f"异常 {type(e).__name__}: {e}")
        self.log(f"[任务] {task.name} -> {r.status_text}  {r.detail}")
        if self.on_status:
            try:
                self.on_status(task.key, r)
            except Exception:
                pass
        return r

    def run_all(self, tasks, keys=None):
        results = {}
        t0 = time.time()
        from task_registry import canonical_task_keys
        selected = None if keys is None else canonical_task_keys(keys)
        sel = [t for k, t in tasks.items() if (selected is None or k in selected)]
        for i, t in enumerate(sel, 1):
            if self.stop_flag:
                self.log("[中止] 用户停止")
                break
            self.log(f"--- ({i}/{len(sel)}) ---")
            results[t.key] = self.run_task(t)
        dt = time.time() - t0
        from task_registry import task_result_summary
        self.log(f"=== 全部结束：{len(results)} 个任务，"
                 f"{task_result_summary(results).replace(chr(10), '；')}，耗时 {dt:.1f}s ===")
        return results


if __name__ == "__main__":
    # 命令行自测：列出任务
    ts = build_tasks()
    print(f"共 {len(ts)} 个任务：")
    for k, t in ts.items():
        print(f"  [{t.category}] {k:14} {t.name:32} probe={t.probe} "
              f"team={'Y' if t.need_team else 'n'}")
