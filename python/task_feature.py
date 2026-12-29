#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 通用「功能任务」工厂 —— 用声明式规格快速接入新玩法。

## 为什么

新增一个玩法任务（Boss秘境 / 派遣 / 挂机…）要写：
  查状态 → 判断可做 → 逐项执行 → 统计结果

每个都手写一遍 `def run(bot, ctx)` 太啰嗦。本模块把它抽象成**声明式链**：

```python
SPEC = {
    "key": "bossrealm",
    "name": "Boss秘境",
    "category": "活动",
    "desc": "13000 查 → 13001 挑战 → 13002 结算",
    # 步骤链
    "steps": [
        {"cmd": 13000, "label": "查列表", "save": "info"},
        {"cmd": 13001, "label": "挑战",
         "vals": lambda ctx: {"dun_id": pick(ctx["info"])},
         "repeat": lambda ctx: ctx["times"]},
    ],
}
```

## 支持的步骤字段

| 字段 | 说明 |
|---|---|
| `cmd` | 命令号 |
| `vals` | dict 或 `lambda ctx: dict`（动态参数） |
| `label` | 日志显示名 |
| `save` | 把回包存进 ctx（供后续步骤用） |
| `repeat` | int 或 `lambda ctx: int`（重复次数） |
| `until` | `lambda reply, ctx: bool`（提前停止条件） |
| `skip_if` | `lambda ctx: bool`（跳过本步） |
| `need_code1` | True 时只有 code==1 才算成功 |

## 用法

```python
from task_feature import mk_feature, register_specs
tasks.append(mk_feature(SPEC))
```

    python task_feature.py --demo     # 看一个示例规格跑起来什么样
"""
from task_registry import _LiveCli   # ★ 动态 cli 代理（重连安全）
import os
import re
import sys
import time
import threading
from collections.abc import MutableSequence

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass

from task_registry import Task, TaskResult  # noqa: E402


# ======================================================================
# 家园·套装奖励档位表
# ======================================================================
# ★ 来源：`src_lua/config/home_data.lua`  →  `Config.HomeData.data_suit_award`
#   5 套 × 4 档，结构 `{id, set_id, num, reward}`；num = 需要集齐的件数。
#   抄成静态表是为了**离线也能判定可领档位**，不必解析 51KB 的 lua。
#
# ```lua
#   [1] = { [101]={id=101,set_id=1,num=3,reward={{3,100}}},
#           [102]={id=102,set_id=1,num=6,...},
#           [103]={id=103,set_id=1,num=10,...},
#           [104]={id=104,set_id=1,num=16,...} },   -- 2..5 套同构，id 前缀换
# ```
SUIT_AWARD_CFG = {
    1: [{"id": 101, "num": 3}, {"id": 102, "num": 6},
        {"id": 103, "num": 10}, {"id": 104, "num": 16}],
    2: [{"id": 201, "num": 3}, {"id": 202, "num": 6},
        {"id": 203, "num": 10}, {"id": 204, "num": 16}],
    3: [{"id": 301, "num": 3}, {"id": 302, "num": 6},
        {"id": 303, "num": 10}, {"id": 304, "num": 16}],
    4: [{"id": 401, "num": 3}, {"id": 402, "num": 6},
        {"id": 403, "num": 10}, {"id": 404, "num": 16}],
    5: [{"id": 501, "num": 3}, {"id": 502, "num": 6},
        {"id": 503, "num": 10}, {"id": 504, "num": 16}],
}

# 家园·26001 回包里的舒适度→家园币产出档位（`home_data.lua home_value_rule`）
#   舒适度 200→16/时，400→20，600→24，800→28，1000→32 … 上限 5000。
HOME_COIN_LEVELS = [
    (200, 16), (400, 20), (600, 24), (800, 28), (1000, 32),
    (1200, 36), (1400, 40), (1600, 44), (1800, 48), (2000, 52),
    (2300, 56), (2600, 60), (2900, 64), (3200, 68), (3500, 72),
    (3800, 76), (4100, 80), (4400, 84), (4700, 88), (5000, 92),
]


def home_coin_rate(soft):
    """按舒适度算家园币每小时产出（超 5000 按上限算）。"""
    try:
        soft = int(soft or 0)
    except (TypeError, ValueError):
        return 0
    rate = 0
    for need, val in HOME_COIN_LEVELS:
        if soft >= need:
            rate = val
    return rate


# ======================================================================
# 公会战(guildwar) 枚举 —— `guildwar_const.lua`
# ======================================================================
GUILDWAR_STATUS = {
    1: "未開啟", 2: "匹配中", 3: "匹配結果展示中", 4: "開戰中", 5: "結算中",
}
GUILDWAR_POS_STATUS = {0: "正常", 1: "正在被攻擊", 2: "已淪陷"}
GUILDWAR_RESULT = {0: "戰鬥中", 1: "失敗", 2: "勝利", 3: "平局"}



def _verdict(reply):
    """回包判据（与 task_runner 一致）。"""
    if not reply:
        return "无回包"
    if not isinstance(reply, dict) or reply.get("_dec_err"):
        return "回包无效"
    code = reply.get("code")
    if code == 1:
        return "OK"
    if code == 0:
        return reply.get("msg") or "失败"
    if code is None:
        # 没有 code 字段（如 10302 推送）—— 有内容就算 OK
        return "OK" if reply else "空"
    return f"code={code}"


def _resolve(v, ctx):
    """dict / lambda / 标量 统一取值。"""
    if callable(v):
        return v(ctx)
    return v


# These operations have one typed reply. Battle/multi-reply operations retain
# the existing collection window; unrelated pushes never terminate a request.
_SINGLE_REPLY_COMMANDS = frozenset({
    10315, 11061, 13314, 20201, 24309, 25601, 31500,
    10400, 10406, 10500, 10501, 10502, 10503, 10800, 10802, 10924, 10926, 10927, 10945, 10980,
    11024, 11079, 11080, 13000, 13005,
    11320, 11321, 11324, 13004, 13006, 13017, 13018, 13030, 13032,
    13300, 13311, 13317, 13334, 13401, 13402, 13403, 13405, 13407, 13518, 13523, 13524, 13574,
    13604, 13606, 13607, 13608, 14100, 14101, 16400, 16402, 16637, 16638, 16640,
    16601, 16602, 16603, 16604, 16605,
    16660, 16661, 16670, 16680, 16705, 16706, 20300, 20301, 21008, 21009,
    21100, 21101, 23200, 23201, 23606, 23607, 26900, 27000, 27800, 30801,
    24900, 24901, 24905, 24920, 24930, 24931, 24952,
    21317, 23802, 23804, 23805, 23806, 24810, 24812,
    24700, 24701, 24702,
    24120, 24122, 24128, 24130,
    25000, 25001, 25002, 25003, 25219,
    26001, 26003, 26004, 26009, 26013, 26014, 26016, 26019, 26020,
    26800, 26801, 26804, 26805, 26810, 13519,
    27220, 27221, 27223, 27224, 27240, 27243, 27251, 27255,
    29000, 29025, 29026, 29031,
    20600, 20602, 20604, 20605, 20608, 20610, 20634, 20635,
    27600, 27601, 27602,
    28600, 28601, 28602, 28603, 28604, 28605, 28611, 28612, 28613,
    28616, 28617, 28620, 28625,
    28700, 28702, 28703, 28704, 28706,
    28800, 28801, 28803,
    29200, 29201, 29202, 29203, 29204, 29211, 29212,
    29301, 29302, 29303, 29331, 29333, 29352, 29366, 29368, 29391, 29392, 29398, 29399,
    29620, 29701, 29702,
    30116, 30117,
    30400, 30401, 30402, 30416, 30417,
    31600, 31604, 31607, 31626,
})


def _ask(cli, cmd, vals=None, secs=8.0, quiet=0.6):
    """发包并收目标回包（复用 R 的语义，但不依赖 get_100）。

    ★★ 2026-10-12 重要修复：区分「服务端没回包」与「传输层断线」★★

    「无回包」有四张脸，**不能混为一谈**（这是本项目第三次踩这个坑）：
      ① 服务端真不响应              → 正常，返回 None
      ② protos.json 字段表错        → `decode` 已改为返回 `_dec_err`（不吞）
      ③ **TCP 断线**（同账号并发登录互踢）→ 原来也被吞成 None ★本次修复
      ④ 参数结构写错                → 本地编码就抛，调用方能看到

    修复方式：断线时在 `cli` 上打标记 `_transport_err`，
    并把异常类型记进 `_last_transport_error`，让调用方能区分。
    **不改变返回值契约**（仍然返回 None），所以不会破坏现有调用方。
    """
    del _LAST_FRAMES[:]
    if getattr(cli, "_transport_err", None):
        _TRANSPORT_ERRORS.append((cmd, "PreviouslyDisconnected"))
        return None
    bag_query = cmd in (10500, 10501, 10502, 10503)
    bag_socket = getattr(cli, "sock", None)
    if bag_query:
        quiet = .2 if quiet > 0 else 0
        if getattr(cli, "_bag_query_incomplete", False):
            raise ValueError("上一份背包回包未收完整，请重新连接后刷新")
    try:
        cli.send(cmd, vals or {})
    except (ConnectionError, ConnectionAbortedError, ConnectionResetError,
            BrokenPipeError, OSError) as e:
        if isinstance(e, PermissionError) and e.errno is None:
            raise
        # ★ 传输层异常：这是断线，不是「服务端没回包」
        try:
            if not getattr(cli, "_transport_err", None):
                cli._transport_err = f"{type(e).__name__}: {str(e)[:80]}"
                cli._transport_err_cmd = cmd
        except Exception:
            pass
        _TRANSPORT_ERRORS.append((cmd, type(e).__name__))
        return None
    except KeyError as e:
        # ★★ 编码失败：命令不在 `Proto.send` 表里 → **本地就发不出去**
        #   （probe_p1 agent 发现的记账漏洞）
        #   原实现 `except Exception: return None` 会把它伪装成
        #   「服务端不响应」，导致把「协议表缺条目」当成「服务端下线」。
        try:
            cli._encode_err = f"KeyError: {str(e)[:80]}"
            cli._encode_err_cmd = cmd
        except Exception:
            pass
        _ENCODE_ERRORS.append((cmd, "KeyError"))
        return None
    except Exception as e:
        # 其它编码/参数类错误：也记下来，别静默吞
        try:
            cli._encode_err = f"{type(e).__name__}: {str(e)[:80]}"
            cli._encode_err_cmd = cmd
        except Exception:
            pass
        _ENCODE_ERRORS.append((cmd, type(e).__name__))
        return None
    t0 = time.time()
    last = None
    hit = None
    while time.time() - t0 < secs:
        step = 0.25 if last is None else min(0.25, quiet)
        try:
            options = {"seconds": step, "quiet_break": quiet}
            if cmd in _SINGLE_REPLY_COMMANDS and not bag_query:
                options["until"] = lambda received: received == cmd
            for c, d in cli.pump(**options):
                _LAST_FRAMES.append((c, d))   # ★ 记下**全部**帧
                if c == cmd:
                    hit = d
                    last = time.time()
                elif bag_query and c == {10500: 10504, 10501: 10505}.get(cmd):
                    last = time.time()
        except (ConnectionError, ConnectionAbortedError,
                ConnectionResetError, BrokenPipeError, OSError) as e:
            if isinstance(e, PermissionError) and e.errno is None:
                raise
            # ★ 收包阶段断线，同样标记
            try:
                if not getattr(cli, "_transport_err", None):
                    cli._transport_err = f"{type(e).__name__}: {str(e)[:80]}"
                    cli._transport_err_cmd = cmd
            except Exception:
                pass
            _TRANSPORT_ERRORS.append((cmd, type(e).__name__))
            hit = None
            break
        # Local receive/decode failures must reach the worker as failures, not
        # masquerade as network silence or a partly yielded successful reply.
        if getattr(cli, "_transport_err", None):
            hit = None
            break
        if hit is not None and cmd in _SINGLE_REPLY_COMMANDS and not bag_query:
            break
        # A multipart roster may be followed by an incomplete TCP frame.
        # Packet silence does not mean completion while those bytes remain.
        pending_roster_bytes = (cmd in (11000, 11025) or bag_query) and bool(getattr(cli, "rx", b""))
        if last is not None and time.time() - last >= quiet and not pending_roster_bytes:
            break
    if bag_query:
        from query_runtime import merge_bag_reply
        if getattr(cli, "sock", None) is not bag_socket or getattr(cli, "_transport_err", None):
            raise RuntimeError("背包查询连接变化或传输异常，未返回部分数据")
        if getattr(cli, "rx", b""):
            cli._bag_query_incomplete = True
            raise ValueError("背包回包尚未收完整，请重新连接后刷新")
        return merge_bag_reply(cmd, list(_LAST_FRAMES))
    return hit


# ★ 本次运行里发生过的传输层异常（脚本可据此判断「无回包」是否可信）
class _ThreadLocalList(MutableSequence):
    """Keep the legacy list API while isolating each account worker's diagnostics."""

    def __init__(self):
        self._local = threading.local()

    def _items(self):
        if not hasattr(self._local, "items"):
            self._local.items = []
        return self._local.items

    def __len__(self):
        return len(self._items())

    def __getitem__(self, key):
        return self._items()[key]

    def __setitem__(self, key, value):
        self._items()[key] = value

    def __delitem__(self, key):
        del self._items()[key]

    def insert(self, index, value):
        self._items().insert(index, value)


_TRANSPORT_ERRORS = _ThreadLocalList()

# ★★ 本次运行里发生过的**编码失败**（命令不在 Proto.send 表里 → 本地发不出）★★
# 背景（probe_p1 agent 发现的记账漏洞）：
#   原 `_ask` 的 `except Exception: return None` 会把 `codec.body()` 的
#   `KeyError` 吞掉，把「客户端发不出」伪装成「服务端不响应」。
#   `probe_p1` 实测有 6 条命令属于此类（21307/23807/23808/23809/24102/22205）。
_ENCODE_ERRORS = _ThreadLocalList()

# ★★ 最近一次 `_ask` 收到的**全部帧**（不只是目标命令）★★
# 背景（probe_p0a agent 实测的坑）：
#   `_ask` 内部只保留目标命令，会把开战后推送的 20002/20004 丢掉。
#   而服务端**要等客户端回 20005 应答**才继续 → 结算永远不来。
#   这里把全部帧缓存下来，让调用方能自己处理战斗帧。
_LAST_FRAMES = _ThreadLocalList()


def last_frames():
    """最近一次 `_ask` 收到的全部帧 `[(cmd, dict), ...]`。

    ★ 用途：开战型命令（13031/27601/11322…）会推 20002/20004 战斗帧，
      需要边收边回 20005。用这个拿到帧后自己应答。

        d = r.send(13031, {"id": 109})
        for c, body in TF.last_frames():
            if c in (20002, 20004):
                r.send(20005, {}, sign=False)   # 应答，让服务端继续
    """
    return list(_LAST_FRAMES)


def clear_frames():
    del _LAST_FRAMES[:]


def ask_battle(cli, cmd, vals=None, secs=20.0, ack=(20005, 20001),
               settle=(20006,)):
    """★ 开战型命令专用：边收边回 ACK，直到结算帧。

    背景（probe_p0a agent 实测）：
        `R.send` / `_ask` 的 `pump()` 只保留目标命令，
        会把战斗帧 20002/20004 吃掉 ⇒ 服务端等不到 20005 ⇒ 永不结算。

    本函数自己跑循环：收到 `ack` 里的命令就立刻回一帧空包，
    直到收到 `settle` 里的命令或超时。

    返回 `(target_reply, all_frames)`。
    """
    target = None
    frames = []
    try:
        cli.send(cmd, vals or {})
    except Exception:
        return None, frames
    t0 = time.time()
    while time.time() - t0 < secs:
        try:
            for c, d in cli.pump(seconds=0.5):
                frames.append((c, d))
                if c == cmd:
                    target = d
                if c in ack:
                    try:
                        cli.send(c, {}, sign=False)
                    except Exception:
                        pass
                if c in settle:
                    return target, frames
        except Exception:
            break
    return target, frames


def transport_errors():
    """返回本次运行里发生过的传输层异常 [(cmd, 异常名), ...]。

    ★ 如果这个列表非空，说明有「无回包」其实是**断线**造成的，
      结论不可信 —— 应换账号/重连后重测。
    """
    return list(_TRANSPORT_ERRORS)


def transport_ok():
    """本次运行是否全程连接健康（没有断线）。"""
    return not _TRANSPORT_ERRORS


def encode_errors():
    """返回本次运行里的**编码失败** `[(cmd, 异常名), ...]`。

    ★ 如果这个列表非空，说明有「无回包」其实是**本地就发不出去**
      （命令不在 `Proto.send` 表里）—— 不是服务端下线。
      这类命令要么手工编码，要么标为「已退役」。
    """
    return list(_ENCODE_ERRORS)


def encode_ok():
    """本次运行是否没有编码失败。"""
    return not _ENCODE_ERRORS


def verdict_of(cmd, reply):
    """★ 统一判定一条命令的结果（把四张脸分开）。

    返回 `'ok'` / `'no_reply'` / `'disconnected'` / `'encode_fail'` /
    `'decode_fail'`。

    用法：
        d = r.send(cmd, vals)
        v = TF.verdict_of(cmd, d)
        if v == 'no_reply' and not TF.transport_ok():
            ...   # 结论不可信
    """
    if reply:
        if isinstance(reply, dict) and reply.get("_dec_err"):
            return "decode_fail"
        return "ok"
    if any(c == cmd for c, _ in _TRANSPORT_ERRORS):
        return "disconnected"
    if any(c == cmd for c, _ in _ENCODE_ERRORS):
        return "encode_fail"
    return "no_reply"


def run_spec(bot, ctx, spec):
    """按规格执行一个功能任务。"""
    cli = _LiveCli(bot)      # ★ 动态代理（重连安全）
    log = ctx.get("log", print)
    ps = (ctx.get("params") or {}).get(spec["key"]) or {}

    # 把参数摊进 ctx，方便 lambda 直接读
    ctx = dict(ctx)
    ctx["ps"] = ps
    ctx["times"] = int(ps.get("times", spec.get("times", 1)) or 1)

    actions = []
    ok_n = skip_n = fail_n = 0
    stopped = ctx.get("stop") or (lambda: False)

    for st in spec.get("steps", []):
        if stopped():
            return TaskResult(False, ok_n, "已停止；未执行剩余步骤", actions)
        cmd = st["cmd"]
        label = st.get("label") or str(cmd)

        # 跳过条件
        if st.get("skip_if"):
            try:
                if st["skip_if"](ctx):
                    log(f"    {label} 跳过")
                    skip_n += 1
                    continue
            except Exception as error:
                return TaskResult(False, ok_n,
                                  f"{label}条件检查失败：{type(error).__name__}", actions)

        rep = st.get("repeat")
        repeat_value = _resolve(rep, ctx) if rep is not None else None
        n = int(repeat_value) if repeat_value is not None else 1
        for i in range(max(0, n)):
            if stopped():
                return TaskResult(False, ok_n, "已停止；未执行剩余步骤", actions)
            vals = _resolve(st.get("vals"), ctx) or {}
            log(f"    {label}" + (f" ({i+1}/{n})" if n > 1 else "") + " …")
            reply = _ask(cli, cmd, vals,
                         secs=float(st.get("secs", 8.0)),
                         quiet=float(st.get("quiet", 0.6)))
            v = _verdict(reply)
            actions.append({"cmd": cmd, "label": label, "vals": vals,
                            "verdict": v, "reply": reply})
            if st.get("save"):
                ctx[st["save"]] = reply
            if v == "OK":
                if not st.get("read_only"):
                    ok_n += 1
            else:
                fail_n += 1
            log(f"      {cmd} -> {v}")
            if st.get("until"):
                try:
                    if st["until"](reply, ctx):
                        log("      达到停止条件")
                        break
                except Exception:
                    pass
            if n > 1:
                time.sleep(float(st.get("gap", 0.8)))

    if not actions and not skip_n:
        return TaskResult(True, 0, "无步骤", idle=True)
    return TaskResult(not fail_n, ok_n,
                      f"{len(actions)} 步，成功动作 {ok_n}，失败 {fail_n}", actions,
                      idle=not fail_n and ok_n == 0)


def mk_feature(spec):
    """把规格转成 Task。"""
    def run(bot, ctx):
        return run_spec(bot, ctx, spec)

    return Task(spec["key"], spec["name"], spec.get("category", "活动"), run,
                probe=spec.get("probe"), desc=spec.get("desc", ""),
                need_team=spec.get("need_team", False),
                default=spec.get("default", False))


def register_specs(specs):
    """批量转 Task。"""
    return [mk_feature(s) for s in specs]


# ======================================================================
# ★ R 兼容垫片 —— 让 probe_* 脚本不依赖 get_100（发行包不带 get_100）
# ======================================================================
class RShim:
    """给 probe_* 脚本用的最小收发封装（接口对齐 get_100.R）。"""

    # ★★ 命令间隔限速（probe_pvp7 agent 实测的坑）★★
    # 连发几十条命令（间隔 <0.6s）会被服务端断开（ConnectionAbortedError），
    # 然后所有后续命令都「无回包」→ 极易误判成「命令号错」。
    # 这里做**最小间隔**限速，让所有调用方受益。
    MIN_GAP = 0.6          # 秒；0 = 关闭限速

    def __init__(self, cli, log=None, bot=None):
        self._cli0 = cli        # 初始 cli（没 bot 时用）
        self.bot = bot          # ★ 用于读 bot.assets 缓存
        self.log = log or (lambda s: None)
        self._assets = None
        self._asset_cli = self.cli
        self._allow_bot_asset_cache = True
        self._last_send = 0.0
        self.partner_reply_evidence = None

    @property
    def cli(self):
        """★★ 动态取 cli（实测踩坑修）。

        ★ 为什么（真服测试抓到）：
            `Runner.ensure_alive()` 断线重连后是**原地替换 `bot.cli`**，
            但 RShim 原来在 `__init__` 里把 cli **存成了固定属性** ⇒
            重连后 RShim 还指着**旧 socket** ⇒
            任务继续抛 `ConnectionAbortedError`
            （实测：`[重连] 成功` 了但任务照样失败）。

        ⇒ 改成 property：每次都从 `bot.cli` 取最新值。
          这样重连后所有持有 RShim 的任务**自动用上新连接**。
        """
        if self.bot is not None:
            c = getattr(self.bot, "cli", None)
            if c is not None:
                return c
        return self._cli0

    @cli.setter
    def cli(self, v):
        self._cli0 = v

    def _pace(self):
        """限速：两次发包之间至少间隔 MIN_GAP 秒。"""
        if not self.MIN_GAP:
            return
        gap = time.time() - self._last_send
        if gap < self.MIN_GAP:
            time.sleep(self.MIN_GAP - gap)
        self._last_send = time.time()

    def send(self, cmd, vals=None, secs=8.0, quiet=0.6):
        self._pace()
        if cmd not in (11000, 11025):
            return _ask(self.cli, cmd, vals or {}, secs=secs, quiet=quiet)
        from query_runtime import QueryReader, QueryStopped, partner_reply_groups, merge_partner_groups
        client = self.cli
        socket = getattr(client, "sock", QueryReader.NO_SOCKET)
        self.partner_reply_evidence = None
        del _LAST_FRAMES[:]

        def check():
            if (client is None or self.cli is not client
                    or getattr(client, "sock", QueryReader.NO_SOCKET) is not socket
                    or socket is None or getattr(client, "_transport_err", None)
                    or (self.bot is not None and getattr(self.bot, "cli", None) is not client)):
                raise QueryStopped("伙伴查询连接已变化或异常，未混用分组")

        check()
        if getattr(client, "_partner_query_incomplete", False):
            raise ValueError("上一份伙伴回包未收完整，请重新连接后刷新；未重复查询")
        reply = _ask(client, cmd, vals or {}, secs=secs, quiet=quiet)
        check()
        if getattr(client, "rx", b""):
            client._partner_query_incomplete = True
            raise ValueError("伙伴回包尚未收完整，请重新连接后刷新；未使用部分名单")
        groups = partner_reply_groups(client, cmd, list(_LAST_FRAMES), reply)
        merged = merge_partner_groups(groups)
        check()
        if merged is not None:
            self.partner_reply_evidence = {
                "command": cmd, "frames": len(groups), "distinctPartners": len(merged["partners"])}
        return merged

    def send_multi(self, cmd, vals=None, n=1, secs=8.0, quiet=0.6):
        """同段塞 N 帧（竞态实验用）。"""
        import struct
        body = self.cli.codec.encode(cmd, vals or {}) \
            if hasattr(self.cli, "codec") else b""
        frames = b""
        for _ in range(max(1, int(n))):
            frames += (struct.pack(">I", len(body) + 2)
                       + struct.pack(">H", cmd) + body)
        try:
            self.cli.send_prev(cmd)
        except Exception:
            pass
        try:
            self.cli.sock.sendall(frames)
        except Exception:
            return []
        t0 = time.time()
        out = []
        while time.time() - t0 < secs:
            try:
                for c, d in self.cli.pump(seconds=0.6):
                    if c == cmd:
                        out.append(d)
            except Exception:
                break
        return out

    def alive(self):
        try:
            return bool(self.cli.sock)
        except Exception:
            return False

    def assets(self, secs=2.5, refresh=False):
        """Return the newest complete asset push belonging to this connection."""
        from nvshen_bot import valid_asset_snapshot
        client = self.cli
        if client is not self._asset_cli:
            self._asset_cli = client
            self._assets = None
            self._allow_bot_asset_cache = False

        def _dec(body):
            try:
                value = body if isinstance(body, dict) else client.codec.decode(10302, body)
                return dict(value) if valid_asset_snapshot(value) else None
            except Exception:
                return None

        # A malformed latest push invalidates the balance; never resurrect an old one.
        for command, body in reversed(getattr(client, "frames", [])):
            if command == 10302:
                self._assets = _dec(body)
                return self._assets or {}
        cached = getattr(self.bot, "assets", None) if self._allow_bot_asset_cache else None
        if not refresh and valid_asset_snapshot(self._assets):
            return dict(self._assets)
        if valid_asset_snapshot(cached):
            self._assets = dict(cached)
            return dict(self._assets)
        try:
            self._pace()
            client.send(10300, {})
        except Exception:
            return {}
        latest = None
        observed = False
        t0 = time.time()
        while time.time() - t0 < secs:
            if self.cli is not client:
                self._assets = None
                self._allow_bot_asset_cache = False
                return {}
            try:
                for c, d in client.pump(seconds=0.25, quiet_break=0.5):
                    if c == 10302:
                        observed = True
                        latest = _dec(d)
            except Exception:
                break
            if observed:
                break
        if observed:
            self._assets = latest
        return dict(latest) if latest is not None else {}


def make_r(bot, log=None):
    """从 bot 造一个 R 兼容对象。"""
    return RShim(bot.cli, log, bot=bot)


# ======================================================================
# ★ 黑市（神秘商店）自动购买
# ======================================================================
def parse_buy_plan(text):
    """把 "14001:1,10401:2" 解析成 [(14001,1),(10401,2)]。"""
    out = []
    for part in str(text or "").replace("，", ",").split(","):
        part = part.strip()
        if not part:
            continue
        if ":" in part:
            a, b = part.split(":", 1)
        elif "x" in part:
            a, b = part.split("x", 1)
        else:
            a, b = part, "1"
        try:
            iid, qty = int(a.strip()), int(b.strip())
            if iid > 0 and qty > 0:
                out.append((iid, qty))
        except ValueError:
            continue
    return out


def mk_blackshop():
    def run(bot, ctx):
        from blackshop_runtime import run_blackshop
        log = ctx.get("log", print)
        return run_blackshop(make_r(bot, log), (ctx.get("params") or {}).get("blackshop"),
                             log, ctx.get("stop"))
    return Task("blackshop", "黑市", "资源", run, probe=13403,
                desc="按明确购物清单逐格购买，复查货架及支付扣减；预览不刷新，默认只免费刷新",
                need_team=False, default=False)


def _legacy_mk_blackshop():
    """黑市自动购买任务。

    协议（子 agent 实测）：
        13403 {type:4}                    拉货架（6 格）
        13405 {type:4}                    刷新（免费 5 次，之后扣 20 鑽石）
        13407 {order, type:4, buy_type:1, num}  购买（扣 discount 价）
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("blackshop") or {}
        plan = parse_buy_plan(ps.get("items", ""))
        if not plan:
            return TaskResult(True, 0, "未配置商品（参数里填 商品id:数量）",
                              skipped=True)
        try:
            import probe_blackshop as BS
        except Exception as e:
            return TaskResult(False, 0, f"缺 probe_blackshop: {e}")

        dry = bool(ps.get("dry_run", False))
        maxr = int(ps.get("max_refresh", 3) or 0)
        # ★★ 用户指出：「如果是黑市刷新的话，刷完 5 次免费就要花钻石了」
        #   实测确认：13403 回包 `free_count=5`（免费剩余）、
        #   配置 `cost_list={{3,20}}`（用完免费后每次 20 鑽石）。
        #   ⇒ 默认 `allow_paid=False`：**免费刷完就停，绝不花钻石**
        allow_paid = bool(ps.get("allow_paid", False))
        r = make_r(bot, log)
        log(f"  目标商品 {plan}，刷新上限 {maxr}，"
            f"{'只查询' if dry else '实际购买'}"
            f"{'，允许花钻石刷新' if allow_paid else '，免费刷完就停'}")

        try:
            res = BS.auto_buy(r, plan, dry_run=dry, allow_refresh=maxr > 0,
                              max_refresh=maxr, allow_paid=allow_paid,
                              log=log)
        except Exception as e:
            return TaskResult(False, 0, f"{type(e).__name__}: {e}")

        bought = res.get("bought") or []
        skipped = res.get("skipped") or []
        stopped = res.get("stopped_by") or ""
        if not bought:
            msg = stopped or (f"未买到（刷新 {res.get('refreshes', 0)} 次，"
                              f"跳过 {len(skipped)}）")
            return TaskResult(True, 0, msg, res, idle=True)
        spent = sum(x.get("cost") or 0 for x in bought)
        tail = f"（{stopped}）" if stopped else ""
        return TaskResult(True, len(bought),
                          f"买 {len(bought)} 项，花 {spent}，"
                          f"刷新 {res.get('refreshes', 0)} 次{tail}", res)

    return Task("blackshop", "黑市", "资源", run,
                probe=13403,
                desc="13403 拉货架 → 13407 买（13405 刷新："
                     "★ 免费 5 次用完就停，不花钻石）",
                need_team=False, default=False)


def mk_dispatch():
    """派遣（联盟远航 / shipping）—— 自定义派单。

    协议（实测打通）：
        23800 {}                                查订单列表
        23802 {order_id, assign_ids:[{partner_id}]}  派出（flag=1 成功）
        23803 {order_id, type}                  完成/领取(0) 或 加速(1)
        23804 {}                                刷新订单
        23805 {}                                活动状态
        23806 {}                                一键领取

    ★ 实测坑：**情报(energy)不足会静默失败**（flag=0, msg 空）。
      每单消耗 2000 情报（expend=[[7,2000]]），
      低情报号（如 energy=1868）会一直派不出去。
      所以本任务先检查 energy，不够就直接报「情报不足」。
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("dispatch") or {}
        dry = bool(ps.get("dry_run", False))
        max_orders = int(ps.get("max_orders", 3) or 0)
        quality_min = int(ps.get("quality_min", 0) or 0)
        refresh_first = bool(ps.get("refresh_first", False))
        auto_speedup = bool(ps.get("auto_speedup", False))
        claim_first = bool(ps.get("claim_first", True))
        prefer = str(ps.get("prefer", "power_asc") or "power_asc")
        task_ids = parse_id_list(ps.get("task_ids", ""))
        # ★★ 用户自定义「接什么 / 不接什么」
        pick_mode = str(ps.get("pick_mode", "all") or "all")
        want_ids = parse_id_list(ps.get("want_ids", ""))
        block_ids = parse_id_list(ps.get("block_ids", ""))
        # ★★ 自动刷新（刷到出现要的订单为止）
        auto_refresh = bool(ps.get("auto_refresh", False))
        refresh_max = int(ps.get("refresh_max", 8) or 8)
        stop_on_coin = bool(ps.get("stop_on_coin", True))
        # ★★★ 默认选单（用户要求）：
        #   「默认只自动接**钻石**和**红，金**的任务，
        #     剩下的就是**绿色及以上**的钻石，30 60 120 300 600钻石这种」
        #   ⇒ 没自定义时自动套用 default_want_ids()：
        #     ① 含钻石且品质 >= 精良（绿）
        #     ② 红(5) / 金(4) 品质
        #     ③ 排除普通(0) 品质的钻石（10/15 钻）
        if pick_mode in ("default", "auto") or \
                (not want_ids and not block_ids and not task_ids):
            try:
                import dispatch_pick as _DP
                _w, _info = _DP.default_want_ids()
                _b = _DP.default_block_ids()
                if _w:
                    want_ids = sorted(_w)
                    if not block_ids:
                        block_ids = sorted(_b)
                    pick_mode = "white"
                    _nd = len(_info["diamond"])
                    _ng = len(_info["gold"])
                    _nr = len(_info["red"])
                    log(f"  ★ 默认选单：{len(want_ids)} 个订单"
                        f"（钻石绿+ {_nd} / 金 {_ng} / 红 {_nr}）"
                        f"，排除 {len(block_ids)} 个普通品质钻石单")
            except Exception as e:
                log(f"  （默认选单失败 {type(e).__name__}: {e}）")

        # 用哪个作为「想接的订单」：优先用户勾选的，其次旧的 task_ids
        eff_want = want_ids if (pick_mode == "white" and want_ids) else task_ids

        # ★★★ 2026-10-18 加：**为了活跃度（90020 派遣 3 次）兜底**
        #
        #   用户要求「活跃度没到 120 的号都补一下」
        #   但严格按品质筛选时经常 1 单都匹配不到

        #
        #   ⇒ 严格筛选后如果**派不满 3 单**，用「任意未接订单」补足 3 单。
        #     这些补的单不追求品质，只为完成活跃任务。
        _ACT_NEED = 3          # 90020 需要派遣 3 次

        try:
            import probe_dispatch as PD
            import dispatch_pick as DP
        except Exception as e:
            return TaskResult(False, 0, f"缺模块: {e}")

        r = make_r(bot, log)

        # ★ 先查情报够不够（实测：不够会静默 flag=0）
        a = r.assets() or {}
        energy = a.get("energy")
        emax = a.get("energy_max")
        log(f"  派遣情报 {energy}/{emax}")
        es = DP.energy_state(a)
        if not es["enough"]:
            return TaskResult(True, 0,
                              f"{es['why']}，派遣会静默失败", idle=True)

        log(f"  订单筛选：模式={pick_mode} 想接={eff_want or '不限'} "
            f"不接={block_ids or '无'} 品质≥{quality_min}")
        if auto_refresh:
            log(f"  ★ 自动刷新开启（最多 {refresh_max} 次，"
                f"情报不足或要花钻石就停）")

        plan = {"max_orders": max_orders, "quality_min": quality_min,
                "refresh_first": refresh_first, "auto_speedup": auto_speedup,
                "claim_first": claim_first, "prefer": prefer,
                "task_ids": eff_want, "dry": dry,
                # ★ 新增：自动刷新 + 黑名单
                "auto_refresh": auto_refresh,
                "refresh_max": refresh_max,
                "stop_on_coin": stop_on_coin,
                "block_ids": block_ids}
        try:
            res = PD.dispatch_by_config(r, plan, log=log)
        except Exception as e:
            return TaskResult(False, 0, f"{type(e).__name__}: {e}")

        disp = res.get("dispatched") or []

        # ★★★ 2026-10-19 用户明确要求：**取消兜底宽松**
        #

        #   > 「派遣拿钻石刷钻石，只要蓝色以上的钻石，
        #   >   其他任何东西都不要，除了刷到红色任务，
        #   >   金色的非钻石任务也不要了」
        #
        #   ## 为什么必须关掉兜底
        #   旧兜底会在严格筛选派不满 3 单时「放宽品质补派」，
        #   实测就把两张**非钻石**订单派了出去：
        #     bid=10210 「廢土的有偿探索」 奖励=[[37001,3]]   ⇐ 不是钻石
        #     bid=10207 「特別食材護送」 奖励=[[29204,10]]  ⇐ 不是钻石
        #   ⇒ 用户要的是「刷钻石」，不是「凑活跃度」，宁可只派 1 单也不乱派。
        #
        #   ## 现在的行为
        #   只派命中 `want_ids` 的订单（蓝色以上钻石 + 红色全接），
        #   派不满 3 单就实话说「只找到 N 单符合条件的」。
        #
        #   想恢复旧行为：把 `_ALLOW_FALLBACK` 改成 True。
        _ALLOW_FALLBACK = False
        try:
            if _ALLOW_FALLBACK and (not dry) and len(disp) < _ACT_NEED:
                _d0 = r.send(23800, {}, secs=9) or {}
                _ol = _d0.get("order_list") or []
                # 还有多少未接（status=1）
                _open = [o for o in _ol if o.get("status") == 1]
                _need = _ACT_NEED - len(disp)
                log(f"  ★ 兜底：严格筛选只派了 {len(disp)} 单，"
                    f"还差 {_need} 单 ⇒ 放宽品质补派")
                if _open and _need > 0:
                    _plan2 = dict(plan)
                    _plan2["task_ids"] = []       # 不限订单
                    _plan2["block_ids"] = []
                    _plan2["quality_min"] = 0
                    _plan2["max_orders"] = _need
                    _plan2["auto_refresh"] = False
                    _plan2["claim_first"] = False
                    _r2 = PD.dispatch_by_config(r, _plan2, log=log)
                    _d2 = _r2.get("dispatched") or []
                    disp += _d2
                    log(f"  ★ 兜底补派 {len(_d2)} 单（共 {len(disp)}）")
        except Exception as e:
            log(f"  （兜底补派失败 {type(e).__name__}: {e}）")
        errs = res.get("errors") or []
        stopped = res.get("stopped_by") or ""
        if not disp:
            msg = stopped or (f"未派出（错误 {len(errs)}）" if errs
                              else "无可派订单")
            return TaskResult(True, 0, msg, res, idle=True)
        tail = f"（{stopped}）" if stopped else ""
        return TaskResult(True, len(disp), f"派出 {len(disp)} 单{tail}", res)

    return Task("dispatch", "派遣任務", "日常", run, probe=23800,
                desc="23800 查 → 23802 派（23806 领/23803 加速/23804 刷新）"
                     "；每单耗 2000 情报。★ 可自定义接哪些订单 + 自动刷新"
                     "（刷到出现要的订单为止，情报不足或要花钻石就停）",
                need_team=False, default=False)


def parse_id_list(text):
    """把 "10102,10105" 解析成 [10102, 10105]。"""
    out = []
    for p in str(text or "").replace("，", ",").split(","):
        p = p.strip()
        if p.isdigit():
            out.append(int(p))
    return out


# ======================================================================
# ★ 星际开拓（planesafk 286xx）
# ======================================================================
def mk_interstellar():
    """星际开拓（试炼之门 id=4，35 级开启）。

    ★ 模块是 `planesafk`（28600–28626）。
      旧模块 `planes`（23100–23123 位面冒險）**服务端已下线**，别用。

    协议（子 agent 实测）：
        28601 {}                    进入副本
        28602 {}                    基础数据（重置时间）
        28603 {}                    查列表（本层地图格子 + is_can_reward）
        28605 {floor}               领本层通关宝箱
        28604 {floor, difficulty}   进入下一层
        28625 {}                    今日已领奖励
        28616 {}                    星际战令
        28617 {id}                  一键领战令等级礼包
        28600 {line,index,action,ext_list}  探索/触发格子

    本任务做**安全收益部分**：领通关宝箱 + 战令奖励 + 今日已领查询。
    完整探索（28600 走格子）耗时长且有风险，默认关闭（explore=True 才做）。
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("interstellar") or {}
        claim_box = bool(ps.get("claim_box", True))
        claim_order = bool(ps.get("claim_order", True))
        next_floor = bool(ps.get("next_floor", False))
        # ★★★ 新增：真战斗链路（用户问「自动战斗做了吗」）
        do_fight = bool(ps.get("do_fight", False))
        max_steps = int(ps.get("max_steps", 30) or 30)
        dry = bool(ps.get("dry_run", False))
        r = make_r(bot, log)
        acts, ok_n = [], 0

        # ① 进入副本（保证状态就绪）
        d = r.send(28601, {}, secs=6)
        log(f"  28601 进入副本 -> {d}")

        # ② 查地图，看有没有可领的通关宝箱
        m = r.send(28603, {}, secs=8)
        floor = (m or {}).get("floor")
        can = (m or {}).get("is_can_reward")
        got = (m or {}).get("is_reward")
        tiles = (m or {}).get("tile_list") or []
        log(f"  28603 floor={floor} is_can_reward={can} is_reward={got} "
            f"格子 {len(tiles)} 个")
        acts.append({"cmd": 28603, "floor": floor, "can_reward": can})

        # ★★★ ②.5 真战斗链路（28611 → 28600 → 28607/28608）
        #
        # ★ 用户问「星际开拓的自动战斗做了吗」—— 原来**没做**（只有进本+领奖）。
        #
        # 客户端链路（`planesafk_controller.lua` 实测）：
        #   28611 {formation_type, pos_info, hallows_id}   ★ 先保存阵容
        #   28600 {line, index, action, ext_list}          ★ 操作格子
        #         `sender28600(line, index, action, ext_list, extend, is_fight)`
        #         —— `is_fight=true` 就是「申请进入战斗」
        #   28607 {}                                       获取对方阵容
        #   28608 {}                                       战斗结果
        if do_fight and not dry and tiles:
            # ① 先保存阵容（否则打不了）
            #
            # ★★★ 关键（实测踩坑）：星际开拓有**自己的阵法**（`28612`），
            #   **不是通用的 `11211`**！
            #     `28612 {}` → `{formation_type, pos_info, hallows_id}`
            #     客户端 `handle28612` → `Get_Form_Data_Event`
            #
            #   ★ 我原来用 `11211`（通用布阵，只有 2 人）⇒ 星际这边
            #     实际是另一套阵容 ⇒ 会报「上陣了已陣亡的夥伴」。
            #
            #   ⇒ **优先用 `28612` 查星际阵容**；拿不到再退 `11211`。
            ftype, pos_info, hallows_id = 0, [], 0
            try:
                cur = r.send(28612, {}, secs=8) or {}
                ftype = int(cur.get("formation_type") or 0)
                hallows_id = int(cur.get("hallows_id") or 0)
                pos_info = [{"pos": p.get("pos"), "id": p.get("id"),
                             "flag": int(p.get("flag") or 0)}
                            for p in (cur.get("pos_info") or [])
                            if p.get("pos") and p.get("id")]
                log(f"  28612 星际阵容: formation_type={ftype} "
                    f"hallows_id={hallows_id} 上阵 {len(pos_info)} 人")
            except Exception as e:
                log(f"  28612 查询失败: {type(e).__name__}: {e}")

            if not pos_info:
                # 退一步：用通用布阵（`11211`）
                try:
                    import probe_formation as PF
                    mode = str(ps.get("form_mode", "arena") or "arena")
                    info = None
                    try:
                        info = PF.query(r, mode)
                    except Exception:
                        info = None
                    if info:
                        ftype = int(info.get("formation_type") or 0)
                        hallows_id = int(info.get("hallows_id") or 0)
                        pos_info = [{"pos": p.get("pos"), "id": p.get("id"),
                                     "flag": 0}
                                    for p in (info.get("pos_info") or [])
                                    if p.get("pos") and p.get("id")]
                    log(f"  阵容（退回通用 {mode}）: "
                        f"formation_type={ftype} "
                        f"hallows_id={hallows_id} 上阵 {len(pos_info)} 人")
                except Exception as e:
                    log(f"  阵容准备失败: {type(e).__name__}: {e}")

            if pos_info:
                sv = r.send(28611, {"formation_type": ftype,
                                    "pos_info": pos_info,
                                    "hallows_id": hallows_id}, secs=8)
                log(f"  28611 保存阵法 -> {sv}")
                acts.append({"cmd": 28611, "reply": sv})

            # ★★★ ext_list 结构（`planesafk_master_window.lua:218-236` 实测）
            #
            # 我第一版发**空 ext_list** ⇒ 服务端回 **`參數錯誤`**（实测）！
            #
            # 客户端真实结构（`Proto_28600` 常量表 + master_window 调用）：
            #   {type=1,  val1=formation_type, val2=0}        战斗阵法
            #   {type=2,  val1=hallows_id,     val2=0}        战斗神兵
            #   {type=3,  val1=pos, val2=partner_id}          战斗武将（每个）
            #   {type=4,  val1=pos, val2=id}                  雇佣武将(flag==1)
            #   {type=10, val1=0, val2=0}                     跳过战斗开关
            # 然后 `sender28600(line, index, 1, ext_list, nil, true)`
            ext = []
            if ftype:
                ext.append({"type": 1, "val1": ftype, "val2": 0})
            if hallows_id:
                ext.append({"type": 2, "val1": hallows_id, "val2": 0})
            for p in pos_info:
                ext.append({"type": 3, "val1": p.get("pos"),
                            "val2": p.get("id")})
            if bool(ps.get("skip_fight", False)):
                ext.append({"type": 10, "val1": 0, "val2": 0})
            log(f"  ext_list {len(ext)} 项"
                f"{'（含跳过战斗）' if ps.get('skip_fight') else ''}")

            # ② 逐格探索（28600）
            #
            # ★ 字段修正（读 `protos.json` 的 `28603.tile_list` 才发现的）：
            #   真实字段是 `line / index / evt_id / is_hide / is_walk /
            #   combat_power` —— **没有 `status`**！
            #   我原来按 `status in (2,3)` 跳过，是**错的**（永远不成立）。
            #
            # ★ action 语义（`planesafk_controller.lua` 调用点实测）：
            #     `action=1`  操作/探索格子（`sender28600(..., 1, {})`）
            #     `action=0`  请求敌方阵容（`sender28600(..., 0, {})`）
            #   真战斗：`planesafk_master_window.lua:230`
            #     `sender28600(line, index, 1, ext_list, nil, true)` ← is_fight
            #
            # ★ 筛格子：只走 `evt_id != 0`（有事件的格子）
            #
            # ★★ 真服实测纠正（我第一版筛反了）：
            #   实测 19 格的值分布：
            #       is_hide  = {0: 19}                （全 0）
            #       is_walk  = {1: 1, 0: 18}
            #       evt_id   = {0: 1, 810205: 1, 810201: 1, ...}  （18 格有事件）
            #       combat_power>0: 3 个
            #
            #   ★ 关键：`is_walk=1` 的**恰好是那个 evt_id=0 的空格子**，
            #     所有**有事件的格子 is_walk 都是 0**。
            #     ⇒ `is_walk` 的语义是「**是空地**」，不是「可通行」！
            #     ⇒ 我原来写 `if is_walk in (0,False): continue` 会把
            #       **全部有事件的格子过滤掉**（实测 0 个可打）。
            #
            #   ⇒ 正确筛法：**只按 `evt_id != 0`**（+ 排除 is_hide）。
            #
            # ★★★ 第三纠正（真服 + 源码双证据）：
            #   **只能打「玩家可达」的格子**！
            #
            #   `28603` 回包顶层有 `line` / `index` = **玩家当前位置**
            #   （不在 tile_list 里，我原来完全没用）。
            #
            #   `planesafk_main_window.lua:620-645` 的 `is_black` 规则：
            #     ```lua
            #     local line, index = model:getRolePos()
            #     if v.line <= line then            -- 已走过/当前行 ⇒ 可见
            #     elseif v.line == line + 1 then    -- 只有 index±1 可见
            #     else                              -- 全黑（够不着）
            #     ```
            #   ⇒ 玩家只能走**上一行的左右一格**。
            #
            #   实测印证：`(3,3) 战力=6074619` → `不能觸發該事件`
            #   （玩家在 line=1，line=3 够不着）。
            p_line = (m or {}).get("line")
            p_idx = (m or {}).get("index")
            log(f"  玩家位置 line={p_line} index={p_idx}")

            def _reachable(t):
                """按客户端 is_black 规则判断能否到达。"""
                if p_line is None:
                    return True
                ln2 = t.get("line")
                ix2 = t.get("index")
                if ln2 is None or ix2 is None:
                    return False
                if ln2 <= p_line:                 # 已走过/当前行
                    return True
                if ln2 == p_line + 1:             # 上一行：只能 index±1
                    return ix2 in (p_idx - 1, p_idx + 1)
                return False                      # 够不着

            # ★★★ 事件类型表（`planesafk_const.lua:Evt_Type` 实测）
            #
            # 客户端 `planesafk_controller.lua:145-185` 的分发规则：
            #   Normal(0)           無需處理
            #   Monster(1)/Guard(2) 战斗（ext_list 带阵法/神兵/武将）
            #   Recover(3)          回復泉水 → 确认后 action=1, ext=[]
            #   Revive(4)           復活祭壇 → 确认后 action=1, ext=[]
            #   LeaseHero(5)        租借武將 → action=0 请求（回 28614）
            #   Buff(6)             遺物     → action=0 请求（回 28614）
            #   Businessman(7)      商人     → action=0 请求（回 28614）
            #   Occurrence(8)       礦點     → （空）
            #
            # `evt_id` 末两位 → 类型（实测 `data_evt_info` 446 条）：
            #   xx01 守衛  xx02 高級守衛  xx03 回復泉水
            #   xx04 七星續命燈  xx05 夥伴僱傭  xx06 旅行商人
            # ★★★ evt 类型表（从 `planes_data.lua:data_evt_info` 真表提取）
            #
            # ★ 为什么不靠 `evt_id % 100` 推算：
            #   真服实测：打完守卫后格子 evt_id 从 `810201` **变成 `3021`**
            #   （`810201.exchange_id = 3021`），而 `3021` 的末两位是 `21`
            #   —— 按 xx01..xx06 规律推算会得到**错类型**（空）。
            #
            # 来源：`data_evt_info` 共 446 条，type 分布
            #   {0:1, 1:82, 2:72, 3:72, 4:72, 5:72, 6:3, 7:72}
            #   名字：守衛/高級守衛/敵將首領/藏寶洞穴 → 1 或 2
            #         回復泉水 → 3、七星續命燈 → 4、夥伴僱傭 → 5
            #         遺物/高級遺物/極品遺物 → 6、旅行商人 → 7
            EVT_TYPE_NAME = {0: "空", 1: "怪物", 2: "守衛", 3: "回復泉水",
                             4: "復活祭壇", 5: "租借武將", 6: "遺物",
                             7: "商人", 8: "礦點"}
            # 末两位 → type（实测众数；xx01/xx02 有歧义但**都是战斗**）
            EVT_TAIL = {1: 2, 2: 2, 3: 3, 4: 4, 5: 5, 6: 7,
                        7: 1, 21: 6, 22: 6, 23: 6}
            # 特例 id → type（覆盖末两位规则）
            EVT_SPECIAL = {}
            BATTLE_TYPES = (1, 2)      # 要打
            CONFIRM_TYPES = (3, 4)     # 要确认（action=1, ext=[]）
            REQUEST_TYPES = (5, 6, 7)  # 要 action=0 拿信息

            def _evt_type_of(eid):
                """★ 识别事件类型（真表优先，末两位兜底）。"""
                eid = int(eid or 0)
                if eid in EVT_SPECIAL:
                    return EVT_SPECIAL[eid]
                return EVT_TAIL.get(eid % 100, 0)

            # ★★★ 迭代式探索（真服实测跑通的完整机制）
            #
            # 实测确认的流程（`_t_pick_buff.py`）：
            #   ① `28600 {line,index,action:0}` → 服务端推
            #      `28614 {ext_list:[{type:1, val1:buff_id}]}`
            #      ★ `type=1` 的 `val1` = **可选遗物 id 列表**
            #   ② `28600 {line,index,action:1,
            #             ext_list:[{type:5,val1:buff_id}]}` → 选遗物
            #      ← 服务端推 `28606 {line,index,tile_list}` ★ **位置在这里更新**
            #      ← `28600 {code:1}`
            #      ← `13017` 资源入账
            #   ③ 格子 `evt_id` 从 `3021` → `0`（已拿走）
            #      玩家位置从 `(1,3)` → `(2,2)` ★ 移动了
            #
            # ★ 铁律：位置靠 **`28606` 推送**更新（`handle28606` →
            #   `updateRolePos`），`28603` 只是查询快照。
            #
            # ★★ 服务端**主动推**的协议（`protos.json` 里 send=[]）
            PUSH_CMDS = {
                28606: "格子數據更新", 28607: "敵方陣容",
                28608: "戰鬥結果", 28609: "回血武將變換",
                28614: "事件信息返回", 28620: "buff列表",
                28621: "商人列表", 28622: "武將租借",
                28623: "武將信息",
            }

            def _drain(cli, secs=4.0):
                """★ 收一段时间的包，返回 {cmd: [reply, ...]}。

                只收推送，不发任何请求。

                ★★★ 性能优化（实测「其它 67.4%」全是这里）：
                    原实现**不管有没有包都要等满 `secs` 秒**：
                        ```python
                        while time.time() - t0 < secs:
                            for c, dd in cli.pump(seconds=0.5): ...
                        ```
                    实测：一轮星际开拓 36.83s 里
                        `_drain` 定时等待 = **24.81s（67.4%）**
                        CPU = **0.00%**
                    ⇒ 换语言（Go/Rust）一点用没有，瓶颈是**这个死等**。

                    ★ 改法：**收到包后静默一小段就返回**
                      · 还没收到包 ⇒ 最多等 `secs`（保持原语义）
                      · 收到过包 + 静默 ≥ `quiet`（0.6s）⇒ 立刻返回
                    ⇒ 有推送时快很多；没推送时行为不变（仍等满）。
                """
                out = {}
                t0 = time.time()
                last_rx = None
                quiet = 0.6
                while time.time() - t0 < secs:
                    try:
                        got = cli.pump(seconds=0.3)
                    except Exception:
                        break
                    if got:
                        for c, dd in got:
                            out.setdefault(c, []).append(dd)
                        last_rx = time.time()
                    elif last_rx and (time.time() - last_rx) >= quiet:
                        break        # ★ 收到过 + 静默够久 ⇒ 提前返回
                return out

            def _take(got):
                """★ 把 `_drain` 结果里的 `28606` 写回 `mm`（更新位置）。

                ★ 为什么需要：遗物/租借/商人分支会**自己先 drain 一次**
                  （把 28606 吃掉），后面第 ④ 步再 drain 就收不到 ⇒
                  `mm` 保持旧位置 ⇒ 下一轮还在原地找格子。
                  实测症状：日志显示「选遗物 -> line=7 index=1」，
                  但下一轮报「无可处理格子（玩家 line=6 index=2）」。
                """
                nonlocal mm
                if got.get(28606):
                    mm = got[28606][-1] or mm
                return got

            # ★ 复活道具「查过一次就记住」缓存（真服实测优化）
            #
            # 实测（`_t_revive.py`）：本账号背包 263 项里
            # **没有**永恆晶石（base_id=10034）⇒ `_revive_all` 每次都
            # 白查一次全背包。加缓存避免重复查。
            _rock_cache = {"checked": False, "slot": None}

            def _revive_all(r2, log2):
                """★★★ 用「永恆晶石」复活全部伙伴（含阵亡）。

                ★ 依据（`planesafk_item_use_panel.lua:205-210`）：
                    ```lua
                    local id = BackpackController:getModel()
                        :getBackPackItemIDByBid(self.item_id)
                    BackpackController:getInstance():sender10515(id, 1)
                    ```
                ★ 道具 base_id = **10034**（永恆晶石）
                  （`Config.PlanesData.data_const.planes_forever_rock_itemid`）

                ★ 效果（配置 desc）：恢復所有夥伴全部生命 +
                  復活所有已陣亡的夥伴 + 下一場戰鬥攻擊力 +30%

                ★ 实测：本账号背包 263 项里**没有这个道具** ⇒ 走"没有"
                  分支。代码路径正确（参数结构从源码抄），但
                  **无法在本账号真服验证**。

                返回 (ok, 说明)。
                """
                ROCK = 10034
                slot = _rock_cache["slot"]
                if not _rock_cache["checked"]:
                    bp = r2.send(10500, {}, secs=8)
                    items = (bp or {}).get("item_list") or []
                    for it in items:
                        if int(it.get("base_id") or 0) == ROCK:
                            slot = it
                            break
                    _rock_cache["checked"] = True
                    _rock_cache["slot"] = slot
                    if not slot:
                        log2(f"      10500 背包 {len(items)} 项里"
                             f"**没有**永恆晶石（base_id={ROCK}）")
                if not slot:
                    return False, (f"背包里没有永恆晶石（base_id={ROCK}）"
                                   f" ⇒ 无法复活；去「競技積分商店」换")
                log2(f"      找到永恆晶石 id={slot.get('id')} "
                     f"数量={slot.get('quantity') or slot.get('num')}")
                rr = r2.send(10515, {"id": slot.get("id"), "quantity": 1,
                                     "args": []}, secs=8)
                ok = bool(rr) and rr.get("flag") == 1
                log2(f"      10515 用永恆晶石 -> {rr}")
                if not ok:
                    log2(f"        （{rr.get('msg') if rr else '无回包'}）")
                return ok, (rr or {}).get("msg") or "已使用"

            def _rebuild_alive(r2, cli2, log2, n_slots=5,
                               ftype=0, hallows=0):
                """★★ 用**存活的**伙伴重新布阵（修「上陣了已陣亡的夥伴」）。

                ★ 实测（第 3 层）：`28600 action=1` 回
                  `上陣了已陣亡的夥伴` ⇒ 打不了。
                ★ 依据：`28613` 返回 `{partner_id, bid, lev, star,
                  power, hp_per, flag}`，`hp_per == 0` = 已阵亡。
                ★ 做法：挑 `hp_per > 0` 且 `power` 最高的 N 个，重存阵容。

                ★★ 修正（实测踩坑）：`formation_type` **不能传 0** ——
                   会回 `相關陣法不存在或未激活`。
                   ⇒ 必须传**真实的阵法类型**（从 `11211` 查到的，
                     实测可用值 14）。

                返回 (ok, 说明)。
                """
                bk = r2.send(28613, {}, secs=8)
                plist = (bk or {}).get("partners") or []
                if not plist:
                    return False, "28613 拿不到伙伴列表", []
                # ★★★ 关键（实测踩坑）：星际开拓有**自己的阵法**（`28612`），
                #   不是通用的 `11211`！
                #   `28612 {}` → `{formation_type, pos_info, hallows_id}`
                #   客户端 `handle28612` → `Get_Form_Data_Event`
                #
                #   ★ 我原来从 `11211` 拿阵容（只有 2 人）⇒ 重布阵后
                #     服务端还是说「上陣了已陣亡的夥伴」（因为那 2 人里
                #     有阵亡的，而服务端校验的是**星际阵容**）。
                #   ⇒ 必须用 `28612` 查星际阵容。
                cur = r2.send(28612, {}, secs=8) or {}
                cur_ft = int(cur.get("formation_type") or 0)
                cur_hs = int(cur.get("hallows_id") or 0)
                cur_pos = cur.get("pos_info") or []
                log2(f"      28612 星际阵容: formation_type={cur_ft} "
                     f"hallows_id={cur_hs} 上阵 {len(cur_pos)} 人 "
                     f"{[(x.get('pos'), x.get('id')) for x in cur_pos[:6]]}")
                alive = [x for x in plist
                         if int(x.get("hp_per") or 0) > 0]
                dead = [x for x in plist
                        if int(x.get("hp_per") or 0) == 0]
                log2(f"      28613 伙伴 {len(plist)} 个："
                     f"存活 {len(alive)}，阵亡 {len(dead)}")
                if not alive:
                    return False, "没有存活的伙伴（需要复活祭坛/道具）", []
                if dead:
                    log2(f"      阵亡: "
                         f"{[(x.get('partner_id'), x.get('bid')) for x in dead[:5]]}")
                # 按战力降序挑 N 个
                #
                # ★★ 修正（实测踩坑）：服务端回
                #   **`不能同時上陣2個相同夥伴`** —— 我挑的 5 个里有
                #   重复伙伴（同一 `bid` 的不同形态，如 `11212`/`11232`）。
                #   ⇒ 必须**按 `bid` 去重**。
                alive.sort(key=lambda x: -(int(x.get("power") or 0)))
                seen_bid = set()
                pick = []
                for x in alive:
                    b = int(x.get("bid") or 0)
                    if b and b in seen_bid:
                        continue
                    if b:
                        seen_bid.add(b)
                    pick.append(x)
                    if len(pick) >= n_slots:
                        break
                posi = [{"pos": i + 1, "id": x.get("partner_id"),
                         "flag": int(x.get("flag") or 0)}
                        for i, x in enumerate(pick)]
                log2(f"      ★ 重布阵 {len(posi)} 人（按 bid 去重）："
                     f"{[(x['pos'], x['id']) for x in posi]}")
                # ★ 用 `28612` 查到的 formation_type（星际专属），
                #   退一步用传入的 ftype，再退 14
                ft_use = cur_ft or int(ftype or 14)
                hs_use = cur_hs or int(hallows or 0)
                sv = r2.send(28611, {"formation_type": ft_use,
                                     "pos_info": posi,
                                     "hallows_id": hs_use}, secs=8)
                ok = bool(sv) and sv.get("flag") == 1
                log2(f"      28611 重存阵容（ftype={ft_use} "
                     f"hallows={hs_use}）-> {sv}")
                # ★ 重存后再查一次确认
                if ok:
                    chk = r2.send(28612, {}, secs=6) or {}
                    cp = chk.get("pos_info") or []
                    log2(f"      28612 重查确认: 上阵 {len(cp)} 人 "
                         f"{[(x.get('pos'), x.get('id')) for x in cp[:6]]}")
                return ok, f"{len(posi)} 人", posi

            def _pick_buff(buffs, ps2):
                """★ 选遗物：默认第一个；`prefer_buff` 可指定优先级。"""
                pref = str(ps2.get("prefer_buff", "") or "").strip()
                if pref:
                    want = []
                    for x in pref.replace("，", ",").split(","):
                        x = x.strip()
                        if x.isdigit():
                            want.append(int(x))
                    for w in want:
                        if w in buffs:
                            return w
                return buffs[0]

            PRIO = {1: 0, 2: 0, 6: 1, 3: 2, 4: 2, 7: 3, 5: 4, 8: 5, 0: 9}
            walked = set()          # 已处理过的格子（防死循环）
            mm = None               # 当前地图快照
            done = 0
            rounds = 0
            # ★★ 连败短路（体验优化，实测教训）：
            #   本层打完后，服务端对**每个**格子都回 `不能觸發該事件`，
            #   但我原来会**逐个重试 10 格**（10 轮白跑，102 个 28600 包）。
            #   ⇒ 连续 N 次「格子不能操作」就认为本层打完，直接退出。
            fail_streak = 0
            FAIL_LIMIT = int(ps.get("fail_limit", 3) or 3)
            max_rounds = int(ps.get("max_rounds", 40) or 40)
            while done < max_steps and rounds < max_rounds:
                rounds += 1
                # ① 拿当前地图（首轮查 28603；之后靠 28606 推送更新）
                if mm is None:
                    mm = r.send(28603, {}, secs=8) or {}
                tl = mm.get("tile_list") or []
                p_line = mm.get("line")
                p_idx = mm.get("index")
                if not tl:
                    log(f"  第 {rounds} 轮：地图为空，结束")
                    break

                # ② 算可达格子（客户端 `is_black` 规则）
                def _reach(t2, _pl=p_line, _pi=p_idx):
                    if _pl is None:
                        return True
                    l2, i2 = t2.get("line"), t2.get("index")
                    if l2 is None or i2 is None:
                        return False
                    if l2 <= _pl:
                        return True
                    if l2 == _pl + 1:
                        return i2 in (_pi - 1, _pi + 1)
                    return False

                cand = []
                for t2 in tl:
                    if not isinstance(t2, dict):
                        continue
                    eid2 = t2.get("evt_id") or 0
                    if not eid2:
                        continue
                    # ★★★ `is_hide` 语义（真服对照实验确认，第 2 层实测）
                    #
                    # 实验：处理 `(4,2)` 泉水后重查地图：
                    #     ★ 该格 `(4,2)` 现在 `evt=0`（已拿走）
                    #     `(4,4) hide 0 → 1`   ← ★★ 关键：下一行被标记
                    #     其他格 hide 不变
                    # ⇒ **`is_hide=1` = 服务端标记「这一行已走过/已处理」**
                    #   （处理一行后，下一行的 hide 变 1）
                    #
                    # 另一组证据：玩家在 `line=3` 时，
                    #   `(2,4)(3,5)(3,3)` 的 `hide=1` 全部在 `line<=3`
                    #   （已走过的行）⇒ 也是「已处理」。
                    #
                    # ⇒ **`is_hide=1` 的格子应该跳过**（发了也回
                    #   `不能觸發該事件`，白跑一轮）。
                    #
                    # ★ 注意：**跳过 ≠ 失败**。不能计入 `fail_streak`
                    #   （否则会被"已处理"的格子误判成"本层打完"）。
                    if t2.get("is_hide"):
                        continue
                    if not _reach(t2):
                        continue
                    key = (t2.get("line"), t2.get("index"), eid2)
                    if key in walked:
                        continue
                    et2 = _evt_type_of(eid2)
                    cand.append((PRIO.get(et2, 9), t2.get("line") or 0,
                                 -(t2.get("combat_power") or 0), t2, et2))
                if not cand:
                    log(f"  第 {rounds} 轮：无可处理格子"
                        f"（玩家 line={p_line} index={p_idx}），结束")
                    break
                cand.sort(key=lambda x: (x[0], x[1], x[2]))
                _p, _l, _c, t, et = cand[0]
                eid = t.get("evt_id") or 0
                ln, ix = t.get("line"), t.get("index")
                etn = EVT_TYPE_NAME.get(et, "?")
                cp = t.get("combat_power") or 0
                walked.add((ln, ix, eid))
                done += 1

                # ③ 按类型发包
                rr = None
                battle_res = None
                if et in BATTLE_TYPES:
                    # 战斗：action=0 请求 → action=1 带阵容打
                    #
                    # ★ 用底层 `cli.send` 发（不 pump），然后自己收包，
                    #   这样 `28607 敌阵容` / `28608 战斗结果` 才收得到。
                    try:
                        r.cli.send(28600, {"line": ln, "index": ix,
                                           "action": 0, "ext_list": []})
                    except Exception:
                        pass
                    got_a = _take(_drain(r.cli, 3.0))
                    for pc, items in sorted(got_a.items()):
                        if pc in PUSH_CMDS and pc != 28614:
                            log(f"      {pc} {PUSH_CMDS[pc]} -> "
                                f"{str(items[-1])[:110]}")
                            acts.append({"cmd": pc, "reply": items[-1]})
                    try:
                        r.cli.send(28600, {"line": ln, "index": ix,
                                           "action": 1, "ext_list": ext})
                    except Exception as e:
                        log(f"      战斗发送失败 {type(e).__name__}: {e}")
                    got_b = _take(_drain(r.cli, 8.0))
                    for pc, items in sorted(got_b.items()):
                        it = items[-1]
                        if pc == 28600:
                            rr = it
                        elif pc == 28608:
                            battle_res = it
                            log(f"      ★ 28608 战斗结果 result="
                                f"{it.get('result')} all_dps="
                                f"{it.get('all_dps')} "
                                f"best={it.get('best_partner')}")
                        elif pc in PUSH_CMDS:
                            log(f"      {pc} {PUSH_CMDS[pc]} -> "
                                f"{str(it)[:110]}")
                        if pc in PUSH_CMDS or pc == 28600:
                            acts.append({"cmd": pc, "reply": it})
                elif et in CONFIRM_TYPES:
                    # 回復泉水/復活祭壇：action=1，ext 空
                    #
                    # ★★ 必须用 `cli.send` + `_drain`（不能用 `r.send`）：
                    #   实测（`_t_pos_after_battle.py`）：打完泉水后服务端推
                    #     `12741 '使用成功，泉水從眼前消失...'`
                    #     `28606 {line:6, index:2, tile_list}`   ← ★ 位置更新
                    #     `28609 {hp_per:100}`                   ← ★ 血回满
                    #   `r.send` 内部 pump 会**吃掉 28606** ⇒ 位置不更新 ⇒
                    #   下一轮还以为在原地（这就是上轮「位置没推进」的真因）。
                    try:
                        r.cli.send(28600, {"line": ln, "index": ix,
                                           "action": 1, "ext_list": []})
                    except Exception as e:
                        log(f"      发送失败 {type(e).__name__}: {e}")
                    got_c = _take(_drain(r.cli, 6.0))
                    for pc, items in sorted(got_c.items()):
                        it = items[-1]
                        if pc == 28600:
                            rr = it
                        elif pc in PUSH_CMDS:
                            log(f"      {pc} {PUSH_CMDS[pc]} -> "
                                f"{str(it)[:110]}")
                        else:
                            # 其他推送（如 12741 泉水提示）也记一下
                            log(f"      {pc} -> {str(it)[:100]}")
                        acts.append({"cmd": pc, "reply": it})
                else:
                    # ★ 遗物(6)/租借(5)/商人(7)/其他：
                    #   action=0 请求 → 收 28614 → 按类型二次交互
                    #
                    # ★★ 关键：用**底层 `cli.send`**（不 pump）发请求，
                    #   否则 `r.send` 内部 pump 会把 `28614` 推送吃掉。
                    #   实测：用 r.send 时永远收不到 28614。
                    try:
                        r.cli.send(28600, {"line": ln, "index": ix,
                                           "action": 0, "ext_list": []})
                    except Exception as e:
                        log(f"      发送失败 {type(e).__name__}: {e}")
                    got = _take(_drain(r.cli, 5.0))
                    ev = (got.get(28614) or [{}])[-1] or {}
                    el = ev.get("ext_list") or []
                    buffs = [x.get("val1") for x in el
                             if x.get("type") == 1 and x.get("val1")]
                    # ★ 记录推送（含 28614），否则统计里看不到
                    for pc, items in sorted(got.items()):
                        if pc in PUSH_CMDS:
                            acts.append({"cmd": pc, "reply": items[-1]})
                            if pc != 28614:
                                log(f"      {pc} {PUSH_CMDS[pc]} -> "
                                    f"{str(items[-1])[:110]}")
                    if ev:
                        log(f"      28614 事件信息 {etn} -> "
                            f"{str(ev)[:100]}")
                    if et == 6 and buffs:
                        # ★ 遗物：选一个（默认第一个）
                        #
                        # ★ 同样必须 `cli.send` + `_drain` —— 选完遗物
                        #   服务端推 `28606`（新位置），`r.send` 会吃掉它。
                        log(f"      可选遗物 {len(buffs)} 个：{buffs[:6]}")
                        if not dry:
                            bid = _pick_buff(buffs, ps)
                            try:
                                r.cli.send(28600, {
                                    "line": ln, "index": ix, "action": 1,
                                    "ext_list": [{"type": 5, "val1": bid,
                                                  "val2": 0}]})
                            except Exception as e:
                                log(f"      发送失败 {type(e).__name__}: {e}")
                            got_s = _take(_drain(r.cli, 6.0))
                            for pc, items in sorted(got_s.items()):
                                it = items[-1]
                                if pc == 28600:
                                    rr = it
                                elif pc in PUSH_CMDS:
                                    log(f"      {pc} {PUSH_CMDS[pc]} -> "
                                        f"{str(it)[:110]}")
                                acts.append({"cmd": pc, "reply": it})
                            log(f"      ★ 选遗物 buff_id={bid} -> {rr}")
                    elif et == 7:
                        # ★ 商人（Businessman）
                        #
                        # 客户端 `planesafk_evt_shop_panel.lua` 三种操作：
                        #   `{type=6, val1=0, val2=0}`            商人點擊前往
                        #   `{type=7, val1=self.data.pos, val2=0}` ★ 商人购买
                        #   `{type=8, val1=0, val2=0}`            商人點擊離開
                        # 货物列表来自 `28621` 的 `item_list`：
                        #   `{pos, id, is_flag}`
                        sh = (got.get(28621) or [{}])[-1] or {}
                        il = sh.get("item_list") or []
                        log(f"      商人货物 {len(il)} 项："
                            f"{[(x.get('pos'), x.get('id'), x.get('is_flag')) for x in il[:6]]}")
                        if il and not dry:
                            # ★ 先「前往」（type=6）才能买
                            try:
                                r.cli.send(28600, {
                                    "line": ln, "index": ix, "action": 1,
                                    "ext_list": [{"type": 6, "val1": 0,
                                                  "val2": 0}]})
                            except Exception:
                                pass
                            got_v = _take(_drain(r.cli, 4.0))
                            for pc, items in sorted(got_v.items()):
                                if pc in PUSH_CMDS:
                                    log(f"      {pc} {PUSH_CMDS[pc]} -> "
                                        f"{str(items[-1])[:110]}")
                                    acts.append({"cmd": pc, "reply": items[-1]})
                            # 买哪些（按参数 want）
                            wl = []
                            for x in str(ps.get("shop_buy", "")
                                         or "").replace("，", ",").split(","):
                                x = x.strip()
                                if x.isdigit():
                                    wl.append(int(x))
                            n_buy = 0
                            for it2 in il:
                                if it2.get("is_flag") == 1:
                                    continue
                                iid = it2.get("id")
                                if wl and iid not in wl:
                                    continue
                                try:
                                    r.cli.send(28600, {
                                        "line": ln, "index": ix,
                                        "action": 1,
                                        "ext_list": [{"type": 7,
                                                      "val1": it2.get("pos"),
                                                      "val2": 0}]})
                                except Exception:
                                    continue
                                got_b2 = _take(_drain(r.cli, 4.0))
                                for pc, items in sorted(got_b2.items()):
                                    it3 = items[-1]
                                    if pc == 28600:
                                        rr = it3
                                    elif pc in PUSH_CMDS:
                                        log(f"      {pc} {PUSH_CMDS[pc]} -> "
                                            f"{str(it3)[:110]}")
                                    acts.append({"cmd": pc, "reply": it3})
                                ok_n += 1 if (rr or {}).get("code") == 1 else 0
                                n_buy += 1
                                log(f"      ★ 商人购买 pos={it2.get('pos')} "
                                    f"id={iid} -> {rr}")
                                time.sleep(0.5)
                            # ★ 买完「离开」（type=8）
                            try:
                                r.cli.send(28600, {
                                    "line": ln, "index": ix, "action": 1,
                                    "ext_list": [{"type": 8, "val1": 0,
                                                  "val2": 0}]})
                                _take(_drain(r.cli, 3.0))
                            except Exception:
                                pass
                            log(f"      ★ 商人共买 {n_buy} 项")
                    elif et == 5:
                        # ★ 租借武將（LeaseHero）
                        #
                        # 客户端 `planesafk_hire_hero_window.lua:69`：
                        #   `sender28600(line, index, 1,
                        #       {{type=Proto_28600._9, val1=pos, val2=0}})`
                        #   ★ `type=9` = 租借选择武将id，`val1=pos`
                        #
                        # 我原来只发 `action=0`（请求）⇒ 没选 ⇒ 返回 None。
                        hr = (got.get(28622) or [{}])[-1] or {}
                        lp = hr.get("planes_load_partner") or []
                        log(f"      可租借武将 {len(lp)} 个："
                            f"{[(x.get('pos'), x.get('bid'), x.get('star')) for x in lp[:5]]}")
                        if lp and not dry:
                            # 按星级选最好的（star 降序）
                            best = max(lp, key=lambda x: (
                                x.get("star") or 0, x.get("lev") or 0))
                            bpos = best.get("pos")
                            try:
                                r.cli.send(28600, {
                                    "line": ln, "index": ix, "action": 1,
                                    "ext_list": [{"type": 9,
                                                  "val1": bpos, "val2": 0}]})
                            except Exception as e:
                                log(f"      发送失败 {type(e).__name__}: {e}")
                            got_h = _take(_drain(r.cli, 6.0))
                            for pc, items in sorted(got_h.items()):
                                it = items[-1]
                                if pc == 28600:
                                    rr = it
                                elif pc in PUSH_CMDS:
                                    log(f"      {pc} {PUSH_CMDS[pc]} -> "
                                        f"{str(it)[:110]}")
                                acts.append({"cmd": pc, "reply": it})
                            log(f"      ★ 租借武将 pos={bpos} "
                                f"bid={best.get('bid')} "
                                f"star={best.get('star')} -> {rr}")
                    else:
                        rr = {"code": 1, "msg": "已交互"}

                # ④ 收推送（28606 更新位置/地图）
                got2 = _take(_drain(r.cli, 3.0))
                for pc, items in sorted(got2.items()):
                    if pc == 28606 and items:
                        mm = items[-1] or mm
                        acts.append({"cmd": 28606, "reply": items[-1]})
                        nl = (mm or {}).get("line")
                        ni = (mm or {}).get("index")
                        if (nl, ni) != (p_line, p_idx):
                            log(f"      ★ 28606 位置更新 ({p_line},{p_idx})"
                                f" -> ({nl},{ni})")
                    elif pc in PUSH_CMDS and pc != 28606:
                        acts.append({"cmd": pc, "reply": items[-1]})
                        log(f"      {pc} {PUSH_CMDS[pc]} -> "
                            f"{str(items[-1])[:100]}")

                good = bool(rr) and rr.get("code") == 1
                ok_n += 1 if good else 0
                msg = (rr or {}).get("msg") or ""
                # ★★★ 「上陣了已陣亡的夥伴」⇒ 用存活伙伴重布阵后重试

                if not good and "已陣亡" in msg:
                    log(f"    ({ln},{ix}) evt={eid}={etn} ⚠️ {msg}")
                    log("      ⇒ 用存活的伙伴重新布阵…")
                    okr, why, new_posi = _rebuild_alive(
                        r, r.cli, log, ftype=ftype, hallows=hallows_id)
                    if okr:
                        # ★★★ 关键：用**新阵容**重建 `ext`！
                        #   （实测 bug：不重建的话重试还是旧阵容 ⇒
                        #    服务端仍回「上陣了已陣亡的夥伴」）
                        ext = [{"type": 1, "val1": ftype or 14,
                                "val2": 0}]
                        if hallows_id:
                            ext.append({"type": 2, "val1": hallows_id,
                                        "val2": 0})
                        for p in new_posi:
                            ext.append({"type": 3, "val1": p.get("pos"),
                                        "val2": p.get("id")})
                        if bool(ps.get("skip_fight", False)):
                            ext.append({"type": 10, "val1": 0, "val2": 0})
                        log(f"      ★ 重建 ext_list {len(ext)} 项"
                            f"（{len(new_posi)} 人）")
                        # 重试一次
                        try:
                            r.cli.send(28600, {
                                "line": ln, "index": ix, "action": 1,
                                "ext_list": ext})
                        except Exception:
                            pass
                        g_retry = _take(_drain(r.cli, 10.0))
                        for pc, items in sorted(g_retry.items()):
                            it = items[-1]
                            if pc == 28600:
                                rr = it
                            elif pc in PUSH_CMDS:
                                log(f"      {pc} {PUSH_CMDS[pc]} -> "
                                    f"{str(it)[:100]}")
                            acts.append({"cmd": pc, "reply": it})
                        good = bool(rr) and rr.get("code") == 1
                        ok_n += 1 if good else 0
                        log(f"      ★ 重试 ({ln},{ix}) -> {rr}")
                    else:
                        log(f"      ✗ 重布阵失败：{why}")
                        # ★★★ 先试「用永恆晶石复活全部」再重试一次
                        if bool(ps.get("use_revive", True)):
                            log("      ⇒ 尝试用永恆晶石复活全部伙伴…")
                            rv_ok, rv_why = _revive_all(r, log)
                            if rv_ok:
                                okr2, why2 = _rebuild_alive(
                                    r, r.cli, log, ftype=ftype,
                                    hallows=hallows_id)
                                if okr2:
                                    # ★ 同样重建 ext
                                    ext = [{"type": 1,
                                            "val1": ftype or 14,
                                            "val2": 0}]
                                    if hallows_id:
                                        ext.append({"type": 2,
                                                    "val1": hallows_id,
                                                    "val2": 0})
                                    for p in (why2 if isinstance(
                                            why2, list) else []):
                                        ext.append({"type": 3,
                                                    "val1": p.get("pos"),
                                                    "val2": p.get("id")})
                                    if bool(ps.get("skip_fight", False)):
                                        ext.append({"type": 10, "val1": 0,
                                                    "val2": 0})
                                    try:
                                        r.cli.send(28600, {
                                            "line": ln, "index": ix,
                                            "action": 1, "ext_list": ext})
                                    except Exception:
                                        pass
                                    g3 = _take(_drain(r.cli, 10.0))
                                    for pc, items in sorted(g3.items()):
                                        it = items[-1]
                                        if pc == 28600:
                                            rr = it
                                        elif pc in PUSH_CMDS:
                                            log(f"      {pc} "
                                                f"{PUSH_CMDS[pc]} -> "
                                                f"{str(it)[:100]}")
                                        acts.append({"cmd": pc, "reply": it})
                                    good = bool(rr) and rr.get("code") == 1
                                    ok_n += 1 if good else 0
                                    log(f"      ★ 复活后重试 ({ln},{ix}) "
                                        f"-> {rr}")
                                    if good:
                                        fail_streak = 0
                                        acts.append({"cmd": 28600,
                                                     "reply": rr})
                                        time.sleep(0.5)
                                        continue
                            else:
                                log(f"      ✗ 复活失败：{rv_why}")
                        # 复活也不行 ⇒ 本层打不动了，退出
                        acts.append({"cmd": 28600, "reply": rr})
                        log(f"  ★ 无存活伙伴且复活不可用 ⇒ 本层打不动，结束")
                        break
                if not good and ("不能觸發" in msg or "參數錯誤" in msg):
                    log(f"    ({ln},{ix}) evt={eid}={etn} 跳过：{msg}")
                    # ★ 连败计数（本层打完时每格都会回这个）
                    fail_streak += 1
                    if fail_streak >= FAIL_LIMIT:
                        log(f"  ★ 连续 {fail_streak} 格不能操作"
                            f" ⇒ 本层已打完，提前结束（省时间）")
                        acts.append({"cmd": 28600, "reply": rr})
                        break
                else:
                    log(f"    ({ln},{ix}) evt={eid}={etn} 战力={cp} -> {rr}")
                    fail_streak = 0
                acts.append({"cmd": 28600, "reply": rr})
                time.sleep(0.5)
            log(f"  ★ 探索 {done} 格（{rounds} 轮）")

        # ③ 领通关宝箱 + 进下一层
        #
        # ★★★ 门禁（真服实测，第 2 层时发现）：
        #     `28604 floor=4` 回 **`通關寶箱還未領取`**
        #   ⇒ **必须先领本层宝箱，才能进下一层**。
        #
        # 客户端 `planesafk_main_window.lua:437-458`：
        #     ```lua
        #     function onClickBoxBtn()            -- 点宝箱
        #         if self.map_data.is_can_reward == 1 then
        #             controller:sender28605(self.map_data.floor)  -- 领
        #     function onClickHardBtn(index)      -- 点下一层
        #         controller:sender28604(self.map_data.floor + 1, 1)
        #     ```
        #
        # ★ 我原来的 bug：`next_floor` 只在 `can == 1` 分支里。
        #   但**宝箱已领过**时（`is_reward=1`，`can` 可能还是 1 或变 0）
        #   ⇒ 永远进不了下一层。
        #   ⇒ 改成：**`is_reward=1`（已领过）也允许进下一层**。
        chest_done = False
        if claim_box and can == 1 and not dry:
            b = r.send(28605, {"floor": floor}, secs=6)
            ok = bool(b) and b.get("flag") == 1
            ok_n += 1 if ok else 0
            log(f"  28605 领通关宝箱 -> {b}")
            acts.append({"cmd": 28605, "reply": b})
            chest_done = ok
            if not ok:
                log(f"        （{b.get('msg') if b else '无回包'}）")
        elif can != 1:
            log("  无通关宝箱可领（is_can_reward≠1）")

        # ★ 已领过（is_reward=1）也算「宝箱已处理」⇒ 可进下一层
        if got == 1:
            chest_done = True
            log("  宝箱已领过（is_reward=1）⇒ 允许进下一层")

        # ④ 进下一层（宝箱处理完才允许）
        if next_floor and chest_done and not dry:
            nf = r.send(28604, {"floor": (floor or 1) + 1,
                                "difficulty": 1}, secs=8)
            good_f = bool(nf) and nf.get("flag") == 1
            ok_n += 1 if good_f else 0
            log(f"  28604 进入下一层（floor={(floor or 1) + 1}）-> {nf}")
            acts.append({"cmd": 28604, "reply": nf})
            if good_f:
                # ★ 收新层地图推送
                gf = _take(_drain(r.cli, 4.0))
                for pc, items in sorted(gf.items()):
                    if pc == 28606:
                        nf2 = (items[-1] or {}).get("floor")
                        log(f"      ★ 已进入第 {nf2} 层")
                    elif pc in PUSH_CMDS:
                        log(f"      {pc} {PUSH_CMDS[pc]} -> "
                            f"{str(items[-1])[:100]}")
        elif next_floor and not chest_done and not dry:
            log("  跳过进下一层 —— 宝箱还没领（服务端会回"
                "「通關寶箱還未領取」）")

        # ⑤ 星际战令
        if claim_order:
            w = r.send(28616, {}, secs=8)
            if w:
                lst = w.get("list") or []
                log(f"  28616 战令 lev={w.get('lev')} 可领 {len(lst)} 档")
                if not dry:
                    for it in lst:
                        iid = it.get("id")
                        if it.get("award_status") == 1:
                            continue
                        rr = r.send(28617, {"id": iid}, secs=5)
                        good = bool(rr) and rr.get("flag") == 1
                        ok_n += 1 if good else 0
                        log(f"    28617 领档 {iid} -> {rr}")
                        acts.append({"cmd": 28617, "id": iid, "reply": rr})
                        time.sleep(0.4)

        # ⑥ 今日已领（仅供参考）
        t = r.send(28625, {}, secs=6)
        if t:
            log(f"  28625 今日已领 {len(t.get('item_list') or [])} 项")
            acts.append({"cmd": 28625, "reply": t})

        return TaskResult(True, ok_n,
                          f"{len(acts)} 步动作，成功 {ok_n}", acts,
                          idle=(ok_n == 0))

    return Task("interstellar", "星際開拓", "活动", run, probe=28603,
                desc="28601 进本 → 28603 查 → 28605 领宝箱；28616/28617 战令",
                need_team=False, default=False)


# ======================================================================
# ★ 陨落迷宫（adventure 206xx）
# ======================================================================
def mk_labyrinth():
    """陨落迷宫（试炼之门 id=5，50 级开启）。

    ★★ 机制（用户确认）：**每 2 天刷新一次**；
       **每次进入时阵容固定** —— 想换阵容**只能等 2 天刷新后的首次进入**。
       ⇒ 本任务的关键是「**在首次进入前把阵容设好**」，
         一旦本轮已开通（`20604` 出战列表非空），**再发 `20605` 会回
         「夥伴已設置完成」**，只能等下一轮。

    协议（子 agent 实测）：
        20600 {}                    本轮进度（is_all_finish / pass_id）
        20602 {}                    本层房间列表
        20604 {}                    ★ 出战 5 人及血量（空 = 本轮未开通）
        20605 {plist:[{id}×5]}      ★ 上阵（开通本轮）—— 唯一改阵容的机会
        20620 {room_id,action,ext_list}  挑战（action=1 → code=1 完成 / code=2 战斗）
        20607 {skill_id:2, val:房间id}   秒杀（=扫荡等价，驱魂药剂）
        20634 {}                    宝箱展示（kill_mon）
        20635 {id}                  领宝箱
        20609 {}                    药剂余量
        20611 {}                    可秒杀房间

    ★ 扫荡注意：`20620 action=3` 服务端**未实现**（恒「操作失敗」），
      等价语义由 `20607 skill_id=2`（驱魂药剂秒杀）承担。
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("labyrinth") or {}
        claim = bool(ps.get("claim_box", True))
        use_kill = bool(ps.get("use_kill", False))
        kill_times = int(ps.get("kill_times", 3) or 0)
        set_team = bool(ps.get("set_team", False))
        dry = bool(ps.get("dry_run", False))
        r = make_r(bot, log)
        acts, ok_n = [], 0

        # ★★ 服务端**主动推**的协议（`protos.json` 里 send=None/[]）
        LABY_PUSH = {
            20603: "服務端通知更新房間", 20606: "每一層結算",
            20609: "技能信息", 20620: "事件反饋",
            20621: "猜拳結果", 20622: "buff信息查看",
            20623: "答題信息", 20624: "怪物信息",
            20625: "獲得技能", 20627: "NPC對話序號",
            20628: "NPC對話結果", 20630: "寶箱打開結果",
            20631: "神秘商店事件",
        }

        def _laby_shop(r2, log2, acts2, ps2):
            """★ 神秘商店：20632 总览 → 20633 购买。

            ★ 用户原话：「遇到商店就点一下，才会记录到最后可购买里面」
            依据（`adventure_controller.lua:1160-1190`）：
                `20632 {}`      → 总览（`data.list`）
                `20633 {id}`    → 购买（`code=1` 成功）
            """
            sh = r2.send(20632, {}, secs=8)
            sl = (sh or {}).get("list") or []
            log2(f"      20632 神秘商店总览 {len(sl)} 项")
            acts2.append({"cmd": 20632, "reply": sh})
            budget = int(ps2.get("shop_budget", 0) or 0)
            want = str(ps2.get("shop_buy", "") or "").strip()
            wl = []
            for x in want.replace("，", ",").split(","):
                x = x.strip()
                if x.isdigit():
                    wl.append(int(x))
            spent = 0
            for it in sl:
                if not isinstance(it, dict):
                    continue
                iid = it.get("id")
                pay = int(it.get("pay_val") or 0)
                if it.get("is_buy") == 1:
                    continue
                if wl and iid not in wl:
                    continue
                if budget and spent + pay > budget:
                    log2(f"        跳过 id={iid}（{pay} 超预算 {budget}）")
                    continue
                rr2 = r2.send(20633, {"id": iid}, secs=6)
                g2 = bool(rr2) and rr2.get("code") == 1
                if g2:
                    spent += pay
                log2(f"        20633 买 id={iid} 付 {pay}"
                     f"(type={it.get('pay_type')}) -> {rr2}")
                acts2.append({"cmd": 20633, "reply": rr2})
                time.sleep(0.5)
            return spent

        def _laby_drain(cli, secs=4.0):
            """★ 收一段时间的包（只收不发）。"""
            out = {}
            t0 = time.time()
            while time.time() - t0 < secs:
                try:
                    for c, dd in cli.pump(seconds=0.5):
                        out.setdefault(c, []).append(dd)
                except Exception:
                    break
            return out

        # ① 查进度 + 房间
        p = r.send(20600, {}, secs=8)
        if p:
            log(f"  20600 进度 pass_id={p.get('pass_id')} id={p.get('id')} "
                f"room={p.get('room')} kill_boss={p.get('is_kill_boss')} "
                f"all_finish={p.get('is_all_finish')}")
            acts.append({"cmd": 20600, "reply": p})
        rm = r.send(20602, {}, secs=8)
        rooms = (rm or {}).get("room_list") or []
        if rooms:
            from collections import Counter
            cnt = Counter(x.get("status") for x in rooms)
            log(f"  20602 房间 {len(rooms)} 个，状态分布 {dict(cnt)}")
            acts.append({"cmd": 20602, "rooms": len(rooms)})

        # ② ★ 查本轮是否已开通（决定能否改阵容）
        tm = r.send(20604, {}, secs=7)
        plist = (tm or {}).get("partners") or (tm or {}).get("plist") or []
        opened = bool(plist)
        if opened:
            gd = None
            try:
                import gamedata as _gd
                gd = _gd
            except Exception:
                pass
            names = []
            for x in plist:
                if not isinstance(x, dict):
                    continue
                bid = x.get("bid")
                nm = ""
                if gd:
                    try:
                        nm = gd.partner_name(bid)
                    except Exception:
                        nm = ""
                hp, hpm = x.get("now_hp"), x.get("hp_max")
                names.append(f"{nm or bid}"
                             + (f"({hp}/{hpm})" if hp is not None else ""))
            log(f"  20604 ★ 本轮已开通，出战 {len(plist)} 人：{names}")
            log("         ⚠️ 阵容已固定 —— 想换只能等下一轮刷新后的首次进入")
            acts.append({"cmd": 20604, "reply": {"opened": True,
                                                 "n": len(plist)}})
        else:
            log("  20604 ★ 本轮未开通（出战为空）—— 现在是唯一能设阵容的时机")
            acts.append({"cmd": 20604, "reply": {"opened": False}})

        # ③ ★ 未开通时才上阵（首次进入）
        if set_team and not opened and not dry:
            # 从 11211 读当前阵容（通用布阵查询，type 见 MODES）
            f = None
            for mode_type in (6, 17, 1):
                f = r.send(11211, {"type": mode_type}, secs=6)
                if f and (f.get("pos_info") or []):
                    break
            pos = (f or {}).get("pos_info") or []
            plist_in = [{"id": x.get("id")} for x in pos
                        if x.get("id") is not None][:5]
            if not plist_in:
                log("  拿不到阵容，跳过上阵（可先在「布阵」页设好）")
            else:
                c = r.send(20605, {"plist": plist_in}, secs=8)
                good = bool(c) and (c.get("code") == 1
                                    or c.get("flag") == 1)
                ok_n += 1 if good else 0
                log(f"  20605 ★ 上阵 {len(plist_in)} 人（本轮已开通）-> {c}")
                acts.append({"cmd": 20605, "reply": c})
                if not good:
                    log("         （若回「夥伴已設置完成」，说明本轮已被别处开通）")
        elif set_team and opened:
            log("  跳过 20605 —— 本轮已开通，改了也会回「夥伴已設置完成」")

        #

        #   「那边也可以拿钻石，买资源什么的，
        #     遇到商店就点一下，**才会记录到最后可购买里面**」
        #
        # ★ 机制（源码 `adventure_shop_window.lua`，标题「冒險商店」）：
        #     `openRootWnd()` → `requestShopTotal()` → `20632 {}`
        #     → `handle20632` → `UpdateShopTotalEvent(data.list)`
        #   ⇒ **总店列表 = 「你遇到过的商店」的累积记录**。
        #     只有**在迷宫里点过商店事件**，商品才会进这个列表。
        #
        # ★ 独立于房间 ⇒ **任何时候都能查**（哪怕本轮已通关）。
        if bool(ps.get("shop", True)):
            sht = r.send(20632, {}, secs=8)
            stl = (sht or {}).get("list") or []
            log(f"  20632 ★ 冒险商店总店（最后可购买）{len(stl)} 项")
            for it in stl[:10]:
                log(f"      id={it.get('id')} bid={it.get('bid')} "
                    f"num={it.get('num')} 付 {it.get('pay_val')}"
                    f"(type={it.get('pay_type')}) "
                    f"{'已买' if it.get('is_buy') == 1 else '可买'}")
            acts.append({"cmd": 20632, "reply": sht})
            if not stl:
                log("      （空 ⇒ 本层还没遇到商店事件）")
            # 按预算/白名单买
            elif not dry:
                budget = int(ps.get("shop_budget", 0) or 0)
                wl = []
                for x in str(ps.get("shop_buy", "")
                             or "").replace("，", ",").split(","):
                    x = x.strip()
                    if x.isdigit():
                        wl.append(int(x))
                spent = 0
                for it in stl:
                    if it.get("is_buy") == 1:
                        continue
                    iid = it.get("id")
                    pay = int(it.get("pay_val") or 0)
                    if wl and iid not in wl:
                        continue
                    if budget and spent + pay > budget:
                        log(f"      跳过 id={iid}（{pay} 超预算 {budget}）")
                        continue
                    rr = r.send(20633, {"id": iid}, secs=6)
                    g2 = bool(rr) and rr.get("code") == 1
                    ok_n += 1 if g2 else 0
                    if g2:
                        spent += pay
                    log(f"      20633 买 id={iid} 付 {pay} -> {rr}")
                    acts.append({"cmd": 20633, "reply": rr})
                    time.sleep(0.5)

        # ★★★ ④.5 推进房间（20608）—— 用户问「能不能打到通关」
        #
        # 客户端 `adventure_controller.lua:72`：
        #     `20608 {room_id}` -- 進去指定房間
        #     `20606`           -- 每一層結算
        #     `20620 {room_id, action, ext_list}` -- 事件反饋
        #
        # ★ 机制：房间有 `status`/`lock`，只有**没锁且未完成**的能进。
        #   进去后服务端推 `20606`（结算）或 `20620`（事件）。
        #
        # ★ 房间状态（从 `20602` 回包实测）：
        #     `status` 0=未打 1=已完成 2=? ; `lock` 1=锁住
        advance = bool(ps.get("advance", True))
        max_rooms = int(ps.get("max_rooms", 12) or 12)
        if advance and rooms and not dry:
            done_rooms = set()
            for _ in range(max_rooms):
                # 重查房间（进度会变）
                rm2 = r.send(20602, {}, secs=8) or {}
                rl = rm2.get("room_list") or []
                todo = []
                for x in rl:
                    if not isinstance(x, dict):
                        continue
                    rid = x.get("id")
                    if rid is None or rid in done_rooms:
                        continue
                    if x.get("status") == 1:        # 已完成
                        continue
                    if x.get("lock") == 1:          # 锁住（前面没打完）
                        continue
                    todo.append(x)
                if not todo:
                    log(f"  ★ 没有可进的房间了（共试 {len(done_rooms)} 个）")
                    break
                # 优先打 boss 房（evt_id 非 0 且有怪）
                todo.sort(key=lambda x: (
                    0 if (x.get("evt_id") or 0) else 1, x.get("id") or 0))
                rx = todo[0]
                rid = rx.get("id")
                done_rooms.add(rid)
                # 先试秒杀（有药剂就秒），否则正常进
                rr = r.send(20608, {"room_id": rid}, secs=10)
                good = bool(rr) and rr.get("code") == 1
                ok_n += 1 if good else 0
                msg = (rr or {}).get("msg") or ""
                log(f"    20608 进房间 {rid}（evt={rx.get('evt_id')} "
                    f"status={rx.get('status')}）-> {rr}")
                acts.append({"cmd": 20608, "reply": rr})
                if not good:
                    if msg:
                        log(f"          （{msg}）")
                    continue
                # ★★ ④.7 处理该房间的**非战斗事件**（用户要的：
                #     「那边也可以拿钻石，买资源什么的，
                #       遇到商店就点一下，才会记录到最后可购买里面」）
                #
                # 依据（`adventure_controller.lua`）：
                #   `AdventureEvenHandleType = {requst=0, handle=1,
                #                               refresh=2, hook=3}`
                #   ⇒ `action=1` = **确认操作**
                #   各事件 ext_list（`evt_view/*.lua` 实测）：
                #     宝箱(4)   {{type=1, val=0}}
                #     猜拳(3)   {{type=2, val=idx}×2}
                #     商店(14)  {{type=1, val=item_id}}
                #     effect(10) {}
                #     NPC(6/13) {{type=1, val=...}}
                evt_id = rx.get("evt_id") or 0
                # 事件类型从 `20602` 房间的 `evt_id` 推（实测是配置 id）
                # ★ 先发一次 `action=1` + 空 ext 试（大部分事件这样就行）
                if evt_id and not dry:
                    # ① 先请求一次（requst=0）拿事件内容
                    rq = r.send(20620, {"room_id": rid, "action": 0,
                                        "ext_list": []}, secs=8)
                    if rq is not None:
                        log(f"      20620 requst room={rid} -> "
                            f"{str(rq)[:110]}")
                        acts.append({"cmd": 20620, "reply": rq})
                    # ★★★ ② 按**事件类型**构造 `ext_list`（权威格式）
                    #
                    #   ## 猜拳（`adventure_evt_fighterguess_view.lua` 原文）
                    #   ```lua
                    #   table.insert(self.ext_list, { type = 1, val = index })  -- 出拳 1/2/3
                    #   table.insert(self.ext_list, { type = 2, val = index })  -- 下注 1..4
                    #   if count >= 2 then send20620(id, handle, ext_list) end
                    #   ```
                    #   ## 答题（`adventure_evt_answer_view.lua:228` 原文）
                    #   ```lua
                    #   local ext_list = { { type = 1, val = btn.index } }
                    #   ```
                    _ext = []
                    _et = 0
                    # 从事件配置拿类型（evt_id 就是配置 id）
                    try:
                        import game_info as _GI
                        _cf = _GI.adventure_evt(evt_id) or {}
                        _et = int(_cf.get("evt_type") or 0)
                    except Exception:
                        _et = 0
                    # 兜底：从 20620 requst 回包猜
                    if not _et and isinstance(rq, dict):
                        _s = str(rq)
                        if "猜拳" in _s or "下注" in _s:
                            _et = 3
                        elif "答題" in _s or "答题" in _s:
                            _et = 5

                    if _et == 3:
                        # ★ 猜拳：{type:1,val:拳} + {type:2,val:档}
                        #   拳 1/2/3 随便（无规律，服务端摇）
                        #   档位按用户偏好（默认最大档 4 = 200 钻）
                        _bet = int(ps.get("mora_bet", 4) or 4)
                        _fist = int(ps.get("mora_fist", 1) or 1)
                        _bets = ([_bet] if _bet else [1, 2, 3, 4])
                        _ok_mora = False
                        for _b in _bets:
                            for _f in (1, 2, 3):
                                _ext = [{"type": 1, "val": _f},
                                        {"type": 2, "val": _b}]
                                hd = r.send(20620, {"room_id": rid,
                                                    "action": 1,
                                                    "ext_list": _ext},
                                            secs=10)
                                good2 = bool(hd) and hd.get("code") == 1
                                ok_n += 1 if good2 else 0
                                log(f"      20620 猜拳 拳{_f} 注{_b} "
                                    f"-> {hd}")
                                acts.append({"cmd": 20620, "reply": hd})
                                if good2:
                                    _ok_mora = True
                                    break
                                time.sleep(0.4)
                            if _ok_mora:
                                break
                        hd = hd if _ok_mora else None
                    elif _et == 5:
                        # ★ 答题：{type:1,val:选项}（1/2/3/4 随便试）
                        hd = None
                        for _c in (1, 2, 3, 4):
                            hd = r.send(20620, {"room_id": rid,
                                                "action": 1,
                                                "ext_list": [{"type": 1,
                                                              "val": _c}]},
                                       secs=10)
                            good2 = bool(hd) and hd.get("code") == 1
                            ok_n += 1 if good2 else 0
                            log(f"      20620 答题 選項{_c} -> {hd}")
                            acts.append({"cmd": 20620, "reply": hd})
                            if good2:
                                break
                            time.sleep(0.4)
                    else:
                        # 其它事件：先空 ext（宝箱/NPC/effect 等）
                        hd = r.send(20620, {"room_id": rid, "action": 1,
                                            "ext_list": []}, secs=10)
                        good2 = bool(hd) and hd.get("code") == 1
                        if not good2 and _et:
                            # 兜底：试 {type:1,val:0}
                            hd = r.send(20620, {"room_id": rid,
                                                "action": 1,
                                                "ext_list": [{"type": 1,
                                                              "val": 0}]},
                                       secs=10)
                            good2 = bool(hd) and hd.get("code") == 1
                        ok_n += 1 if good2 else 0
                        log(f"      20620 handle room={rid} "
                            f"(evt_type={_et}) -> {hd}")
                        acts.append({"cmd": 20620, "reply": hd})
                    # ③ 收事件窗口推送（20621 猜拳 / 20623 答题 /
                    #    20630 宝箱 / 20631 商店 / 20627 NPC对话）
                    got_e = _laby_take(_drain(r.cli, 3.0))
                    for pc, items in sorted(got_e.items()):
                        nm = LABY_PUSH.get(pc)
                        if not nm:
                            continue
                        it = items[-1]
                        log(f"        {pc} {nm} -> {str(it)[:120]}")
                        acts.append({"cmd": pc, "reply": it})
                        # ★ 宝箱打开结果 ⇒ 直接给东西
                        if pc == 20630:
                            il = (it or {}).get("items") or []
                            if il:
                                log(f"          ★ 宝箱开出："
                                    f"{[(x.get('bid'), x.get('num')) for x in il[:6]]}")
                        # ★ 神秘商店事件 ⇒ 拉总览并买
                        if pc == 20631 and bool(ps.get("shop", False)):
                            _laby_shop(r, log, acts, ps)

                # 收服务端推送（20606 结算 / 20620 事件 / 20630 宝箱）
                got = _laby_take(_drain(r.cli, 4.0))
                for pc, items in sorted(got.items()):
                    nm = LABY_PUSH.get(pc)
                    if not nm:
                        continue
                    it = items[-1]
                    log(f"      {pc} {nm} -> {str(it)[:120]}")
                    acts.append({"cmd": pc, "reply": it})
                    # ★ 宝箱打开结果（20630）⇒ 直接给东西，不用再领
                    if pc == 20606:
                        il = (it or {}).get("items_list") or []
                        if il:
                            log(f"        ★ 本层结算："
                                f"{[(x.get('bid'), x.get('num')) for x in il[:6]]}")
                time.sleep(0.6)
            # 查最终进度
            p2 = r.send(20600, {}, secs=8)
            if p2:
                log(f"  20600 最终 pass_id={p2.get('pass_id')} "
                    f"all_finish={p2.get('is_all_finish')}")
                acts.append({"cmd": 20600, "reply": p2})

        # ★★ ④.6 神秘商店（20632 总览 / 20633 购买）
        #
        # 客户端 `adventure_controller.lua:92-93`：
        #     `20632`          -- 神秘商店總覽
        #     `20633 {id}`     -- 神秘商店購買

        #   ⇒ 先 `20632` 拿总览，再按预算买
        if bool(ps.get("shop", False)) and not dry:
            sh = r.send(20632, {}, secs=8)
            sl = (sh or {}).get("list") or []
            log(f"  20632 神秘商店 {len(sl)} 项")
            acts.append({"cmd": 20632, "reply": sh})
            budget = int(ps.get("shop_budget", 0) or 0)
            want_ids = str(ps.get("shop_buy", "") or "").strip()
            wl = []
            for x in want_ids.replace("，", ",").split(","):
                x = x.strip()
                if x.isdigit():
                    wl.append(int(x))
            spent = 0
            for it in sl:
                if not isinstance(it, dict):
                    continue
                iid = it.get("id")
                pay = it.get("pay_val") or 0
                ptype = it.get("pay_type")
                if wl and iid not in wl:
                    continue
                if budget and spent + pay > budget:
                    log(f"    跳过 id={iid}（{pay} 超预算 {budget}）")
                    continue
                rr = r.send(20633, {"id": iid}, secs=6)
                good = bool(rr) and rr.get("code") == 1
                ok_n += 1 if good else 0
                if good:
                    spent += pay
                log(f"    20633 买 id={iid} 付 {pay}(type={ptype}) -> {rr}")
                acts.append({"cmd": 20633, "reply": rr})
                time.sleep(0.5)

        # ④ 宝箱状态
        b = r.send(20634, {}, secs=6)
        kill_mon = (b or {}).get("kill_mon")
        boxes = (b or {}).get("list") or []
        log(f"  20634 kill_mon={kill_mon} 宝箱 {len(boxes)} 个")
        acts.append({"cmd": 20634, "reply": b})

        # ⑤ 领已达标的宝箱
        if claim and not dry:
            for bx in boxes:
                if bx.get("status") == 1:
                    rr = r.send(20635, {"id": bx.get("id")}, secs=5)
                    good = bool(rr) and rr.get("code") == 1
                    ok_n += 1 if good else 0
                    log(f"    20635 领宝箱 {bx.get('id')} -> {rr}")
                    acts.append({"cmd": 20635, "id": bx.get("id"), "reply": rr})
                    time.sleep(0.4)

        # ④ 秒杀（用驱魂药剂，等价扫荡）
        if use_kill and kill_times > 0 and not dry:
            sk = r.send(20609, {}, secs=6)
            if sk:
                for it in (sk.get("skill_list") or []):
                    if it.get("bid") == 2:
                        log(f"  20609 驱魂药剂余量 {it.get('num')}")
            mg = r.send(20611, {}, secs=6)
            targets = [x.get("id") for x in ((mg or {}).get("room_list") or [])]
            log(f"  20611 可秒杀 {len(targets)} 个：{targets[:8]}")
            for i, rid in enumerate(targets[:kill_times]):
                rr = r.send(20607, {"skill_id": 2, "val": rid}, secs=6)
                good = bool(rr) and rr.get("code") == 1
                ok_n += 1 if good else 0
                log(f"    20607 秒杀房间 {rid} -> {rr}")
                acts.append({"cmd": 20607, "room": rid, "reply": rr})
                time.sleep(0.8)

        return TaskResult(True, ok_n,
                          f"{len(acts)} 步，成功 {ok_n}", acts,
                          idle=(ok_n == 0))

    return Task("labyrinth", "隕落迷宮", "活动", run, probe=20600,
                desc="★ 每 2 天刷新，阵容在首次进入时固定 —— "
                     "勾「上阵」可在本轮未开通时设好阵容（唯一机会）。"
                     "20600/20602 查 → 20634/20635 领宝箱；"
                     "扫荡用 20607 秒杀（20620 action=3 服务端不支持）",
                need_team=True, default=False)


# ======================================================================
# ★ 四个秘境（子 agent 实测打通）
# ======================================================================

def mk_gemrealm():
    """One bounded engine; unknown mutation results never fall back or replay."""
    def run(bot, ctx):
        ps = (ctx.get("params") or {}).get("gemrealm")
        if isinstance(ps, dict) and "caretaker" in ps:
            if ps["caretaker"] is not True:
                return TaskResult(False, 0, "宝石托管开关无效")
            from gem_care import run_gem_care
            return run_gem_care(make_r(bot, ctx.get("log")), ps.get("rules"),
                                ctx.get("log"), ctx.get("stop"))
        from gemrealm_run import run_task
        log = ctx.get("log", print)
        return run_task(make_r(bot, log), (ctx.get("params") or {}).get("gemrealm"),
                        log, ctx.get("stop"))

    return Task("gemrealm", "寶石秘境", "活动", run, probe=30704,
                desc="五房筛选目标；按预算挑战并独立确认，未知结果不重发",
                need_team=False, default=False)


def mk_festival():
    """★★★ 盛典活動（元宵冒險 / 逐浪之夏 / 松果大作戰，24810~24812）。

    ## ★ 权威身份（`action_constants.lua:211`）
    ```lua
    yuanzhen_adventure = 93018,   --元宵冒險、逐浪之夏、松果大作戰
    limit_yuanzhen     = 93017,   --元宵兌換
    ```
    ⇒ `16601` 里叫「**盛典活躍挑戰**」的 bid=93018，就是**换皮的元宵冒險**
    （名字随季节活动变）

    ## 协议（`action_controller.lua` 注释原文）
    ```
    24810 {}      元宵冒險-數據 → {quest_list:[{id,finish,progress}], camp_id}
    24811         推送任務
    24812 {id}    ★ 完成任務（提交）→ {code,msg,id}
    24813 {}      試煉之境-數據
    ```

    ## ★★★ 钻石在哪（配置表原文，共 264 条）
    `config/holiday_lanterm_adventure_data.lua`：
    ```lua
    ["26002_202"] = {title="潛心修行", desc="每日獲取100活躍度", award={{3,50}}}
    ["27010_303"] = {title="夏日新裝", desc="觀看「水色悠夢」皮膚預覽",
                     award={{3,100}}}
    ```
    物品 id **3 = 鑽石**（`item_data1.lua:1820`）

    ## ★★ finish 语义（同 `TaskConst.task_status`）
    ```
    0=進行中   1=可提交（★只提这个）   2=已提交   3=已過期
    ```

    ## ★★★ 安全边界
    **只提交 `finish==1`**；服务端回「任務未完成」立刻停。
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("festival") or {}
        from festival_runtime import run_festival
        from query_runtime import QueryReader
        return run_festival(QueryReader(make_r(bot, log), ctx.get("stop")), ps, log)

    return Task("festival", "盛典活躍挑戰", "活动", run, probe=24810,
                desc="按当前活动批次查询任务；只领取已完成的免费奖励并独立复查，不消耗钻石",
                need_team=False, default=False)

def mk_giftcode():
    def run(bot, ctx):
        import gift_code
        log = ctx.get("log", print)
        return gift_code.run_giftcodes(make_r(bot, log),
                                      (ctx.get("params") or {}).get("giftcode"),
                                      log, ctx.get("stop"))
    return Task("giftcode", "★ 禮包碼", "资源", run, probe=None,
                desc="只兑换已提供的码；预览不发包，未知结果停止，不探测或猜测礼包码",
                default=False)


def _legacy_mk_giftcode():
    """★★★ 禮包碼兌換（`10945`）。

    ## 用户要求（原话）
    > 「话说你能跑这种礼包码吗，看看有没有内部码什么的」

    ## ★ 协议（`role_system_set_panel.lua:283` 原文）
    ```lua
    function RoleSystemSetPanel:onExchangeBtn()
        local text = string.gsub(str, "\n", "")
        controller:sender10945(text)          -- ★ 礼包码 = 10945
    end

    function RoleController:sender10945(card_id)
        local protocal = {}
        protocal.card_id = card_id            -- string
        self:SendProtocal(10945, protocal)
    end
    ```
    ```
    10945 {card_id: string} -> {code, msg}
       code=1  "領取成功"                   ★
       code=0  "已经领取过该礼包" / "礼包码不存在"
    ```

    ## ★ 实测（真服 2026-10-18）
    ```
    NSVUHCNE -> code=1 領取成功   （+450 钻/号）
    NSWRKT3F -> code=1 領取成功   （+450 钻/号）
    NSVIP666 -> code=0 已经领取过该礼包（存在，早期推广码）
    13 个号 × 2 码 = 24 次成功，合计 **+10,800 钻**
    ```

    ## ★ 内部码探测结果
    客户端里**没有硬编码礼包码**（`gift_data.lua` 是礼包配置，
    `invite_code_data.lua` 是邀请码）。礼包码由**服务端**校验。
    试探 63 个常见组合，只有 `NSVIP666` 存在（已全服领完）。

    ## ★ 码库来源（按优先级合并去重）
    ```
    ① gift_codes.json          程序内维护的码库（`gift_code.py --add`）
    ② giftcodes.txt            纯文本，**一行一个码**（兼容用户自己贴）
    ③ 参数 codes               手填，逗号/空格/换行分隔
    ④ 参数 codes_file          指定任意路径的文本文件
    ```
    ★ 为什么加 txt：原来只能靠 `gift_codes.json`（要 python 命令改），
      用户手上有一堆码时直接存个 txt 丢进来最省事。
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        r = make_r(bot, log)
        ps = (ctx.get("params") or {}).get("giftcode") or {}
        extra = str(ps.get("codes") or "").strip()
        dry = bool(ps.get("dry_run", True))
        codes = []
        src = []
        try:
            import gift_code as GC
            codes = list(GC.load_codes())
            src.append(f"json {len(codes)}")
        except Exception:
            codes = ["NSVUHCNE", "NSWRKT3F"]
            src.append("内置 2")
        # ★ ② txt 批量（giftcodes.txt 或参数指定路径），一行一个码
        for path in _giftcode_files(ps.get("codes_file")):
            try:
                n0 = len(codes)
                for ln in open(path, encoding="utf-8", errors="replace"):
                    c = ln.strip().strip(",;\"'")
                    if not c or c.startswith("#"):
                        continue
                    u = c.upper()
                    if u not in codes:
                        codes.append(u)
                src.append(f"{os.path.basename(path)} +{len(codes) - n0}")
            except Exception as e:
                log(f"    (读 {path} 失败 {type(e).__name__}: {e})")
        # ★ ③ 额外码（用户手填，逗号/空格/换行分隔）
        n1 = len(codes)
        if extra:
            for c in re.split(r"[,;\s]+", extra):
                u = c.strip().upper()
                if u and u not in codes:
                    codes.append(u)
            src.append(f"手填 +{len(codes) - n1}")
        if not codes:
            return TaskResult(True, 0, "码库为空", idle=True)
        log(f"    码库 {' / '.join(src)} ⇒ 合计 {len(codes)} 个码")
        log(f"    {codes}")
        acts = []
        ok_n = 0
        fails = []
        for code in codes:
            if dry:
                log(f"    (dry) 将兑换 {code}")
                continue
            try:
                rr = r.send(10945, {"card_id": code}, secs=10)
            except Exception as e:
                fails.append(f"{code}:{type(e).__name__}")
                continue
            c = (rr or {}).get("code")
            m = (rr or {}).get("msg") or ""
            if c in (1, 256):
                ok_n += 1
                log(f"    ✔ {code} -> {m}")
            else:
                fails.append(f"{code}:{m[:12]}")
                log(f"    · {code} -> {m}")
            acts.append({"cmd": 10945, "reply": rr})
            time.sleep(1.1)
        if dry:
            return TaskResult(True, 0, f"dry：{len(codes)} 个码", acts,
                              idle=True)
        if ok_n == 0:
            return TaskResult(True, 0,
                              f"无可兑换（{len(fails)} 个失败）", acts,
                              idle=True)
        return TaskResult(True, ok_n, f"兑换 {ok_n}/{len(codes)} 个成功",
                          acts)

    return Task("giftcode", "★ 禮包碼", "资源", run, probe=10945,
                desc="★ 用户要求：「你能跑这种礼包码吗」。"
                     "10945 {card_id} → 兑换礼包码。"
                     "实测 NSVUHCNE / NSWRKT3F 各 +450 钻/号。"
                     "★ NSVIP666 也有效（早期推广码，多号已领）。"
                     "★ 码库合并 order：gift_codes.json → giftcodes.txt"
                     "（一行一码）→ 手填 → codes_file",
                need_team=False, default=False)


def _giftcode_files(explicit=""):
    """礼包码文本文件候选（`giftcodes.txt` + 参数指定的那个）。"""
    here = os.path.dirname(os.path.abspath(__file__))
    out = []
    for c in (os.path.join(here, "giftcodes.txt"),
              os.path.join(here, "gift_codes.txt")):
        if os.path.exists(c):
            out.append(c)
    e = str(explicit or "").strip()
    if e:
        if not os.path.isabs(e):
            e = os.path.join(here, e)
        if os.path.exists(e) and e not in out:
            out.append(e)
    return out


def mk_crossladder():
    """Use existing 跨服天梯 attempts, never buy or mistake refresh for claims."""
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("crossladder") or {}
        try:
            import cross_ladder as CL
            res = CL.run_ladder(
                make_r(bot, log), bot, log, want=ps.get("times", 10),
                dry=ps.get("dry_run", False), stop=ctx.get("stop"))
        except Exception as e:
            return TaskResult(False, 0, type(e).__name__)
        return TaskResult(res["ok"], res["fights"], res["msg"],
                          res["evidence"], idle=res["idle"])

    return Task("crossladder", "跨服天梯", "战斗", run, probe=24312,
                desc="跨服天梯开放状态以服务端为准。只用现有挑战次数，"
                     "从名次更高的非本人对手中优先挑战低战力；独立确认结算和次数。"
                     "不买次数、不刷新对手、不改阵容；结果未知即停，不重发。",
                need_team=False, default=False)


def mk_gapscan():
    """Read daily objectives and team-arena status without gameplay requests."""
    def run(bot, ctx):
        from daily_runtime import daily_snapshot, chest_snapshot, TIERS
        from pvp_runtime import Session, team_state
        log = ctx.get("log", print)
        reader = make_r(bot, log)
        records, failures = [], []
        try:
            objectives = daily_snapshot(reader)
            for qid, row in sorted(objectives.items()):
                if row["finish"] == 0:
                    progress = ", ".join(f"{p['value']}/{p['target']}" for p in row["progress"])
                    text = f"{row['name']}：未完成" + (f"（{progress}）" if progress else "")
                elif row["finish"] == 1:
                    text = f"{row['name']}：可领取"
                else:
                    continue
                records.append({"kind": "daily", "id": qid, "detail": text})
                log("  " + text)
        except Exception as error:
            failures.append("日常任务：" + str(error))
        try:
            claimed = chest_snapshot(reader)
            missing = [tier for tier in TIERS if tier not in claimed]
            text = "未领取的活跃宝箱：" + ("/".join(map(str, missing)) if missing else "无")
            records.append({"kind": "chests", "claimed": claimed, "detail": text})
            log("  " + text)
        except Exception as error:
            failures.append("活跃宝箱：" + str(error))
        try:
            session = Session(reader, ctx.get("stop"))
            info = team_state(session.codec, 27220, session.request(27220))
            from pvp_modes import AT_STATE
            text = f"组队竞技场：{AT_STATE[info['state']]}，剩余次数 {info['count']}，可领宝箱 " + str(
                sum(row["status"] == 1 for row in info["award_list"]))
            records.append({"kind": "teamarena", "state": info["state"], "count": info["count"],
                            "signed": info["is_sign"], "detail": text})
            log("  " + text)
        except Exception as error:
            failures.append("组队竞技场：" + str(error))
        for failure in failures:
            log("  查询失败：" + failure)
        return TaskResult(not failures, 0,
                          f"只读检查：发现 {len(records)} 项状态，查询失败 {len(failures)} 项",
                          records)

    return Task("gapscan", "查漏补缺（只读）", "活跃度", run, probe=10400,
                desc="查询日常任务、活跃宝箱和组队竞技场状态，不执行或领取", default=False)


def mk_goldtouch():
    """ExchangeWindow's free point-gold, never the unrelated treasure lottery."""
    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("goldtouch")
        return rewards.run_point_gold(make_r(bot, log), ps, log, ctx.get("stop"))

    return Task("goldtouch", "每日點金", "资源", run, probe=23606,
                desc="只领取面板价格为零的免费次数，每次复查；不使用付费档或探宝",
                default=False)


def mk_crossarena():
    """Reach today's five participations using existing tickets and verified chests."""
    def run(bot, ctx):
        log = ctx.get("log", print)
        r = make_r(bot, log)
        ps = (ctx.get("params") or {}).get("crossarena") or {}
        try:
            import cross_arena as CA
            res = CA.run_arena(r, bot, log, want=ps.get("times", 5),
                               dry=ps.get("dry_run", False), stop=ctx.get("stop"))
        except Exception as e:
            return TaskResult(False, 0, f"{type(e).__name__}: {e}")
        return TaskResult(res["ok"], res["fights"] + res["resumed"] + len(res["awards"]), res["msg"], [res],
                          idle=res["idle"])

    return Task("crossarena", "跨服競技", "战斗", run, probe=25600,
                desc="周二/四/六开放，以服务端状态为准；只补足今日累计 5 次："
                     "1次=勇者印記×100 / 3次=×200 / 5次=×200+高級芯核×1。"
                     "使用现有挑战券和已保存阵容，不购买、不改阵；逐档复查已领状态。",
                need_team=False, default=False)


def mk_festivalclaim():
    """★★★ 活動總領獎（三套协议一次跑完）。

    ## 用户要求
    > 「那你集成到gui界面了没」→「可以」（要独立任务，不要只藏在 actchain）

    ## 三套协议（全部真服实测）

    ### ① 盛典活躍挑戰（`24810` / `24812`）
    ```
    24810 {}      -> {quest_list:[{id, finish, end_time, progress}]}
    24812 {id}    -> {code, msg, id}    ★ 领取
    finish: 0=未完成 1=**可领** 2=已领
    ```
    抓包来源：`cele.cap`(24MB) / `c2.cap`(118MB)，接管 MuMu 从
    「首页 → 夏日盛典 → 活躍挑戰」点进去抓的。
    实测：可领 7 条 → 全 `code=1` → 钻石 **+200**

    ### ② 簽到好禮类（`16602` / `16603` / `16604`）
    ```
    16602 {}                    -> {holiday_list:[{bid, can_get_num}]}
    16603 {bid}                 -> {aim_list:[{aim, aim_str, status, item_list}]}
    16604 {bid, aim, arg:0}      -> {code, msg}    ★ 领取
    status: 0=未达成 1=**可领** 2=已领
    ```
    实测：`991027 簽到好禮` aim=1/2/3 全 `code=1` → 钻石 **+300**

    ### ③ 挂機獎勵（`13017` / `13018`）
    ```
    13017 {} -> {hook_time, list:[{bid, num}]}
    13018 {} -> {code}                 ★ 一键领
    ```
    实测：`hook_time 43200`（12h 满）→ **0**
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("festivalclaim") or {}
        from query_runtime import QueryReader, PinnedTaskBot
        import task_runner as TR
        done, records, reader = 0, [], None
        try:
            if not isinstance(ps, dict) or any(
                    key in ps and type(ps[key]) is not bool
                    for key in ("dry_run", "do_festival", "do_holiday", "do_hook")):
                raise ValueError("活動總領獎开关必须为布尔值")
            reader = QueryReader(make_r(bot, log), ctx.get("stop"))
            pinned = PinnedTaskBot(bot, reader, log)
            dry = ps.get("dry_run", False)
            for switch, key in (("do_festival", "festival"), ("do_holiday", "actclaim"),
                                ("do_hook", "hangji")):
                reader.check()
                if not ps.get(switch, True):
                    continue
                params = dict(ctx.get("params") or {})
                options = dict(params.get(key) or {}, dry_run=dry)
                if key == "actclaim":
                    catalog = reader.send(16601, secs=6)
                    if (not isinstance(catalog, dict)
                            or any(not isinstance(name, str) or name.startswith("_") for name in catalog)):
                        raise ValueError("活动列表未确认，未领取")
                    rows = TR._id_rows(catalog, "holiday_list", "bid")
                    options["bids"] = [bid for bid in rows if bid != 93018]
                    options["generic_only"] = False
                params[key] = options
                task = mk_festival() if key == "festival" else TR.build_tasks()[key]
                result = task.run(pinned, dict(ctx, params=params, stop=reader.stop))
                done += result.done
                records.append({"key": key, "ok": result.ok, "done": result.done,
                                "detail": result.detail, "operations": result.replies})
                reader.check()
                if not result.ok:
                    return TaskResult(False, done, result.detail, records)
            return TaskResult(True, done, f"活動總領獎：独立确认 {done} 项", records,
                              skipped=dry, idle=not dry and done == 0)
        except Exception as error:
            detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
            return TaskResult(False, done, "活動總領獎未完成：" + detail, records)

    return Task("festivalclaim", "★ 活動總領獎", "活动", run,
                probe=24810,
                desc="三套一起领：① 盛典活躍挑戰 24810→24812"
                     "（finish==1）② 簽到好禮 16602→16603→16604"
                     "（status==1）③ 挂機獎勵 13017→13018。"
                     "★ 用户要求：「秋日盛典里面的日常任务也没帮我领」",
                need_team=False, default=False)


def _legacy_mk_heavenruins():
    """★★★ 遺跡探索（`game/heaven/`，25200~25231）。

    ## ★ 权威出处（C 端原文）

    `config/dailyplay_data.lua :: data_exerciseactivity[8]`：
    ```lua
    [8] = {id=8, name="遺跡探索", activate={{'world_lev',110},{'lev',105}},
           desc="全天開放，參與獲戰鬥義肢", val={{17193,28}},
           lock_desc="105級 且 世界等級110級 開啟 或 只需個人達120級開啟",
           goto_id=8, activate_2={{'lev',120}}, pic_name="txt_cn_activity_item_18"}
    ```

    ## ★★★ 真服实测

    ```
    25200: count=2  buy_count=0  max_dun_id=10480
           chapter_info: list[48]   ← ★ **48 章**（用户说的对）
    25219: recruit_list: [
             {group_id:2, free_times:1, baodi_count:3,  day_count:0},
             {group_id:1, free_times:1, baodi_count:11, day_count:0}]
           ← ★ **每组每天 1 次免费抽**（用户说的「每天1次免费抽战体」对）
    ```

    ## 协议（`heaven_controller.lua` 注释原文）

    ```
    25200 {}      天界基礎數據（章节+次数）
    25201 {id}    某一章節數據
    25205 {id,order_id}  挑戰關卡
    25208 {id,order_id}  掃蕩
    25215 {id,award_id}  ★ 領取章節獎勵
    25217 {group_id,times,recruit_type}  ★ 神裝抽獎
    25219 {}      神裝相關數據
    25231 {group_id,id}  ★ 領取保底禮包
    ```

    ## ★★★ 安全边界（只抽免费）

    `HeavenConst.Dial_Way = {Free=1, Item=2, Gold=3}`
    ⇒ **只用 `recruit_type=1`（免費）**，`free_times<=0` 就**不抽**。
    **绝不用道具/元宝抽。**
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("heavenruins") or {}
        dry = bool(ps.get("dry_run", False))
        claim = bool(ps.get("claim_award", True))
        draw = bool(ps.get("free_draw", True))
        sweep = bool(ps.get("sweep", False))
        max_sweep = int(ps.get("max_sweep", 3) or 3)
        max_draw = int(ps.get("max_draw", 2) or 2)
        r = make_r(bot, log)
        acts = []
        try:
            import heaven_ruins as HR
        except Exception as e:
            return TaskResult(False, 0, f"缺 heaven_ruins: {e}")

        base = r.send(25200, {}, secs=8)
        if not base:
            return TaskResult(True, 0, "25200 无回包（功能未开放）",
                              acts, idle=True)
        acts.append({"cmd": 25200, "reply": base})
        chs = base.get("chapter_info") or []
        log(f"  25200 章节 {len(chs)} 个，剩余挑战次数 "
            f"{base.get('count')}，max_dun_id={base.get('max_dun_id')}")

        ok_n = 0
        stopped_by = ""

        # ---- ① 章节奖励 ----
        if claim:
            todo = HR.chapter_plan(base)
            # ★ flag==1「可領取」才算能领（0=未達成 / 2=已領取 都不领）
            log(f"  章节可领奖励 {len(todo)} 个（flag==1 可領取）")
            if todo and dry:
                log(f"    (dry) 将领: {todo[:8]}")
            for cid, aid, tier in (todo if not dry else []):
                rr = r.send(25215, {"id": cid, "award_id": aid}, secs=8)
                good = bool(rr) and rr.get("code") == 1
                ok_n += 1 if good else 0
                log(f"    25215 第{cid}章 {tier} -> "
                    f"code={(rr or {}).get('code')}")
                acts.append({"cmd": 25215, "reply": rr})
                if good:
                    time.sleep(0.5)

        # ---- ② 免费抽神裝（★ 只抽免费）----
        if draw:
            t19 = r.send(25219, {}, secs=7)
            acts.append({"cmd": 25219, "reply": t19})
            if t19:
                plan = HR.free_draw_plan(t19)
                log(f"  神裝抽奖：{len(plan)} 组有免费次数 "
                    f"{[(p['group_id'], p['free_times']) for p in plan]}")
                for p in plan[:max_draw]:
                    if dry:
                        log(f"    (dry) 免费抽组{p['group_id']} "
                            f"（剩 {p['free_times']} 次）")
                        continue
                    # ★★★ 用 draw_free（**发命令 + 收推送**）
                    #
                    # ★ 为什么不用 `r.send`：
                    #   `25217` 成功时**回包走推送 25219**，
                    #   `r.send` 的内部 pump 会把推送吃掉 ⇒ 看起来"无回包"。
                    #   实测：免费次数 1→0、all_award_count 77→78，
                    #   但 `send` 返回 None（假失败）。
                    dr = HR.draw_free(r, p["group_id"], log=log)
                    good = bool(dr.get("ok"))
                    ok_n += 1 if good else 0
                    log(f"    25217 免费抽组{p['group_id']} type=1(免費) "
                        f"-> ok={good} 免费 {dr.get('free_before')}"
                        f"->{dr.get('free_after')}")
                    acts.append({"cmd": 25217, "reply": dr})
                    msg = dr.get("msg") or ""
                    if not good and any(k in msg for k in
                                        ("元寶", "钻石", "道具", "不足")):
                        stopped_by = f"抽奖受限（{msg}）⇒ 停止"
                        log(f"      ⛔ {stopped_by}")
                        break
                    time.sleep(0.8)
            else:
                log("  25219 无回包（神裝功能未开放）")

        # ---- ③ 扫荡（可选）----
        if sweep:
            todo = []
            for ch in chs[:8]:
                for du in (ch.get("dun_info") or []):
                    if du.get("state") == 2 and (du.get("star") or 0) >= 3:
                        todo.append((ch.get("id"), du.get("id")))
            for cid, oid in todo[:max_sweep]:
                if dry:
                    continue
                rr = r.send(25208, {"id": cid, "order_id": oid}, secs=10)
                good = bool(rr) and rr.get("code") == 1
                ok_n += 1 if good else 0
                log(f"    25208 扫荡 {cid}/{oid} -> "
                    f"code={(rr or {}).get('code')}")
                acts.append({"cmd": 25208, "reply": rr})

        tail = f"（{stopped_by}）" if stopped_by else ""
        if dry:
            return TaskResult(True, 0,
                              f"dry：{len(chs)} 章，"
                              f"{len(HR.chapter_plan(base))} 个待领奖励{tail}",
                              acts, idle=True)
        return TaskResult(True, ok_n,
                          f"{len(chs)} 章，成功 {ok_n}{tail}", acts,
                          idle=(ok_n == 0))

    return Task("heavenruins", "遺跡探索", "活动", run, probe=25200,
                desc="★ 25200 查 48 章 → 25215 领章节奖励 / "
                     "25217 免费抽神裝（type=1 免費）/ 25208 扫荡。"
                     "★★★ 只抽**免费**次数（每组每天 1 次），"
                     "绝不用元宝/道具抽",
                need_team=False, default=False)

def _legacy_mk_heaven():
    """天界副本（试炼之门 id=8，105 级开启；游戏内显示「遺跡探索」）。

    协议（实测，★ 修了 2 个真 bug）：
        25200 {}                          章节基础（count / award_info flag）
        25210 {type:1|2}                  天界阵型（★ 不是 11211，那是 Arena）
        25211 {type, formations:[{...}]}  保存阵型（★ 必须包 formations 数组）
        25205 {id, order_id}              挑战 → 推 25206 结算
        25208 {id, order_id}              扫荡（只对 3 星关）
        25207 {}                          买挑战次数
        25215 {id, award_id}              章节星级奖
        25217 祈愿 / 25219 数据 / 25230 许愿 / 25231 领保底
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("heaven") or {}
        sweep = bool(ps.get("sweep", False))
        claim = bool(ps.get("claim", True))
        buy = bool(ps.get("buy_count", False))
        dry = bool(ps.get("dry_run", True))
        r = make_r(bot, log)
        acts, ok_n = [], 0

        # ① 章节基础
        c = r.send(25200, {}, secs=8)
        cnt = (c or {}).get("count")
        chs = (c or {}).get("chapter_info") or []
        log(f"  25200 挑战次数={cnt} 章节 {len(chs)} 个")
        acts.append({"cmd": 25200, "reply": c})

        # ② 阵型
        fm = r.send(25210, {"type": 1}, secs=6)
        forms = (fm or {}).get("formations") or []
        log(f"  25210 天界阵型 {len(forms)} 套")

        # ③ 找可扫荡的 3 星关
        todo = []
        for ch in chs[:6]:
            for du in (ch.get("dun_info") or []):
                if du.get("state") == 2 and (du.get("star") or 0) >= 3:
                    todo.append((ch.get("id"), du.get("id") or du.get("order_id")))
        log(f"  可扫荡 3 星关 {len(todo)} 个")

        # ④ 扫荡
        if sweep and todo and not dry:
            for cid, oid in todo[:int(ps.get("max_sweep", 3) or 3)]:
                rr = r.send(25208, {"id": cid, "order_id": oid}, secs=10)
                good = bool(rr) and rr.get("code") == 1
                ok_n += 1 if good else 0
                log(f"    25208 扫荡 章{cid}-关{oid} -> {rr}")
                acts.append({"cmd": 25208, "reply": rr})
                time.sleep(0.8)

        # ⑤ 领章节星级奖
        if claim and not dry:
            for ch in chs:
                for aw in (ch.get("award_info") or []):
                    if aw.get("flag") == 1:
                        rr = r.send(25215, {"id": ch.get("id"),
                                            "award_id": aw.get("award_id")},
                                    secs=5)
                        good = bool(rr) and rr.get("code") == 1
                        ok_n += 1 if good else 0
                        log(f"    25215 领奖 章{ch.get('id')} "
                            f"档{aw.get('award_id')} -> {rr}")
                        acts.append({"cmd": 25215, "reply": rr})
                        time.sleep(0.4)

        # ⑥ 买次数
        if buy and not dry:
            b = r.send(25207, {}, secs=5)
            good = bool(b) and b.get("code") == 1
            ok_n += 1 if good else 0
            log(f"  25207 买次数 -> {b}")
            acts.append({"cmd": 25207, "reply": b})

        return TaskResult(True, ok_n, f"{len(acts)} 步，成功 {ok_n}", acts,
                          idle=(ok_n == 0))

    return Task("heaven", "天界副本", "活动", run, probe=25200,
                desc="25200 章节 → 25210 阵型 → 25208 扫荡 → 25215 领奖；"
                     "阵型用 25210/25211（非 11211）",
                need_team=False, default=False)


def mk_heavenruins():
    def run(bot, ctx):
        from heaven_runtime import run_heaven
        log = ctx.get("log", print)
        return run_heaven(make_r(bot, log), (ctx.get("params") or {}).get("heavenruins"),
                           log, ctx.get("stop"), route="heavenruins")
    return Task("heavenruins", "遺跡探索", "活动", run, probe=25200,
                desc="确认章节奖和已达标祈禱进度奖；仅免费祈禱，可选使用已有次数扫荡三星关",
                need_team=False, default=False)


def mk_heaven():
    def run(bot, ctx):
        from heaven_runtime import run_heaven
        log = ctx.get("log", print)
        return run_heaven(make_r(bot, log), (ctx.get("params") or {}).get("heaven"),
                           log, ctx.get("stop"), route="heaven")
    return Task("heaven", "天界副本", "活动", run, probe=25200,
                desc="共用遺跡探索核验：章节奖、免费祈禱及三星扫荡，不购买次数或自动挑战新关",
                need_team=False, default=False)


def mk_element():
    from element_temple import _mk_element
    return _mk_element()


def _legacy_mk_element():
    """阵营秘境（= 元素聖殿 = 赤壁之戰，试炼之门 id=7，90 级开启）。

    协议（实测打通）：
        25000 {}                5 阵营列表 + 挑战次数
        25001 {type,boss_id,formation_type,pos_info,hallows_id}  挑战
        25002 {type,boss_id}    扫荡
        25003 {}                购买次数
    阵型 type 12..16 对应 5 个阵营。`is_skip="true"`，无 20027 握手。
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("element") or {}
        sweep = bool(ps.get("sweep", False))
        # ★★★ 新增：真挑战（带阵容）—— 用户问「自动战斗做了吗」，原来只有扫荡
        challenge = bool(ps.get("challenge", False))
        buy = bool(ps.get("buy_count", False))
        dry = bool(ps.get("dry_run", True))
        r = make_r(bot, log)
        acts, ok_n = [], 0

        d = r.send(25000, {}, secs=8)
        lst = (d or {}).get("list") or []
        log(f"  25000 day={d.get('day') if d else '?'} 挑战次数="
            f"{d.get('num') if d else '?'} 阵营 {len(lst)} 个")
        for g in lst:
            log(f"    type={g.get('type')} boss_id={g.get('boss_id')} "
                f"num={g.get('num')}")
        acts.append({"cmd": 25000, "reply": d})

        # ★★★ 真挑战（25001，带阵容）—— 这才是「自动战斗」
        #
        # 客户端 `ElementController:sender25001(type, boss_id,
        #     formation_type, pos_info, hallows_id)`（实测源码）
        #
        # ★ 与 `25002 扫荡` 的区别：
        #     25002 send = {type, boss_id}                    ← 无阵容（扫荡）
        #     25001 send = {type, boss_id, formation_type,
        #                   pos_info, hallows_id}              ← ★ 带阵容（真打）
        if challenge and lst and not dry:
            # ① 取一套阵容（优先用参数里指定的玩法，否则用 11211 查一个）
            ftype = int(ps.get("formation_type", 0) or 0)
            pos_info = []
            hallows_id = int(ps.get("hallows_id", 0) or 0)
            try:
                import probe_formation as PF
                mode = str(ps.get("form_mode", "element") or "element")
                info = None
                try:
                    info = PF.query(r, mode)
                except Exception:
                    info = None
                if info:
                    ftype = ftype or int(info.get("formation_type") or 0)
                    hallows_id = hallows_id or int(
                        info.get("hallows_id") or 0)
                    pos_info = [{"pos": p.get("pos"), "id": p.get("id")}
                                for p in (info.get("pos_info") or [])
                                if p.get("pos") and p.get("id")]
                log(f"  阵容来源 {mode}: formation_type={ftype} "
                    f"hallows_id={hallows_id} 上阵 {len(pos_info)} 人")
            except Exception as e:
                log(f"  取阵容失败（继续尝试无阵容）: "
                    f"{type(e).__name__}: {e}")

            # ★ 只挑**有 boss 的**阵营（实测：5 个阵营里常常只有 1 个
            #   `boss_id != 0`，其余是 0 = 今天没开）
            #
            #   实测坑：原来直接 `lst[:max_challenge]` 取前 N 个 ⇒
            #   拿到 `type=5 boss_id=0` 然后跳过 ⇒ **一个都没打**
            #   （日志：`type=5 boss_id=0（今天没开）跳过`，成功 0）。
            cand = [g for g in lst if (g.get("boss_id") or 0) != 0]
            if not cand:
                log("  5 个阵营都没有 boss（今天全没开）")
            for g in cand[:int(ps.get("max_challenge", 5) or 5)]:
                bid = g.get("boss_id")
                rr = r.send(25001, {
                    "type": g.get("type"), "boss_id": bid,
                    "formation_type": ftype, "pos_info": pos_info,
                    "hallows_id": hallows_id}, secs=12)
                good = bool(rr) and rr.get("code") == 1
                ok_n += 1 if good else 0
                log(f"    ★ 25001 挑战 type={g.get('type')} boss={bid} "
                    f"-> {rr}")
                acts.append({"cmd": 25001, "reply": rr})
                time.sleep(1.0)

        # 扫荡
        if sweep and lst and not dry:
            for g in lst[:int(ps.get("max_sweep", 5) or 5)]:
                if (g.get("boss_id") or 0) == 0:
                    continue
                rr = r.send(25002, {"type": g.get("type"),
                                    "boss_id": g.get("boss_id")}, secs=8)
                good = bool(rr) and rr.get("code") == 1
                ok_n += 1 if good else 0
                log(f"    25002 扫荡 type={g.get('type')} -> {rr}")
                acts.append({"cmd": 25002, "reply": rr})
                time.sleep(0.8)

        if buy and not dry:
            b = r.send(25003, {}, secs=5)
            good = bool(b) and b.get("code") == 1
            ok_n += 1 if good else 0
            log(f"  25003 买次数 -> {b}")
            acts.append({"cmd": 25003, "reply": b})

        return TaskResult(True, ok_n, f"{len(acts)} 步，成功 {ok_n}", acts,
                          idle=(ok_n == 0))

    return Task("element", "陣營秘境", "活动", run, probe=25000,
                desc="25000 五阵营 → ★25001 挑战（带阵容，真战斗）/ "
                     "25002 扫荡（无阵容）/ 25003 买次数",
                need_team=True, default=False)


def mk_guildsecret():
    def run(bot, ctx):
        from guildsecret_runtime import run_guildsecret
        log = ctx.get("log", print)
        return run_guildsecret(make_r(bot, log), (ctx.get("params") or {}).get("guildsecret"),
                               log, ctx.get("stop"))
    return Task("guildsecret", "公會秘境", "活动", run, probe=26800,
                desc="查询真实讨伐轮次，领取已达标阶段奖；仅现有次数挑战或按已存伤害扫荡，开启须明确领主与共享活跃确认",
                need_team=False, default=False)


def _legacy_mk_guildsecret():
    """Boss秘境 = 公會秘境（guildsecretarea 268xx）。

    ★ 命名澄清：全 src_lua **无字面「Boss秘境」**。游戏内带「秘境」的只有
      寶石/陣營/公會/水晶四个，**只有公會秘境是讨伐 Boss 的玩法**
      （`combat_type_data[34]="公會秘境"`，协议注释 `26802 挑戰公會秘境Boss`）。

    协议：
        26800 {}            数据（bid / end_time / boss 信息）
        26801 {}            开启新一轮讨伐（★ 只有 bid==0 才能开）
        26802 {boss_id,...} 挑战 Boss
        26804/26805 ...     结算/领奖

    ★ 状态门：`bid != 0` 或 `end_time` 已过期时，26802 回
      「該Boss不在挑戰時間範圍內」。轮次间隔 172800s（2 天）。
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("guildsecret") or {}
        start = bool(ps.get("start", False))
        challenge = bool(ps.get("challenge", False))
        dry = bool(ps.get("dry_run", True))
        r = make_r(bot, log)
        acts, ok_n = [], 0

        d = r.send(26800, {}, secs=8)
        if d:
            bid = d.get("bid")
            et = d.get("end_time")
            log(f"  26800 bid={bid} end_time={et} "
                f"boss={[(b.get('boss_id'), b.get('hp')) for b in (d.get('boss_list') or [])][:3]}")
            # 状态门判断
            if not bid:
                log("  ★ bid=0 → 可以开启新一轮")
            else:
                import time as _t
                if et and et < time.time():
                    log(f"  ★ 本轮已过期（end_time 早于现在），需等下一轮")
                else:
                    log(f"  ★ 本轮进行中（剩 {int((et or 0) - time.time())}s）")
            acts.append({"cmd": 26800, "reply": d})

        if start and not dry:
            b = r.send(26801, {}, secs=6)
            good = bool(b) and (b.get("flag") == 1 or b.get("code") == 1)
            ok_n += 1 if good else 0
            log(f"  26801 开启新一轮 -> {b}")
            acts.append({"cmd": 26801, "reply": b})

        if challenge and not dry:
            bl = (d or {}).get("boss_list") or []
            if bl:
                rr = r.send(26802, {"boss_id": bl[0].get("boss_id")}, secs=10)
                good = bool(rr) and (rr.get("code") == 1
                                     or rr.get("flag") == 1)
                ok_n += 1 if good else 0
                log(f"  26802 挑战 -> {rr}")
                acts.append({"cmd": 26802, "reply": rr})
            else:
                log("  无可挑战 Boss")

        return TaskResult(True, ok_n, f"{len(acts)} 步，成功 {ok_n}", acts,
                          idle=(ok_n == 0))

    return Task("guildsecret", "公會秘境", "活动", run, probe=26800,
                desc="26800 数据 → 26801 开启 → 26802 挑战Boss"
                     "（bid≠0 或过期时会被状态门挡）",
                need_team=False, default=False)


# ======================================================================
# ★ 试炼塔 / 试炼之境（COVERAGE.md 指出：battle_modes.py 已实现链路，
#   只差接进任务。这里用现有 RShim 重新实现，不依赖 battle_modes 的 Bot 类）
# ======================================================================
def mk_practise():
    """活动塔：专用保存阵容，最多一场；结算后独立复查次数和楼层。"""
    def run(bot, ctx):
        from practise_runtime import run_practise
        log = ctx.get("log", print)
        return run_practise(make_r(bot, log),
                            (ctx.get("params") or {}).get("practise"),
                            log, ctx.get("stop"))

    return Task("practise", "試煉之塔", "战斗", run, probe=29100,
                desc="专用保存阵容挑战下一层；最多一场，结算后复查；默认不购买",
                need_team=True, default=False)


def _legacy_mk_trial():
    """试炼之境（活动 Boss，COVERAGE.md P1-1）。

    协议（`battle_modes.py cmd_trial` 已验证链路）：
        25410 {}           信息（round/difficulty/count/hp_per/status）
        25414 {}           已用伙伴
        25413              挑战
        25412              领奖
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("trial") or {}
        claim = bool(ps.get("claim", True))
        do_fight = bool(ps.get("fight", False))
        dry = bool(ps.get("dry_run", True))
        r = make_r(bot, log)
        acts, ok_n = [], 0

        info = r.send(25410, {}, secs=8)
        if not info:
            log("  25410 无回包（活动未开）")
            return TaskResult(True, 0, "无回包（该功能今天可能未开放）", acts, idle=True)
        log(f"  25410 round={info.get('round')} "
            f"diff={info.get('difficulty')} "
            f"count={info.get('count')} buy={info.get('buy_count')} "
            f"hp={info.get('hp_per')} status={info.get('status')}")
        acts.append({"cmd": 25410, "reply": info})

        used = r.send(25414, {}, secs=5)
        if used:
            pl = used.get("p_list") or []
            log(f"  25414 已用伙伴 {len(pl)} 个")

        if claim and not dry:
            c = r.send(25412, {}, secs=6)
            good = bool(c) and (c.get("flag") == 1 or c.get("code") == 1)
            ok_n += 1 if good else 0
            log(f"  25412 领奖 -> {c}")
            acts.append({"cmd": 25412, "reply": c})

        if do_fight and not dry:
            d = r.send(25413, {}, secs=10)
            good = bool(d) and (d.get("flag") == 1 or d.get("code") == 1)
            ok_n += 1 if good else 0
            log(f"  25413 挑战 -> {d}")
            acts.append({"cmd": 25413, "reply": d})

        return TaskResult(True, ok_n, f"{len(acts)} 步，成功 {ok_n}", acts,
                          idle=(ok_n == 0))

    return Task("trial", "試煉之境", "活动", run, probe=25410,
                desc="25410 信息 → 25412 领奖 / 25413 挑战（25414 查已用伙伴）",
                need_team=False, default=False)


def mk_trial():
    """試煉之境：同轮领奖复查、单次真实战斗结算，不自动买次数。"""
    def run(bot, ctx):
        from limitexercise_runtime import run_limitexercise
        log = ctx.get("log", print)
        return run_limitexercise(make_r(bot, log),
                                 (ctx.get("params") or {}).get("trial"),
                                 log, ctx.get("stop"))
    return Task("trial", "試煉之境", "活动", run, probe=25410,
                desc="同轮宝箱状态复查；使用专用保存队伍，等待真实结算并复查关卡次数",
                need_team=False, default=False)


# ======================================================================
# ★ P0 缺口（COVERAGE.md 排序 + 我逐条复测验证：17/18 有回包）
# ======================================================================
def mk_donate():
    """公會捐獻：每天一次金幣捐獻；只领达标且尚未领取的宝箱。"""
    def run(bot, ctx):
        from donation_runtime import run_donation
        log = ctx.get("log", print)
        return run_donation(make_r(bot, log),
                            (ctx.get("params") or {}).get("donate"),
                            log, ctx.get("stop"))

    return Task("donate", "公會捐獻", "日常", run, probe=13523,
                desc="每天最多一次金幣捐獻；达标且未领的宝箱逐个领取并独立复查",
                need_team=False, default=False)


def _legacy_mk_stonedun():
    """日常副本 —— 6 种资源副本（**名字统一用 C 端原文**）。

    ## 游戏里叫什么（用户要求「统一叫 C 端看到的名字」）

    **模块名 = 「日常副本」**
    出处：`game/stone_dungeon/view/stone_dungeon_window.lua:35`
    ```lua
    :getChildByName("Text_12"):setString(TI18N("日常副本"))
    ```
    另一处：`game/activity/view/helper_panel.lua:151`
    ```lua
    self.tab_array[4].label:setString(TI18N("日常副本"))
    ```

    ## 6 种副本的 C 端名字

    | type | **C 端名字** | 等级门 | 关卡 id |
    |---|---|---|---|
    | 1 | **金幣副本** | 15 | 101..108 |
    | 4 | **經驗副本** | 17 | 401..408 |
    | 2 | **夥伴副本** | 18 | 201..208 |
    | 3 | **星艦副本** | 20 | 301..308 |
    | 5 | **芯片副本** | 70 | 501..507 |
    | 6 | **星神副本** | ?  | 601..609 |

    ★ 5 个名字的权威出处（`helper_panel.lua:145-151`，小助手面板原文）：
    ```lua
    rush_1:setString(TI18N("金幣副本"))
    rush_2:setString(TI18N("經驗副本"))
    rush_3:setString(TI18N("夥伴副本"))
    rush_4:setString(TI18N("星艦副本"))
    rush_5:setString(TI18N("芯片副本"))
    ```
    ★ 交叉验证（`config/source_data.lua:59-63`，`evt_dun_stone` 产出表）：
    等级门 15/18/20/17/70 **完全一致** ⇒ 确认同一玩法。
    ★ **type=6 客户端配置里没有**（两处都只到 5 种），后加的。
      按用户确认的 C 端名 = **星神副本**。

    ## 协议

    ```
    13030 {id}      数据（list[{type, day_num}]，day_num=今日已用次数）
    13031 {id,type} 挑战
    13032 {id,type} 扫荡
    ```

    ## ★★★ 安全边界

    每类型每日免费 2 次（`data_const.free_num = 2`）。
    用尽后服务端回「需要vip等級達1級後可購買」⇒ 本任务**立刻停，不花钻石**。
    """
    # ★★★ type 语义（**统一用 C 端看到的名字**）
    #
    # 用户要求：「都统一叫 C 端看到的名字」
    #
    # ★ 权威出处（客户端 UI 原文，不是推测）：
    #
    # ① `game/activity/view/helper_panel.lua:145-151`
    #    —— 小助手的「日常副本模块」面板，5 个开关的标题（见 docstring）
    #
    # ② `config/source_data.lua:59-63` —— 产出表（`evt_type="evt_dun_stone"`）
    #    等级门与 `data_type_open` 完全一致 ⇒ 确认同一玩法
    #
    # ③ **type=6 客户端配置里没有**（两处都只到 5 种），是后加的。
    #    按用户确认的 C 端名 = **星神副本**。
    # ★★★ 名字来自**图片资源**（比配置表更可信，我逐张看过）：
    #   `ui_assets/res/resource/activity/activity_tab/activity_tab_{id}.png`
    #   客户端按 `"activity_tab_"..data.id` 取图 ⇒ **图片索引 = type**
    #
    #   实测（看图的结论）：
    #     activity_tab_1 = 「金幣副本」
    #     activity_tab_2 = 「英雄副本」  ★ 配置表写的「夥伴日常」是过时的
    #     activity_tab_3 = 「星艦副本」
    #     activity_tab_4 = 「經驗副本」
    #     activity_tab_5 = 「芯片副本」
    #     activity_tab_6 = 「星神副本」
    #
    #   ⇒ **图片 > 配置表 > 注释**（配置表会过时，图是最终显示）
    # ★★★ 2026-10-18 修正（`dungeon_stone_data.lua` 配置原文核对）
    #
    #   配置段落名（`data_award_list[tp][lid].name`）：
    #     type=1 -> "金幣日常"
    #     type=2 -> "夥伴日常"      ← 旧写「英雄副本」（错）
    #     type=3 -> "星艦日常"
    #     type=4 -> "經驗日常"
    #     type=5 -> "芯片日常"
    #     type=6 -> **配置里没有**（游戏里叫「星神副本」）
    #
    #   关卡 id 真实归属（旧代码错位，但服务端接受已通关关卡所以碰巧能过）：
    #     type=1 -> 101..109     type=2 -> **301..309**
    #     type=3 -> 401..409     type=4 -> **201..209**
    #     type=5 -> 501..509     type=6 -> 无
    TYPE_NAME = {
        1: "金幣副本",
        2: "夥伴副本",
        3: "星艦副本",
        4: "經驗副本",
        5: "芯片副本",
        6: "星神副本",
    }
    # ★ 小助手面板原文（`helper_panel.lua:145-151`）用的是「金幣副本/經驗副本/
    #   夥伴副本/星艦副本/芯片副本」，两套命名都有出处，这里以配置表为准。
    # ★ 日程里的旧称呼（保留做参考，**不再显示**）
    #   日程 1002 地下城   ←→ type=2 夥伴副本
    #   日程 1004 異界裂縫 ←→ type=6 星神副本
    #   日程 1005 鳳凰神殿 ←→ type=4 經驗副本
    #   日程 1006 巨龍神殿 ←→ type=1 金幣副本
    TYPE_ALIAS = {1: "巨龍神殿", 2: "地下城", 4: "鳳凰神殿", 6: "異界裂縫"}
    # ★ 等级门（dungeon_stone_data.data_type_open）
    TYPE_LEV = {1: 15, 2: 18, 3: 20, 4: 17, 5: 70}

    def _load_stages():
        """从 `dungeon_stone_data.lua` 读「type -> 可挑战关卡 id 列表」。

        ★★★ 2026-10-18 修（用户指正：扫荡关卡错乱）
          配置真实结构（两层）：
          ```lua
          data_award_list = {
              [1] = {                          -- 外层 = dun_type
                  [101] = {id=101, name="金幣日常", dun_type=1, ...},
                  [102] = {id=102, ...},
              },
              [2] = { [201] = {...}, },        -- 英雄副本
              [3] = { [301] = {...}, },        -- 星艦副本
              [4] = { [401] = {...}, },        -- 經驗副本
              [5] = { [501] = {...}, },        -- 芯片副本
              [6] = { [601] = {...}, },        -- 星神副本
          }
          ```
          旧正则从每个 `[id] = {` 起试探，跨段错配 ⇒
          type=2 拿到 301、type=3 拿到 401（全错一位）。
          ⇒ 改成**先按外层分段，再在段内取关卡**。
        """
        import os
        import re as _re
        # ★★★ 2026-10-19 关键：**优先用热更新解密目录**
        #
        #   用户指正：「type=6 无配置是错的，客户端热更新有了，
        #             逆向安装包看不到」
        #
        #   实测确认：
        #     - 安装包 `src_lua/config/dungeon_stone_data.lua` 里
        #       **`dun_type=6` 出现 0 次**（星神副本是热更新后加的）
        #     - 模拟器 `/data/data/com.game.nns.gjx/files/assets/src/config/`
        #       是热更新后的 81 个 `.luac`，解密后**有完整 type=6**
        #
        #   热更新版 `[6]` 段（原文）：
        #     601 星神副本 簡單   602 普通   603 困難
        #     604 噩夢1  605 噩夢2 606 地獄1 607 地獄2
        #     608 深淵1  609 深淵2
        #
        #   ⇒ 搜索顺序：hotfix_lua（解密后） > src_lua（安装包）
        _root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
        _here = os.path.dirname(os.path.abspath(__file__))
        cands = []
        # ⓪ ★★★ 最高优先：**打包内自带**（`bot/src_lua/config/`）
        #    `build_release` 会把 bot/src_lua/config/*.lua 打进 DATA
        cands.append(os.path.join(_here, "src_lua", "config",
                                  "dungeon_stone_data.lua"))
        # ① 热更新解密目录（可能在 _lab_nvshen 或 bot 的父级）
        for _up in (1, 2):
            _b = _root
            for _ in range(_up):
                _b = os.path.dirname(_b)
            cands.append(os.path.join(_b, "hotfix_lua", "config",
                                      "dungeon_stone_data.lua"))
        cands.append(os.path.join(_root, "hotfix_lua", "config",
                                  "dungeon_stone_data.lua"))
        # ② 安装包目录
        cands.append(os.path.join(_root, "src_lua", "config",
                                  "dungeon_stone_data.lua"))
        p = None
        for c in cands:
            if c and os.path.exists(c):
                p = c
                break
        out = {}
        if not p:
            return out
        try:
            t = open(p, encoding="utf-8", errors="replace").read()
        except Exception:
            return out
        i = t.find("data_award_list = {")
        if i < 0:
            return out
        seg = t[i:]
        # ① 切出每个外层 type 段
        heads = list(_re.finditer(r"\n\t\[(\d+)\]\s*=\s*\{", seg))
        for k, m in enumerate(heads):
            tp = int(m.group(1))
            if not (1 <= tp <= 20):
                continue
            end = heads[k + 1].start() if k + 1 < len(heads) else len(seg)
            body = seg[m.end():end]
            # ② 段内取「[lid] = {id=lid, ... dun_type=tp」
            ids = []
            for mm in _re.finditer(
                    r"\[(\d+)\]\s*=\s*\{\s*id=\1\b[^\n]*?dun_type=(\d+)",
                    body):
                lid, dt = int(mm.group(1)), int(mm.group(2))
                if dt == tp:
                    ids.append(lid)
            if ids:
                out[tp] = sorted(set(ids))
        # ★★★ 2026-10-19 更新：`type=6` 现在**由热更新配置提供**
        #
        #   用户指正：「type=6 无配置这个是错的，实际上游戏客户端是更新有的，
        #             可能因为是热更新，所以你逆向安装包就看不到」
        #
        #   验证结果：
        #     - 安装包 `src_lua/config/` 里 `dun_type=6` **0 次**
        #     - 模拟器 `/data/data/com.game.nns.gjx/files/assets/src/config/`
        #       的 `.luac` 解密后 **有完整 `[6]` 段**：
        #         601 簡單 / 602 普通 / 603 困難
        #         604 噩夢1 / 605 噩夢2 / 606 地獄1 / 607 地獄2
        #         608 深淵1 / 609 深淵2
        #
        #   ⇒ 已把 81 个热更新配置覆盖进 `src_lua/config/`
        #     （备份 `src_lua/config_bak_20261019`）
        #     `_load_stages()` 会自动解析出 type=6
        #
        #   兜底：万一配置又缺（下次热更新没跟上），用探测确认的范围
        if 6 not in out:
            out[6] = list(range(601, 610))
        return out
        try:
            t = open(p, encoding="utf-8", errors="replace").read()
        except Exception:
            return out
        i = t.find("data_award_list = {")
        if i < 0:
            return out
        # 每个 type 段：[type] = { [id] = {id=..., dun_type=TYPE, ...} }
        for m in _re.finditer(r"\[(\d+)\]\s*=\s*\{\s*\n?\s*\[(\d+)\]\s*=\s*\{"
                              r"id=(\d+),[^}]*?dun_type=(\d+)", t):
            lid, t2 = int(m.group(3)), int(m.group(4))
            out.setdefault(t2, []).append(lid)
        for k in out:
            out[k] = sorted(set(out[k]))
        return out

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("stonedun") or {}
        dun_id = int(ps.get("dun_id", 1) or 1)
        sweep = bool(ps.get("sweep", True))
        do_challenge = bool(ps.get("do_challenge", True))
        max_n = int(ps.get("max_sweep", 12) or 12)
        want_types = ps.get("types") or []
        dry = bool(ps.get("dry_run", False))
        r = make_r(bot, log)
        acts, ok_n = [], 0

        # ★★★ 2026-10-18 修（用户指正：「怎么一堆都没做的，不应该把免费的全清了吗」）
        #
        #   旧版三个 bug：
        #     ① 每个 type **只扫 1 次**（应扫满 2 次）
        #     ② `sweep=True` 时 `do_challenge` 分支永远进不来
        #     ③ `elif sweep:` 误打「可扫」日志（实际已扫过）
        #
        #   实测（刷新后）：13030 返回 6 个 type，**全部 day_num=0**
        #     ⇒ 6 类 × 2 次 = **12 次免费**，一个都不能剩

        FREE_PER_TYPE = 2       # `data_const.free_num = 2`

        def _refresh():
            """重新拉 13030，返回 {type: 今日已用次数}。"""
            dd = r.send(13030, {"id": dun_id}, secs=8) or {}
            out = {}
            for it in (dd.get("list") or []):
                out[int(it.get("type") or 0)] = int(it.get("day_num") or 0)
            return out, dd

        used, d0 = _refresh()
        if not d0:
            log(f"  13030 id={dun_id} 无回包")
            return TaskResult(True, 0, "无回包（该功能今天可能未开放）",
                              acts, idle=True)
        log(f"  13030 id={dun_id} 共 {len(used)} 个类型")
        for t in sorted(used):
            nm = TYPE_NAME.get(t, f"type{t}")
            left = max(0, FREE_PER_TYPE - used[t])
            log(f"    type={t} {nm:<20} 今日已用={used[t]} 剩={left} "
                f"（等级门 {TYPE_LEV.get(t, '?')}）")
        acts.append({"cmd": 13030, "reply": d0})

        stages = _load_stages()
        stopped_by = ""

        def _left(t):
            return max(0, FREE_PER_TYPE - used.get(t, 0))

        def _do_one(t, mode):
            """扫荡或挑战 1 次。返回 (ok, msg)。

            ## ★★★★★★★★ 2026-10-25 修（用户指正「芯片副本漏了」）

            ### 旧 bug
            ```
            cand = stages.get(t)      # 配置读到的关卡列表
            lid = cand[-1]            # ← 永远取最后一个
            ```
            **实测（芯片副本 type=5）:**
            ```
            cand = [501,502,...,507, 601,602,...,609]
            lid  = 609
            13032 sweep id=609 -> 「需要vip等級達1級後可購買」  ❌
            13032 sweep id=608 -> 「需要vip等級達1級後可購買」  ❌
            ...
            13032 sweep id=507 -> ★ 成功！                      ✅
            ```
            **⇒ 6xx 是 VIP 付费关卡，5xx 才是免费。取最后一个永远失败。**

            ### 修法
            ```
            从后往前逐个试，遇到 VIP/未通关 就往下试
            成功即返回
            ```
            """
            nonlocal ok_n
            cand = stages.get(t) or []
            if not cand:
                log(f"    type={t} 配置表无关卡，跳过")
                return False, "no_stage"
            cmd = 13032 if mode == "sweep" else 13031
            nm = TYPE_NAME.get(t, t)
            if dry:
                log(f"    (dry) 将 {mode} {nm} 关卡id={cand[-1]}")
                return True, ""
            # ★ 从高到低逐个试（跳过 VIP/未通关）
            last_msg = ""
            for lid in reversed(cand):
                s = r.send(cmd, {"id": lid, "type": t}, secs=9)
                good = bool(s) and (s.get("code") == 1
                                    or s.get("flag") == 1)
                msg = str((s or {}).get("msg") or "")
                log(f"    {cmd} {mode} {nm} 关卡id={lid} 剩{_left(t)} -> "
                    f"{'★' if good else msg[:20]}")
                acts.append({"cmd": cmd, "reply": s})
                if good:
                    ok_n += 1
                    return True, ""
                last_msg = msg
                # ★ 跳过这两类，继续试更低关卡
                if ("vip" in msg.lower() or "VIP" in msg
                        or "通關前置" in msg or "尚未通關" in msg
                        or "未通關" in msg):
                    continue
                # 其他错误 ⇒ 直接返回（次数用尽等）
                return False, msg
            return False, last_msg

        # ★ 玩法：先把每个有剩余的类型**扫满 2 次**；
        #   扫不动（无已通关关卡）就改挑战
        tried_types = [t for t in sorted(used)
                       if (not want_types or t in want_types)
                       and _left(t) > 0]
        rounds = 0
        while rounds < max_n:
            rounds += 1
            pending = [t for t in tried_types if _left(t) > 0]
            if not pending:
                break
            progressed = False
            for t in pending:
                if rounds > max_n:
                    break
                modes = ["sweep", "challenge"] if do_challenge else ["sweep"]
                got = False
                for mode in modes:
                    good, msg = _do_one(t, mode)
                    if good:
                        got = True
                        progressed = True
                        # ★ 用服务端数据校正本地计数
                        used2, _ = _refresh()
                        if used2:
                            used.update(used2)
                        time.sleep(0.6)
                        break
                    # ★ VIP 提示 ⇒ 该类免费次数真用尽，标记满
                    if "vip" in str(msg).lower():
                        log(f"      ⛔ {TYPE_NAME.get(t, t)} 免费次数耗尽"
                            f"（{msg}）⇒ 不再试")
                        used[t] = FREE_PER_TYPE
                        break
                    # 失败但不是 VIP ⇒ 换 mode 再试
                    time.sleep(0.4)
                if not got:
                    # 该类彻底做不了
                    if _left(t) > 0:
                        log(f"    · {TYPE_NAME.get(t, t)} 本次未能完成"
                            f"（剩 {_left(t)}）")
                        used[t] = FREE_PER_TYPE
            if not progressed:
                stopped_by = "本轮无进展 ⇒ 停止"
                break

        # ★ 收尾复查
        used3, _ = _refresh()
        if used3:
            used.update(used3)
        left_total = sum(max(0, FREE_PER_TYPE - used.get(t, 0))
                         for t in (want_types or used))
        log(f"  收尾：6 类免费共 {FREE_PER_TYPE * len(used)} 次，"
            f"已用 {sum(used.values())}，剩 {left_total}")
        if left_total and not stopped_by:
            stopped_by = f"还剩 {left_total} 次未用"

        detail = f"{len(acts)} 步，成功 {ok_n}"
        if stopped_by:
            detail += f"（{stopped_by}）"
        return TaskResult(True, ok_n, detail, acts, idle=(ok_n == 0))
    return Task("stonedun", "日常副本", "资源", run, probe=13030,
                desc="★ 6 种资源副本（名字用 C 端原文）："
                     "金幣副本(type1) / 經驗副本(type4) / 夥伴副本(type2) / "
                     "星艦副本(type3) / 芯片副本(type5) / 星神副本(type6)。"
                     "13030 查次数 → 13031 挑战 / 13032 扫荡。"
                     "★ 每类型每日免费 2 次，用尽即停**不花钻石**",
                need_team=False, default=False)


def mk_stonedun():
    def run(bot, ctx):
        from stonedun_runtime import run_stonedun
        log = ctx.get("log", print)
        return run_stonedun(make_r(bot, log), (ctx.get("params") or {}).get("stonedun"),
                            log, ctx.get("stop"))

    return Task("stonedun", "日常副本", "资源", run, probe=13030,
                desc="按通关记录扫荡；星神副本默认用满VIP次数，其他类型仅用2次免费",
                need_team=False, default=False)


def mk_training():
    """一次性八关教程；只用教程伙伴，不读取或更改玩家阵容。"""
    def run(bot, ctx):
        from training_runtime import run_training
        log = ctx.get("log", print)
        return run_training(make_r(bot, log),
                            (ctx.get("params") or {}).get("training"),
                            log, ctx.get("stop"))

    return Task("training", "訓練營", "资源", run, probe=27600,
                desc="一次性八关教程；已完成不重打，使用教程伙伴；结算后复查通关记录",
                need_team=False, default=False)


def mk_primus():
    """名人堂：保留已有神位，单次挑战后等待结算并独立复查归属。"""
    def run(bot, ctx):
        from primus_runtime import run_primus
        log = ctx.get("log", print)
        return run_primus(make_r(bot, log), getattr(bot, "role", None),
                          (ctx.get("params") or {}).get("primus"),
                          log, ctx.get("stop"))

    return Task("primus", "名人堂", "活动", run, probe=20700,
                desc="保留已有神位；排名达标后单次挑战，等待结算并复查归属",
                need_team=False, default=False)


def mk_hallows():
    """圣器/幻化任务（COVERAGE.md P1-4）。

    协议（实测 `24120`/`24128` 有回包，幻化任务 4 条）：
        24120 {}       圣器任务列表
        24122 {id}     圣器任务提交
        24128 {}       幻化任务数据（list[{id,finish,target_val,value}]）
        24130 {id}     幻化任务提交
    """
    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        log = ctx.get("log", print)
        return rewards.run_hallows_tasks(make_r(bot, log),
                                        (ctx.get("params") or {}).get("hallows"), log, ctx.get("stop"))

    return Task("hallows", "聖器", "日常", run, probe=24128,
                desc="提交已完成的聖器及幻化任务，逐项确认已领；不激活或升级",
                need_team=False, default=False)


def mk_pvp():
    def run(bot, ctx):
        from pvp_runtime import run_overview
        return run_overview(make_r(bot, ctx.get("log", print)),
                            (ctx.get("params") or {}).get("pvp"),
                            ctx.get("log"), ctx.get("stop"))

    return Task("pvp", "PVP總覽", "战斗", run, probe=20200,
                desc="查询競技場、精英賽、跨服天梯及公會戰的当前状态和排行榜；"
                     "开启挑战后每类至多一场，独立确认结算，不购买次数或自动领奖。",
                need_team=False, default=False)


def _legacy_mk_pvp():
    """PvP 总览 + 可选挑战（擂台/段位赛/天梯/公会战）。

    ★ 命令号来自 `probe_pvp7.MODES`（agent 从源码抄的，实测查询全通）：
        擂臺    20200 个人数据 / 20201 对手 / 20220+20221 排行 / 20202.. 写
        段位賽  24900+24905 / 24901 对手 / 24911+24940 排行 / 24902.. 写
        天梯    24300+24312 / 24301 对手 / 24308+24309 排行 / 24302.. 写
        聯盟戰  24204 状态 / 24213+24205 排行 / 24201.. 写

    ★ 只读优先：默认只查状态。挑战需显式开 `fight`。
    """
    # (key, 名称, 信息命令, 对手命令, 挑战命令, 排名命令列表)
    SPECS = [
        ("arena", "擂臺", 20200, 20201, 20202, [20220, 20221]),
        ("elitematch", "段位賽", 24900, 24901, 24902, [24911, 24940]),
        ("ladder", "天梯對決", 24300, 24301, 24303, [24308, 24309]),
        ("guildwar", "聯盟戰", 24204, 24200, 24201, [24213, 24205]),
    ]
    # ★ 全局排行榜 type（agent 实测）：5=擂臺 33=天梯 39=精英段位 30=公會戰
    RANK_TYPE = {"arena": 5, "ladder": 33, "elitematch": 39,
                 "guildwar": 30}
    # 跨服的榜（要传 is_cluster=1）
    CLUSTER = {"ladder"}

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("pvp") or {}
        fight = bool(ps.get("fight", False))
        only = ps.get("only") or []
        show_rank = bool(ps.get("show_rank", True))
        dry = bool(ps.get("dry_run", True))
        r = make_r(bot, log)
        acts, ok_n = [], 0

        for key, nm, info_cmd, foe_cmd, fight_cmd, rank_cmds in SPECS:
            if only and key not in only:
                continue
            d = r.send(info_cmd, {}, secs=7)
            if not d:
                tag = "" if transport_ok() else "  ⚠️ 有断线，不可信"
                log(f"  [{nm}] {info_cmd} 无回包（可能未开放）{tag}")
                continue
            bits = []
            for k in ("rank", "best_rank", "score", "can_combat_num",
                      "buy_combat_num", "cont_win", "lev", "state",
                      "status", "day_combat_count"):
                if d.get(k) not in (None, ""):
                    bits.append(f"{k}={d[k]}")
            log(f"  [{nm}] {info_cmd} " + " ".join(bits[:6]))
            acts.append({"cmd": info_cmd, "reply": d})

            if foe_cmd:
                f = r.send(foe_cmd, {}, secs=6)
                if f:
                    lst = f.get("list") or f.get("role_list") or []
                    log(f"    {foe_cmd} 对手 {len(lst)} 个")
                    acts.append({"cmd": foe_cmd, "reply": f})

            # ★ 排行榜（本地 + 全局）
            if show_rank:
                for rc in rank_cmds:
                    rd = r.send(rc, {}, secs=6)
                    if rd:
                        rl = rd.get("rank_list") or []
                        log(f"    {rc} 榜 {len(rl)} 名"
                            + (f"  我 #{rd.get('rank')}" if rd.get("rank")
                               else ""))
                        acts.append({"cmd": rc, "reply": rd})
                rt = RANK_TYPE.get(key)
                if rt:
                    cl = 1 if key in CLUSTER else 0
                    gd = r.send(12900, {"type": rt, "start": 1, "num": 10,
                                        "is_cluster": cl}, secs=7)
                    if gd and not gd.get("_dec_err"):
                        rl = gd.get("rank_list") or []
                        log(f"    12900 type={rt} cluster={cl} 榜 {len(rl)} 名"
                            f"  我={gd.get('my_val1')}")
                        acts.append({"cmd": 12900, "reply": gd})

            if fight and not dry:
                c = r.send(fight_cmd, {}, secs=10)
                good = bool(c) and (c.get("code") == 1
                                    or c.get("flag") == 1)
                ok_n += 1 if good else 0
                log(f"    {fight_cmd} 挑战 -> {c}")
                acts.append({"cmd": fight_cmd, "reply": c})
            time.sleep(0.3)

        return TaskResult(True, ok_n, f"{len(acts)} 步，成功 {ok_n}", acts,
                          idle=(ok_n == 0))

    return Task("pvp", "PVP總覽", "战斗", run,
                probe=20200,
                desc="20200/24900/24300/24204 查状态 + 20220/24911/24308/24213 "
                     "排行 + 12900 全局榜（5/33/39/30）；挑战需开 fight",
                need_team=True, default=False)


def _legacy_mk_guildbox():
    """公会战宝箱 + 公会副本 + 公会航海领奖（COVERAGE.md P1）。

    协议（`probe_p1.py` 实测，8 系统全通）：
        24200 {}              公会战详细信息
        24208 {}              本方据点数据
        24220 {}              公会战宝箱数据（可领列表）
        24221 {order}         领公会战宝箱（实测 `result=0「寶箱已過期」`）
        21300 {}              公会副本基础信息
        21305 {}              ★ 加 buff（实测 `code=1「成功提升Buff！」`）
        21312 {type}          买挑战次数（type 0=普通 1=挑战次数）
        23800 {}              公会航海基础订单信息
        23806 {}              ★ 一键领取（实测 `flag=1`，领到 7 单）

    ★★ 已退役命令（`probe_p1` 实测：客户端有调用但 `proto_mate.lua`
       里整个搜不到 ⇒ native 编码器无字段表 ⇒ **根本发不出去**）：
           `21307` 公会副本重置   `23807` 航海互助加速
           `23808` 航海捐献物品   `23809` 航海领订单奖励
           `24102` 圣灵穿戴       `22205` 徽章升级
       两账号实测（手工编码绕开）全无回包 ⇒ **服务端已下线**。
       ⇒ 航海领奖**只能用 `23806` 一键领取**，别用 `23809`。

    ★ `21304`/`21320`/`21321` 客户端发送已注释，**不做**。
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("guildbox") or {}
        claim_war = bool(ps.get("claim_war", True))
        claim_voyage = bool(ps.get("claim_voyage", True))
        add_buff = bool(ps.get("add_buff", False))
        buy = bool(ps.get("buy_count", False))
        dry = bool(ps.get("dry_run", True))
        r = make_r(bot, log)
        acts, ok_n = [], 0

        # ---- 公会战宝箱 ----
        from guildwar_runtime import run_guildwar_box
        war = run_guildwar_box(r, getattr(bot, "role", None), claim_war, dry, ctx.get("stop"))
        acts.extend(war.replies)
        if not war.ok:
            return war
        ok_n += war.done
        log("  " + war.detail)

        # ---- 公会副本 ----
        d13 = r.send(21300, {}, secs=6)
        if d13:
            log(f"  21300 公会副本 fid={d13.get('fid')} "
                f"max_id={d13.get('max_id')} count={d13.get('count')} "
                f"buff_lev={d13.get('buff_lev')}")
            acts.append({"cmd": 21300, "reply": d13})
        if add_buff and not dry:
            # ★ 21305 加 buff（实测 code=1「成功提升Buff！」）
            bc = r.send(21305, {}, secs=7)
            good = bool(bc) and bc.get("code") == 1
            ok_n += 1 if good else 0
            log(f"  21305 加Buff -> {bc}")
            acts.append({"cmd": 21305, "reply": bc})
        if buy and not dry and (d13 or {}).get("count") == 0:
            bc = r.send(21312, {"type": 0}, secs=6)
            good = bool(bc) and bc.get("code") == 1
            ok_n += 1 if good else 0
            log(f"  21312 买挑战次数 -> {bc}")
            acts.append({"cmd": 21312, "reply": bc})

        # ---- 公会航海（★ 只用 23806，23809 已退役）----
        v = r.send(23800, {}, secs=7)
        orders = []
        if v:
            for k in ("order_list", "list", "orders"):
                if isinstance(v.get(k), list):
                    orders = v[k]
                    break
            log(f"  23800 航海订单 {len(orders)} 个 free={v.get('free_times')}")
            acts.append({"cmd": 23800, "reply": v})
        if claim_voyage and not dry:
            # ★ 23809 已退役（proto_mate.lua 里搜不到）→ 用 23806 一键领取
            c = r.send(23806, {}, secs=7)
            good = bool(c) and (c.get("flag") == 1 or c.get("code") == 1)
            ok_n += 1 if good else 0
            log(f"  23806 一键领取 -> {c}")
            acts.append({"cmd": 23806, "reply": c})

        return TaskResult(True, ok_n, f"{len(acts)} 步，成功 {ok_n}", acts,
                          idle=(ok_n == 0))

    return Task("guildbox", "公會寶箱", "活动", run, probe=24220,
                desc="24220→24221 领公会战宝箱 / 21300 公会副本(21305 加Buff,"
                     "21312 买次数) / 23800→23806 一键领取。"
                     "★ 23809/23807/23808/21307/24102/22205 已退役",
                need_team=False, default=False)


def mk_guildbox():
    """Shared verified guild-war box, guild dungeon and dispatch rewards."""
    def run(bot, ctx):
        from guildbox_runtime import run_guildbox
        log = ctx.get("log", print)
        return run_guildbox(make_r(bot, log), getattr(bot, "role", None),
                            (ctx.get("params") or {}).get("guildbox"),
                            log, ctx.get("stop"))
    return Task("guildbox", "公會寶箱", "活动", run, probe=24220,
                desc="公會戰宝箱与派遣奖励独立复查；公會副本增益和购买需显式开启",
                need_team=False, default=False)


def mk_homeworld():
    """task_feature"""
    def run(bot, ctx):
        from homeworld_runtime import run_homeworld
        log = ctx.get("log", print)
        return run_homeworld(make_r(bot, log),
                             (ctx.get("params") or {}).get("homeworld"),
                             log, ctx.get("stop"))

    return Task("homeworld", "家園", "日常", run, probe=26004,
                desc="26004 形象(=家园总开关 is_finish) → 26013 套装奖励 → "
                     "26014 领取 / 26016 领家园币 / 26001 房间 / 26003 串门。"
                     "协议取自 homeworld_controller.lua registerProtocals() 21 条",
                need_team=False, default=False)


def _legacy_mk_guildwar():
    """task_feature"""
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("guildwar") or {}
        claim = bool(ps.get("claim_box", True))
        fight = bool(ps.get("fight", False))
        diff = int(ps.get("difficulty", 1) or 1)
        if diff not in (1, 2, 3):
            diff = 1
        dry = bool(ps.get("dry_run", True))
        max_fight = int(ps.get("max_fight", 1) or 1)
        r = make_r(bot, log)
        acts, ok_n = [], 0

        # ---- ① 24204 状态（决定后面能不能打）----
        st = r.send(24204, {}, secs=7)
        if st is None:
            log("  24204 无回包（公会战可能未开放）")
            return TaskResult(True, 0, "24204 无回包", acts, idle=True)
        status = st.get("status")
        sname = GUILDWAR_STATUS.get(status, f"未知({status})")
        log(f"  24204 状态 status={status} {sname} flag={st.get('flag')}")
        acts.append({"cmd": 24204, "reply": st})

        # ---- ② 24200 详细信息（对阵双方 / 星数 / 已挑战次数）----
        d00 = r.send(24200, {}, secs=7)
        if d00:
            log(f"  24200 {d00.get('gname1')}(hp={d00.get('hp1')}) "
                f"VS {d00.get('gname2')}(hp={d00.get('hp2')}) "
                f"已挑战={d00.get('count')} 战果={GUILDWAR_RESULT.get(d00.get('result'))}")
            top = [r_.get("name") for r_ in (d00.get("ranks") or [])[:3]
                   if isinstance(r_, dict)]
            if top:
                log(f"    前三名: {' / '.join(str(x) for x in top)}")
            acts.append({"cmd": 24200, "reply": d00})

        # ---- ③ 24208 本方据点（战况）----
        d08 = r.send(24208, {}, secs=6)
        if d08:
            dfd = d08.get("defense") or []
            alive = sum(1 for x in dfd
                        if isinstance(x, dict) and (x.get("hp") or 0) > 0)
            log(f"  24208 我方总血量={d08.get('hp')} 据点{len(dfd)}个 "
                f"存活{sum(1 for x in dfd if isinstance(x, dict) and (x.get('hp') or 0) > 0)}")
            acts.append({"cmd": 24208, "reply": d08})

        # ---- ④ 24213 详细排名 ----
        d13 = r.send(24213, {}, secs=6)
        if d13:
            rk = d13.get("ranks") or []
            log(f"  24213 排名 {len(rk)} 人")
            for x in rk[:5]:
                if isinstance(x, dict):
                    log(f"    #{x.get('rank')} {x.get('name')} "
                        f"战功={x.get('war_score')} 星={x.get('star')}")
            acts.append({"cmd": 24213, "reply": d13})

        # ---- ⑤ 24220/24221 宝箱 ----
        b20 = r.send(24220, {}, secs=6)
        boxes = []
        if b20 is not None:
            boxes = b20.get("guild_war_box") or []
            log(f"  24220 宝箱 {len(boxes)} 个 result={b20.get('result')} "
                f"status={b20.get('status')}")
            acts.append({"cmd": 24220, "reply": b20})
        if claim and boxes and not dry:
            for bx in boxes[:6]:
                if not isinstance(bx, dict):
                    continue
                od = bx.get("order")
                if od is None:
                    continue
                c = r.send(24221, {"order": od}, secs=7)
                # ★ 成功是 result==1；「寶箱已過期」是 result=0
                good = bool(c) and (c.get("result") == 1
                                    or c.get("code") == 1)
                ok_n += 1 if good else 0
                log(f"    24221 领宝箱 order={od} -> "
                    f"{(c or {}).get('msg') or c}")
                acts.append({"cmd": 24221, "reply": c})
                time.sleep(0.4)
        elif claim and boxes:
            log("    （dry_run，未领宝箱）")
        elif claim:
            log("    无可领宝箱")

        # ---- ⑥ 24202 出战（★ 必须 status==4 且没打完）----
        if not fight:
            log("  24202 出战：未开启（fight=False）")
        elif dry:
            log("  24202 出战：（dry_run，未发）")
        elif status != 4:
            log(f"  24202 出战：跳过（status={status} {sname}，需 4 開戰中）")
        else:
            # 挑敌人：从 24200.defense 里选 hp>0 且难度匹配的据点
            cand = []
            for x in ((d00 or {}).get("defense") or []):
                if not isinstance(x, dict):
                    continue
                if x.get("pos") is None:
                    continue
                if (x.get("hp") or 0) <= 0:
                    continue
                cand.append(x)
            # 难度越高的据点战力越高 ⇒ 按战力排序，取「打得过」的
            cand.sort(key=lambda z: z.get("power") or 0)
            if diff >= 3 and cand:
                pick = cand[min(len(cand) - 1, len(cand) // 2)]
            elif diff == 2 and cand:
                pick = cand[min(1, len(cand) - 1)]
            elif cand:
                pick = cand[0]
            else:
                pick = None
            if pick is None:
                log("  24202 出战：敌人全灭或无据点（业务门），不虚空发")
            else:
                for i in range(max(0, min(max_fight, 5))):
                    c = r.send(24202, {"pos": pick["pos"], "hp": diff,
                                       "flag": 0}, secs=20)
                    good = bool(c) and c.get("code") == 1
                    ok_n += 1 if good else 0
                    log(f"    24202 出战 pos={pick['pos']} 难度={diff} -> "
                        f"{(c or {}).get('msg') or c}")
                    acts.append({"cmd": 24202, "reply": c})
                    if not good:
                        break          # 业务门（已摧毁/次数用尽）就别连发
                    time.sleep(0.6)

        detail = (f"{len(acts)} 步，成功 {ok_n}，状态={sname}"
                  + ("，报名协议不存在（服务端自动匹配）" if True else ""))
        return TaskResult(True, ok_n, detail, acts, idle=(ok_n == 0))

    return Task("guildwar", "公會戰", "公会", run,
                probe=24204,
                desc="24204 状态 → 24200 详情 / 24208 据点 / 24213 排名 → "
                     "24220→24221 领宝箱 / 24202 出战。"
                     "★ 无「报名」协议（guildwar_const 状态机为服务端自动匹配）",
                need_team=True, default=False)


def mk_guildwar():
    """公會戰：一期一箱；结算后复查挑战次数，不把受理当完成。"""
    def run(bot, ctx):
        from guildwar_runtime import run_guildwar
        log = ctx.get("log", print)
        return run_guildwar(make_r(bot, log), getattr(bot, "role", None),
                            (ctx.get("params") or {}).get("guildwar"),
                            log, ctx.get("stop"))
    return Task("guildwar", "公會戰", "公会", run, probe=24204,
                desc="本期宝箱仅领一次；出战等待实际结算并复查次数和据点",
                need_team=True, default=False)


def _legacy_mk_halidom():
    """徽章（游戏内也叫「圣器/基础徽章」）养成 —— 注能循环补满。

    ## 协议出处（逐条对过客户端 Lua，不是猜的）

    | 命令 | 字段 | 出处 |
    |---|---|---|
    | 22200 | send `{}` → recv `{list:[{id,lev,exp,step,all_attr:[{name,val}]}]}` | `game/halidom/halidom_controller.lua:73-83` `sender22200` / `handle22200` |
    | 22201 | 纯 s2c 推送 `{id,lev,exp,step,all_attr}` | 同上 `:86`（**没有 sender**，只能收） |
    | 22202 | `{id:uint8, list:[{id:uint32}]}` 激活 | `:97-108` `sender22202(id, list)` |
    | 22203 | `{id:uint8}` 注能（升 exp） | `:111-121` `sender22203(id)` |
    | 22204 | `{id, list1:[{id}], list2:[{id}]}` 进阶 | `:124-139` `sender22204(id, list1, list2)` |
    | 22205 | 纯 s2c `{id}`，打开升级窗 | `:142` `handle22205`（**无 sender**，`proto_mate.lua` 也没有 send 表） |

    ## 三个「一用就错」的点（本次修的就是这些）

    ① **22202 / 22204 不能只发 `{id}`**
       旧代码 `for cmd in (22203, 22204): r.send(cmd, {"id": bid})` ——
       `22204` 的 send 表是 `{id, list1, list2}`，缺两个数组会编码成
       「list1 长度 0 / list2 长度 0」，服务端回 `code=0「徽章等級不足」`
       （`_p1_final.log:229` 实测原文），看着像等级不够，其实是参数缺项。
       ⇒ 本任务：`22204` 只在 `advance=True` 且能凑出夥伴 id 时才发。

    ② **33203 一次只加一格 exp，必须循环**
       `halidom_main_panel.lua:944-948` 的「注能」按钮就是**点一次发一次 22203**；
       面板进度 `exp/total_exp`（`:425`）说明每次 +`lvup_cfg.exp`
       （`config/halidom_data.lua` 里 `exp=10`）。
       实测 `_p1_verify.log`：`22200.list[4].exp 10 → 30`（一次点击 +20，两格）。
       ⇒ 旧代码「每个徽章只点 1 次」永远注不满；本任务**循环到服务端不再回
       `code=1`**（或到达 `times` 上限）。

    ③ **`dry_run` 缺省值自相矛盾**
       `task_config.py` 里 `dry_run` 默认 False，旧代码写
       `ps.get("dry_run", True)` ⇒ 没存过参数就永远只读。
       本任务统一按 `False` 处理（与 task_config / 其它任务一致）。

    ## 消耗与安全边界

    * `22203` 注能只花 **徽章能量 + 铜钱**（`halidom_data.lua` 的
      `data_lvup[id][lev].loss = {{17001..17005, N}, {1, 金币}}`），
      能量是按阵营分的：camp1→17001 / camp2→17002 / camp3→17003 /
      camp4→17004 / camp5→17005（`item_data*.lua` 物品名逐条核对过）。
      这类消耗**可再获取**，所以默认自动循环是安全的。
    * `22202` 激活 / `22204` 进阶 会**吃掉夥伴**（`data_base[id].loss = {{camp,4,1}}`
      = 献祭 1 个 4 星同阵营夥伴；`data_step[id][step].loss_rand` / `loss_items`），
      **不可逆** ⇒ 默认 **不做**，必须显式 `unlock=True` / `advance=True`。
    * `22205` 发不出去（无 send 表），不要浪费时间重试。

    ## 参数（`task_config.TASK_PARAMS["halidom"]` 之外的开关走默认值）

    | 参数 | 默认 | 含义 |
    |---|---|---|
    | `do` | False | 总开关；False = 只读（拉 22200 打印现状） |
    | `dry_run` | False | 只读；True 时不发 22203 |
    | `times` | 20 | 全账号最多注能几次（防手滑把能量+铜钱烧光） |
    | `per_id` | 6 | 单个徽章最多连点几次 |
    | `unlock` | False | 是否尝试 22202 激活（**吃夥伴，默认关**） |
    | `advance` | False | 是否尝试 22204 进阶（**吃夥伴，默认关**） |
    """
    #: 每个徽章最多连点几次（服务端说不行就提前 break）
    cap_total = 20
    cap_per_id = 6

    def _camp_of(hid):
        """徽章 id → 阵营（1..5）。halidom_data.lua `data_base[id].camp`。

        id 与 camp 目前是 1:1（1=钴蓝/冰海, 2=绯红/熔岩, 3=翡翠/暴风,
        4=圣贤/光, 5=晦暗/暗），但仍然按「查表 → 回退同值」两步走，
        免得以后配置改成多徽章同阵营时算错。
        """
        table = {1: 1, 2: 2, 3: 3, 4: 4, 5: 5}
        try:
            return table.get(int(hid), int(hid))
        except (TypeError, ValueError):
            return 0

    def _energy_bid(hid):
        """徽章 id → 对应阵营的徽章能量物品 id（17001..17005）。

        出处：`config/halidom_data.lua` `data_lvup[id][lev].loss[1][1]`
        （camp1 用 17001，camp2 用 17002 …），与
        `data_const.halidom_cost = {17001..17005, 17011..17015, 1}` 一致。
        """
        camp = _camp_of(hid)
        return 17000 + camp if 1 <= camp <= 5 else 0

    def _snap(r, log):
        """拉一次 22200 并返回 `{id: {lev,exp,step}}`（失败返回 None）。"""
        d = r.send(22200, {}, secs=7)
        if not d:
            return None, None
        out = {}
        for it in (d.get("list") or []):
            if isinstance(it, dict) and it.get("id") is not None:
                out[it["id"]] = {"lev": it.get("lev") or 0,
                                 "exp": it.get("exp") or 0,
                                 "step": it.get("step") or 0}
        return d, out

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("halidom") or {}
        do = bool(ps.get("do", False))
        # ★ 修：旧代码默认 True，与 task_config 的 default=False 矛盾
        dry = bool(ps.get("dry_run", False))
        unlock = bool(ps.get("unlock", False))
        advance = bool(ps.get("advance", False))
        try:
            total_cap = max(1, min(200, int(ps.get("times") or cap_total)))
        except (TypeError, ValueError):
            total_cap = cap_total
        try:
            per_cap = max(1, min(50, int(ps.get("per_id") or cap_per_id)))
        except (TypeError, ValueError):
            per_cap = cap_per_id

        r = make_r(bot, log)
        acts, ok_n = [], 0

        # ---------- ① 只读：22200 现状 ----------
        d, before = _snap(r, log)
        if d is None:
            log("  22200 无回包（功能未开放 / 未到 90 级门槛）")
            return TaskResult(True, 0, "22200 无回包", acts, idle=True)
        lst = d.get("list") or []
        log(f"  22200 徽章 {len(lst)} 个（最多 5 个：data_base_length=5）")
        for it in lst:
            if not isinstance(it, dict):
                continue
            hid = it.get("id")
            attrs = it.get("all_attr") or []
            log(f"    id={hid} lev={it.get('lev')} exp={it.get('exp')} "
                f"step={it.get('step')} 能量物={_energy_bid(hid)} "
                f"属性{len(attrs)}条")
        acts.append({"cmd": 22200, "reply": {"n": len(lst)}})

        if not lst:
            return TaskResult(True, 0, "徽章列表空（未激活任何徽章）",
                              acts, idle=True)
        if not do:
            log("  （do=False，只读；勾上「执行注能」才会发 22203）")
            return TaskResult(True, 0, f"只读：{len(lst)} 个徽章", acts,
                              idle=True)
        if dry:
            log("  （dry_run，未发 22203）")
            return TaskResult(True, 0, "只读（dry_run）", acts, idle=True)

        # ---------- ② 22203 注能：按「循环到满」打 ----------
        #
        # ★ 为什么按 id 升序：id 1..5 对应 camp 1..5，
        #   `data_lvup` 里每级消耗固定，先打低级徽章更省（各级同价，
        #   但低级徽章 total_exp 小 ⇒ 同样能量换更多等级/属性）。
        notes = []
        for it in sorted(
                [x for x in lst if isinstance(x, dict)],
                key=lambda x: (x.get("id") or 0)):
            if ok_n >= total_cap:
                log(f"  已达本次上限 {total_cap} 次注能，停止")
                break
            hid = it.get("id")
            if hid is None:
                continue
            lev0, exp0 = it.get("lev"), it.get("exp")
            n_this, last_msg = 0, ""
            while n_this < per_cap and ok_n < total_cap:
                c = r.send(22203, {"id": hid}, secs=7)
                if not c:
                    last_msg = "无回包"
                    break
                code = c.get("code")
                if code != 1:
                    last_msg = c.get("msg") or f"code={code}"
                    break
                n_this += 1
                ok_n += 1
                acts.append({"cmd": 22203, "reply": {"id": hid, "code": code}})
                time.sleep(0.3)
            if n_this:
                log(f"    22203 注能 id={hid} x{n_this}（lev {lev0}→?）"
                    + (f" 停因：{last_msg}" if last_msg else " 已到 per_id 上限"))
                notes.append(f"id{hid}+{n_this}")
            elif last_msg:
                log(f"    22203 注能 id={hid} 失败：{last_msg}")

        # ---------- ③ 可选：22202 激活（吃夥伴，默认关） ----------
        #
        # 字段（`halidom_controller.lua:97`）：{id, list:[{id:uint32}]}
        # list 是要献祭的夥伴实例 id（`halidom_main_panel.lua:930-937`
        # 从选卡面板 CollectedHeroList 里拼的），**不是** bid。
        # 拿不到合法列表就宁可不发 —— 发空 list 服务端会回
        # 「徽章已激活」或「所需夥伴不足」，白费一次心跳。
        if unlock:
            have = set()
            for x in lst:
                if isinstance(x, dict):
                    try:
                        have.add(int(x.get("id")))
                    except (TypeError, ValueError):
                        continue
            for hid in sorted({1, 2, 3, 4, 5} - have):
                c = r.send(22202, {"id": hid, "list": []}, secs=7)
                log(f"    22202 激活 id={hid} list=[] -> "
                    f"{(c or {}).get('msg') or c}")
                acts.append({"cmd": 22202,
                             "reply": {"id": hid, "code": (c or {}).get("code")}})
                time.sleep(0.4)

        # ---------- ④ 可选：22204 进阶（吃夥伴，默认关） ----------
        #
        # 字段（`halidom_controller.lua:124`）：{id, list1:[{id}], list2:[{id}]}
        #   list1 = 指定夥伴（data_step 的 loss_fixed）
        #   list2 = 随机同阵营夥伴（data_step 的 loss_rand）
        # 需要按 `data_step` 选卡，本任务不做自动选卡（会吃不可逆资源），
        # 只发「空 list」验证协议存活 —— 服务端会回业务门槛，
        # 这样至少能在日志里看到「等级不足 / 夥伴不足」的真实原因。
        if advance:
            for it in sorted(
                    [x for x in lst if isinstance(x, dict)],
                    key=lambda x: (x.get("id") or 0)):
                hid = it.get("id")
                if hid is None:
                    continue
                c = r.send(22204, {"id": hid, "list1": [], "list2": []},
                           secs=7)
                log(f"    22204 进阶 id={hid} list1=[] list2=[] -> "
                    f"{(c or {}).get('msg') or c}")
                acts.append({"cmd": 22204,
                             "reply": {"id": hid, "code": (c or {}).get("code")}})
                time.sleep(0.4)

        # ---------- ⑤ 复查：22200 再看一次，给出真实增量 ----------
        d2, after = _snap(r, log)
        delta = []
        for hid, a in (after or {}).items():
            b = (before or {}).get(hid) or {}
            if a != b:
                delta.append(f"id{hid} lev {b.get('lev')}→{a.get('lev')} "
                             f"exp {b.get('exp')}→{a.get('exp')} "
                             f"step {b.get('step')}→{a.get('step')}")
        for line in delta:
            log(f"    ✔ {line}")

        summary = (f"注能 {ok_n} 次"
                   + (f"（{'/'.join(notes)}）" if notes else "")
                   + (f"；变化 {len(delta)} 个徽章" if delta else "；数值未变"))
        return TaskResult(True, ok_n, summary, acts, idle=(ok_n == 0))

    return Task("halidom", "徽章", "日常", run, probe=22200,
                desc="22200 读徽章 → 22203 循环注能到服务端拒绝（默认上限 20 次）；"
                     "22202 激活 / 22204 进阶 会吃夥伴，默认不做。"
                     "★ 这是 halidom（徽章/圣器），不是 hallows（神兵/圣器大厅）",
                need_team=False, default=False)


def mk_halidom():
    def run(bot, ctx):
        from halidom_runtime import run_halidom
        log = ctx.get("log", print)
        return run_halidom(make_r(bot, log), (ctx.get("params") or {}).get("halidom"),
                           log, ctx.get("stop"))

    return Task("halidom", "徽章", "日常", run, probe=22200,
                desc="注能逐次复查等级经验与金币、能量扣量；激活和进阶需在游戏内选取伙伴",
                need_team=False, default=False)


def mk_friendenergy():
    """好友友情点（COVERAGE.md P1，每日必做）。

    ★★ 命名纠正（`probe_p3` agent 实测）：**不是「体力」是「友情點」**
        回包 msg 原文「今天贈送友情點已達到上限」/「沒有可領取的友情點」
        货币是 `bid=14 友情點`
        佐证 `home_data.lua data_const.friends_praise_reward={{31,50},{14,20}}`

    协议：
        13300 {}                    好友列表
        13316 {rid,srv_id,code,type}  ★ code 语义：**0=赠送 1=领取**
        13317 {list:[{rid,srv_id}]}  一键赠送/领取
        13334 {}                     全部同意申请

    ★★ 关键坑（agent 实测）：`13317` 的 `list` **一次塞太多（57 个）
        会掐断 TCP** —— 这就是「断线污染」的真实成因！
        之后 6 个系统全部「无回包」，极易误判成「命令号错」。
        ⇒ 本任务**限制 list 最多 10 条**。
    """
    MAX_LIST = 10

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("friendenergy") or {}
        r = make_r(bot, log)
        acts, ok_n = [], 0
        stopped = ctx.get("stop") or (lambda: False)
        client = getattr(r, "cli", None)
        no_socket = object()
        original_socket = getattr(client, "sock", no_socket)
        identity = tuple((getattr(bot, "role", {}) or {}).get(key)
                         for key in ("rid", "srv_id", "name"))
        now = getattr(client, "now", time.time)
        day = int(now() + 28800) // 86400

        def check():
            if (stopped() or getattr(r, "cli", None) is not client
                    or getattr(client, "sock", no_socket) is not original_socket
                    or original_socket is None or getattr(client, "_transport_err", None)
                    or identity != tuple((getattr(bot, "role", {}) or {}).get(key)
                                         for key in ("rid", "srv_id", "name"))
                    or int(now() + 28800) // 86400 != day):
                raise RuntimeError("好友操作已停止、跨日或角色连接变化，未继续")

        def clean(value):
            if isinstance(value, dict):
                if any(not isinstance(key, str) or key.startswith("_") for key in value):
                    raise ValueError("好友回包含异常标记，未重发")
                for child in value.values():
                    clean(child)
            elif isinstance(value, list):
                for child in value:
                    clean(child)

        def query(command, values=None, evidence=None):
            check()
            if evidence is not None:
                evidence["requestAttempted"] = True
            value = r.send(command, values or {}, secs=6)
            if evidence is not None:
                evidence["reply"] = value
            check()
            if not isinstance(value, dict):
                raise ValueError("好友回包缺失或不完整，未重发")
            clean(value)
            return value

        def rows(value, field, flags=False):
            if not isinstance(value.get(field), list):
                raise ValueError("好友列表无效，未继续")
            result = {}
            for row in value[field]:
                if (not isinstance(row, dict) or row.get("_dec_err") or row.get("_trailing")
                        or type(row.get("rid")) is not int or not 0 < row["rid"] <= 0xffffffff
                        or not isinstance(row.get("srv_id"), str) or not row["srv_id"]):
                    raise ValueError("好友身份无效，未继续")
                identity = (row["rid"], row["srv_id"])
                if identity in result:
                    raise ValueError("好友列表重复，未继续")
                if flags and any(type(row.get(key)) is not int or row[key] not in (0, 1, 2)
                                 for key in ("is_present", "is_draw")):
                    raise ValueError("好友赠领状态无效")
                result[identity] = row
            return result

        def friends():
            value = query(13300)
            if any(type(value.get(key)) is not int or not 0 <= value[key] <= 65535
                   for key in ("present_count", "draw_count")):
                raise ValueError("好友剩余次数无效，未赠领")
            return value, rows(value, "friend_list", True)

        def identities(keys):
            return [{"rid": rid, "srv_id": server} for rid, server in keys]

        try:
            if any(key in ps and type(ps[key]) is not bool for key in ("onekey", "agree", "dry_run")):
                raise ValueError("好友操作开关无效，未查询")
            dry = ps.get("dry_run", False)
            state, current = friends()
            log(f"  好友 {len(current)} 人，剩余赠送 {state['present_count']} / 领取 {state['draw_count']}")
            if dry:
                return TaskResult(True, 0, "好友赠领仅预览", skipped=True)
            if ps.get("onekey", True):
                for code, field, remaining, eligible, final in (
                        (0, "is_present", "present_count", 0, (1,)),
                        (1, "is_draw", "draw_count", 1, (0, 2))):
                    batches = 0
                    while state[remaining] > 0:
                        selected = [key for key, row in current.items() if row[field] == eligible]
                        selected = selected[:min(MAX_LIST, state[remaining])]
                        if not selected:
                            break
                        if batches >= 10:
                            raise ValueError("好友操作达到安全批次上限，尚未全部处理，未继续")
                        record = {"cmd": 13317, "type": code, "requested": len(selected),
                                  "confirmed": 0, "selected": identities(selected), "reply": None,
                                  "requestAttempted": False,
                                  "beforeRemaining": state[remaining],
                                  "beforeStates": [{key: row[key] for key in (
                                      "rid", "srv_id", "is_present", "is_draw")} for row in current.values()]}
                        acts.append(record)
                        reply = query(13317, {"code": code, "list": identities(selected)}, evidence=record)
                        if (type(reply.get("code")) is not int or reply["code"] != 1
                                or type(reply.get("type")) is not int or reply["type"] != code):
                            raise ValueError("好友赠领被拒绝或类型未确认，未重发")
                        acknowledged = rows(reply, "list", True)
                        # One-key replies identify the actual server-selected friends,
                        # which can differ from the submitted subset.
                        if (not acknowledged or len(acknowledged) > len(selected)
                                or any(key not in current or current[key][field] != eligible
                                       or row[field] not in final for key, row in acknowledged.items())):
                            raise ValueError("好友赠领应答身份、范围或状态无效，未继续")
                        after, fresh = friends()
                        record["afterRemaining"] = after[remaining]
                        record["afterStates"] = [{key: row[key] for key in (
                            "rid", "srv_id", "is_present", "is_draw")} for row in fresh.values()]
                        # Other accounts can send gifts while this account gives or draws.
                        incoming = {key for key, row in current.items()
                                    if key in fresh and row["is_draw"] == 0
                                    and fresh[key]["is_draw"] == 1}
                        changed = {key for key, row in current.items()
                                   if key in fresh and row[field] != fresh[key][field]}
                        if (set(fresh) != set(current)
                                or changed != set(acknowledged) | (incoming if code == 1 else set())
                                or any(fresh[key][field] not in final for key in acknowledged)
                                or after[remaining] != state[remaining] - len(acknowledged)
                                or after["draw_count" if code == 0 else "present_count"]
                                != state["draw_count" if code == 0 else "present_count"]
                                or after.get("draw_all") != state.get("draw_all")
                                or any(fresh[key]["is_draw" if code == 0 else "is_present"]
                                       != current[key]["is_draw" if code == 0 else "is_present"]
                                       for key in current if code != 0 or key not in incoming)):
                            raise ValueError("好友赠领已受理，但新列表或剩余次数未确认，未重发")
                        record["confirmed"] = len(acknowledged)
                        record["concurrentIncoming"] = identities(sorted(incoming))
                        record["serverSelectedOutsideRequest"] = identities(sorted(set(acknowledged) - set(selected)))
                        ok_n += 1
                        batches += 1
                        log(f"  好友{'赠送' if code == 0 else '领取'}已独立确认 {len(acknowledged)} 人，"
                            f"剩余 {after[remaining]} 次")
                        state, current = after, fresh
                        if len(acknowledged) != len(selected):
                            raise ValueError("好友仅部分赠领已确认，未继续或重发")
            if ps.get("agree", True):
                pending = rows(query(13311), "friend_req_list")
                selected = list(pending)[:MAX_LIST]
                if selected:
                    reply = query(13334, {"role_ids": identities(selected)})
                    if set(rows(reply, "role_ids")) != set(selected):
                        raise ValueError("同意好友申请名单未确认")
                    still_pending = rows(query(13311), "friend_req_list")
                    _, fresh = friends()
                    if any(key in still_pending or key not in fresh for key in selected):
                        raise ValueError("同意好友申请后新列表未确认")
                    ok_n += 1
                    acts.append({"cmd": 13334, "confirmed": len(selected)})
            return TaskResult(True, ok_n, f"好友操作独立确认 {ok_n} 批", acts, idle=(ok_n == 0))
        except Exception as error:
            detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
            return TaskResult(False, ok_n, detail, acts)

    return Task("friendenergy", "好友友情點", "日常", run, probe=13300,
                desc="13300 好友 → "
                     "13317 {code,list} 一键（code=0 赠送 / code=1 领取，"
                     "★ 必须分两次发；限 10 条防掐断 TCP）/ 13334 同意申请",
                need_team=False, default=False)


def mk_homepet():
    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        log = ctx.get("log", print)
        return rewards.run_homepet(make_r(bot, log),
                                   (ctx.get("params") or {}).get("homepet"), log, ctx.get("stop"))

    return Task("homepet", "萌寵", "日常", run, probe=26100,
                desc="确认当前事件后按编号处理通知及领取奖励并逐次复查；不喂食、购买、改行囊或删除收藏",
                need_team=False, default=False)


def mk_battlepass():
    def run(bot, ctx):
        import battlepass_runtime as passes
        log = ctx.get("log", print)
        return passes.run_battlepass(make_r(bot, log),
                                     (ctx.get("params") or {}).get("battlepass"), log, ctx.get("stop"))

    return Task("battlepass", "模因戰令", "活动", run, probe=24952,
                desc="王者之證 / 招募戰令 / 模因戰令 / 祈禱進度獎勵；仅领已解锁达标奖励，逐次复查，不激活或抽奖",
                need_team=False, default=False)


def mk_vediolike():
    def run(bot, ctx):
        import replay_runtime as replay
        log = ctx.get("log", print)
        return replay.run_replays(make_r(bot, log),
                                  (ctx.get("params") or {}).get("vediolike"), log, ctx.get("stop"))

    return Task("vediolike", "錄像館", "日常", run, probe=19906,
                desc="按每日剩余次数点赞并逐次复查；可选收藏首条并复查收藏列表，不播放录像",
                need_team=False, default=False)


SHOP_QUERIES = (
    ("活動商城", 16660), ("自選禮包", 27800), ("公會寶庫", 26900),
    ("奪寶", 30801), ("轉盤", 16670), ("花火大會", 27000), ("砸蛋", 16680),
)
SHOP_ALIASES = {
    "活动商城": "活動商城", "自选礼包": "自選禮包", "公会宝库": "公會寶庫",
    "羽翼商店": "奪寶", "转盘": "轉盤", "花火大会": "花火大會",
}


def selected_shop_queries(params=None):
    ps = {} if params is None else params
    if not isinstance(ps, dict):
        raise ValueError("商店合集设置必须为对象")
    only = ps.get("only", [])
    if not isinstance(only, list) or any(not isinstance(name, str) for name in only):
        raise ValueError("商店合集选查项必须为名称列表")
    selected = [SHOP_ALIASES.get(name, name) for name in only]
    names = {name for name, _ in SHOP_QUERIES}
    if any(name not in names for name in selected) or len(set(selected)) != len(selected):
        raise ValueError("商店合集含未知或重复选查项，未查询")
    return [(name, command) for name, command in SHOP_QUERIES if not selected or name in selected]


def _validate_shop_fields(fields, value):
    if (not isinstance(value, dict)
            or set(value) != {field["name"] for field in fields}):
        raise ValueError("商店查询回包缺失或字段不完整")
    for field in fields:
        item = value[field["name"]]
        kind = field["type"]
        if kind in ("uint8", "uint16", "uint32"):
            bits = int(kind[4:])
            if type(item) is not int or not 0 <= item < 1 << bits:
                raise ValueError("商店查询数值类型或范围无效")
        elif kind == "string":
            if not isinstance(item, str) or len(item.encode("utf-8")) > 65535:
                raise ValueError("商店查询文本无效")
        elif kind == "array":
            if not isinstance(item, list) or len(item) > 65535:
                raise ValueError("商店查询列表无效")
            for row in item:
                _validate_shop_fields(field["fields"], row)
        else:
            raise ValueError("商店查询结构不受支持，未使用回包")


def validate_shop_reply(codec, command, value):
    if command not in {code for _, code in SHOP_QUERIES}:
        raise ValueError("不是商店合集只读查询")
    fields = codec.recv.get(str(command))
    if not isinstance(fields, list) or not fields:
        raise ValueError("商店查询协议定义缺失")
    _validate_shop_fields(fields, value)
    return value


def smashegg_catalog_state(codec, value):
    """The native activity tab is panel109; silence alone never proves closure."""
    from query_runtime import validate_fields
    fields = codec.recv.get("16601")
    if not isinstance(fields, list) or not fields:
        raise ValueError("当前活动目录协议缺失")
    validate_fields(fields, value)
    seen, advertised = set(), False
    for row in value["holiday_list"]:
        if row["bid"] <= 0 or row["bid"] in seen:
            raise ValueError("当前活动目录身份重复或无效")
        seen.add(row["bid"])
        if row["bid"] == 93024 and row["panel_type"] != 109:
            raise ValueError("砸蛋活动入口身份不匹配")
        advertised |= row["panel_type"] == 109
    return "advertised" if advertised else "not-advertised"


def mk_shops():
    """商店合集（COVERAGE.md P2，只读浏览）。

    协议（`probe_p2` 实测）：
        16660/16661   活动商城（实测 商城组=3）
        27800/27801   自选礼包（实测 礼包=9）
        26900-26906   公会宝库（实测 商品=17）
        30801-30805   羽翼商店（实测 num=4 档位=10）
        16670-16676   转盘（实测 num=0 奖池=0）
        27000-27008   花火大会（实测 score=5600 档位=10）
        16680-16685   砸蛋（缺回包时独立核对本次活动目录）
    """
    def run(bot, ctx):
        from query_runtime import QueryReader
        log = ctx.get("log", print)
        acts, selected = [], []
        identity = tuple((getattr(bot, "role", {}) or {}).get(key)
                         for key in ("rid", "srv_id", "name"))
        try:
            selected = selected_shop_queries((ctx.get("params") or {}).get("shops"))
            reader = QueryReader(make_r(bot, log), ctx.get("stop"))

            def check():
                reader.check()
                if (getattr(reader.client, "_transport_err", None)
                        or identity != tuple((getattr(bot, "role", {}) or {}).get(key)
                                             for key in ("rid", "srv_id", "name"))):
                    raise RuntimeError("商店查询连接异常或角色变化，未继续读取")

            for name, command in selected:
                check()
                record = {"name": name, "cmd": command, "reply": None, "confirmed": False,
                          "availability": "unconfirmed"}
                acts.append(record)
                started = time.monotonic()
                reply = reader.send(command, {}, secs=7)
                record["reply"] = reply
                check()
                record["seconds"] = round(time.monotonic() - started, 3)
                try:
                    validate_shop_reply(reader.client.codec, command, reply)
                except ValueError as error:
                    record["error"] = str(error)
                    if command == 16680 and reply is None:
                        record["catalog"] = reader.send(16601, {}, secs=7)
                        check()
                        try:
                            record["availability"] = smashegg_catalog_state(
                                reader.client.codec, record["catalog"])
                        except ValueError as catalog_error:
                            record["catalogError"] = str(catalog_error)
                        if record["availability"] == "not-advertised":
                            log("  [砸蛋] 当前活动目录未开放该入口；未刷新、购买或砸蛋")
                            continue
                    log(f"  [{name}] 查询未确认：{error}")
                    continue
                record["confirmed"] = True
                record["availability"] = "query-confirmed"
                log(f"  [{name}] 只读查询已确认")
            check()
        except Exception as error:
            detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
            count = sum(row["confirmed"] for row in acts)
            return TaskResult(False, 0, f"只读查询确认 {count}/{len(selected)} 项；{detail}", acts)
        count = sum(row["confirmed"] for row in acts)
        unavailable = [row["name"] for row in acts if row["availability"] == "not-advertised"]
        failed = [row["name"] for row in acts if not row["confirmed"]
                  and row["availability"] != "not-advertised"]
        detail = f"只读查询确认 {count}/{len(selected)} 项；未购买或领奖"
        if unavailable:
            detail += "；当前未开放：" + "、".join(unavailable)
        if failed:
            detail += "；未确认：" + "、".join(failed)
        return TaskResult(not failed, 0, detail, acts, idle=not failed)

    return Task("shops", "商店合集", "资源", run, probe=16660,
                desc="16660 活動商城 / 27800 自選禮包 / 26900 公會寶庫 / "
                     "30801 奪寶 / 16670 轉盤 / 27000 花火大會 / "
                     "16680 砸蛋（只读浏览）",
                need_team=False, default=False)


def mk_yanfu():
    def run(bot, ctx):
        import yanfu_runtime
        log = ctx.get("log", print)
        return yanfu_runtime.run_yanfu(
            make_r(bot, log), (ctx.get("params") or {}).get("yanfu"), log, ctx.get("stop"))

    return Task("yanfu", "閻浮寶樹", "活动", run, probe=29604,
                desc="领取已解锁的模因戰令奖励；可选升级逐次核验星级上限、材料和新等级",
                need_team=False, default=False)


def mk_eliteclaim():
    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        log = ctx.get("log", print)
        return rewards.run_elite_ranks(make_r(bot, log),
                                      (ctx.get("params") or {}).get("eliteclaim"), log, ctx.get("stop"))

    return Task("eliteclaim", "精英賽領獎", "活动", run, probe=24900,
                desc="按当前可领段位逐项领取并复查；保留开战状态与个人记录查询，不出战或购买",
                need_team=False, default=False)


def mk_starup():
    from activity_rewards import run_starup
    return Task("starup", "升星計劃", "活动", run_starup, probe=29200,
                desc="29200 查状态 → 按配置选择/锁定 → 只领可领免费档并独立复查",
                need_team=False, default=False)


def _legacy_mk_starup():
    """升星计划（`actionstarup` 29200-29212，活动期每日）。

    ★★★ 定性（用户指出）：
        「starup 升星计划 **是领奖的**，改变伙伴状态的只有升星，
         **升星计划就单纯领奖**」

        ⇒ 本任务**只领奖，不改伙伴状态**。
          29202 选伙伴 / 29203 锁定 只是**领奖的前置门** ——
          不会消耗伙伴、也不会改伙伴属性。
          （真正改伙伴状态的是「升星」功能，不在这个任务里。）

    ★★ agent 实测**完整三步链**（顺序不能跳）：
        29200 {}              信息（end_time / choose_partner_bid /
                              award_list 9 档 / islock）
        29201 {}              可选伙伴（partner_list 27 个）
        29202 {partner_id}    ★ 选伙伴（实测 `{"code":1}`）
        29203 {}              ★ 锁定（未选时回「請先選擇夥伴」）
        29204 {partner_star}  ★ 领免费档（未锁时回「夥伴未鎖定」）
        29211 {}              另一套信息（partner_bid/partner_star）
        29212                 只发不收（无 RegisterProtocal）

    **副作用铁证**：发 `29202` 后 `29200` 的 `choose_partner_bid` **0→20501**、
    `award_list[0].free_state` **0→1**。
    ⇒ 注意：这两个字段变的是**领奖进度**，不是伙伴属性。

    **状态门原文**（证明顺序）：
        未选时发 29203 → `請先選擇夥伴`
        选过但未锁时发 29204 → `夥伴未鎖定`
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("starup") or {}
        do = bool(ps.get("do", False))
        dry = bool(ps.get("dry_run", True))
        r = make_r(bot, log)
        acts, ok_n = [], 0

        d = r.send(29200, {}, secs=7)
        if not d:
            log("  29200 无回包（活动未开）")
            return TaskResult(True, 0, "无回包（该功能今天可能未开放）", acts, idle=True)
        log(f"  29200 end_time={d.get('end_time')} "
            f"已选伙伴={d.get('choose_partner_bid')} "
            f"锁定={d.get('islock')} "
            f"奖励档={len(d.get('award_list') or [])}")
        # ★ 实测档位字段：star / free_itemid / free_num / free_state /
        #   own_award_list[{own_itemid,own_num}] / chagerid / limit_buy
        try:
            import gamedata as _gd
        except Exception:
            _gd = None
        for aw in (d.get("award_list") or [])[:9]:
            if not isinstance(aw, dict):
                continue
            nm = ""
            if _gd:
                try:
                    nm = _gd.name_of(aw.get("free_itemid"))
                except Exception:
                    nm = ""
            log(f"    档 star={aw.get('star')} free={nm}x{aw.get('free_num')} "
                f"free_state={aw.get('free_state')} "
                f"限购={aw.get('limit_buy')}")
        acts.append({"cmd": 29200, "reply": d})

        pl = r.send(29201, {}, secs=6)
        cands = []
        if pl:
            cands = pl.get("partner_list") or []
            log(f"  29201 可选伙伴 {len(cands)} 个")
            acts.append({"cmd": 29201, "reply": pl})

        if not (do and not dry):
            log("  （dry_run，未选/未锁/未领）")
            return TaskResult(True, ok_n, f"{len(acts)} 步", acts,
                              idle=(ok_n == 0))

        # ---- ① 选伙伴（未选过才发）----
        if not d.get("choose_partner_bid") and cands:
            pid = ps.get("partner_id")
            if not pid:
                x = cands[0]
                pid = x.get("partner_id") if isinstance(x, dict) else x
            c = r.send(29202, {"partner_id": pid}, secs=7)
            good = bool(c) and c.get("code") == 1
            ok_n += 1 if good else 0
            log(f"  29202 选伙伴 partner_id={pid} -> {c}")
            acts.append({"cmd": 29202, "reply": c})
        elif d.get("choose_partner_bid"):
            log(f"  已选过伙伴（{d.get('choose_partner_bid')}），跳过 29202")

        # ---- ② 锁定 ----
        if not d.get("islock"):
            c = r.send(29203, {}, secs=7)
            good = bool(c) and c.get("code") == 1
            ok_n += 1 if good else 0
            log(f"  29203 锁定 -> {c}")
            acts.append({"cmd": 29203, "reply": c})
        else:
            log("  已锁定，跳过 29203")

        # ---- ③ 领免费档 ----
        # ★ 实测档位字段是 `star`（不是 partner_star）
        for aw in (d.get("award_list") or []):
            if not isinstance(aw, dict):
                continue
            if aw.get("free_state"):
                continue
            star = aw.get("star")
            if star is None:
                continue
            c = r.send(29204, {"partner_star": star}, secs=7)
            good = bool(c) and c.get("code") == 1
            ok_n += 1 if good else 0
            log(f"  29204 领免费档 star={star} -> {c}")
            acts.append({"cmd": 29204, "reply": c})
            time.sleep(0.4)
            break

        return TaskResult(True, ok_n, f"{len(acts)} 步，成功 {ok_n}", acts,
                          idle=(ok_n == 0))

    return Task("starup", "升星計劃", "活动", run, probe=29200,
                desc="29200 信息 → 29202 选伙伴 → 29203 锁定 → 29204 领免费档"
                     "（★ 顺序不能跳：未选→「請先選擇夥伴」/未锁→「夥伴未鎖定」）",
                need_team=False, default=False)


def mk_orderact():
    def run(bot, ctx):
        import daily_rewards_runtime as rewards
        log = ctx.get("log", print)
        return rewards.run_new_order(make_r(bot, log),
                                     (ctx.get("params") or {}).get("orderact"), log, ctx.get("stop"))

    return Task("orderact", "英靈戰令", "活动", run, probe=28700,
                desc="提交已完成任务并逐档领取已达标奖励；不充值或激活",
                need_team=False, default=False)


def _legacy_mk_usegift():
    """使用自选礼包（10515，★ **会消耗物品**）。

    ★★ agent 实测成功的 `args` 编码（`gift_select_panel.lua:143-182`）：
        `[{name:1, value:<子项 base_id>}, {name:2, value:<sort_id>}]`
      **`id` 传背包「实例 id」不是 `base_id`**（agent 第一轮踩的坑）

    实测：
        10500 → 背包 264 件，自选礼包 16 件
        10515 {id:945, quantity:1,
               args:[{name:1,value:17210},{name:2,value:1}]} → ✅ flag=1

    ★ `gift_data.lua` 是**纯配置**（全客户端只有 3 处引用），
      协议面在 `game/backpack/`（收 21 live / 发 14 live）。
    """
    # 默认只处理「自選信物」（agent 实测的那个）
    DEFAULT_BIDS = [39158]

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("usegift") or {}
        use = bool(ps.get("use", False))
        dry = bool(ps.get("dry_run", True))
        bids = ps.get("bids") or DEFAULT_BIDS
        max_n = int(ps.get("max_use", 1) or 1)
        r = make_r(bot, log)
        acts, ok_n = [], 0

        d = r.send(10500, {}, secs=8)
        if not d:
            log("  10500 无回包")
            return TaskResult(True, 0, "无回包（该功能今天可能未开放）", acts, idle=True)
        items = d.get("item_list") or []
        log(f"  10500 背包 {len(items)} 件")

        # ★ 找目标礼包：id 是「实例 id」，base_id 才是物品 id
        gifts = []
        for it in items:
            if not isinstance(it, dict):
                continue
            if it.get("base_id") in bids:
                gifts.append(it)
        log(f"  匹配礼包（base_id ∈ {bids}）: {len(gifts)} 件")
        for g in gifts[:5]:
            log(f"    实例id={g.get('id')} base_id={g.get('base_id')} "
                f"数量={g.get('quantity')}")
        acts.append({"cmd": 10500, "reply": {"n": len(items),
                                             "gifts": len(gifts)}})

        if not (use and not dry):
            log("  （dry_run，未使用礼包）")
            return TaskResult(True, ok_n, f"{len(acts)} 步", acts,
                              idle=(ok_n == 0))
        if not gifts:
            log("  没有可用的自选礼包")
            return TaskResult(True, ok_n, f"{len(acts)} 步", acts,
                              idle=(ok_n == 0))

        sub = ps.get("sub_bid")
        sort_id = int(ps.get("sort_id", 1) or 1)
        for g in gifts[:max_n]:
            args = []
            if sub:
                args = [{"name": 1, "value": int(sub)},
                        {"name": 2, "value": sort_id}]
            vals = {"id": g.get("id"), "quantity": 1}
            if args:
                vals["args"] = args
            c = r.send(10515, vals, secs=8)
            good = bool(c) and (c.get("flag") == 1 or c.get("code") == 1)
            ok_n += 1 if good else 0
            log(f"  10515 用礼包 实例id={g.get('id')} args={args} -> {c}")
            acts.append({"cmd": 10515, "reply": c})
            time.sleep(0.6)

        return TaskResult(True, ok_n, f"{len(acts)} 步，成功 {ok_n}", acts,
                          idle=(ok_n == 0))

    return Task("usegift", "自選禮包", "资源", run, probe=10500,
                desc="10500 找礼包（★ id=实例id 不是 base_id）→ 10515 使用"
                     "（args=[{name:1,value:子项base_id},{name:2,value:sort_id}]）"
                     "。★ 会消耗物品，默认只读",
                need_team=False, default=False)


def mk_usegift():
    def run(bot, ctx):
        from usegift_runtime import run_usegift
        log = ctx.get("log", print)
        return run_usegift(make_r(bot, log), (ctx.get("params") or {}).get("usegift"),
                           log, ctx.get("stop"))

    return Task("usegift", "自選禮包", "资源", run, probe=10500,
                desc="默认只查看自選信物；明确选择奖励后逐个使用，独立确认扣减及到账",
                need_team=False, default=False)


def mk_activity_tasks():
    """★★ 活动体系 —— **框架是底座，按刷新周期分门别类**。

    用户要求：
    > 「框架肯定是要你在框架的基础上搭建啊，而不是专门分一个叫做框架的东西出来，
    >   可以给这里面抓的东西专门开一个，比如叫什么**每周活动**，
    >   还有一些东西是**每14天刷新一次**的」

    ⇒ 所以这里**不产出「活动框架」这个任务**，而是把 `activity_hub` 当引擎，
      **按周期生成一组分类任务**：

    | 任务 | 周期 | 实测数量（2026-10-12） |
    |---|---|---|
    | 每周活动 | 7 天 | 26 个（主批，结束于周四 0 点）|
    | 双周活动 | **14 天** | 2 个（樱花妹·阿璃 / 阿璃試煉）|
    | 每日活动 | 1 天 | 视当日 |
    | 常驻活动 | 0（`remain_sec==0`）| 7 个 |
    | 其他活动 | 待确认 | 4 个 |

    **周期怎么来的**：活动轮换没有配置表（客户端只在登录拉一次 `16601`），
    所以按「**绝对结束时刻**」分桶反推 —— 同批活动结束时刻完全相同，
    桶间间隔就是周期。主批(10-15) 与 长批(10-22) 差 **604800 秒 = 恰好 7 天**
    ⇒ 长批是 14 天周期。

    `activity_cadence.json` 里可以人工/agent 确认后覆盖（优先级最高）。
    """
    # 分类 → (任务 key, 显示名, 说明)
    PLAN = [
        ("weekly", "act_weekly", "每周活动",
         "每周轮换（7 天）—— 结束时对齐周四 0 点"),
        ("biweekly", "act_biweekly", "双周活动",
         "★ 每 14 天刷新（与每周批同时开始，但持续两周）"),
        ("daily", "act_daily", "每日活动", "每日刷新（1 天）"),
        ("permanent", "act_perm", "常驻活动",
         "常驻（`remain_sec==0`，但确实在开 —— 不能当「已结束」）"),
        ("other", "act_other", "其他活动", "周期待确认（单快照推不出）"),
    ]

    out = []
    for kind, key, name, note in PLAN:
        out.append(_mk_activity_kind(kind, key, name, note))
    return out


def _mk_activity_kind(kind, key, name, note):
    def run(bot, ctx):
        from activity_categories_runtime import run_category
        return run_category(bot, make_r(bot, ctx.get("log", print)), ctx, kind)

    return Task(key, name, name, run, probe=16601,
                desc=f"{note}。按当前活动分类限定范围，共用活動未領獎勵的独立复查流程。",
                need_team=False, default=False)


def _legacy_mk_activity_kind(kind, key, name, note):
    """生成一个「按周期分类」的活动任务（引擎仍是 `activity_hub`）。"""
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get(key) or {}
        dry = bool(ps.get("dry_run", True))
        do = bool(ps.get("do", True))
        r = make_r(bot, log)
        acts_ok, ok_n = [], 0
        try:
            import activity_hub as AH
            import activity_cadence as AC
        except Exception as e:
            log(f"  缺 activity_hub/activity_cadence: {e}")
            return TaskResult(False, 0, "缺模块")

        allacts = AH.open_activities(r)
        # ★ 用 16605 拿绝对结束时间戳（权威，用于准确判常驻）
        ends = {}
        try:
            ends = AC.query_end_times(r, [a.get("bid") for a in allacts])
            log(f"  16605 拿到 {len(ends)} 个活动的绝对结束时间")
            an = getattr(AC, "ANCHOR", {}) or {}
            if an:
                log(f"  ★ 每周活动轮换锚点：{an.get('weekday_cn')} "
                    f"{an.get('hour'):02d}:00（用户实测确认）")
        except Exception:
            pass
        groups, detail = AC.split(allacts, ends=ends)
        mine = groups.get(kind) or []
        if not mine:
            log(f"  当前没有「{name}」在开")
            return TaskResult(True, 0, "无活动", acts_ok, idle=True)

        log(f"  {name}：{len(mine)} 个在开")
        # 组内计划（只取本分类的 bid）
        my_bids = {a.get("bid") for a in mine}
        p = AH.plan(r)
        steps = [s for s in (p.get("steps") or []) if s.get("bid") in my_bids]
        for s in mine:
            d = detail.get(s.get("bid")) or {}
            st = next((x for x in steps if x.get("bid") == s.get("bid")), None)
            tag = f"可领{st.get('can_get_num')}" if st else "无可领"
            log(f"    {str(s.get('title'))[:18]:<20} "
                f"bid={s.get('bid'):<10} {tag:<10} "
                f"{st.get('handler_cn') if st else ''}")

        if not (do and not dry and steps):
            log("  （dry_run 或无步可执行）")
            return TaskResult(True, 0, f"{len(mine)} 个（只读）", acts_ok,
                              idle=(ok_n == 0))

        sub = {"steps": steps}
        n, reps = AH.run_plan(r, sub, dry=False)
        ok_n += n
        for rp in reps:
            if rp.get("ok"):
                log(f"    ★ {str(rp.get('title'))[:18]:<20} "
                    f"领到 {rp.get('ok')}")
        acts_ok.append({"kind": kind, "n": len(mine), "ok": n})
        if not transport_ok():
            log("  ⚠️ 有断线，结果可能不完整")
        return TaskResult(True, ok_n, f"{len(mine)} 个，领到 {ok_n}",
                          acts_ok, idle=(ok_n == 0))

    return Task(key, name, name, run, probe=16601,
                desc=f"{note}。引擎：activity_hub（16601→16602→16603→16604/专用命令）",
                need_team=False, default=False)


def mk_reset_tasks():
    """★★ 重置周期体系 —— 非活动系统按刷新周期分门别类。

    用户要求：
    > 「框架肯定是要你在框架的基础上搭建啊……可以给这里面抓的东西专门开一个，
    >   比如叫什么**每周活动**，还有一些东西是**每14天刷新一次**的」

    `activity_hub` 只管**活动**（`16601` 那 39 个）；
    但游戏里还有**大量非活动系统**也有刷新周期。这里把它们按周期分类。

    ★★ 数据来源：`reset_cycles.json`（`reset_activity` agent 普查，含证据链）
    ```
    daily 18 / weekly 16 / biweekly 7 / season 4 / two_day 2 / three_day 1 / permanent 3
    ```

    ★★ **用户说的「每 14 天刷新一次」= 阎浮战令**
        `blastia_activity_order_data.lua:12`
        ```lua
        period_duration = {val=14, desc="循环周期的天数"}
        ```
        **全配置唯一显式写 14 的周期字段**。实测 `29620.end_time` 是倒计时
        （两次采样归零一致）→ 归零 2026-10-14 23:59:58 周三。

        > 「双周」概念全配置只有 1 处：`cross_show_data.lua:12`
        > 「跨服組…**每 2 周的週一 0:00** 進行跨服重組」。
        > 其余「14 天」都是**有效期**（回归特权/头像框 `expire_time=20160` 分），
        > **不是刷新周期**。

    ★★ 重置时刻（**用户实测纠正**，2026-10-12）
        用户原话：
        > 「都是0点刷新，然后每周活动是到周4的0点，
        >   除了招募的免费次数是5点刷，其他没有5点刷新的东西了」

        | 时刻 | 内容 |
        |---|---|
        | **00:00** | **几乎全部**（每日 + 每周重置）|
        | **05:00** | **只有「招募免费次数」**（用户确认）+ 公会副本周结算（我实测）|

        ★ 我之前的错误：照抄了配置**描述文本**。实测反例：
          `guild_dun_data.lua reward_desc02` 写「每週一 **00:00** 結算獎勵」，
          但服务端 `21300.ref_time` 反算 = **2026-10-19 05:00（周一）**。
          ⇒ **配置文本 ≠ 真实行为**。
    """
    PLAN = [
        ("daily", "reset_daily", "每日重置",
         "★ 一律 00:00（用户实测纠正）。只有「招募免费次数」是 05:00"),
        ("two_day", "reset_2day", "每2天重置",
         "星際開拓、隕落迷宮，按当前服务端周期检查并执行"),
        ("three_day", "reset_3day", "每3天重置",
         "无尽挑战新模式轮替（冰海軍—熔岩團—暴風隊—神魔）"),
        ("weekly", "reset_weekly", "每周重置",
         "天梯/跨服竞技/公会战/竞技场赛季/五大秘境周轮换/攻城战…"),
        ("biweekly", "reset_biweekly", "★ 每14天重置",
         "★ 阎浮战令（全配置唯一显式 14 天周期字段）"
         "/ 跨服重组（每2周周一0:00）/ 强强对决赛季"),
        ("season", "reset_season", "赛季重置",
         "精英赛 21 天 / 段位战令 30 天 / 英雄崛起战令 30 天"),
    ]
    return [_mk_reset_kind(k, key, name, note) for k, key, name, note in PLAN]


def _mk_reset_kind(kind, key, name, note):
    def run(bot, ctx):
        from reset_runtime import run_reset, run_two_day
        log = ctx.get("log", print)
        if kind == "two_day":
            return run_two_day(bot, ctx, log)
        return run_reset(make_r(bot, log), kind, log, ctx.get("stop"))

    return Task(key, name, name, run, probe=None,
                desc=("按当前周期执行星際開拓与隕落迷宮，完成后不重新开局；"
                      "使用两个单项的已保存设置" if kind == "two_day" else
                      "只读查询当前状态；目录周期仅作参考，不领奖、移动或战斗"),
                need_team=False, default=False)


def _legacy_mk_reset_kind(kind, key, name, note):
    """生成一个「按重置周期分类」的任务（只读目录 + 服务端字段判定）。"""
    def run(bot, ctx):
        log = ctx.get("log", print)
        r = make_r(bot, log)
        acts = []
        try:
            import reset_catalog as RC
        except Exception as e:
            log(f"  缺 reset_catalog: {e}")
            return TaskResult(False, 0, "缺 reset_catalog")

        lst = RC.by_kind(kind)
        if not lst:
            log(f"  周期目录里没有「{name}」条目")
            return TaskResult(True, 0, "无条目", acts, idle=True)

        log(f"  {name}：{len(lst)} 个系统")
        for x in lst:
            nm = x.get("system") or x.get("name") or "?"
            cmds = x.get("cmds") or x.get("cmd") or []
            rm = RC.reset_moment(nm)
            tag = f" [{rm}]" if rm else ""
            log(f"    {str(nm)[:24]:<26} {str(cmds)[:20]:<22}{tag}")

        # ★ 第 1 层：直接读服务端字段（只读探测，不改状态）
        probes = []
        for x in lst:
            cs = x.get("cmds") or x.get("cmd") or []
            if isinstance(cs, int):
                cs = [cs]
            for c in cs[:1]:
                try:
                    ci = int(c)
                except (TypeError, ValueError):
                    continue
                d = r.send(ci, {}, secs=6)
                if d:
                    probes.append({"cmd": ci, "system": x.get("system"),
                                   "reply": {k: v for k, v in list(d.items())[:6]
                                             if not isinstance(v, (list, dict))}})
                break
        for p in probes[:8]:
            log(f"    → {p['cmd']} {str(p['reply'])[:70]}")
        acts = probes
        if not transport_ok():
            log("  ⚠️ 有断线，结果可能不完整")
        return TaskResult(True, len(probes),
                          f"{len(lst)} 个系统，探到 {len(probes)} 个回包",
                          acts, idle=(len(probes) == 0))

    return Task(key, name, name, run, probe=None,
                desc=f"{note}。目录来源 reset_cycles.json；"
                     f"判定优先用服务端回包字段（见 reset_catalog.server_field_rules）",
                need_team=False, default=False)


# ======================================================================
# ★★ 活跃度体系（用户要求专开一类）
#

#   「你再专门拉一个，日常分类出来吧，就是**活跃度宝箱跟完成的那些前置任务**什么的」
#
# ## 活跃度机制
#
# 宝箱 4 档（`config/activity_data.lua data_get`）：
#     25  → 鑽石20 + 金幣10000
#     50  → 鑽石30 + 進階石2
#     75  → 鑽石50 + 招募券1
#     100 → 鑽石100 + 金幣50000
#
# 领奖：`20301 {activity}`；查已领：`20300` → `activity_box`
# 活跃度由**服务端**算（客户端只显示）⇒ 攒法就是**做日常玩法**
#
# ## 攒活跃度的 13 项（`helper_panel.lua:sendToServer` 的 10980 开关）
#
#     fp_switch           自动赠领友情点
#     dj_1/2/3            点金（免费 / 20 钻 / 50 钻）
#     tower_sweep         通天塔扫荡
#     guild_dun_sweep     公会副本扫荡
#     guild_donate        公会捐献
#     egg_switch          自动收科研箱（砸蛋）
#     dungeon_sweep_1..5  金币/经验/伙伴/星舰/芯片副本
# ======================================================================

# 活跃度宝箱档位（与 config/activity_data.lua 一致）
ACT_TIERS = [25, 50, 75, 100]

# 10980 的 13 个开关（顺序即服务端 results 顺序）
HELPER_KEYS = ["fp_switch", "dj_1", "dj_2", "dj_3", "tower_sweep",
               "guild_dun_sweep", "guild_donate", "egg_switch",
               "dungeon_sweep_1", "dungeon_sweep_2", "dungeon_sweep_3",
               "dungeon_sweep_4", "dungeon_sweep_5"]


def _act_of(r):
    """读当前活跃度（10302 是推送型，用 assets() 扫帧缓存）。"""
    try:
        d = r.assets() or {}
        return int(d.get("activity") or 0)
    except Exception:
        return 0




def quest_snapshot(r, log=None):
    """★★★ 一次查全部 13 条日常任务进度（统筹优化，提示3）。

    ★ 为什么需要（用户提示3：统筹）：
        原来 `tower_sweep` 和 `recruit_hint` **各自**发 `10400` 查进度，
        而且 `recruit_hint` **每次招募都查一次** ⇒
        一个号跑完要发 **5~7 次 `10400`**（每次 ~1s + 限速）。

      ⇒ 发**一次** `10400`，把 13 条全存下来，各玩法共享。

    Returns:
        `{qid: {"finish": n, "value": v, "target": t, "name": n, "act": a}}`
        外带 `"_raw"` 存原始 `quest_list`（给别的用处）
    """
    log = log or (lambda s: None)
    out = {}
    try:
        d = r.send(10400, {}, secs=8) or {}
        ql = d.get("quest_list") or []
        out["_raw"] = ql
        for q in ql:
            qid = q.get("id")
            if qid not in QUEST_ACT:
                continue
            nm, act, cond = QUEST_ACT[qid]
            pr = (q.get("progress") or [{}])[0]
            out[qid] = {
                "finish": q.get("finish"),
                "value": pr.get("value") or 0,
                "target": pr.get("target_val") or 0,
                "name": nm, "act": act, "cond": cond,
            }
    except Exception as e:
        log(f"    10400 快照失败 {type(e).__name__}: {e}")
    return out


def quest_state(snap, qid):
    """★ 从快照读某条 `(finish, value, target)`（不发包）。"""
    x = (snap or {}).get(qid)
    if not x:
        return None
    return (x.get("finish"), x.get("value"), x.get("target"))


def tower_sweep_fast(r, snap, log=None, times=3):
    """★★ 通天塔扫荡（**用快照，不重复查 10400**）。

    ★ 优化（提示3）：
        · 原来每次都发 `10400` 复查 ⇒ 现在**先看快照**
        · 快照说已满 ⇒ **直接跳过，一次包都不发**
        · 扫荡完**只复查一次**（确认进度涨了）

    Returns:
        `{"tried": N, "progress": (...), "skipped": bool}`
    """
    log = log or (lambda s: None)
    # ★ ① 先看快照：已满就直接跳
    p0 = quest_state(snap, 90012)
    if p0 and p0[0] == 1:
        log(f"    90012 通天塔已达标 {p0} ⇒ 跳过（省 3 次扫荡）")
        return {"tried": 0, "progress": p0, "skipped": True}
    if p0 and p0[1] >= p0[2] >= 1:
        log(f"    90012 进度已满 {p0} ⇒ 跳过")
        return {"tried": 0, "progress": p0, "skipped": True}

    d = r.send(11320, {}, secs=8) or {}
    lev = d.get("lev") or d.get("max_tower") or 0
    if not lev:
        return {"tried": 0, "progress": p0, "skipped": False,
                "msg": "拿不到层数"}
    log(f"    11320 lev={lev} count={d.get('count')} "
        f"（VIP0 每日 3 次）")

    cli = getattr(r, "cli", None)
    tried = 0
    for i in range(1, int(times) + 1):
        try:
            if cli is not None:
                cli.send(11324, {"tower": lev})
            else:
                r.send(11324, {"tower": lev}, secs=6)
        except Exception as e:
            log(f"    11324 异常 {type(e).__name__}: {e}")
            break
        tried += 1
        try:
            if cli is not None:
                _drain(cli, 2.5, 0.5)      # ★ 收推送（不额外 sleep）
        except Exception:
            pass
    log(f"    11324 扫荡 ×{tried} tower={lev}")
    # ★ 统筹优化：**不在这里复查**，交给调用方**合并查一次**
    return {"tried": tried, "progress": None, "skipped": False}


def recruit_hint_fast(r, snap, log=None, high=1, normal=2):
    """★★ 招募（**用快照 + 只在必要时复查**，提示2+3）。

    ## 用户提示2
    > 「招募走1次高级和2次低级，其中2次免费次数，共计花费1次低级招募券」

    ## ★ 优化（提示3）
        · 原来**每次招募后都发 `10400` 复查** ⇒ 现在**只在最后一次复查**
        · 快照说已满 ⇒ 直接跳过
        · `23200` 查免费次数（1 次）

    Returns:
        `{"tried": N, "progress": (...), "free": {...}, "skipped": bool}`
    """
    log = log or (lambda s: None)
    p0 = quest_state(snap, 90003)
    if p0 and (p0[0] == 1 or (p0[2] >= 1 and p0[1] >= p0[2])):
        log(f"    90003 招募已达标/已满 {p0} ⇒ 跳过（省券）")
        return {"tried": 0, "progress": p0, "free": {}, "skipped": True}

    d = r.send(23200, {}, secs=8) or {}
    free = {}
    for it in (d.get("recruit_list") or []):
        gid = it.get("group_id")
        if gid not in (100, 200, 300):
            continue
        for dl in (it.get("draw_list") or []):
            if dl.get("times") == 1:
                kv = {x.get("key"): x.get("val")
                      for x in (dl.get("kv_list") or [])}
                free[gid] = kv.get(4) or 0
    NM = {100: "普通招募", 200: "友情招募", 300: "高级招募"}
    log(f"    23200 免费: "
        f"{ {NM.get(k, k): v for k, v in free.items()} }")

    cli = getattr(r, "cli", None)
    plan = [(300, "高级招募")] * int(high) +            [(100, "普通招募")] * int(normal)
    free_left = dict(free)
    tried = 0
    for gid, nm in plan:
        left = free_left.get(gid) or 0
        # ★★★ 真服实测：用券是 **3**（不是 2）
        rt = 1 if left > 0 else 3          # 1=免费 3=道具券
        if left > 0:
            free_left[gid] = left - 1
        try:
            if cli is not None:
                cli.send(23201, {"group_id": gid, "times": 1,
                                 "recruit_type": rt})
            else:
                r.send(23201, {"group_id": gid, "times": 1,
                               "recruit_type": rt}, secs=6)
        except Exception as e:
            log(f"    23201 异常 {type(e).__name__}: {e}")
            continue
        tried += 1
        try:
            if cli is not None:
                _drain(cli, 2.5, 0.5)      # ★ 只收推送，不 sleep
        except Exception:
            pass
        log(f"    23201 {nm} gid={gid} type={rt}"
            f"（{'免费' if rt == 1 else '道具券'}）")

    # ★ 统筹优化：**不在这里复查**，交给调用方**合并查一次**
    return {"tried": tried, "progress": None, "free": free,
            "skipped": False}


def tower_sweep(r, log=None, times=3):
    """★★ 通天塔扫荡（提示1：**扫荡 3 次吃满**）。

    ## 权威依据（`config/star_tower_data.lua`）
    ```lua
    Config.StarTowerData.data_tower_vip = {
      [0] = {vip=0, buy_count=3},    -- ★ **VIP0 每天就能扫荡 3 次**
      [1] = {vip=1, buy_count=3}, ...
    }
    ```
    ⇒ **每天 3 次**（VIP0 也是 3）—— 用户提示「3次吃满」正确。

    ## 协议
    `11324 {tower}` —— `tower` = `11320` 的 `lev`（当前层）
    （`star_tower_main_window.lua:154`：`sender11324(self.data.lev)`）

    ## ★ 关键（本项目第 6 次踩的坑）
    `11324` 的 `r.send()` **返回 None**（成功走推送），
    但**服务端实际生效**（实测 `90012` 2/3 → 3/3）。
    ⇒ 用 `cli.send` 发，`_drain` 收，**从 `10400` 复查进度**判定成功。

    Returns:
        `{"tried": N, "ok": M, "progress": (finish, value, target)}`
    """
    log = log or (lambda s: None)
    d = r.send(11320, {}, secs=8) or {}
    lev = d.get("lev") or d.get("max_tower") or 0
    cnt = d.get("count")
    if not lev:
        return {"tried": 0, "ok": 0, "progress": None,
                "msg": "11320 拿不到层数"}
    log(f"    11320 当前层 lev={lev} count={cnt} "
        f"（VIP0 每日扫荡上限 3）")

    cli = getattr(r, "cli", None)
    tried = 0
    for i in range(1, int(times) + 1):
        try:
            if cli is not None:
                cli.send(11324, {"tower": lev})
            else:
                r.send(11324, {"tower": lev}, secs=6)
        except Exception as e:
            log(f"    11324 发包异常 {type(e).__name__}: {e}")
            break
        tried += 1
        # ★ 收推送（结算走推送）
        try:
            if cli is not None:
                _drain(cli, 3.0, 0.6)
        except Exception:
            pass
        log(f"    11324 扫荡#{i} tower={lev}")
        import time as _t
        _t.sleep(1.2)

    # ★ 从 10400 复查（权威判定）
    prog = quest_progress(r, 90012)
    ok = 1 if (prog and prog[0] == 1) else 0
    log(f"    ⇒ 90012 通天塔挑戰 = {prog}")
    return {"tried": tried, "ok": ok, "progress": prog}


def recruit_hint(r, log=None, high=1, normal=2):
    """task_feature"""
    log = log or (lambda s: None)
    d = r.send(23200, {}, secs=8) or {}
    free = {}
    for it in (d.get("recruit_list") or []):
        gid = it.get("group_id")
        if gid not in (100, 200, 300):
            continue
        for dl in (it.get("draw_list") or []):
            if dl.get("times") == 1:
                kv = {x.get("key"): x.get("val")
                      for x in (dl.get("kv_list") or [])}
                free[gid] = kv.get(4) or 0
    NM = {100: "普通招募", 200: "友情招募", 300: "高级招募"}
    log(f"    23200 免费次数: "
        f"{ {NM.get(k, k): v for k, v in free.items()} }")

    cli = getattr(r, "cli", None)
    plan = [(300, "高级招募")] * int(high) + \
           [(100, "普通招募")] * int(normal)
    tried = 0
    # ★★★ 招募类型分配（用户提示2）：
    #   > 「招募走1次高级和2次低级，其中**2次免费次数**，
    #   >   共计**花费1次低级招募券**」
    #   ⇒ 有免费就用**免费**（type=1），没有才用**道具**（type=2）
    #   ⇒ 用 `free[gid]` 的剩余免费数决定
    free_left = dict(free)
    for gid, nm in plan:
        # ★ 先复查进度：已经满 3/3 就不抽了（省券）
        _p0 = quest_progress(r, 90003)
        if _p0 and _p0[0] == 1:
            log(f"    ⇒ 90003 已达标 {_p0}，停止招募")
            break
        left = free_left.get(gid) or 0
        rt = 1 if left > 0 else 2
        if left > 0:
            free_left[gid] = left - 1
        # ★★ 发一次 + **复查确认**（`23201` 走推送，r.send 看不到回包；
        #    且实测连发太快会漏计 ⇒ 每次发完都复查进度）
        _before = quest_progress(r, 90003)
        for _try in (1, 2):
            try:
                if cli is not None:
                    cli.send(23201, {"group_id": gid, "times": 1,
                                     "recruit_type": rt})
                else:
                    r.send(23201, {"group_id": gid, "times": 1,
                                   "recruit_type": rt}, secs=6)
            except Exception as e:
                log(f"    23201 发包异常 {type(e).__name__}: {e}")
                break
            try:
                if cli is not None:
                    _drain(cli, 3.5, 0.8)
            except Exception:
                pass
            import time as _t
            _t.sleep(1.8)                    # ★ 加长间隔（防漏计）
            _after = quest_progress(r, 90003)
            if _after and _before and _after[1] > _before[1]:
                tried += 1
                log(f"    23201 {nm} gid={gid} type={rt}"
                    f"（{'免费' if rt == 1 else '道具券'}）"
                    f" ⇒ 进度 {_before[1]}→{_after[1]}/{_after[2]}")
                break
            if _try == 2:
                log(f"    23201 {nm} gid={gid} type={rt} ⇒ "
                    f"发了但进度没动（{_after}）")

    prog = quest_progress(r, 90003)
    ok = 1 if (prog and prog[0] == 1) else 0
    log(f"    ⇒ 90003 招募 = {prog}")
    return {"tried": tried, "ok": ok, "free": free, "progress": prog}


def quest_progress(r, qid):
    """★ 查某条活跃任务进度 → `(finish, value, target)`。"""
    m = quest_progress_multi(r, [qid])
    return m.get(qid)


def quest_progress_multi(r, qids):
    """★★★ **一次查多条**活跃任务进度（提示3 统筹优化）。

    ★ 为什么需要：
        `tower_sweep_fast` 和 `recruit_hint_fast` **各自**发一次 `10400`
        复查 ⇒ 2 次。合并成**一次查两条** ⇒ 1 次。

    Returns:
        `{qid: (finish, value, target)}`（查不到的 qid 不在里面）
    """
    want = set(qids or [])
    out = {}
    if not want:
        return out
    try:
        d = r.send(10400, {}, secs=8) or {}
        for q in (d.get("quest_list") or []):
            qid = q.get("id")
            if qid in want:
                pr = (q.get("progress") or [{}])[0]
                out[qid] = (q.get("finish"), pr.get("value") or 0,
                            pr.get("target_val") or 0)
    except Exception:
        pass
    return out


def _act_of_live(r, wait=2.5):
    """★★★ 主动刷新活跃度（发 10300 拉一次 + 等 10302 推送）。

    ★ 为什么需要（真服实测）：
        `_act_of` 读的是**帧缓存**。`10406` 提交日常任务成功后，
        服务端把新活跃度放在**下一帧 `10302` 推送**里，
        提交瞬间缓存还是**旧值** ⇒
          · 汇总显示「活跃 45->45」（看起来没变）
          · **宝箱判定用旧活跃度** ⇒ 该领的档领不到

        实测：`actchain` 提交后汇总显示 45（没变），
        但 30 秒后再查 = **60**（45 + 竞技场 15）。

    ⇒ 发一次 `10300`（基础数据请求）促使服务端推 `10302`，等一会儿再读。
    """
    import time as _t
    try:
        r.send(10300, {}, secs=wait)      # ★ 主动拉，触发 10302 推送
    except Exception:
        pass
    _t.sleep(min(wait, 2.0))
    # ★★★ 关键：**强制刷新**（清 assets 缓存），否则永远读旧值
    try:
        d = r.assets(refresh=True) or {}
        return int(d.get("activity") or 0)
    except TypeError:
        # 老的 assets 不接受 refresh ⇒ 退回普通读
        return _act_of(r)
    except Exception:
        return _act_of(r)


# ★★ 日常任务表（`config/quest_data.lua` 的 `data_get`，13 条）
#
# ★★★ 关键发现：**活跃度就藏在这 13 条任务的 `commit_rewards` 里**！
#    每条奖励都有 `{9, N}` —— **物品 9 = 活跃度**，N 是给多少：
#
#     | id | 名字 | 活跃 | 达成条件 |
#     |---|---|---|---|
#     | 90000 | 日常登錄 | **5** | 登录 1 次 |
#     | 90001 | 好友贈送 | **5** | 赠友情点 5 次 |
#     | 90003 | 招募 | **10** | 招募 3 次 |
#     | 90005 | 競技場 | **15** | 竞技场 3 次 |
#     | 90007 | 快速作戰 | **15** | 快速作战 5 次 |
#     | 90012 | 通天塔挑戰 | **10** | 通天塔 3 次 |
#     | 90013 | 公會Boss | **15** | 公会 Boss 3 次 |
#     | 90014 | 公會捐獻 | **10** | 捐献 1 次 |
#     | 90018 | 無盡試煉 | **10** | 无尽 1 次 |
#     | 90020 | 派遣任務 | **10** | 派遣 3 次 |
#     | 90023 | 日常副本 | **10** | 日常副本 2 次 |
#     | 90024 | 裝備合成 | **15** | 合成装备 1 次 |
#     | 90025 | 酒店約會 | **5** | 约会 1 次 |
#
#     合计 **130 点** —— 宝箱满档只要 100 ⇒ **做一半就够**。
#
# ⇒ 所以「活跃度」= **做这 13 条日常任务并提交**（`10406 {id}`），
#   **不是** 10980 小助手（那个不给活跃度，实测过）。
QUEST_ACT = {
    90000: ("日常登錄", 5, "登录 1 次"),
    90001: ("好友贈送", 5, "赠友情点 5 次"),
    90003: ("招募", 10, "招募 3 次"),
    90005: ("競技場", 15, "竞技场 3 次"),
    90007: ("快速作戰", 15, "快速作战 5 次"),
    90012: ("通天塔挑戰", 10, "通天塔 3 次"),
    90013: ("公會Boss", 15, "公会 Boss 3 次"),
    90014: ("公會捐獻", 10, "捐献 1 次"),
    90018: ("無盡試煉", 10, "无尽 1 次"),
    90020: ("派遣任務", 10, "派遣 3 次"),
    90023: ("日常副本", 10, "日常副本 2 次"),
    90024: ("裝備合成", 15, "合成装备 1 次"),
    90025: ("酒店約會", 5, "约会 1 次"),
}
QUEST_TOTAL = sum(v[1] for v in QUEST_ACT.values())     # 130


# ★★ 10980 小助手 = **官方内置的「一键日常」** —— 它替玩家点那些按钮。
#

# > 「小助手是官方内置接口帮你做日常任务，
# >   你可以自己拉一下对应一遍他调用了什么」
#
# 服务端 `handle10980` 只转发（`activity_controller.lua:276`），
# 真正干活的是**它内部去调各模块的协议**。对照表（从 `helper_panel.lua`
# 的界面文案 + 各模块 controller 抄出来）：
#
# | 开关 | 界面文案 | 底层模块 | 等价协议 |
# |---|---|---|---|
# | fp_switch | 自動贈領友情點 | `game/friend/` | `13316` 单人 / `13317` 一键 |
# | dj_1/2/3 | 金幣點金 | `game/action/`（點金）| 点金面板 |
# | tower_sweep | 通天塔掃蕩 | `game/startower/` | `11324` 掃蕩星命塔 |
# | guild_dun_sweep | 公會副本 | `game/guildboss/` | `21317` 掃蕩 |
# | guild_donate | 公會捐獻 | `game/guild/` | 捐献（`13518` 查）|
# | egg_switch | 自動收取並鑒定科研箱 | `game/elfin/` | 科研箱开箱 |
# | dungeon_sweep_1 | 金幣副本 | `game/dungeon/` | `13031` 扫荡 |
# | dungeon_sweep_2 | 經驗副本 | 同上 | 同上 |
# | dungeon_sweep_3 | 夥伴副本 | 同上 | 同上 |
# | dungeon_sweep_4 | 星艦副本 | 同上 | 同上 |
# | dungeon_sweep_5 | 芯片副本 | 同上 | 同上 |
#
# ★★ 关键结论：**小助手本身不给活跃度**（实测 10980 成功 11 项，
#   但 `10302.activity` 仍是 0）。它只是**替玩家做那些玩法**；
#   活跃度来自 `10400` 的 13 条日常任务（`{9,N}` 奖励）。
#   ⇒ 正确姿势：**先用小助手把玩法做了 → 再提交日常任务 → 活跃度就到手**。
HELPER_MAP = {
    "fp_switch": ("自動贈領友情點", "friend", "13316/13317"),
    "dj_1": ("金幣點金(免费)", "action", "點金面板"),
    "dj_2": ("金幣點金(20钻)", "action", "點金面板"),
    "dj_3": ("金幣點金(50钻)", "action", "點金面板"),
    "tower_sweep": ("通天塔掃蕩", "startower", "11324"),
    "guild_dun_sweep": ("公會副本掃蕩", "guildboss", "21317"),
    "guild_donate": ("公會捐獻", "guild", "13518"),
    "egg_switch": ("自動收取並鑒定科研箱", "elfin", "科研箱"),
    "dungeon_sweep_1": ("金幣副本掃蕩", "dungeon", "13031"),
    "dungeon_sweep_2": ("經驗副本掃蕩", "dungeon", "13031"),
    "dungeon_sweep_3": ("夥伴副本掃蕩", "dungeon", "13031"),
    "dungeon_sweep_4": ("星艦副本掃蕩", "dungeon", "13031"),
    "dungeon_sweep_5": ("芯片副本掃蕩", "dungeon", "13031"),
}


def eqm_compose_table(path=None):
    """解析「战争工厂」合成链配置：`config/partner_eqm_data.lua` → `data_eqm_compose_id`。

    ## 出处
        `src_lua/config/partner_eqm_data.lua` 第 **472-546** 行：

        ```lua
        Config.PartnerEqmData.data_eqm_compose_id = {
            [1] = {                                  -- 组1：裝備鍛造
                [1] = {id=40102, type=1, expend={{40101,3},{1,1056}}, next_id=40103},
                ...
                [16] = {id=40117, type=1, expend={{40116,3},{1,4494242}}, next_id=0},
            },
            [2] = { ... type=3 ... 40202..40217 },   -- 組2：芯片合成
            [3] = { ... type=4 ... 40302..40317 },   -- 組3：寶石合成
            [4] = { ... type=2 ... 40402..40417 },   -- 組4：腳部義肢
        }
        ```

        字段语义：
            `id`      —— 产物 bid（也是 11079/11080/11081 的 `base_id`）
            `type`    —— 与服务端 11079 回包的 `type` 同义
                         1=裝備鍛造 3=芯片合成 4=寶石合成 2=腳部義肢
                         **0 才是「可以合成」**（`forgehouse_controller.lua:56`）
                         2/3 表示材料或铜钱不足
            `expend`  —— `{{材料bid, 数量}, {铜钱bid, 铜钱数}}`，铜钱 bid 恒为 1
            `next_id` —— 下一阶产物，0 = 已到顶

    ## 为什么单独抽出来
        任务（`mk_equipmake`）和只读面板（`panel_equip`）都要这张表：
        任务用它挑 base_id、面板用它算「材料够不够」。抽成函数避免两处各写一遍
        （也避免像旧版那样把 4 个 id 硬编码在代码里、配置一改就对不上）。

    Args:
        path: 配置路径；None = 自动找 `../src_lua/config/partner_eqm_data.lua`。

    Returns:
        `{"groups": [{"no":1, "ids":[40102..40117], "type":1,
                      "rows":[{id, type, mat_bid, mat_num, coin, next_id}]}],
          "by_id": {40102: row, ...}}`
        文件读不到时返回 `{"groups": [], "by_id": {}}`（不抛异常）。
    """
    import re as _re
    out = {"groups": [], "by_id": {}}
    from paths import lua_config_path
    cands = [path] if path is not None else [lua_config_path("partner_eqm_data.lua")]
    text = None
    for p in cands:
        try:
            pp = os.path.normpath(p)
            if os.path.isfile(pp):
                with open(pp, encoding="utf-8", errors="replace") as stream:
                    text = stream.read()
                out["path"] = pp
                break
        except OSError:
            continue
    if not text:
        return out

    i = text.find("data_eqm_compose_id = {")
    j = text.find("data_eqm_compose_id_fun")
    seg = text[i:j] if i >= 0 else text
    pat = _re.compile(
        r"\{id=(\d+), type=(\d+), expend=\{\{(\d+),(\d+)\},\{(\d+),(\d+)\}\},"
        r" next_id=(\d+)\}")
    rows = []
    for m in pat.finditer(seg):
        rows.append({"id": int(m.group(1)),
                     "type": int(m.group(2)),
                     "mat_bid": int(m.group(3)),
                     "mat_num": int(m.group(4)),
                     "coin_bid": int(m.group(5)),
                     "coin": int(m.group(6)),
                     "next_id": int(m.group(7))})
    if not rows:
        return out
    # ★ 分组：配置里每组 16 条、**组内 type 恒定、组间 type 改变**
    #   （组1 type=1 → 组2 type=3 → 组3 type=4 → 组4 type=2，
    #    见 partner_eqm_data.lua:475 / 493 / 511 / 529）。
    #   ★ 不能用「id 变小」切段：40117 → 40202 是**变大**的，那样只会得到 1 组。
    groups, cur = [], []
    for r in rows:
        if cur and r["type"] != cur[-1]["type"]:
            groups.append(cur)
            cur = []
        cur.append(r)
    if cur:
        groups.append(cur)
    for gi, g in enumerate(groups, 1):
        ids = [r["id"] for r in g]
        out["groups"].append({"no": gi,
                              "ids": ids,
                              "type": g[0]["type"],
                              "rows": g})
        for r in g:
            out["by_id"][r["id"]] = r
    return out


def _compose_ok(c):
    """判定 11080/11081 合成回包是否成功。

    回包字段：`{result:uint8, msg:string}`（`protos.json` recv 表；
    `forgehouse_controller.lua:67-72` 直接 `message(data.msg)`，
    `:80-86` 的 11081 只有 `result == 1` 才关窗口 ⇒ **`result==1` 才算成功**）。

    Missing, boolean, corrupt and trailing replies are never success.
    """
    return (isinstance(c, dict) and not c.get("_dec_err") and not c.get("_trailing")
            and type(c.get("result")) is int and c["result"] == 1)


def mk_equipmake():
    """One lowest-tier item; all entrypoints share independent verification."""
    def run(bot, ctx):
        from equipment_runtime import run_equipment
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("equipmake") or {}
        dry = bool(ps.get("dry_run", True))
        result = run_equipment(
            make_r(bot, log), log=log, dry=dry, stop=ctx.get("stop"),
            base_id=ps.get("base_id", 0), num=ps.get("num", 1),
            times=ps.get("times", 1), one_key=ps.get("one_key", False))
        return TaskResult(result["ok"], result["made"], result["msg"],
                          replies=[result], idle=result["idle"],
                          skipped=dry and result["ok"] and not result["idle"])

    return Task("equipmake", "裝備合成", "活跃度", run, probe=11079,
                desc="仅合最低阶一个；预览、产物材料和日常进度分别核实，"
                     "不执行批量或全链合成。日常由统一收尾提交。", default=True)


def _legacy_mk_equipmake():
    """★ 战争工厂合成装备 —— 完成日常任务 `90024`（+15 活跃），可循环做满。

        「在战争工厂合成装备，这个你随便找一个**低级的物品，合成 1 个**
          就算完成了」

    ## 我第一版走错了模块（如实记录，别重犯）
        以为「战争工厂」= `game/equipmake/`（橙裝製作），
        发 `11080 {partner_id, eqm_type}` → 服务端回 **「本裝備不能合成」**。
        `11080` 其实是**两个模块共用**的：
            `equipmake_controller.lua:76-81`  → `11080 {partner_id, eqm_type}` 橙装
            `forgehouse_controller.lua:61-66` → `11080 {base_id, num}`     ★ 装备合成
        **「战争工厂」= `game/forgehouse/`**（裝備鍛造 / 芯片合成 / 寶石合成）。

    ## 完整协议（`forgehouse_controller.lua:44-99`，逐行对过）

    ```
    11079 {base_id:uint32, num:uint32}
          -> {type:uint8, coin:uint32, list:[{bid:uint16, num:uint16}]}
          ★ `type == 0` 才是「可以合成」（`:56` `if data.type == 0 then`）；
            `list` 为空 ⇒ 客户端提示「暫時無法合成任何裝備或銅錢不足」（`:52-55`）。
          ★ `list[].num` = **能做几个**（不是需要几个）；
            `coin` = 这一批要花的铜钱总数。

    11080 {base_id:uint32, num:uint32}   合成指定 base_id，一次调用做 `num` 个
          -> {result:uint8, msg:string}  `result == 1` 才算成功

    11081 {base_id:uint32, num:uint32}   ★ 一键合成（走完整条链）
          -> {result:uint8, msg:string}
          ★ 客户端「一鍵合成」按钮的真实发法（`forgehouse_window.lua:364-376`）：
                local base_id = eqm_comp_list[cur_index][#eqm_comp_list[cur_index]].id
                controller:send11079(base_id)              -- num 缺省 = 0
            点「確定」时（`equipment_all_synthesis_window.lua:49-53`）：
                controller:send11081(send_id)              -- num 也缺省 = 0
            ⇒ **一键合成用的是本组「最高阶 id」+ `num=0`**，不是最低阶！
              我旧版只试 4 个最低阶 id（40102/40202/40302/40402），
              所以永远只能一个个合，做不满，也碰不到一键合成。

    11082 {}                           合成记录（只读，本任务不发）
    ```

    ## 本次修掉的 4 个缺陷
        ① 旧版只 `11080` 打一次 ⇒ 用不了「循环做满」。
           现在有 `times`（默认 1，可调到 99）真正循环，材料不够就提前停。
        ② 旧版把 `11080` 的成功判据放宽到 `res != 0`（见 `_compose_ok` 注释），
           会把未知错误码当成功。
        ③ 旧版硬编码 4 个最低阶 id，**没有一键合成**。
           现在从配置表 `data_eqm_compose_id` 取全 64 条（`eqm_compose_table()`），
           并支持 `one_key=True` 走 `11081` 全链一键（用本组最高阶 id + num=0）。
        ④ `dry_run` 分支不发 11079 就能算出来要合成什么，但旧版 `acts` 是空的，
           汇总里看不到「将花多少铜钱」⇒ 现在把预览结果写进 detail。

    ## 安全边界
        合成只消耗 **低阶义肢 + 铜钱**（`partner_eqm_data.lua` 的 `expend`，
        铜钱 bid=1），两种都是可再获取资源，所以默认自动做满不吃亏。
        ★ 但 `num` 传太大会一次把铜钱烧光 ⇒ 默认 `times=1`、`num=1`，
          与用户「合成 1 个就完成」一致；要攒多个再显式调大。
    """
    # ★ 最低阶合成 ID 兜底（配置读不到时用；顺序 = 组1..组4）
    LOW_ID = {"equip": 40102, "chip": 40202, "gem": 40302, "leg": 40402}

    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("equipmake") or {}
        dry = bool(ps.get("dry_run", False))
        want_bid = int(ps.get("base_id") or 0)      # 0=自动挑
        num = max(1, min(99, int(ps.get("num") or 1)))
        one_key = bool(ps.get("one_key", False))
        try:
            times = max(1, min(99, int(ps.get("times") or 1)))
        except (TypeError, ValueError):
            times = 1
        r = make_r(bot, log)
        acts, ok_n = [], 0

        cfg = eqm_compose_table()
        groups = cfg.get("groups") or []
        log(f"  合成链配置：{len(cfg.get('by_id') or {})} 条 / "
            f"{len(groups)} 组（partner_eqm_data.lua data_eqm_compose_id）")

        # ---------- ① 90024 是否已完成 ----------
        #
        # ★★★ 统筹优化（用户提示3）：
        #   原来**无条件**发一次 `10400` 判断「是否已完成」⇒ 浪费 1 次。
        #   现在：`ctx` 里有 `_quest_snap`（actchain 传进来的快照）就**用快照**。
        #
        # ★ finish 语义（`src_lua/game/task/task_const.lua` 的 `task_status`）：
        #   0=進行中 1=**可提交** 2=已提交 3=已過期
        #   ⇒ `finish == 2` 表示今天已经交过了，不用再合成。
        _snap = ctx.get("_quest_snap") or {}
        q24 = _snap.get(90024) if _snap else None

        def _done(q):
            """90024 已提交（finish==2）→ 今天不用再做。"""
            return isinstance(q, dict) and q.get("finish") == 2

        if q24:
            log(f"  90024 用快照: finish={q24.get('finish')}")
            if _done(q24):
                log("  90024 裝備合成 已提交，无需再做（用快照，省 1 次 10400）")
                return TaskResult(True, 0, "任务已完成", acts, idle=True)
        else:
            d = r.send(10400, {}, secs=9)
            ql = (d or {}).get("quest_list") or []
            q24 = next((q for q in ql
                        if isinstance(q, dict) and q.get("id") == 90024),
                       None)
            if _done(q24):
                log("  90024 裝備合成 已提交，无需再做")
                return TaskResult(True, 0, "任务已完成", acts, idle=True)

        # ---------- ② 挑 base_id ----------
        #
        # ★ 一键合成（11081）= 本组**最高阶** id + num=0
        #   （`forgehouse_window.lua:371` 取 `[#eqm_comp_list[cur]][.id]`）
        # ⇒ one_key 时先试各组最高阶，再退回最低阶。
        if want_bid:
            cands = [want_bid]
        elif groups:
            tops = [g["ids"][-1] for g in groups]
            lows = [g["ids"][0] for g in groups]
            cands = (tops + lows) if one_key else (lows + tops)
        else:
            cands = list(LOW_ID.values())

        pick_bid, pv, pv_list = None, None, []
        for bid in cands:
            pv = r.send(11079, {"base_id": bid, "num": 0}, secs=8)
            lst = (pv or {}).get("list") or []
            typ = (pv or {}).get("type")
            coin = (pv or {}).get("coin")
            log(f"  11079 base_id={bid} -> 可合成 {len(lst)} 项，"
                f"铜钱={coin} type={typ}")
            if lst and typ == 0:
                pick_bid, pv_list = bid, lst
                break
            if lst and typ is None:
                # 服务端没给 type（老版本/解包异常）时，有清单就认
                pick_bid, pv_list = bid, lst
                break
        if pick_bid is None:
            log("  没有可合成的装备（材料/铜钱不足）")
            return TaskResult(True, 0, "没有可合成的装备", acts, idle=True)

        row = (cfg.get("by_id") or {}).get(pick_bid) or {}
        # 可做上限：11079 的 list 里对应 bid 的 num（服务端算好的）
        cap = 0
        for x in pv_list:
            if isinstance(x, dict) and x.get("bid") == pick_bid:
                cap = int(x.get("num") or 0)
                break
        if not cap and pv_list:
            first = next((x for x in pv_list if isinstance(x, dict)), {})
            cap = int(first.get("num") or 0)
        coin = (pv or {}).get("coin") or 0
        log(f"  选中 base_id={pick_bid}"
            + (f"（材料 {row.get('mat_bid')}x{row.get('mat_num')}"
               f" + 铜钱 {row.get('coin')}）" if row else "")
            + f"，最多可做 {cap} 个，预览铜钱={coin}")

        if dry:
            log("  （dry_run，未合成）")
            return TaskResult(True, 0,
                              f"只读（将合成 {pick_bid} x{num}"
                              + (f"，最多 {cap} 个" if cap else "") + "）",
                              acts, idle=True)

        # ---------- ③ 合成：11081 一键 or 11080 循环 ----------
        cmd = 11081 if one_key else 11080
        rounds = 1 if one_key else times
        for i in range(rounds):
            # 一键合成的 num 固定 0（= 服务端自己算满），单合才用 num
            send_num = 0 if one_key else num
            c = r.send(cmd, {"base_id": pick_bid, "num": send_num}, secs=9)
            good = _compose_ok(c)
            ok_n += 1 if good else 0
            msg = (c or {}).get("msg") or ""
            log(f"  {cmd} 合成 {pick_bid} x{send_num}"
                f"（第 {i + 1}/{rounds} 次） -> {c}")
            acts.append({"cmd": cmd, "reply": c})
            if not good:
                if msg:
                    log(f"    停止循环：{msg}")
                break
            if i + 1 < rounds:
                time.sleep(0.5)

        # ---------- ④ 复查 90024 + 提交 ----------
        d2 = r.send(10400, {}, secs=8)
        ql2 = (d2 or {}).get("quest_list") or []
        q24b = next((q for q in ql2
                     if isinstance(q, dict) and q.get("id") == 90024), None)
        fin = (q24b or {}).get("finish")
        log(f"  90024 状态: finish={fin}"
            f"（{'已提交' if fin == 2 else '可提交' if fin == 1 else '进行中'}）")
        # finish==1 = 已完成待提交 ⇒ 顺手提交，把 +15 活跃度拿到
        if fin == 1:
            sc = r.send(10406, {"id": 90024}, secs=7)
            log(f"    10406 提交 90024 -> {sc}")
            acts.append({"cmd": 10406, "reply": sc})
            if sc and (sc.get("flag") == 1 or sc.get("code") in (1, 256)):
                ok_n += 1
        a = _act_of(r)
        log(f"  活跃度 = {a}")

        return TaskResult(True, ok_n,
                          f"合成 {pick_bid} x{num if not one_key else 0}"
                          f"（{rounds} 次，成功 {ok_n}）"
                          f"，90024 finish={fin}，活跃={a}",
                          acts, idle=(ok_n == 0))

    return Task("equipmake", "裝備合成", "活跃度", run, probe=11079,
                desc="11079 预览（type=0 才可做）→ 11080 逐个合成 或 "
                     "11081 一键合成全链 → 自动提交 90024（+15 活跃）。"
                     "默认只合 1 次（times=1）；one_key=True 走一键合成"
                     "（用本组最高阶 id + num=0，与客户端一致）。"
                     "★ 是 forgehouse（装备锻造），不是 equipmake（橙装制作）",
                need_team=False, default=True)


def _item_lev(bid):
    """查装备等级（用于挑「最低级」）。查不到返回 9999。"""
    try:
        import gamedata as GD
        for fn in ("item_level", "item_lev", "lev_of_item"):
            f = getattr(GD, fn, None)
            if f:
                v = f(bid)
                if v:
                    return int(v)
    except Exception:
        pass
    try:
        import json
        import os
        p = os.path.join(HERE, "bag_itemdb_cache.json")
        if os.path.exists(p):
            d = json.load(open(p, encoding="utf-8"))
            it = d.get(str(bid)) or d.get(bid)
            if isinstance(it, dict):
                for k in ("lev", "level", "need_lev", "eqm_lev"):
                    if it.get(k):
                        return int(it[k])
    except Exception:
        pass
    return 9999


def mk_actdaily():
    """★ 一键攒活跃 —— **提交 13 条日常任务**（`10400` → `10406`）。

    ★★★ 修正（之前搞错了）：
        我原来以为攒活跃度是发 `10980` 小助手 —— **实测不给活跃度**
        （10980 成功 11 项，但 `10302.activity` 仍是 0）。

        真实链路（`game/task/task_controller.lua:343` + `config/quest_data.lua`）：
            10400 {}           → {quest_list: [{id, finish, progress}]}
            10406 {id}         → 提交该任务，发奖励
        13 条任务的 `commit_rewards` 里都有 **`{9, N}`**，
        **物品 9 = 活跃度** ⇒ 提交就涨活跃度。

        合计 **130 点**（宝箱满档 100）⇒ 做一半就够。
    ## ★★ 本轮修复（逐条）
    ```
    ① **活跃度读的是旧缓存** —— 原来收尾用 `_act_of(r)`，它读 `r.assets()`
       的**帧缓存**；`10406` 成功后新活跃度在**下一帧 10302 推送**里，
       提交瞬间缓存还是旧值 ⇒ 汇总永远显示「活跃 95 -> 95」（像没干活）。
       ⇒ 改用 `_act_of_live(r)`（发 10300 + 强制 refresh）。

    ② **finish==2（已提交）被当成「未完成」打印** ——
       `task_const.lua` 的 `task_status`：0=進行中 1=可提交 2=已提交 3=已過期。
       原来非 1 全塞进 `undone`，日志上会显示「进度 x/y」误导。
       ⇒ 拆成三档：可提交 / **已提交（跳过）** / 真未完成（要做玩法）。

    ③ **只提交、不领宝箱** —— 提交完活跃度涨了，但宝箱还得另跑
       `actchest`（用户得勾两个任务）。⇒ 加 `claim_chest`（默认 True）：
       提交完直接按 20300/20301 把**已达标未领**的档位领掉。
       ★ 只领「活跃度已经够」的档，不会多发一条写命令。
    ```

    协议：
        10400 {}          → {quest_list:[{id, finish, progress:[{value, target_val}]}]}
        10406 {id}        → 提交该任务（发 {9,N} = 活跃度）
        20300 {}          → {activity_box:[{activity}]} 已领档位
        20301 {activity}  → 领该档（25/50/75/100）
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("actdaily") or {}
        dry = bool(ps.get("dry_run", False))
        claim_chest = bool(ps.get("claim_chest", True))
        r = make_r(bot, log)
        from daily_runtime import daily_snapshot, finish_daily
        if dry:
            snapshot = daily_snapshot(r)
            ready = sum(1 for q in snapshot.values() if q["finish"] == 1)
            return TaskResult(True, 0, f"只读：可提交 {ready} 项，未执行",
                              skipped=True)
        return finish_daily(r, log=log, claim=claim_chest)["result"]

    return Task("actdaily", "★ 一鍵攒活躍", "活跃度", run, probe=10400,
                desc="10400 拉 13 条日常任务 → 10406 提交已完成的 →"
                     "（可选）20300/20301 领已达标宝箱。"
                     "★ 活跃度来自任务的 {9,N} 奖励（物品9=活跃度），"
                     "合计 130 点；★ 10980 小助手**不给**活跃度。"
                     "按任务提交状态复查；宝箱由服务端判定，不用资产缓存推断",
                need_team=False, default=True)


def mk_actchest():
    """★ 活跃度宝箱 —— 查已领档位 → 领已达标的。

    协议：
        20300 {}            → {activity_box: [{activity}]} 已领档位
        20301 {activity}    → 领该档（25/50/75/100）
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("actchest") or {}
        dry = bool(ps.get("dry_run", False))
        r = make_r(bot, log)
        from daily_runtime import chest_snapshot, finish_daily
        if dry:
            have = chest_snapshot(r)
            return TaskResult(True, 0, f"只读：已领宝箱 {have}，未执行",
                              skipped=True)
        return finish_daily(r, log=log, submit=False)["result"]

    return Task("actchest", "★ 活躍度寶箱", "活跃度", run, probe=20300,
                desc="20300 查已领 → 20301 领已达标的档位"
                     "（25/50/75/100 四档）",
                need_team=False, default=True)


# ======================================================================
# ★★★ 兑换商店（exchange）—— 用多余材料换有用道具
# ======================================================================
#: 货币 id → 中文名（`item_data.lua` 的 `data_assets_id2label`，**实测核对**）
#:
#: ★ pay_type 就是**资产 id**（不是道具 bid）：
#:   `13407` 回包里没写货币，靠 10302 的资产字段名对账确认 ——
#:   实测 type=2 order=1 付 5000，10302 里 `hero_soul` -5000（=资产 11）★
EXCH_ASSET_CN = {
    1: "金幣", 2: "銀幣", 3: "鑽石", 4: "紅鑽", 5: "經驗", 6: "夥伴經驗",
    7: "體力", 8: "競技幣", 9: "活躍度", 10: "公會貢獻", 11: "英魂",
    12: "功勳", 13: "Boss積分", 14: "友情點", 16: "公會經驗",
    17: "星魂", 18: "探寶積分", 19: "競技幣(舊)", 20: "競技猜分",
    21: "天梯幣", 22: "英雄經驗", 23: "普招積分", 24: "高招積分",
    25: "征戰勳章", 26: "神器祝福", 27: "精英幣", 28: "聖裝幣",
    29: "皮膚碎片", 30: "跨服幣", 31: "家園幣", 32: "聖器精煉",
    33: "跨服猜幣", 34: "跨服猜分", 35: "羽毛", 36: "勇者印記",
    37: "巔峰猜幣", 38: "巔峰猜分", 39: "預測點數", 41: "鳳姬活躍",
    42: "秘境幣", 46: "魚幣", 47: "海幣",
}

#: `data_shop_list` 的 32 家商店 → (中文名, 客户端配置表)
#: ★ 实测：**只有 6 家**能用 `13403` 拿到货架（有价格/限购/已买数）；
#:   其余回「該商城類型錯誤」—— 那些走 16660/26900/其它专用协议。
EXCH_SHELF_VERIFIED = [
    (4, "黑市", "data_shop_exchage_secret_"),      # 服务端随机货架
    (2, "夥伴/英魂", "data_shop_exchage_hero"),    # 服务端随机货架
    (9, "模組", "data_shop_exchage_cost"),         # 模块币商店
    (16, "探寶", "data_shop_exchage_guess"),       # ★ 本地配置表缺失
    (34, "跨服競技", "data_shop_exchage_crosschampion"),
    (43, "家園隨機", "data_shop_exchage_furniture"),
    (92, "星神", "data_shop_exchage_fishing"),
]

#: 客户端配置里有货、但服务端 13403 不认的商店（报告用，不发包）
EXCH_SHELF_CFG_ONLY = [
    (1, "道具", "data_shop_exchage_gold"),
    (5, "公會", "data_shop_exchage_guild"),
    (6, "競技", "data_shop_exchage_arena"),
    (17, "段位", "data_shop_exchage_elite"),
    (18, "皮膚", "data_shop_exchage_skin"),
    (28, "戰體", "data_shop_exchage_suit"),
    (30, "格鬥場", "data_shop_exchage_ladder"),
    (31, "精英商店", "data_shop_exchage_seer"),
    (36, "冠軍", "data_shop_exchage_crosschampion"),
    (37, "巔峰", "data_shop_exchage_peakchampion"),
    (41, "傢俱", "data_shop_exchage_furniture"),
    (42, "出行", "data_shop_exchage_pet"),
    (53, "英魂", "data_shop_exchage_herosoul"),
    (82, "秘境", "data_shop_exchage_secret"),
]


def _exch_cfg_path():
    """找 `exchange_data.lua`（发行包内嵌 / 热更新 / 安装包 三处都试）。

    ★ 搜索顺序与 `mk_stonedun` 的 `dungeon_stone_data.lua` 保持一致：
        ⓪ 打包内嵌 `RES_DIR/src_lua/config/`（PyInstaller onefile 的
           `sys._MEIPASS`，发行包走这条）
        ① `bot/src_lua/config/`（开发目录，`build_release` 会拷到这里）
        ② 父级 `hotfix_lua/config/`（热更新解密后，比安装包新）
        ③ 父级 `src_lua/config/`（安装包原始）
    """
    here = os.path.dirname(os.path.abspath(__file__))
    root = os.path.dirname(here)
    rel = os.path.join("src_lua", "config", "exchange_data.lua")
    cands = []
    # ⓪ 打包资源目录（只读）—— 冻结环境下必走这条
    try:
        import paths as _P
        cands.append(os.path.join(_P.RES_DIR, rel))
        cands.append(os.path.join(_P.APP_DIR, rel))
    except Exception:
        pass
    cands.append(os.path.join(here, rel))
    for _up in (1, 2):
        _b = root
        for _ in range(_up):
            _b = os.path.dirname(_b)
        cands.append(os.path.join(_b, "hotfix_lua", "config",
                                  "exchange_data.lua"))
        cands.append(os.path.join(_b, rel))
    cands.append(os.path.join(root, "hotfix_lua", "config",
                              "exchange_data.lua"))
    cands.append(os.path.join(root, rel))
    seen = set()
    for c in cands:
        if not c or c in seen:
            continue
        seen.add(c)
        if os.path.exists(c):
            return c
    return ""


def _exch_label2id():
    """`item_data.lua` 的 `data_assets_label2id`（资产名 → 资产 id，带缓存）。

    ★ 为什么要：`exchange_data.lua` 里 `pay_type` 大多数写的是**名字**
      （`pay_type="gold"` / `"guild"` / `"recruithigh_hero"`），
      而服务端 `13403` 回的是**数字 id**。两边要能对上账。
    """
    if "label2id" in _EXCH_CFG:
        return _EXCH_CFG["label2id"]
    out = dict(ASSET_NAME2ID)
    try:
        import game_info as _GI
        t = _GI._cfg("item_data.lua")
        i = t.find("data_assets_label2id = {")
        if i >= 0:
            body = t[i:t.find("}", i) + 1]
            for m in re.finditer(r"(\w+)\s*=\s*(\d+)", body):
                out.setdefault(m.group(1), int(m.group(2)))
    except Exception:
        pass
    _EXCH_CFG["label2id"] = out
    return out


def parse_exchange_cfg():
    """★★ 解析 `config/exchange_data.lua` → 完整兑换配置。

    ## 结构（客户端原文，`Config.ExchangeData`）
    ```
    data_shop_list           32 家商店（id / name / subtype / item_bid）
    data_shop_exchage_<x>    各店商品：type id order item_bid item_name
                             item_num pay_type price limit_day/week/month
                             discount …
    data_shop_exchage_cost   43 条规则（开放等级 / 刷新消耗 / 免费次数…）
    ```

    ## 解析结果（实测）
    ```
    32 家商店 / 19 张商品表 / 752 条商品 / 43 条规则
    ```

    Returns:
        `{"ok":bool, "path":str, "shops":[...], "goods":[...],
          "rules":{...}, "by_type":{type: [...]}, "n_goods":int}`
    """
    p = _exch_cfg_path()
    out = {"ok": False, "path": p, "shops": [], "goods": [],
           "rules": {}, "by_type": {}, "n_goods": 0}
    if not p:
        return out
    try:
        t = open(p, encoding="utf-8", errors="replace").read()
    except Exception:
        return out

    def _brace(s, i):
        """从 s[i]=='{' 起取配对花括号。"""
        depth, k, n = 0, i, len(s)
        while k < n:
            if s[k] == "{":
                depth += 1
            elif s[k] == "}":
                depth -= 1
                if depth == 0:
                    return s[i:k + 1]
            k += 1
        return s[i:]

    def _fld(body, key):
        """取 `key=value`（去引号 / int / str）。"""
        m = re.search(r"\b" + re.escape(key) + r"\s*=\s*"
                      r"(\"(?:[^\"\\]|\\.)*\"|'(?:[^'\\]|\\.)*'|-?\d+)",
                      body)
        if not m:
            return None
        v = m.group(1)
        if v and v[0] in "\"'":
            return v[1:-1]
        try:
            return int(v)
        except ValueError:
            return v

    # ---- ① data_shop_list（32 家）----
    i = t.find("Config.ExchangeData.data_shop_list = {")
    if i >= 0:
        body = _brace(t, t.find("{", i))
        for m in re.finditer(r"\[(\d+)\]\s*=\s*\{", body):
            e = _brace(body, m.end() - 1)
            sub = re.search(r"subtype\s*=\s*\{([^}]*)\}", e)
            out["shops"].append({
                "id": int(m.group(1)),
                "name": _fld(e, "name") or "",
                "item_bid": _fld(e, "item_bid"),
                "subtype": [int(x) for x in
                            re.findall(r"\d+", sub.group(1))]
                           if sub else [],
                "limit": _fld(e, "limit"),
                "sort": _fld(e, "sort"),
            })

    # ---- ② data_shop_exchage_cost（43 条规则）----
    i = t.find("Config.ExchangeData.data_shop_exchage_cost = {")
    if i >= 0:
        body = _brace(t, t.find("{", i))
        for m in re.finditer(r"\[?\"?(\w+)\"?\]?\s*=\s*\{key=", body):
            e = _brace(body, m.end() - 1)
            v = _fld(e, "val")
            if v is None:
                vm = re.search(r"val\s*=\s*(\{[^}]*\}|\"[^\"]*\")", e)
                v = vm.group(1) if vm else None
            out["rules"][m.group(1)] = {"val": v, "desc": _fld(e, "desc")}

    # ---- ③ 各商品表 ----
    for m in re.finditer(r"Config\.ExchangeData\.(data_shop_exchage_\w+)"
                         r"\s*=\s*\{", t):
        tbl = m.group(1)
        if tbl.endswith("_cost") or tbl.endswith("_boss_type"):
            continue
        body = _brace(t, m.end() - 1)
        for mm in re.finditer(r"\[(\d+)\]\s*=\s*\{", body):
            e = _brace(body, mm.end() - 1)
            g = {
                "table": tbl,
                "key": int(mm.group(1)),
                "type": _fld(e, "type"),
                "id": _fld(e, "id"),
                "order": _fld(e, "order"),
                "item_bid": _fld(e, "item_bid"),
                "item_name": _fld(e, "item_name") or "",
                "item_num": _fld(e, "item_num") or 1,
                "pay_type": _fld(e, "pay_type"),
                "price": _fld(e, "price") or 0,
                "discount": _fld(e, "discount") or 0,
                "limit_day": _fld(e, "limit_day") or 0,
                "limit_week": _fld(e, "limit_week") or 0,
                "limit_month": _fld(e, "limit_month") or 0,
                "limit_vip": _fld(e, "limit_vip") or 0,
            }
            # ★ 实付价：有折扣就按折扣（实测服务端就扣这个数）
            pt = g["pay_type"]
            if isinstance(pt, str):
                # ★★ 配置里大量是**字符串资产名**（`gold` / `guild` /
                #   `recruithigh_hero` / `sky_coin` …），不是数字。
                #   用 `item_data.lua` 的 `data_assets_label2id` 换成 id，
                #   否则面板上会显示成 `gold` 而不是「鑽石」。
                pt = ASSET_NAME2ID.get(pt) or _exch_label2id().get(pt)
                g["pay_type"] = pt
            g["pay_cn"] = (EXCH_ASSET_CN.get(pt) if isinstance(pt, int)
                           else str(pt or ""))
            pr, dc = int(g["price"] or 0), int(g["discount"] or 0)
            g["pay"] = dc if 0 < dc < pr else pr
            out["goods"].append(g)
    out["n_goods"] = len(out["goods"])
    for g in out["goods"]:
        if isinstance(g.get("type"), int):
            out["by_type"].setdefault(g["type"], []).append(g)
    out["ok"] = bool(out["goods"])
    return out


#: 兑换配置缓存（解析一次，任务/面板共用）
_EXCH_CFG = {}


def exchange_cfg():
    """带缓存的 `parse_exchange_cfg()`。"""
    if "cfg" not in _EXCH_CFG:
        _EXCH_CFG["cfg"] = parse_exchange_cfg()
    return _EXCH_CFG["cfg"]


def parse_exch_plan(text):
    """把兑换计划解析成 `[(type, order, num)]`。

    支持三种写法（逗号分隔，可混用）：
        `2:1`        → type=2 的 order=1，换 1 个
        `2:1*3`      → type=2 的 order=1，换 3 个
        `2:1@2`      → 同上（* 和 @ 都认）
        `evt:993066:8` → 活动兑换（16660 bid=993066, aim=8）

    Returns:
        `[(kind, a, b, num)]`，kind ∈ {"shelf", "evt"}
    """
    out = []
    for part in str(text or "").replace("，", ",").replace("；", ",").split(","):
        s = part.strip()
        if not s:
            continue
        num = 1
        for sep in ("*", "@", "x"):
            if sep in s:
                s, _, rhs = s.partition(sep)
                try:
                    num = max(1, int(rhs.strip()))
                except ValueError:
                    num = 1
                s = s.strip()
                break
        bits = [b.strip() for b in s.split(":") if b.strip()]
        if len(bits) >= 3 and bits[0].lower() in ("evt", "event", "a"):
            try:
                out.append(("evt", int(bits[1]), int(bits[2]), num))
            except ValueError:
                continue
        elif len(bits) >= 2:
            try:
                out.append(("shelf", int(bits[0]), int(bits[1]), num))
            except ValueError:
                continue
    return out


def _exch_assets(r):
    """读一份**新鲜**的资产（10302），返回 `{资产id: 余额}`。"""
    raw = {}
    try:
        raw = r.assets(refresh=True) or {}
    except Exception:
        raw = {}
    out = {}
    for k, v in raw.items():
        if not isinstance(v, (int, float)):
            continue
        aid = ASSET_NAME2ID.get(k)
        if aid:
            out[int(aid)] = int(v)
    return out, raw


#: 资产字段名 → 资产 id（`item_data.lua data_assets_label2id`，核对过）
ASSET_NAME2ID = {
    "coin": 1, "silver_coin": 2, "gold": 3, "red_gold": 4, "exp": 5,
    "partner_exp": 6, "energy": 7, "arena_cent": 8, "activity": 9,
    "guild": 10, "hero_soul": 11, "feat_point": 12, "boss_point": 13,
    "friend_point": 14, "guild_exp": 16, "star_hun": 17, "star_point": 18,
    "arena_coin": 19, "arena_guesscent": 20, "sky_coin": 21,
    "hero_exp": 22, "recruit_hero": 23, "recruithigh_hero": 24,
    "expedition_medal": 25, "artifact_bless": 26, "elite_coin": 27,
    "holy_eqm_coin": 28, "skin_debris": 29, "cluster_coin": 30,
    "home_coin": 31, "hallow_refine": 32, "cluster_guess_coin": 33,
    "cluster_guess_cent": 34, "feather_exchange": 35, "brave_symbol": 36,
    "peak_guess_coin": 37, "peak_guess_cent": 38, "predict_point": 39,
    "fj_activity": 41, "secret_coin": 42, "fish_coin": 46, "sea_coin": 47,
}


def mk_mallbuy():
    """task_feature"""
    def run(bot, ctx):
        import mall_buy
        return mall_buy.run_task(make_r(bot, ctx.get("log")),
                                 (ctx.get("params") or {}).get("mallbuy"),
                                 ctx.get("log"), ctx.get("stop"), plan="weekly")

    return Task("mallbuy", "★ 商城買物（周常）", "资源", run,
                probe=None,
                desc="公會碎片与芯片、秘境寶石；竞技商店另需开启一次周购买，逐份核对扣款和入包")


def mk_mallbuy_daily():
    """★ 商城買物（每日）—— 高級核核/高招券。"""
    def run(bot, ctx):
        import mall_buy
        return mall_buy.run_task(make_r(bot, ctx.get("log")),
                                 (ctx.get("params") or {}).get("mallbuy_daily"),
                                 ctx.get("log"), ctx.get("stop"), plan="daily")

    return Task("mallbuy_daily", "★ 商城買物（每日）", "资源", run,
                probe=None, desc="高級芯核每日限购1份，25鑽石；需明确开启鑽石消耗并设置预算")


def mk_exchange():
    def run(bot, ctx):
        from exchange_runtime import run_exchange
        return run_exchange(make_r(bot, ctx.get("log")),
                            (ctx.get("params") or {}).get("exchange"),
                            ctx.get("log"), ctx.get("stop"))
    return Task("exchange", "★★ 兌換商店", "资源", run, probe=None,
                desc="预留材料与预算，逐项核对限购、扣款和物品到账；默认只预览，不刷新或补买材料",
                need_team=False, default=False)


def _legacy_mk_exchange():
    """task_feature"""
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("exchange") or {}
        dry = bool(ps.get("dry_run", True))
        r = make_r(bot, log)
        acts, ok_n = [], 0

        # ---------- ① 配置表（离线也要能报「有多少可换」） ----------
        cfg = exchange_cfg()
        if cfg.get("ok"):
            log(f"  配置表 {os.path.basename(cfg['path'])}："
                f"{len(cfg['shops'])} 家商店 / {cfg['n_goods']} 条商品 / "
                f"{len(cfg['rules'])} 条规则")
        else:
            log("  配置表 exchange_data.lua 未找到（只靠服务端货架）")

        # ---------- ② 资产（算材料够不够） ----------
        bal, raw = _exch_assets(r)
        log(f"  资产 {len(bal)} 项：" + "，".join(
            f"{EXCH_ASSET_CN.get(k, k)}={v}"
            for k, v in sorted(bal.items())[:12]) + " …")
        # ★★ 实测踩坑：刚进服时 10302 推送可能还没到 ⇒ 读到 0 项资产，
        #   接着 13403 全「无货」—— 看着像「功能全挂」，其实是**连接没热**。
        #   ⇒ 重试一轮（发 10300 + 再读一次），仍为 0 就明确报「连接未就绪」。
        warmed = False
        if not bal:
            log("  资产为空 ⇒ 连接可能还没热，重试一轮…")
            for _try in (1, 2):
                try:
                    r.send(10300, {}, secs=2.5)
                except Exception:
                    pass
                time.sleep(1.2)
                bal, raw = _exch_assets(r)
                if bal:
                    warmed = True
                    log(f"  重试后资产 {len(bal)} 项 ✔")
                    break
            if not bal:
                return TaskResult(
                    True, 0,
                    "連接未就緒：10302 資產一直讀不到（重試 2 次）"
                    "⇒ 不發任何貨，稍後重跑",
                    acts, idle=True)

        # ---------- ③ 服务端货架（13403） ----------
        types = ps.get("types") or [x[0] for x in EXCH_SHELF_VERIFIED]
        shelves = {}
        for tid in types:
            try:
                d = r.send(13403, {"type": int(tid)}, secs=8) or {}
            except Exception as e:
                log(f"  13403 type={tid} 异常 {type(e).__name__}: {e}")
                continue
            items = [x for x in (d.get("item_list") or [])
                     if isinstance(x, dict)]
            if items:
                shelves[int(tid)] = items
                log(f"  13403 type={tid:<2} 货架 {len(items)} 件"
                    f"（免费刷新 {d.get('free_count')} / 上限 {d.get('num')}）")
            else:
                log(f"  13403 type={tid:<2} {d.get('msg') or '无货'}")
                continue
            time.sleep(0.45)

        # ★ 货架全空 + 资产也是空的 ⇒ 连接没热，别误报「没有可兑换」
        if not shelves and not bal:
            return TaskResult(
                True, 0,
                "連接未就緒：資產/貨架都讀不到 ⇒ 不發任何貨，稍後重跑",
                acts, idle=True)

        # ---------- ④ 活动兑换（16660） ----------
        events = {}
        try:
            d = r.send(16660, {}, secs=9) or {}
            for h in (d.get("holiday_exchanges") or []):
                if not isinstance(h, dict):
                    continue
                bid = int(h.get("bid") or 0)
                events[bid] = h
                log(f"  16660 活动 [{bid}] {h.get('exchange_name')} "
                    f"材料 need_id={h.get('need_id')} "
                    f"{len(h.get('exchange_list') or [])} 项")
            acts.append({"cmd": 16660, "reply": {"events": len(events)}})
        except Exception as e:
            log(f"  16660 异常 {type(e).__name__}: {e}")

        # ---------- ⑤ 材料盘点（背包 10500，活动兑换需要） ----------
        bag = {}
        if events:
            try:
                b = r.send(10500, {}, secs=9) or {}
                for it in (b.get("item_list") or []):
                    if isinstance(it, dict):
                        bid = int(it.get("base_id") or 0)
                        bag[bid] = bag.get(bid, 0) + int(
                            it.get("quantity") or 0)
                log(f"  10500 背包 {len(bag)} 种"
                    f"（活动材料类 {sum(1 for k in bag if k >= 500000)} 种）")
            except Exception as e:
                log(f"  10500 异常 {type(e).__name__}: {e}")

        # ---------- ⑥ 组计划 ----------
        plan = parse_exch_plan(ps.get("items"))
        keep = {}
        for part in str(ps.get("keep") or "").replace("，", ",").split(","):
            if ":" in part:
                a, _, b = part.partition(":")
                try:
                    keep[int(a.strip())] = int(b.strip())
                except ValueError:
                    pass
        allow_dia = bool(ps.get("allow_diamond", False))

        todo = []      # [(kind, tid/evt, order/aim, num, 单价, 货币, 名)]
        skipped = []   # [(说明, 原因)]

        if plan:
            # ★ 用户给了明确清单 ⇒ 只按清单来
            for kind, a, b, num in plan:
                if kind == "shelf":
                    items = shelves.get(int(a)) or []
                    g = next((x for x in items
                              if int(x.get("order") or 0) == int(b)), None)
                    if not g:
                        skipped.append((f"{a}:{b}", "货架上没有该 order"))
                        continue
                    unit = _exch_pay(g)
                    todo.append(("shelf", int(a), int(b), num, unit,
                                 int(g.get("pay_type") or 0),
                                 f"{g.get('item_id')}×{g.get('item_num')}",
                                 g))
                else:
                    h = events.get(int(a))
                    if not h:
                        skipped.append((f"evt:{a}:{b}", "16660 没有该活动"))
                        continue
                    e = next((x for x in (h.get("exchange_list") or [])
                              if int(x.get("aim") or 0) == int(b)), None)
                    if not e:
                        skipped.append((f"evt:{a}:{b}", "活动里没有该 aim"))
                        continue
                    todo.append(("evt", int(a), int(b), num,
                                 int(e.get("expend_num") or 0),
                                 int(e.get("expend_id") or 0),
                                 e.get("aim_str") or "", e))
        elif bool(ps.get("auto", True)):
            # ★★ 自动模式（保守）：从**有余量的货币**里挑「还能买 + 买得起」的
            #
            #   ★ 设计原则（用户要求「材料攒着没用，自动换成有用的」）：
            #     ① **绝不花钻石**（除非 allow_diamond）
            #     ② 每种货币**按余量排序优先**（余量越大的越先花）
            #     ③ 单个商品默认只买 **1 个**（max_qty），
            #        总共最多 **max_items 个**（默认 5）⇒ 不会一次扫光
            #     ④ 买完保留 `keep` 指定的下限
            max_items = max(1, int(ps.get("max_items", 5) or 5))
            max_qty = max(1, int(ps.get("max_qty", 1) or 1))
            moneyless = ps.get("types") or [x[0] for x in EXCH_SHELF_VERIFIED]
            cand = []
            for tid, items in shelves.items():
                if int(tid) not in [int(x) for x in moneyless]:
                    continue
                for g in items:
                    pt = int(g.get("pay_type") or 0)
                    unit = _exch_pay(g)
                    have = bal.get(pt, 0)
                    left = _exch_left(g)
                    if left <= 0:
                        continue
                    if unit <= 0 or have <= 0:
                        continue
                    if pt in (3, 4, 15) and not allow_dia:
                        skipped.append(
                            (f"type{tid}#{g.get('order')}",
                             "要花鑽石（未开 allow_diamond）"))
                        continue
                    low = keep.get(pt, 0)
                    can = min(left, max_qty, (have - low) // unit)
                    if can <= 0:
                        continue
                    # 排序键：货币余量大 → 先花；同货币内单价低的先买
                    cand.append((-(have - low) * 1000 // max(1, unit),
                                 unit, tid, g, pt, can))
            cand.sort(key=lambda x: (x[0], x[1]))
            for _sc, unit, tid, g, pt, can in cand[:max_items]:
                todo.append(("shelf", tid, int(g.get("order") or 0),
                             int(can), unit, pt,
                             f"{g.get('item_id')}×{g.get('item_num')}",
                             g))
            # ---- 活动兑换 ----
            for bid, h in events.items():
                eid = int(h.get("need_id") or 0)
                have = bag.get(eid, 0)
                big = 0
                for e in (h.get("exchange_list") or []):
                    big = max(big, int(e.get("expend_num") or 0))
                if have <= 0:
                    skipped.append((f"evt:{bid}",
                                    f"材料 {eid} 一个都没有（0/{big}）"))
                    continue
                for e in (h.get("exchange_list") or []):
                    unit = int(e.get("expend_num") or 0)
                    left = _exch_left(e)
                    if unit <= 0 or left <= 0:
                        continue
                    can = min(left, max_qty, have // unit)
                    if can <= 0:
                        continue
                    todo.append(("evt", bid, int(e.get("aim") or 0),
                                 int(can), unit, eid,
                                 e.get("aim_str") or "", e))
        else:
            return TaskResult(True, 0,
                              "没有配置 items 且 auto=False，只做了只读盘点",
                              acts, idle=True)

        # ---------- ⑦ 算清材料（不够就别发） ----------
        need_by_cur = {}
        real = []
        for (kind, a, b, num, unit, cur, nm, raw_obj) in todo:
            have = bal.get(cur, 0) if kind == "shelf" else bag.get(cur, 0)
            want = num * unit
            low = keep.get(cur, 0) if kind == "shelf" else 0
            afford = max(0, (have - low) // unit) if unit > 0 else 0
            if afford <= 0:
                skipped.append(
                    (f"{kind}:{a}:{b}",
                     f"{EXCH_ASSET_CN.get(cur, cur)} 不够"
                     f"（有 {have}，单价 {unit}，保留下限 {low}）"))
                continue
            if afford < num:
                skipped.append(
                    (f"{kind}:{a}:{b}", f"只够 {afford} 个（要 {num}）⇒ 按 {afford} 发"))
                num = afford
            need_by_cur[cur] = need_by_cur.get(cur, 0) + num * unit
            real.append((kind, a, b, num, unit, cur, nm, raw_obj))

        if not real:
            log("  ⇒ 没有可执行的兑换（材料不足 / 限购已满 / 配置为空）")
            for nm, why in skipped[:12]:
                log(f"    · {nm}：{why}")
            return TaskResult(True, 0,
                              f"无可兑换（{len(skipped)} 项被跳过）",
                              acts, idle=True)

        log("  计划：")
        for (kind, a, b, num, unit, cur, nm, _o) in real:
            log(f"    · {kind} {a}:{b} ×{num}  单价 {unit} "
                f"{EXCH_ASSET_CN.get(cur, cur)}  = {num * unit}  [{nm}]")
        log("  合计花费：" + "，".join(
            f"{EXCH_ASSET_CN.get(k, k)} {v}" for k, v in need_by_cur.items()))

        if dry:
            log("  （dry_run，未发货）")
            return TaskResult(True, 0,
                              f"dry：{len(real)} 项可换，花费 "
                              + "/".join(f"{EXCH_ASSET_CN.get(k, k)}{v}"
                                         for k, v in need_by_cur.items()),
                              acts, idle=True)

        # ---------- ⑧ 真发（逐条，回包打印） ----------
        log("  === 开始发货（每条回包）===")
        for (kind, a, b, num, unit, cur, nm, raw_obj) in real:
            if kind == "shelf":
                vals = {"order": b, "type": a, "buy_type": 1, "num": num}
            else:
                vals = {"bid": a, "aim": b, "num": num}
            cmd = 13407 if kind == "shelf" else 16661
            try:
                rr = r.send(cmd, vals, secs=10)
            except Exception as e:
                log(f"    {cmd} {vals} 异常 {type(e).__name__}: {e}")
                acts.append({"cmd": cmd, "vals": vals,
                             "error": f"{type(e).__name__}: {e}"})
                continue
            okk = isinstance(rr, dict) and rr.get("code") in (1, 256)
            ok_n += 1 if okk else 0
            log(f"    {cmd} {vals} → {rr}  {'✔' if okk else '✗'}"
                f"  [{nm}]")
            acts.append({"cmd": cmd, "vals": vals, "reply": rr, "ok": okk})
            time.sleep(1.0)

        # ---------- ⑨ 对账（重读资产/背包） ----------
        bal2, _raw2 = _exch_assets(r)
        diff = []
        for k, v in need_by_cur.items():
            b0, b1 = bal.get(k, 0), bal2.get(k, 0)
            if b0 != b1:
                diff.append(f"{EXCH_ASSET_CN.get(k, k)} {b0}→{b1}")
        if diff:
            log("  资产变化：" + "，".join(diff))
        else:
            log("  资产无明显变化（可能走推送，下次登录可见）")

        tail = f"（跳过 {len(skipped)} 项）" if skipped else ""
        return TaskResult(True, ok_n,
                          f"兑换 {ok_n}/{len(real)} 项{tail}", acts,
                          idle=(ok_n == 0))

    return Task("exchange", "★★ 兌換商店", "资源", run, probe=13403,
                desc="13403 拉货架（实测只有 6 个 type 有货）→ 13407 购买；"
                     "16660 活动兑换 → 16661。"
                     "★ 实付 = discount>0 ? discount : price（真服验证）。"
                     "★ 发货前先核材料/限购/保留额，不够不发行。"
                     "★ 默认 dry_run=True",
                need_team=False, default=False)


def _exch_pay(g):
    """13403 一条商品的**实付价**（有折扣就按折扣 —— 真服实测）。"""
    try:
        pr = int(g.get("price") or 0)
        dc = int(g.get("discount") or 0)
    except (TypeError, ValueError):
        return 0
    return dc if 0 < dc < pr else pr


def _exch_left(g):
    """还能换几次。

    * `13403` 货架：`limit_count - has_buy`（`limit_count=0` ⇒ 不限，**不自动买**）
    * `16660` 活动兑换：`limit_buy - buy_count`（`limit_buy=0` ⇒ 不限，同样不自动买）
    """
    try:
        lim = int(g.get("limit_count") or g.get("limit_buy") or 0)
        got = int(g.get("has_buy") or g.get("buy_count") or 0)
    except (TypeError, ValueError):
        return 0
    if lim <= 0:
        return 0           # 服务端没给限购 ⇒ 不自动买（避免误刷）
    return max(0, lim - got)


def mk_actchain():
    def run(bot, ctx):
        from daily_runtime import run_daily_flow
        return run_daily_flow(bot, params=ctx.get("params"), log=ctx.get("log", print),
                              stop=ctx.get("stop"), keys=ctx.get("daily_keys"),
                              on_progress=ctx.get("daily_progress"))

    return Task("actchain", "★ 活躍一條龍", "活跃度", run, probe=10400,
                desc="按已注册玩法完成日常 → 提交并复查 → 领取四档宝箱；"
                     "已达标任务不重复消耗，仍未完成的项目单独列出",
                need_team=False, default=True)


def _legacy_mk_actchain():
    """★ 活跃一条龙 —— 先攒活跃，再领宝箱，最后报告差多少。

    顺序很重要：**先做日常（攒活跃）→ 再领宝箱**，
    反过来的话刚做的活跃度就白攒了（要等下次）。
    """
    def run(bot, ctx):
        log = ctx.get("log", print)
        ps = (ctx.get("params") or {}).get("actchain") or {}
        dry = bool(ps.get("dry_run", False))
        r = make_r(bot, log)
        acts, ok_n = [], 0

        before = _act_of(r)
        # ★★ 第 0 步：先把「安全免费」的玩法跑一遍，让日常任务达成
        #
        # 为什么加：日常任务要**先达成**才能提交。用户勾「活跃一条龙」
        # 就是想要「一条龙」——不想自己去勾 10 个任务。
        #
        # ★ 只跑安全的（不花钻）：
        #   friendenergy(好友贈送+5) arena(競技場+15) fastcombat(快速作戰+15)
        #   tower(通天塔+10) guildboss(公會Boss+15) donate(公會捐獻+10)
        #   endless(無盡試煉+10) dispatch(派遣+10) stonedun(日常副本+10)
        #   equipmake(裝備合成+15)
        #   ⇒ 合计 120 点 > 宝箱满档 100 ⇒ **不用碰花钻的**
        do_gameplay = bool(ps.get("do_gameplay", True))
        if do_gameplay and not dry:
            log(f"=== 第 0 步：先做玩法（让日常任务达成）===")
            try:
                import task_runner as _TR
                _all = _TR.build_tasks()
                # ★★★ 统筹优化（用户提示3）：
                #   「先把任务做完再去领活跃度」「时间规划一下有统筹方法」
                #   ⇒ **发一次 10400 拿全部 13 条进度**，各玩法共享快照，
                #     不再各自重复查（原来一个号要发 5~7 次 10400）
                _snap = quest_snapshot(r, log=log)
                _n_done = sum(1 for k, v in _snap.items()
                              if k != "_raw" and v.get("finish") == 1)
                _n_todo = sum(1 for k, v in _snap.items()
                              if k != "_raw" and v.get("finish") == 0)
                log(f"    [快照] 13 条日常：可提交 {_n_done} / "
                    f"进行中 {_n_todo}")
                # ★★★ 统筹优化（提示3）：把快照**塞进 ctx**，
                #   让下游玩法（equipmake 等）**复用**，不各自重查 10400
                ctx["_quest_snap"] = _snap

                # ★ 提示1：通天塔扫荡 3 次吃满（用快照，不重复查）
                try:
                    _ts = tower_sweep_fast(r, _snap, log=log, times=3)
                    log(f"    [通天塔扫荡] tried={_ts.get('tried')} "
                        f"skipped={_ts.get('skipped')} "
                        f"progress={_ts.get('progress')}")
                except Exception as e:
                    log(f"    [通天塔扫荡] 异常 {type(e).__name__}: {e}")
                # ★ 提示2：招募 1 高 + 2 低（用快照）
                try:
                    _rh = recruit_hint_fast(r, _snap, log=log,
                                            high=1, normal=2)
                    log(f"    [招募] tried={_rh.get('tried')} "
                        f"skipped={_rh.get('skipped')} "
                        f"progress={_rh.get('progress')}")
                except Exception as e:
                    log(f"    [招募] 异常 {type(e).__name__}: {e}")
                # ★★★ 统筹优化（提示3）：**合并复查一次**
                #   通天塔和招募都做完后，**一次 10400 查两条**
                _chk = quest_progress_multi(r, [90012, 90003])
                for _qid, _nm in ((90012, "通天塔"), (90003, "招募")):
                    log(f"    [复查] {_qid} {_nm} = {_chk.get(_qid)}")
                if _chk.get(90012):
                    _ts["progress"] = _chk[90012]
                if _chk.get(90003):
                    _rh["progress"] = _chk[90003]
                # ★★★ `90025 酒店約會`（+5）+ ★ 用户提示4：**每天 5 次吃满**
                #
                #   ## 用户提示4（原话）
                #   > 「酒吧约会之前写过啊，可以稳定每次拿200」
                #
                #   ## ★★★ 权威确认（`config/partner_love_data.lua`）
                #   ```lua
                #   Config.PartnerLoveData.data_get_const = {
                #     ["daily_plot_num"] = {code="daily_plot_num", val=5,
                #                           desc="每日劇情播放次數"},  -- ★ 5 次
                #     ["max_point_level"] = {val=10, desc="好感度最大等級"}
                #   }
                #   ```
                #   ⇒ **每天 5 次 × 200 钻 = 1000 钻/天**
                #
                #   ## ★ 我上轮的错
                #   为了「只完成 `90025`」，传了 `times=1`
                #   ⇒ **每次浪费 4 次 = 800 钻**。已改成 **5 次**。
                #   （`date` 自带「今日次数已满」容错 ⇒ 超额也安全）
                try:
                    _dt = _all.get("date")
                    if _dt is not None:
                        _dctx = dict(ctx)
                        _dp = dict((_dctx.get("params") or {}))
                        # ★ times=5（每日上限，见 partner_love_data）
                        _dp["date"] = {"plot": 103, "times": 5,
                                       "dry_run": dry}
                        _dctx["params"] = _dp
                        _rr = _dt.run(bot, _dctx)
                        log(f"    [date 酒吧約會] {_rr.status_text}  "
                            f"{str(_rr.detail)[:70]}")
                except Exception as e:
                    log(f"    [date 酒吧約會] 异常 {type(e).__name__}: {e}")

                # ★★★ 新破解玩法（本轮）：能真正推进 90018 / 90013
                #
                #   ① 無盡試煉（90018）—— 三要素（`endless_trail2.py`）：
                #      阵法 1~6 + owner_id 统一 + 阵营匹配 & bid 去重
                #      （旧的 `"endless"` 走 type=5，**不计入 90018**）
                try:
                    import endless_trail2 as _ET2

                    class _ER:
                        pass

                    _ER.cli = getattr(r, "cli", None)
                    _ER._bot = getattr(r, "bot", None)   # ★ RShim.bot
                    _er = _ET2.endless_fight(_ER, log=log, formation=1,
                                             want=5)
                    log(f"    [無盡試煉三要素] code={_er.get('code')} "
                        f"{(_er.get('msg') or '')[:40]}")
                except Exception as e:
                    log(f"    [無盡試煉三要素] 异常 {type(e).__name__}: {e}")
                #   ② 公會Boss（90013）—— ★★★ **只走竞态，不发 21308**
                #
                #   ★ 用户 2026-10-17 明确要求：
                #   > 「公会boos记得走竞态」
                #   问过之后确认：「**只走竞态，完全不发 21308**」
                #
                #   实测补充（保留记录）：
                #     · 竞态会扣 `21300.count`（1→0），但不推进 `90013`
                #     · `21308` 真挑战推进 `90013`，但不扣 count
                #   ⇒ 用户选择**只走竞态**（按用户偏好，不擅自加 21308）
                try:
                    import guild_race as _GR
                    if hasattr(_GR, "run_guild_race_daily"):
                        _gr = _GR.run_guild_race_daily(bot, ctx)
                        log(f"    [公會競態] 轮={_gr.get('races')} "
                            f"命中={_gr.get('hits')} "
                            f"买次数={'是' if _gr.get('bought') else '否'}")
                except Exception as e:
                    log(f"    [公會競態] 异常 {type(e).__name__}: {e}")

                # ★★★ 每日點金（16638）—— 白拿金币，不花钻石
                #
                #   用户要求：「所有号都要记得领挂机奖励和每天的免费点金」
                #   ★ 规则（`misc_data.lua touch_gold_tips`）：
                #     每日刷新 3 次（0:00 / 9:00 / 19:00），每次重置剩余次数
                #   ★ 协议（真服实测）：`16638 {type, type2}`
                #     type:  1=基础点金 / 2=进阶点金
                #     type2: 1=第1档 / 2=第2档
                #     实测金币：type1/1 +8万、type1/2 +32万、
                #              type2/1 +150万、type2/2 +450万
                #     **全部钻石 0 消耗**，一轮合计 **640 万金币**
                # ★★★ 每日簽到（14100 查 / 14101 领）
                #   用户要求：「主页——福利——签到，那里也领一下」
                #   协议（`welfare_controller.lua`）：
                #     14100 -> {day, status}       status=0 可领
                #     14101 -> {code, msg, day, status}

                try:
                    _sd = r.send(14100, {}, secs=9) or {}
                    _sst = _sd.get("status")
                    _sday = _sd.get("day")
                    if _sst == 0 or _sst == 1:
                        _sr = r.send(14101, {}, secs=10) or {}
                        _sc = _sr.get("code")
                        _smsg = str(_sr.get("msg") or "")
                        if _sc in (1, 256):
                            log(f"    [每日簽到] 第 {_sr.get('day')} 天 领取成功")
                        elif "沒有可以領取" in _smsg or "没有可以领取" in _smsg:
                            log(f"    [每日簽到] 今天已领（day={_sday}）")
                        else:
                            log(f"    [每日簽到] {_sr}")
                    else:
                        log(f"    [每日簽到] status={_sst} 跳过")
                except Exception as e:
                    log(f"    [每日簽到] 异常 {type(e).__name__}")

                try:
                    _gt_total = 0
                    _gt_n = 0
                    # ★★★ 2026-10-18 实测修正（用户要求「默认点免费的」）：
                    #   (1,1) -> code=1 免费      ★
                    #   (1,2) -> "VIP2方可開啟此功能"  ← 要 VIP2
                    #   (2,1) -> code=1 免费 +300万 ★
                    #   (2,2) -> code=0 额度用完
                    #   ⇒ 默认只点 (1,1) 和 (2,1)
                    for _tp, _t2 in ((1, 1), (2, 1)):
                        _rr = r.send(16638, {"type": _tp, "type2": _t2},
                                     secs=9)
                        if (isinstance(_rr, dict)
                                and _rr.get("code") in (1, 256)):
                            _g = sum((x.get("num") or 0)
                                     for x in (_rr.get("awards2") or [])
                                     if isinstance(x, dict)
                                     and x.get("bid") in (1, 22))
                            _gt_total += _g
                            _gt_n += 1
                        time.sleep(0.7)
                    if _gt_n:
                        log(f"    [每日點金] {_gt_n} 档 金币 +{_gt_total:,}")
                except Exception as e:
                    log(f"    [每日點金] 异常 {type(e).__name__}")

                # ★★★ 挂机奖励（13017 查 / 13018 领）
                #
                #   用户指正：「你怎么不帮我领挂机奖励啊」
                #   实测：`13017` -> {hook_time: 43200（12h满）, list:[4种]}
                #         `13018` -> {code:1}  ★ 一键领
                #         hook_time **43200 → 0**
                try:
                    _hd = r.send(13017, {}, secs=8) or {}
                    _hl = _hd.get("list") or []
                    if _hl:
                        _hr = r.send(13018, {}, secs=8)
                        log(f"    [掛機獎勵] {_hd.get('hook_time')}s "
                            f"{len(_hl)}种 -> code={(_hr or {}).get('code')}")
                except Exception as e:
                    log(f"    [掛機獎勵] 异常 {type(e).__name__}")

                # ★★★ 盛典活躍挑戰领奖（24810 查 / 24812 领）
                #
                #   用户指正：「秋日盛典里面的日常任务也没帮我领」
                #   ★ 抓包破解（用户让接管 MuMu，从「夏日盛典 → 活躍挑戰」抓的）：
                #     `24810 {}` -> {quest_list:[{id, finish}]}
                #     `24812 {id}` -> {code, msg, id}    ★ 领取
                #     finish: 0=未完成 1=**可领** 2=已领

                try:
                    import festival_claim as _FC
                    _fr = _FC.claim_all(r, log=log)
                    _n = len(_fr.get("claimed") or [])
                    if _n:
                        _gb = _fr.get("gems_before")
                        _ga = _fr.get("gems_after")
                        _d = ((_ga or 0) - (_gb or 0)) if (_gb is not None
                                                           and _ga is not None) else 0
                        log(f"    [盛典活躍挑戰] 領到 {_n} 条  钻石{_d:+d}")
                except Exception as e:
                    log(f"    [盛典活躍挑戰] 异常 {type(e).__name__}: {e}")

                # ★★★ 总活动任务领奖（16602 查 / 16603 详情 / 16604 领）
                #
                #   用户指正：「秋日盛典里面的日常任务也没帮我领」
                #   实测 `991027 簽到好禮`：
                #     aim=1 累計登陸1天 300钻  status=1
                #     aim=2 累計登陸2天 200券  status=1
                #     aim=3 累計登陸3天 5高招 status=1
                #   16604 -> {'code':1} × 3 ⇒ **+300 钻**
                try:
                    _hd = r.send(16602, {}, secs=8) or {}
                    _n_hol = 0
                    for _x in (_hd.get("holiday_list") or []):
                        if not isinstance(_x, dict):
                            continue
                        _bid = _x.get("bid")
                        if not (_x.get("can_get_num") or 0):
                            continue
                        _d3 = r.send(16603, {"bid": _bid}, secs=8) or {}
                        for _a in (_d3.get("aim_list") or []):
                            if not isinstance(_a, dict):
                                continue
                            if _a.get("status") != 1:
                                continue
                            _rr = r.send(16604, {"bid": _bid,
                                                 "aim": _a.get("aim"),
                                                 "arg": 0}, secs=8)
                            if _rr and (_rr.get("code") in (1, 256)
                                        or _rr.get("flag") == 1):
                                _n_hol += 1
                            time.sleep(0.4)
                    if _n_hol:
                        log(f"    [活動任務] 領到 {_n_hol} 项")
                except Exception as e:
                    log(f"    [活動任務] 异常 {type(e).__name__}")

                # ★★★ 派遣（90020）—— 本轮修复的关键
                #

                #
                #   ★ 修的三件事（真服实测）：
                #   ① `23802` 的字段是 **`assign_ids:[{partner_id}]`**
                #      （不是 `partner_ids`）
                #   ② `pick_partners` 里硬取 `p['name']`/`p['camp_name']`
                #      ⇒ `11000` 返回没这两个字段 ⇒ `KeyError` ⇒ 一单派不出
                #      （已改成 `.get()` 容错）
                #   ③ **`auto_refresh=True` 反而坏事**：先刷新把订单刷掉，
                #      导致「派出 0 单」。改用 `auto_refresh=False`
                #      ⇒ 直接派已有订单 ⇒ 实测 2/3 → **3/3**

                #         并领到 **100 档宝箱**
                try:
                    import probe_dispatch as _PD
                    _plan = {"max_orders": 3, "quality_min": 0,
                             "refresh_first": False, "auto_speedup": False,
                             "claim_first": True, "prefer": "star_asc",
                             "task_ids": [], "block_ids": [], "dry": dry,
                             "auto_refresh": False,      # ★ 关键
                             "refresh_max": 1, "stop_on_coin": True,
                             "partners": None}
                    _dr = _PD.dispatch_by_config(r, _plan, log=log)
                    _n = len(_dr.get("dispatched") or [])
                    log(f"    [派遣] 派出 {_n} 单")
                except Exception as e:
                    log(f"    [派遣] 异常 {type(e).__name__}: {e}")

                for tk in ("friendenergy", "fastcombat", "tower", "arena",
                           "donate", "dispatch", "stonedun",
                           "equipmake"):
                    t = _all.get(tk)
                    if t is None:
                        continue
                    # ★★★ 关键修正（真服实测 2026-10-18）：
                    #   `arena` / `stonedun` **单次只做 1 遍**，不会做满
                    #   ⇒ 循环调用直到进度达标（否则 90005/90023 永远差）
                    #   实测：`90005 (0,0,3)` 跑 1 次 → `(0,1,3)`，需跑 3 次
                    _LOOP = {"arena": (90005, 3), "stonedun": (90023, 2),
                             "fastcombat": (90007, 5), "tower": (90012, 1)}
                    _qi = _LOOP.get(tk)
                    _rn = 1
                    if _qi:
                        try:
                            _q = quest_progress(r, _qi[0]) or (0, 0, 1)
                            _rn = max(1, min(8, _qi[1] - (_q[1] or 0)))
                        except Exception:
                            _rn = 1
                    for _ri in range(_rn):
                        try:
                            rr = t.run(bot, ctx)
                            log(f"    [{tk}#{_ri+1}] {rr.status_text}  "
                                f"{str(rr.detail)[:50]}")
                            acts.append({"cmd": f"task:{tk}",
                                         "reply": rr.status_text})
                        except Exception as e:
                            log(f"    [{tk}] 异常 {type(e).__name__}: {e}")
                        time.sleep(0.5)
                    # ★ 统筹优化（提示3）：去掉 sleep(0.3)
                    #   `RShim.send` 自带 `MIN_GAP=0.6` 限速 ⇒ 不用再等
            except Exception as e:
                log(f"  玩法阶段出错（继续提交）: {type(e).__name__}: {e}")
            mid0 = _act_of(r)
            log(f"  玩法做完，活跃度 = {mid0}")

        log(f"\n=== 第 1 步：提交日常任务攒活跃（当前 {before}）===")
        # ★ 真实链路：10400 拉任务 → 10406 提交已完成的（每条给 {9,N} 活跃度）
        # ★★★ 统筹优化（提示3）：**复用第 0 步的快照**（不重新发 10400）
        #   但快照是「做玩法之前」的 ⇒ 玩法做完状态变了 ⇒ **必须重查一次**
        #   （这是必要的，不是浪费：提交前必须拿最新的 finish 状态）
        d = r.send(10400, {}, secs=9)
        ql = (d or {}).get("quest_list") or []
        done = []
        for q in ql:
            if not isinstance(q, dict):
                continue
            qid = q.get("id")
            if qid in QUEST_ACT and q.get("finish") == 1:
                done.append((qid,) + QUEST_ACT[qid])
        log(f"  10400 任务 {len(ql)} 条，可提交 {len(done)} 条")
        if not dry:
            for qid, nm, act, cond in done:
                c = r.send(10406, {"id": qid}, secs=7)
                good = bool(c) and (c.get("code") in (1, 256)
                                    or c.get("flag") == 1)
                ok_n += 1 if good else 0
                log(f"    10406 提交 [{qid}] {nm} (+{act}) -> {c}")
                acts.append({"cmd": 10406, "reply": c})
                # ★ 统筹优化：去掉 sleep(0.4)（RShim 自带限速）
        else:
            log("  （dry_run，跳过提交）")

        # ★★★ 提交后**主动刷新活跃度**（真服实测抓到的坑）：
        #
        #   `_act_of` 读的是**帧缓存**，而 `10406` 提交成功后服务端把新活跃度
        #   放在**下一帧 `10302` 推送**里 ⇒ 直接读缓存拿到的是**旧值**。
        #
        #   实测：`actchain` 提交 [90005] 競技場（+15）后汇总显示
        #   「活跃 45 -> 45」（没变），但 30 秒后再查 = **60**（45+15）。
        #   ⇒ 宝箱判定用的是 45（旧值）⇒ 该领的 50 档领不到。
        mid = _act_of_live(r) if not dry else _act_of(r)
        log(f"\n=== 第 2 步：领宝箱（活跃 {mid}）===")
        have = set()
        d0 = r.send(20300, {}, secs=7)
        if d0:
            for x in (d0.get("activity_box") or []):
                if isinstance(x, dict) and x.get("activity") is not None:
                    have.add(int(x["activity"]))
        todo = [t for t in ACT_TIERS if mid >= t and t not in have]
        log(f"  已领={sorted(have)} 可领={todo}")
        if not dry:
            for t in todo:
                c = r.send(20301, {"activity": t}, secs=7)
                good = bool(c) and (c.get("code") in (1, 256)
                                    or c.get("flag") == 1)
                ok_n += 1 if good else 0
                log(f"    20301 领 {t} 档 -> {c}")
                acts.append({"cmd": 20301, "reply": c})
                time.sleep(0.4)

        nxt = next((t for t in ACT_TIERS if mid < t), None)
        tail = f"；下一档 {nxt}（差 {nxt-mid}）" if nxt else "；已满档"
        # ★ 领完宝箱后再刷一次，汇总报**最终**活跃度
        final = _act_of_live(r) if not dry else mid
        _nxt2 = next((t for t in ACT_TIERS if final < t), None)
        _tail2 = f"；下一档 {_nxt2}（差 {_nxt2-final}）" if _nxt2 else "；已满档"
        log(f"\n=== 汇总：活跃 {before} -> {final}，"
            f"领到 {len(todo)} 档{_tail2} ===")
        return TaskResult(True, ok_n,
                          f"活跃 {before}->{final}，领 {len(todo)} 档{_tail2}",
                          acts, idle=(ok_n == 0))

    return Task("actchain", "★ 活躍一條龍", "活跃度", run, probe=10400,
                desc="★★ 真正的一条龙：先做 10 个安全玩法（好友/竞技场/快速作战/"
                     "通天塔/公会Boss/捐献/无尽/派遣/日常副本/装备合成）→ "
                     "再提交日常任务 → 再领活跃宝箱 → 报告差多少。"
                     "★ 只跑不花钻的（合计 120 点 > 满档 100）",
                need_team=False, default=True)


# ======================================================================
# ★★★ PVP 三玩法（A 批次：补齐可自动化玩法）
#   引擎在 `pvp_modes.py`（三套流程骨架相同，差异只在命令号/字段名）

# ======================================================================
def _pvp_params(ctx, key):
    """取 PVP 任务的参数（默认 dry_run=True —— 写操作必须显式开）。"""
    ps = (ctx.get("params") or {}).get(key) or {}
    return (int(ps.get("times") or 3),
            bool(ps.get("dry_run", True)),
            bool(ps.get("buy", False)))


def _pvp_why(res, default="未开放"):
    """把 `pvp_modes` 的第一条说明规整成一句原因（去掉重复前缀）。"""
    why = (res.get("msgs") or [default])[0]
    for _ in range(3):
        if why.startswith("未开放："):
            why = why[len("未开放："):]
        elif why.startswith("未开战："):
            why = why[len("未开战："):]
        else:
            break
    return why


def mk_arenateam():
    """task_feature"""
    def run(bot, ctx):
        from pvp_runtime import run_team_mode
        return run_team_mode(make_r(bot, ctx.get("log", print)), "arenateam",
                             (ctx.get("params") or {}).get("arenateam"),
                             ctx.get("log"), ctx.get("stop"))

    return Task("arenateam", "合縱連橫", "战斗", run, probe=27220,
                desc="★ 合纵连横（`arena_team_data.lua` open_lev=70）。"
                     "周五12点开组队 → 周六0点开挑战 → 周日23点关，23:40结算。"
                     "使用已保存队伍和现有次数，整场结算与进度复查后才计完成；"
                     "预览不报名或挑战，敌方含白名单角色则停止，不购买或改阵。",
                need_team=True, default=False)


def mk_arenamany():
    """★★★ 多人竞技（多人擂臺，`arenamanypeople` 29000~29035）。

    ## ★ 权威配置（`config/holiday_arena_team_data.lua` C 端原文）
    ```lua
    ["team_open_lev"]    = {val=55, desc="開啟等級"}
    ["team_battle_free"] = {val=2,  desc="每日免費挑戰次數"}
    ["team_battle_pay"]  = {val=2,  desc="每日付費挑戰次數"}
    data_explain[1].desc = "…本玩法需玩家到達55級才可參加…"
    data_explain[2].desc = "1.本玩法採用三局兩勝制…"
    ```
    ⇒ 55 级开、**每天 2 次免费 + 2 次付费**、三局两胜。

    ## ★ 协议（真服实测）
    ```
    29000 {}                     -> {state, end_time, count, buy_count,
                                     team_members[], award_list[], team_count}
    29016 {}                     -> {code, msg, atk_team_members[],
                                     def_team_members[], ref_count, is_enter}
    29017 {}                     -> {code,msg}  刷新对手
    29019 {pos_info:[{rid,sid,pos}]} -> {code,msg}   ★ 发起战斗
    29025 {start_num,end_num}    -> {rank, team_members[]}
    29030 {}                     -> {code,msg,count,buy_count}  买次数
    29031 {id}                   -> {code,msg,id,award_list[]}  领宝箱
    ```

    ## ★ 实测（两个号、两个区服，2026-10-19 周一）
    ```
    29000 -> {state:0, count:0, end_time:0, award_list:[]}
    29016 -> {"code":0,"msg":"活動未開啟"}
    29025 -> {rank:0, team_members:[]}
    29026 -> 0 条     29028 -> {"point":0}
    ```
    ⇒ 本玩法是**限时活动**，`state=0` 一律「活動未開啟」，任务友好返回。

    ## ★★ 白名单
    `29016` 的 `atk_team_members` / `def_team_members` 任意一人是自己人
    ⇒ 不打，发 `29017` 刷新换一批。
    """
    def run(bot, ctx):
        from pvp_runtime import run_team_mode
        return run_team_mode(make_r(bot, ctx.get("log", print)), "arenamany",
                             (ctx.get("params") or {}).get("arenamany"),
                             ctx.get("log"), ctx.get("stop"))

    return Task("arenamany", "多人擂臺", "战斗", run, probe=29000,
                desc="★ 多人擂臺（`holiday_arena_team_data.lua` "
                     "team_open_lev=55，每天 2 次免费 + 2 次付费，三局两胜）。"
                     "预览只查活动状态，不发起匹配；现有次数挑战、整场结算与次数复查，"
                     "逐档确认宝箱。白名单只检查敌方，不拦我方队友，不购买或改阵。",
                need_team=True, default=False)


def mk_elitematch():
    def run(bot, ctx):
        from pvp_runtime import run_elite
        params = (ctx.get("params") or {}).get("elitematch") or {}
        return run_elite(make_r(bot, ctx.get("log", print)),
                         params,
                         ctx.get("log"), ctx.get("stop"))

    return Task("elitematch", "序列段位", "战斗", run, probe=24900,
                desc="只使用现有次数，允许挑战自己的镜像；未确认的战斗先查战报，不重复发起。",
                need_team=False, default=False)


def _legacy_mk_elitematch():
    """task_feature"""
    def run(bot, ctx):
        log = ctx.get("log", print)
        times, dry, buy = _pvp_params(ctx, "elitematch")
        r = make_r(bot, log)
        try:
            import pvp_modes as PM
            res = PM.run_elitematch(r, bot, log, want=times, dry=dry,
                                    buy=buy)
        except Exception as e:
            return TaskResult(False, 0, f"{type(e).__name__}: {e}")
        sk = len(res.get("skipped") or [])
        nf = res.get("fights") or 0
        cl = res.get("claimed") or []
        tag = "（dry）" if dry else ""
        if not res.get("open"):
            return TaskResult(True, 0,
                              f"未开放：{_pvp_why(res, '未开战')}",
                              idle=True)
        extra = ""
        if sk:
            # ★ 去重：同一个自己人会被重匹配多次跳过，摘要里只报一次
            uniq = []
            for s in (res.get("skipped") or []):
                nm = str((s or {}).get("name") or "?")
                if nm not in uniq:
                    uniq.append(nm)
            extra = (f"，白名单跳过 {len(uniq)} 个自己人"
                     f"（{'、'.join(uniq[:3])}"
                     f"{'…' if len(uniq) > 3 else ''}）")
        if cl:
            extra += f"，领奖 {len(cl)} 项"
        detail = f"{tag}打 {nf} 次" + extra
        if nf == 0 and not cl:
            return TaskResult(True, 0, f"没打成（{detail}）", idle=True)
        return TaskResult(True, max(nf, len(cl)), detail,
                          [{"cmd": 24903}, {"cmd": 24915}])

    return Task("elitematch", "精英賽", "战斗", run, probe=24900,
                desc="★ 序列排位/段位賽（`arena_elite_data.lua` "
                     "open_person_lev_limit=90，每日免费3次、可买5次）。"
                     "协议 24900 查 → 24902 匹配（无回包是正常的）→ "
                     "24901 拿 rand_list → 24903 挑战 → 24915/24953 领奖。"
                     "★ 未开战看 24905.state（end_time 是剩余秒数）。"
                     "★★ 白名单：rand_list 直接过 pick_target；"
                     "实测重复 24902 不换人 ⇒ 命中自己人本轮放弃，绝不硬打",
                need_team=False, default=False)


# ======================================================================
# ★ 已打通的功能规格
# ======================================================================

# ======================================================================
FEATURE_SPECS = [
    # ---------- 挂机奖励（子 agent 实测打通）----------
    #   13017 → {"hook_time": 22980, "list":[{bid,num},...]}
    #   13018 → {"code":1}   领完 hook_time 归零
    #   同批推 13007（奖励明细）+ 10302（energy +5465）
    {
        "key": "hangji",
        "name": "掛機獎勵",
        "category": "资源",
        "desc": "13017 查累积 → 13018 一键领取（挂机收益池）",
        "probe": 13017,
        "steps": [
            {"cmd": 13017, "label": "查累积挂机时间", "save": "acc", "read_only": True},
            {"cmd": 13018, "label": "领取挂机奖励",
             "skip_if": lambda c: (c.get("ps") or {}).get("dry_run")
             or not (c.get("acc") or {}).get("hook_time")},
        ],
    },
]


if __name__ == "__main__":
    if "--demo" in sys.argv:
        # 用「刷新资源面板」当示例跑一遍规格引擎
        demo = {
            "key": "resources", "name": "示例", "category": "资源",
            "desc": "演示用",
            "steps": [{"cmd": 10300, "label": "拉资产", "save": "assets"}],
        }
        from offline_login3 import OfflineLogin
        ol = OfflineLogin("demo_user", "demo_user", log=print)
        roles = ol.fetch_roles()
        if not roles:
            sys.exit(1)
        bot = ol.connect(max(roles, key=lambda x: x.get("lev") or 0))
        if not bot:
            sys.exit(1)
        res = run_spec(bot, {"log": print, "params": {}}, demo)
        print(f"\n结果: {res}")
        try:
            bot.close()
        except Exception:
            pass
    else:
        print(__doc__)
        print(f"已注册功能规格: {len(FEATURE_SPECS)} 个")
