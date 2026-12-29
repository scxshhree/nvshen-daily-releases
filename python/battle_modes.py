#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""多玩法战斗：星命塔 / 演武場（PvE，无等级门），自动握手到结算。

用法：
    python battle_modes.py startower      # 星命塔：11322 {tower} -> 11323 结算
    python battle_modes.py practise       # 演武場：29101 {id,阵容} -> 29102 结果
    python battle_modes.py info           # 只看各玩法状态

握手（所有玩法共用）：
    20027/20020 -> 20001；20013 -> 20028；20002 -> 20019；20004 -> 20005
"""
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
from nvshen_bot import Codec, GameClient, resolve_gateway, HERE
from daily_runtime import BATTLE_ACKS as ACK


def _auto_login():
    """★ 延迟导入：`auto_login` 只服务**旧版模拟器路径**（驱动 SDK 界面抓 code）。

    纯脱机模式（GUI 的 offline_login3）完全不需要它，
    所以改成按需导入 —— 发行包里可以不带这个模块。
    """
    import importlib
    try:
        return importlib.import_module("auto_login")
    except Exception as e:
        raise RuntimeError(
            "本功能需要模拟器支持模块 auto_login（纯脱机模式不需要）"
        ) from e


QUIET = {20004, 20002, 20027, 13016, 10350, 11007, 1199}
# Explicit state reads used by this module and modes_new. Never infer safety
# from a command-number range: nearby commands can buy, claim, or challenge.
RETRYABLE_QUERIES = frozenset({
    10400, 11213, 11320, 13300, 20200, 20201, 20222,
    23900, 23902, 23903, 24220, 24900, 24952, 25000,
    25200, 25201, 26500, 28616, 29100,
    16601, 29200, 29201, 29211, 30116, 30400, 30401, 30416,
    29301, 29331, 29366, 29391, 29398,
})

# Original combat_type_data.lua/battle_const.lua and each initiating protocol.
BATTLE_REQUEST_TYPES = {
    13003: 3, 11322: 7, 20203: 2, 21308: 9,
    23901: 11, 25001: 25, 28801: 41, 29101: 43, 31001: 111,
}
PROGRESS_ONLY_COMMANDS = frozenset({23902, 25004, 25005})


class Bot:
    def __init__(self, codec, cfg, log=print):
        self.codec, self.cfg, self.log = codec, cfg, log
        self.cli = None
        self.settle = []
        self.cred = None

    def login(self, tries=3):
        host, port = resolve_gateway(self.cfg, self.cfg["srv_id"])
        last = None
        for i in range(tries):
            got = _auto_login().obtain_code()
            if not got:
                self.log(f"[!] 第{i+1}次取凭据失败，重试")
                continue
            self.cred = got
            tag = f"（缓存 {got.get('_age')}s）" if got.get("_cached") else "（UI 登录）"
            self.log(f"[凭据]{tag} account={got['account']} token={got['token']}")
            cfg = dict(self.cfg, account=got["account"], token=got["token"],
                       enter_srv_id=self.cfg["srv_id"])
            self.cli = GameClient(self.codec, host, port, log=lambda m: None)
            self.cli.connect()
            self.cli.login(cfg)
            self.cli.pump(seconds=8.0, until=lambda c: c == 1110)
            info = None
            for c, b in self.cli.frames:
                if c == 1110:
                    info = self.codec.decode(1110, b)
            if info and info.get("roles"):
                role = next((r for r in info["roles"] if r["srv_id"] == self.cfg["srv_id"]),
                            info["roles"][0])
                self.role = role
                self.log(f"[进服] {role['rid']}@{role['srv_id']} {role['name']} lev={role['lev']}")
                self.cli.enter(role["rid"], role["srv_id"])
                self.cli.start_heartbeat()
                return self
            last = info
            self.log(f"[!] 第{i+1}次进服被拒：{json.dumps(info, ensure_ascii=False)[:120]}")
            try:
                self.cli.close()
            except Exception:
                pass
        raise SystemExit(f"进服失败: {last}")

    def ask(self, cmd, vals=None, want=None, secs=6.0):
        """Retry verified state reads only; an unknown mutation stays unknown."""
        from task_feature import _SINGLE_REPLY_COMMANDS

        self.ensure_conn()
        wanted = {cmd} if want is None else set(want)
        values = {} if vals is None else vals

        def try_once():
            if isinstance(getattr(self.cli, "frames", None), list):
                self.cli.last_request = (cmd, len(self.cli.frames))
            self.cli.send(cmd, values)
            options = {"seconds": secs}
            if len(wanted) == 1 and next(iter(wanted)) in _SINGLE_REPLY_COMMANDS:
                options["until"] = lambda command: command in wanted
            return self.cli.pump(**options)

        for attempt in range(2):
            try:
                got = try_once()
            except OSError as error:
                self.log(f"[!] {cmd} 通信异常 {type(error).__name__}，结果未确认")
                got = []
            valid = [(command, data) for command, data in got
                     if command in wanted and isinstance(data, dict)
                     and not data.get("_dec_err") and not data.get("_trailing")]
            if valid:
                return got if want is None else valid
            if cmd not in RETRYABLE_QUERIES:
                self.log(f"[!] {cmd} 结果未知，未重发可能改变状态的请求")
                return []
            if attempt or not self.ensure_conn(force=True):
                break
            self.log(f"[重连] 仅重查只读协议 {cmd}，最多一次")
        return []

    def ensure_conn(self, force=False):
        """连接已断开时重连并重新进服。返回 True 表示做过重连。

        凭据策略：先复用会话内凭据；若进服被拒（如 code 已失效/被顶掉），
        自动强制刷新一次 UI code 再试。
        """
        try:
            if not force and self.cli.sock is not None:
                return False
        except Exception:
            pass
        if self.cli is not None:
            try:
                self.cli.close()
            except Exception:
                pass

        host, port = resolve_gateway(self.cfg, self.cfg["srv_id"])

        def try_login(got, tag):
            self.cli = GameClient(self.codec, host, port, log=lambda m: None)
            try:
                self.cli.connect()
                self.cli.login(dict(self.cfg, account=got["account"], token=got["token"],
                                    enter_srv_id=self.cfg["srv_id"]))
                self.cli.pump(seconds=8.0, until=lambda c: c == 1110)
            except Exception as e:
                self.log(f"[!] 重连({tag}) 异常 {e}")
                return None
            info = None
            for c, b in self.cli.frames:
                if c == 1110:
                    info = self.codec.decode(1110, b)
            if info and info.get("roles"):
                return info
            self.log(f"[!] 重连({tag}) 进服被拒: "
                     f"{json.dumps(info, ensure_ascii=False)[:90] if info else 'no 1110'}")
            return None

        # 1) 复用会话内凭据
        cred = getattr(self, "cred", None)
        info = None
        if cred:
            self.log(f"[重连] 复用会话凭据 token={cred['token']}")
            info = try_login(cred, "复用")
        # 2) 失败则强制刷新 UI code
        if not info:
            self.log("[重连] 强制刷新凭据（跳过缓存）")
            cred = _auto_login().obtain_code(force=True)
            if not cred:
                self.log("[!] 重连取凭据失败")
                return False
            self.cred = cred
            info = try_login(cred, "刷新")
        if not info:
            return False

        role = next((r for r in info["roles"] if r["srv_id"] == self.cfg["srv_id"]),
                    info["roles"][0])
        self.role = role
        self.cli.enter(role["rid"], role["srv_id"])
        self.cli.start_heartbeat()
        self.log(f"[重连] {role['rid']}@{role['srv_id']} {role['name']}")
        return True

    def formation(self, ftype=1):
        got = self.ask(11213, {"type_list": [{"type": ftype}]}, want={11213}, secs=6.0)
        if not got:
            return None
        for it in got[0][1].get("info", []):
            if it.get("type") == ftype:
                return it
        return None

    def fight(self, settle_cmds, deadline=180.0, tag="fight", *,
              after=None, combat_type=None, stop=None, idle_timeout=20, battle_speed=None,
              max_actions=None, replay=False, resume_action=None, skip_world_boss=False):
        """Consume fresh playback once, optionally using the holiday boss's native skip."""
        self.last_fight_wait_reason = "unconfirmed"
        self.last_fight_ack = None
        cli = self.cli
        if not isinstance(getattr(cli, "frames", None), list):
            self.log("  缺少可关联的战斗帧历史，结算未确认")
            return None
        request, start = getattr(cli, "last_request", (None, len(cli.frames)))
        if after is not None:
            if type(after) is not int or not 0 <= after <= len(cli.frames):
                raise ValueError("Invalid battle frame cursor")
            start = after
        expected = combat_type if combat_type is not None else BATTLE_REQUEST_TYPES.get(request)
        index = max(start, getattr(cli, "_legacy_battle_cursor", 0))
        settles = set(settle_cmds) - PROGRESS_ONLY_COMMANDS
        if (type(replay) is not bool or (replay and (
                type(combat_type) is not int or not 0 < combat_type < 1000 or settles != {20006}))):
            raise ValueError("Historical replay requires an explicit base type and team-result command")
        settlement_type = expected + 1000 if replay else expected
        if battle_speed is not None and (type(battle_speed) is not int or not 1 <= battle_speed <= 3):
            raise ValueError("Invalid unlocked battle speed")
        if max_actions is not None and (type(max_actions) is not int or not 1 <= max_actions <= 30):
            raise ValueError("Invalid battle round limit")
        if type(skip_world_boss) is not bool or skip_world_boss and (
                replay or after is None or expected != 41 or settles != {28802}):
            raise ValueError("Skip requires a fresh holiday-boss playback window")
        if resume_action is not None and (
                type(resume_action) is not int or max_actions is None
                or not 1 <= resume_action <= max_actions
                or type(expected) is not int or expected != 28 or replay
                or settles != {20006, 25611} or after is None):
            raise ValueError("Only an owned cross-arena skill-round wait may continue")
        relevant = set(ACK) | settles | {10957, 20001, 20028}
        if skip_world_boss:
            relevant.add(20062)
        initialized = skip_sent = skip_waiting = False
        if battle_speed is not None:
            relevant.add(20022)
        speed_sent = resume_action is not None
        last_action = resume_action or 0
        pending_ready = set()
        current_type = expected or 0
        last_progress = time.monotonic()
        end = last_progress + max(0, deadline)
        stopped = stop or (lambda: False)
        while time.monotonic() < end:
            if stopped():
                self.last_fight_wait_reason = "stopped"
                self.log("  已停止等待；未发送退出、跳过或重复挑战")
                return None
            for command, body in cli.frames[index:]:
                if stopped():
                    self.last_fight_wait_reason = "stopped"
                    return None
                index += 1
                cli._legacy_battle_cursor = index
                if command not in relevant and command != request:
                    continue
                data = body if isinstance(body, dict) else cli.codec.decode(command, body)
                if (not isinstance(data, dict) or data.get("_dec_err") or data.get("_trailing")):
                    self.log(f"  战斗协议 {command} 数据无效，结算未确认")
                    return None
                if command == request and command in BATTLE_REQUEST_TYPES:
                    verdict = {11322: "result", 28801: "flag", 29101: "flag"}.get(command, "code")
                    if type(data.get(verdict)) is not int or data[verdict] != 1:
                        self.log("  挑战应答未确认，未重发或切换挑战")
                        return None
                    continue
                if command in (20001, 20028):
                    if command in pending_ready:
                        pending_ready.remove(command)
                        if type(data.get("code")) is not int or data["code"] != 1:
                            self.log("  战斗准备应答未确认，未重发")
                            return None
                    continue
                if command == 20022 and battle_speed is not None:
                    self.log("  战斗倍速已确认" if type(data.get("code")) is int and data["code"] == 1
                             else "  战斗倍速未获确认，继续原速且不重发")
                    continue
                if command == 20062 and skip_world_boss:
                    if not skip_waiting:
                        continue
                    skip_waiting = False
                    if type(data.get("code")) is not int or data["code"] not in (0, 1):
                        return None
                    if data["code"] == 0:
                        cli.send(ACK[20002], {})
                    last_progress = time.monotonic()
                    continue
                if command == 10957:
                    cli.send(10958, {"combat_msg": f"[fight_type:{current_type}]"})
                    continue
                received_type = data.get("combat_type")
                if expected is not None:
                    if command in ACK or command in (20006, 13016, 31005):
                        required_type = settlement_type if command == 20006 else expected
                        if received_type != required_type:
                            continue
                elif type(received_type) is int and received_type > 0:
                    expected = current_type = received_type
                    settlement_type = expected
                if command in ACK:
                    if command in (20027, 20020, 20013):
                        initialized = True
                        speed_sent = False
                        last_action = 0
                    if command == 20002 and max_actions is not None:
                        action = data.get("action_count")
                        # Server emits the next-round marker before settling a
                        # round-limit draw; it must not carry another skill round.
                        if type(action) is not int or not last_action < action <= max_actions + 1:
                            self.log("  战斗回合计数超限或重复，未继续确认")
                            return None
                        last_action = action
                    if command == 20004 and max_actions is not None:
                        action = data.get("action_count")
                        if type(action) is not int or not 1 <= action == last_action <= max_actions:
                            self.log("  战斗技能回合与当前计数不匹配，未继续确认")
                            return None
                    if command == 20002 and battle_speed is not None and not speed_sent:
                        speed_sent = True
                        cli.send(20022, {"speed": battle_speed})
                    if (skip_world_boss and command == 20002 and initialized
                            and not pending_ready and not skip_sent):
                        skip_sent = skip_waiting = True
                        cli.send(20062, {})
                        last_progress = time.monotonic()
                        continue
                    cli.send(ACK[command], {})
                    self.last_fight_ack = (ACK[command], data.get("action_count"))
                    if command in (20027, 20020, 20013):
                        pending_ready.add(ACK[command])
                    last_progress = time.monotonic()
                elif command in settles:
                    verdict = {20006: "result", 13016: "result", 11323: "result",
                               29102: "flag", 20210: "result", 21309: "all_dps",
                               31005: "result"}.get(command)
                    if verdict is not None and (type(data.get(verdict)) is not int
                                                 or data[verdict] < 0):
                        self.log("  结算缺少有效结果，未确认完成")
                        return None
                    self.settle.append((command, data))
                    self.last_fight_wait_reason = "settled"
                    self.log(f"  已收到匹配的结算协议 {command}（{tag}）")
                    return data
            if getattr(cli, "sock", None) is None:
                break
            remaining = min(end - time.monotonic(),
                            idle_timeout - (time.monotonic() - last_progress))
            if remaining <= 0:
                break
            cli.pump(seconds=min(0.5, remaining),
                     until=lambda command: command in relevant)
        self.last_fight_wait_reason = (
            "transport" if getattr(cli, "sock", None) is None or getattr(cli, "_transport_err", None)
            else "deadline" if time.monotonic() >= end else "idle_timeout")
        self.log("  未确认战斗结算；未重发、跳过或退出")
        return None

    def close(self):
        self.cli.close()


def cmd_info(bot):
    bot.log("=== 星命塔 11320 ===")
    for c, d in bot.ask(11320, want={11320}):
        bot.log(f"  {json.dumps(d, ensure_ascii=False)[:300]}")
    bot.log("=== 演武場 29100 ===")
    for c, d in bot.ask(29100, want={29100}):
        bot.log(f"  flag={d.get('flag')} id={d.get('id')} time={d.get('time')} "
                f"last_buy={d.get('last_buy_time')} rank_n={len(d.get('practise_role_rank') or [])}")
    bot.log("=== 竞赛场 20201 ===")
    for c, d in bot.ask(20201, want={20201}):
        fl = d.get("f_list") or []
        bot.log(f"  对手 {len(fl)} 个: " + ", ".join(
            f"{x.get('name')}(rid={x.get('rid')},lev={x.get('lev')},pw={x.get('power')})"
            for x in fl[:4]))
    bot.log("=== 阵容 11213(type=1) ===")
    f = bot.formation(1)
    if f:
        bot.log(f"  formation_type={f.get('formation_type')} hallows_id={f.get('hallows_id')} "
                f"pos={[(x['pos'], x['id']) for x in f.get('pos_info', [])]}")


def cmd_startower(bot):
    info = None
    for c, d in bot.ask(11320, want={11320}):
        info = d
    if not info:
        bot.log("拿不到星命塔信息")
        return
    bot.log(f"[星命塔] max_tower={info.get('max_tower')} count={info.get('count')} "
            f"buy_count={info.get('buy_count')} award={len(info.get('award_list') or [])}")
    # 先领可用通关奖励
    for a in (info.get("award_list") or []):
        if a.get("status") == 1:
            bot.log(f"  领通关奖励 11328 id={a['id']}")
            for c, d in bot.ask(11328, {"id": a["id"]}, want={11328}):
                bot.log(f"    -> {json.dumps(d, ensure_ascii=False)[:160]}")

    target = int(info.get("max_tower") or 0) + 1
    bot.log(f"[星命塔] 挑战 11322 tower={target}")
    for c, d in bot.ask(11322, {"tower": target}, want={11322}, secs=5.0):
        bot.log(f"  11322 -> {json.dumps(d, ensure_ascii=False)[:200]}")
        if d.get("result") != 1:
            bot.log("  挑战未被接受，停止")
            return
    bot.fight({11323}, deadline=180.0, tag="startower")


def cmd_practise(bot, ctx=None):
    """Share the registered event-tower flow, including saved disabled settings."""
    import task_config
    import task_feature
    if ctx is None:
        ctx = {"params": task_config.load_params(), "log": bot.log}
    result = task_feature.mk_practise().run(bot, ctx)
    bot.log(f"  試煉之塔：{result.status_text}，{result.detail}")
    return result


def cmd_arena(bot):
    """竞技场：20201 对手列表 -> 20203 {rid,srv_id,is_auto} 开打 -> 20006/结算。"""
    history = None
    for command, data in bot.ask(20208, {}, want={20208}):
        if command == 20208:
            history = data
    if (not isinstance(history, dict) or history.get("_dec_err") or history.get("_trailing")
            or type(history.get("had_combat_num")) is not int or history["had_combat_num"] < 0):
        bot.log("  本赛季已挑战次数未确认，未发起挑战")
        return 0
    auto = int(history["had_combat_num"] >= 1)
    fl = []
    for c, d in bot.ask(20201, want={20201}):
        fl = d.get("f_list") or []
    if not fl:
        bot.log("没有可挑战的对手")
        return
    for x in fl[:4]:
        bot.log(f"[竞技场] 候选 idx={x.get('idx')} {x.get('name')} rid={x.get('rid')} "
                f"srv={x.get('srv_id')} lev={x.get('lev')} power={x.get('power')}")
    # 选战力最低的（正常玩家的常规做法）
    tgt = min(fl, key=lambda x: x.get("power") or 0)
    bot.log(f"[竞技场] 选目标 {tgt.get('name')} rid={tgt.get('rid')} power={tgt.get('power')}")
    accepted = None
    for command, data in bot.ask(20203, {"rid": tgt["rid"], "srv_id": tgt["srv_id"],
                                        "is_auto": auto}, want={20203}, secs=6):
        if command == 20203:
            accepted = data
    if (not isinstance(accepted, dict) or accepted.get("_dec_err") or accepted.get("_trailing")
            or type(accepted.get("code")) is not int or accepted["code"] != 1):
        bot.log("  挑战应答未确认，未重发或切换模式")
        return 0
    result = bot.fight({20210, 20006}, deadline=90.0, tag="arena", combat_type=2)
    if not isinstance(result, dict) or type(result.get("result")) is not int:
        bot.log("  竞技场结算未确认，未重复挑战")
        return 0
    # 结算没推过来的话，主动查竞技场主数据/日志
    for probe, want in ((20200, {20200}), (20222, {20222}), (20201, {20201})):
        for c, d in bot.ask(probe, want=want, secs=5.0):
            bot.log(f"  补查 {probe} -> {json.dumps(d, ensure_ascii=False)[:240]}")
    # ★★ 复查活跃任务 90005 进度（如实报「有没有推进」）
    try:
        for c, d in bot.ask(10400, want={10400}, secs=6.0):
            for q in (d.get("quest_list") or []):
                if q.get("id") == 90005:
                    pr = (q.get("progress") or [{}])[0]
                    bot.log(f"  ⇒ 90005 競技場 进度 "
                            f"{pr.get('value')}/{pr.get('target_val')} "
                            f"finish={q.get('finish')}")
    except Exception as e:
        bot.log(f"  复查进度失败 {type(e).__name__}: {e}")
    return int(result["result"] == 1)


def cmd_sweep(bot, ctx=None):
    import story_sweep_runtime
    import task_config
    import task_feature
    if ctx is None:
        ctx = {"params": task_config.load_params(), "log": bot.log}
    log = ctx.get("log", getattr(bot, "log", lambda _: None))
    return story_sweep_runtime.run_sweep(task_feature.make_r(bot, log),
        (ctx.get("params") or {}).get("sweep"), log, ctx.get("stop"))


def _legacy_cmd_sweep(bot):
    """星命塔扫荡（11324）：按已通关层数直接结算奖励。"""
    info = None
    for c, d in bot.ask(11320, want={11320}):
        info = d
    if not info:
        bot.log("拿不到星命塔信息")
        return
    bot.log(f"[星命塔] max_tower={info.get('max_tower')} count={info.get('count')}")
    t = int(info.get("max_tower") or 0)
    bot.log(f"[扫荡] 11324 tower={t}")
    for c, d in bot.ask(11324, {"tower": t}, want={11324}, secs=8.0):
        bot.log(f"  11324 -> {json.dumps(d, ensure_ascii=False)[:220]}")
    # 扫荡后一般会推 11323 结算
    for c, d in bot.cli.pump(seconds=6.0):
        if c == 11323:
            bot.log(f"  ★ 扫荡结算 11323: {json.dumps(d, ensure_ascii=False)[:260]}")


def cmd_endless(bot, ctx=None):
    """Use the registered trial flow and its configured cancellation/resource rules."""
    if "--all-types" in sys.argv:
        raise ValueError("無盡試煉不支持轮试其它类型；请使用服务端当前类型")
    import task_config
    import task_runner

    if ctx is None:
        ctx = {"params": task_config.load_params(), "log": bot.log}
    result = task_runner.build_tasks()["endless2"].run(bot, ctx)
    bot.log(f"  無盡試煉：{result.status_text}，{result.detail}")
    return result


def cmd_trial(bot, ctx=None):
    """Use the registered saved-settings path; never silently enable a fight."""
    import task_config
    import task_runner
    if ctx is None:
        ctx = {"params": task_config.load_params(), "log": bot.log}
    result = task_runner.build_tasks()["trial"].run(bot, ctx)
    bot.log(f"  試煉之境：{result.status_text}，{result.detail}")
    return result


def main():
    mode = sys.argv[1] if len(sys.argv) > 1 else "info"
    codec = Codec(json.load(open(os.path.join(HERE, "protos.json"), encoding="utf-8")))
    cfg = json.load(open(os.path.join(HERE, "config.json"), encoding="utf-8"))
    bot = Bot(codec, cfg)
    try:
        bot.login()
        if mode == "info":
            cmd_info(bot)
        elif mode == "startower":
            cmd_startower(bot)
        elif mode == "practise":
            cmd_practise(bot)
        elif mode == "arena":
            cmd_arena(bot)
        elif mode == "sweep":
            cmd_sweep(bot)
        elif mode == "endless":
            cmd_endless(bot)
        elif mode == "trial":
            cmd_trial(bot)
        else:
            print("用法: python battle_modes.py [info|startower|sweep|arena|practise|endless|trial]")
    finally:
        bot.close()


if __name__ == "__main__":
    main()
