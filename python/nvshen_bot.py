#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""nvshen_bot"""
import argparse
import hashlib
import json
import os
import re
import socket
import struct
import sys
import threading
import time

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
PROTOS_PATH = os.path.join(HERE, "protos.json")
CONFIG_PATH = os.path.join(HERE, "config.json")
LOG_PATH = os.path.join(HERE, "bot.log")

# ---------------------------------------------------------------- 常量
PREAMBLE = b"game_client------------"          # 23B，连上就发
SIGN_KEY = "DEMO_SIGN_KEY"
LOGSIGN_SALT = "DEMO_LOGSIGN_SALT"
PASSWORD_SALT = "DEMO_PASSWORD_SALT"         # /api.php/local/local/cdn/ 的 cdn3
NO_SIGN = {10300, 16601, 16602, 16603}         # GameNet:SendPrev 里显式跳过的
HEARTBEAT_IDLE = 10.0                          # 客户端 600 帧 ≈ 10s
TRUE_CODES = {1, 256}                          # 服务端成功码（两处都出现过）

# ★★ 帧级详细日志（默认关）。
#   开=每帧打完整 hex body + 600 字 JSON ⇒ 调试协议时有用，但
#   GUI 里会让日志面板疯狂重绘、界面卡顿（用户反馈「点一下就卡」）。
#   要开：环境变量 NVSHEN_VERBOSE_FRAMES=1
VERBOSE_FRAMES = bool(os.environ.get("NVSHEN_VERBOSE_FRAMES"))

# 在线奖励 12 档：index -> 需要累计在线秒数（config/misc_data.lua data_get_time_items）
ONLINE_TIERS = [(1, 120), (2, 240), (3, 360), (4, 480), (5, 960), (6, 1200),
                (7, 1500), (8, 1800), (9, 2400), (10, 3000), (11, 3600), (12, 5400)]

INT_FMT = {"int8": (">b", 1), "uint8": (">B", 1), "byte": (">B", 1),
           "int16": (">h", 2), "uint16": (">H", 2),
           "int32": (">i", 4), "uint32": (">I", 4),
           "int64": (">q", 8), "uint64": (">Q", 8)}


def md5(s):
    return hashlib.md5(s.encode() if isinstance(s, str) else s).hexdigest()


def valid_asset_snapshot(data):
    """Reject decoder diagnostics and invalid numeric assets before using balances."""
    if (not isinstance(data, dict)
            or any(not isinstance(key, str) or key.startswith("_") for key in data)
            or not all(key in data for key in ("lev", "coin", "activity"))):
        return False
    return all(type(value) is int and 0 <= value <= (
        0xffff if key in ("lev", "activity", "fj_activity") else 0xffffffff)
        for key, value in data.items())


# ---------------------------------------------------------------- 编解码
class Codec:
    """按 proto_mate.lua 的字段表编码/解码。"""

    def __init__(self, protos):
        self.send = protos["send"]
        self.recv = protos["recv"]

    # ---- encode
    def enc_fields(self, fields, values):
        out = bytearray()
        for f in fields:
            out += self._enc_one(f, values.get(f["name"]))
        return bytes(out)

    def _enc_one(self, f, v):
        t = f["type"]
        if t == "string":
            if v is None:
                v = ""
            b = v.encode("utf-8") if isinstance(v, str) else bytes(v)
            return struct.pack(">H", len(b)) + b
        if t in INT_FMT:
            fmt, _ = INT_FMT[t]
            return struct.pack(fmt, int(v or 0))
        if t == "array":
            items = v or []
            out = bytearray(struct.pack(">H", len(items)))
            for it in items:
                out += self.enc_fields(f["fields"], it)
            return bytes(out)
        raise ValueError("unsupported type " + t)

    def body(self, cmd, values=None):
        fs = self.send.get(str(cmd))
        if fs is None:
            raise KeyError(f"cmd {cmd} 不在 Proto.send 表里")
        return self.enc_fields(fs, values or {})

    # ---- decode
    def dec_fields(self, fields, buf, p=0, depth=0):
        d = {}
        for f in fields:
            d[f["name"]], p = self._dec_one(f, buf, p, depth)
        return d, p

    def _dec_one(self, f, buf, p, depth):
        t = f["type"]
        if t == "string":
            n = struct.unpack_from(">H", buf, p)[0]
            p += 2
            raw = buf[p:p + n]
            try:
                return raw.decode("utf-8"), p + n
            except UnicodeDecodeError:
                return raw.hex(), p + n
        if t in INT_FMT:
            fmt, sz = INT_FMT[t]
            return struct.unpack_from(fmt, buf, p)[0], p + sz
        if t == "array":
            n = struct.unpack_from(">H", buf, p)[0]
            p += 2
            items = []
            for _ in range(n):
                it, p = self.dec_fields(f["fields"], buf, p, depth + 1)
                items.append(it)
            return items, p
        raise ValueError("unsupported type " + t)

    def decode(self, cmd, buf):
        """解一帧。

        ★★ 2026-10-12 重要修复（防误判「无回包」）★★

        原实现让 `dec_fields` 的异常直接抛出。而调用链是：
            `R.send()` → `cli.pump()` → `codec.decode()`
        `pump()` 里的异常被 `R.send` 的 except 吞掉 → 返回 None
        → **看起来像「服务端没回包」，实际是「字段表不对，解不开」**。

        实测证据（verify_noreply.py）：
            [12900] type=1
              ★ pump 抛错: unpack_from requires a buffer of at least
                           14750 bytes for unpacking 2 bytes
        帧**明明到了**（14750 字节），却因 `protos.json` 字段表与实际不符
        而崩溃 → 被误判成「排行榜已下线」。

        这个误判会让整个逆向方向走偏（把「字段表错」当「功能下线」），
        所以改成**永不抛异常**：解不开就返回原始字节 + 错误原因，
        让调用方能区分「真没回包」与「回了但解不开」。
        """
        fs = self.recv.get(str(cmd))
        if fs is None:
            return {"_raw": buf.hex() if hasattr(buf, "hex") else str(buf),
                    "_no_schema": True}
        try:
            d, p = self.dec_fields(fs, buf, 0)
        except Exception as e:
            # ★ 解不开：保留原始字节供分析，不吞掉证据
            return {
                "_raw": bytes(buf).hex() if isinstance(buf, (bytes, bytearray))
                else str(buf),
                "_dec_err": f"{type(e).__name__}: {str(e)[:160]}",
                "_len": len(buf) if hasattr(buf, "__len__") else 0,
                "_schema_mismatch": True,
            }
        if p != len(buf):
            d["_trailing"] = len(buf) - p
        return d


# ---------------------------------------------------------------- 客户端
class GameClient:
    def __init__(self, codec, host, port, log=None, timeout=12.0):
        self.codec = codec
        self.host = host
        self.port = port
        self.sock = None
        self.timeout = timeout
        self.rx = bytearray()
        self.idx = 0                      # send_cmd_idx
        self.time_diff = 0                # 服务端时间偏移
        self.log = log or (lambda *a: None)
        self.frames = []                  # [(cmd, body)]
        self.pkts = []                    # [(dir, cmd, body)]
        self._hb_stop = threading.Event()
        self._hb_thread = None
        self._send_lock = threading.RLock()
        self.last_rx = time.time()
        self._retry_tracking = True
        self._mutation_epoch = 0
        self._activity_catalog_epoch = 0

    # ---- transport
    def connect(self):
        self.sock = socket.create_connection((self.host, self.port), timeout=self.timeout)
        self.sock.settimeout(1.0)
        self.sock.sendall(PREAMBLE)
        self.log(f"[+] TCP {self.host}:{self.port} 已连接，前导 {len(PREAMBLE)}B 已发")
        return self

    def close(self):
        self._hb_stop.set()
        if self.sock:
            try:
                self.sock.close()
            except Exception:
                pass
            self.sock = None
        self._role_session_lease = None
        self._role_session_identity = None
        self._account_session_lease = None

    def now(self):
        return int(time.time()) + self.time_diff

    def set_srv_time(self, t):
        if t:
            self.time_diff = int(t) - int(time.time())

    def _transport_failed(self, active, error, command=0):
        if self.sock is not active:
            return
        closing = self._hb_stop.is_set()
        self.sock = None
        self._hb_stop.set()
        try:
            active.close()
        except OSError:
            pass
        if closing:
            return
        self._transport_err = type(error).__name__
        self._transport_err_cmd = command
        self.log(f"[-] 通信连接失效（{type(error).__name__}），已标记断线")
        import task_feature
        task_feature._TRANSPORT_ERRORS.append((command, type(error).__name__))

    # ---- send
    def _send_raw(self, cmd, body):
        pkt = struct.pack(">IH", 2 + len(body), cmd) + body
        active = self.sock
        if active is None:
            # ★★ 修正（实测踩坑）：原来 `if self.sock is not None:` 就**静默丢弃**，
            #   调用方以为发出去了，实际什么都没做 ⇒
            #   任务报「无回包」而不是「断线」，极难排查。
            #   ⇒ 明确抛错，让 ensure_alive / 任务能识别成断线。
            raise OSError("连接已断开（socket 为空），请重连")
        try:
            from daily_recovery import READ_ONLY
            if cmd not in READ_ONLY:
                self._mutation_epoch = getattr(self, "_mutation_epoch", 0) + 1
            active.sendall(pkt)
        except OSError as error:
            self._transport_failed(active, error, cmd)
            raise
        self.pkts.append(("TX", cmd, body))
        # ★★ 性能（用户反馈「点一下就卡」）：
        #   原来**每一帧**都把完整 hex body 打进 GUI 日志 ——
        #   一条命令 = 1 个 1197 + 1 个真包 = 2 条日志，
        #   每个 body 几十~几百字节 hex ⇒ 日志面板疯狂重绘 ⇒ 界面卡。
        #   ⇒ 默认只打**摘要**（命令号+长度），完整 hex 要开 VERBOSE_FRAMES。
        if VERBOSE_FRAMES:
            self.log(f"[TX] {cmd:>6} len={len(body):<5} {body.hex()}")
        else:
            self.log(f"[TX] {cmd:>6} len={len(body)}")
        return pkt

    def send_prev(self, cmd):
        """GameNet:SendPrev —— 除白名单/跳过区间外，每条命令前发一个 1197。"""
        if cmd in NO_SIGN:
            return None
        num = cmd // 100
        if num == 111 or num == 200:
            return None
        self.idx += 1
        idx = self.idx
        t = self.now()
        sign = md5(f"{idx}{t}{cmd}" + SIGN_KEY)
        code = (cmd + (idx + 5) % 16) & 0xFFFF
        # 真包 1197 body = 44B：0020 + 32B sign + idx(4) + code(2) + time(4)
        body = self.codec.enc_fields(
            [{"name": "sign", "type": "string"}, {"name": "idx", "type": "uint32"},
             {"name": "code", "type": "uint16"}, {"name": "time", "type": "uint32"}],
            {"sign": sign, "idx": idx, "code": code, "time": t})
        self._send_raw(1197, body)
        return {"idx": idx, "time": t, "code": code, "sign": sign}

    def send(self, cmd, values=None, sign=True):
        from version_policy import blocked_reason
        reason = blocked_reason()
        if reason and cmd not in {1199, 10958, 20001, 20005, 20019, 20022, 20028}:
            raise PermissionError(reason)
        # Encoding must succeed before consuming a signature sequence number.
        body = self.codec.body(cmd, values)
        with self._send_lock:
            from spending import check_wire
            check_wire(self, cmd, body)
            if cmd not in {1199, 10958, 20001, 20005, 20019, 20022, 20028}:
                self.last_request = (cmd, len(self.frames))
            if sign:
                self.send_prev(cmd)
            return self._send_raw(cmd, body)

    # ---- recv
    def _decode_pending(self):
        got = []
        while len(self.rx) >= 6:
            total = struct.unpack_from(">I", self.rx, 0)[0]
            if total < 2 or total > 0x100000:
                self.rx = self.rx[1:]
                continue
            flen = 4 + total
            if len(self.rx) < flen:
                break
            cmd = struct.unpack_from(">H", self.rx, 4)[0]
            body = bytes(self.rx[6:flen])
            del self.rx[:flen]
            d = self.codec.decode(cmd, body)
            self.frames.append((cmd, body))
            self.pkts.append(("RX", cmd, body))
            if VERBOSE_FRAMES:
                self.log(f"[RX] {cmd:>6} len={len(body):<5} {body.hex()}")
                self.log(f"      -> {json.dumps(d, ensure_ascii=False)[:600]}")
            else:
                self.log(f"[RX] {cmd:>6} len={len(body)}")
            got.append((cmd, d))
            if (cmd == 16607 and isinstance(d, dict) and set(d) == {"type"}
                    and type(d["type"]) is int and d["type"] == 0):
                self._activity_catalog_epoch = getattr(self, "_activity_catalog_epoch", 0) + 1
            if cmd == 1199 and isinstance(d, dict) and d.get("time"):
                self.set_srv_time(d["time"])
            if cmd == 10102 and isinstance(d, dict) and d.get("timestamp"):
                self.set_srv_time(d["timestamp"])
        return got

    def pump(self, seconds=3.0, until=None, quiet_break=0.35):
        """收包直到超时/静默/命中 until(cmd)。返回本次新收到的 [(cmd, dict)]。

        ★★ 性能优化（用户反馈「发包执行效率好慢」「点一下就卡」）：
            原实现用 `recv(65536)` **阻塞**等 —— 服务端回完包后，
            还会一直阻塞到 socket 超时，再等 `quiet_break` 才返回。
            实测每条命令白等 **1.2~3 秒**，几十条命令就是几十秒。

            ⇒ 改成 `select.select()` **先探测可读**：
              · 有数据 → 立刻收（不阻塞）
              · 收到过数据 + 静默超过 quiet_break → 立刻返回
              · 完全没有数据 → 最多等到 seconds（保留原语义）
            这样「回包快的命令」不再白等。
        """
        import select as _sel
        got = []
        end = time.time() + seconds
        last = time.time()
        while True:
            # Drain every complete frame already received, including frames after
            # an until-match in the same TCP read.
            got.extend(self._decode_pending())
            now = time.time()
            if now >= end:
                break
            # ★ 静默判定：收过包且静默够久 ⇒ 立刻返回（不等满 seconds）
            # Unrelated pushes do not end a request waiting for a typed reply.
            if not until and got and (now - last) > quiet_break:
                break
            if until and got and any(until(c) for c, _ in got):
                break
            # ★ 非阻塞探测（最多等到 end，但不空转）
            wait = min(end - now, 0.05)
            # ★★ socket 已被标记关闭（对端断开）⇒ 立刻返回，别空转
            if self.sock is None:
                break
            active = self.sock
            try:
                rd, _w, _x = _sel.select([active], [], [], wait)
            except InterruptedError:
                continue
            except (OSError, ValueError, TypeError) as error:
                self._transport_failed(active, error)
                break
            if not rd:
                continue
            try:
                data = active.recv(65536)
            except (socket.timeout, BlockingIOError, InterruptedError):
                continue
            except OSError as error:
                self._transport_failed(active, error)
                break
            if not data:
                # ★★ 修正（实测踩坑）：`recv` 返回空 = **对端已关闭连接**。
                #   原来只打一行日志就 break —— 但**没有标记断线** ⇒
                #   `transport_ok()` 仍然为真 ⇒ 后续任务继续用死 socket
                #   直到某次 send 抛 `ConnectionAbortedError`。
                #
                #   实测：连发心跳被服务端踢掉后，pump 一直返回 0 回包
                #   （rd=1 但 recv 空），任务却以为「无回包」而不是「断线」。
                #
                #   ⇒ 必须**关掉 socket 并记一笔传输错误**，
                #     这样 `ensure_alive()` 下次就能重连。
                self._transport_failed(active, EOFError("server closed connection"))
                break
            last = self.last_rx = time.time()
            self.rx += data
        return got

    # ---- heartbeat
    def start_heartbeat(self):
        def loop():
            while not self._hb_stop.wait(1.0):
                if time.time() - self.last_rx >= HEARTBEAT_IDLE:
                    try:
                        self.send(1199, {})
                    except Exception as e:
                        self.log(f"[!] 心跳失败 {e}")
                        return
        self._hb_thread = threading.Thread(target=loop, daemon=True)
        self._hb_thread.start()

    # ---- 高层
    def login(self, cfg):
        """发 1110 登录包。timestamp 用本机 os.time()，password/logsign 现算。"""
        acct = cfg["account"]
        ts = str(int(time.time()))
        pw = md5(acct + ts + PASSWORD_SALT)
        logs_base = ("sszg" + acct + cfg["device_id"] + cfg["idfa"] + cfg["channel"]
                     + cfg.get("gettui_cid", "") + cfg.get("emulator", "false")
                     + cfg.get("php_ip", ""))
        logsign = md5(logs_base + LOGSIGN_SALT)
        kv = [("account", acct), ("timestamp", ts),
              ("enter_srv_id", cfg.get("enter_srv_id", "")),
              ("platform", cfg.get("platform", "demo")),
              ("device_id", cfg["device_id"]),
              ("device_type", cfg.get("device_type", "android")),
              ("gettui_cid", cfg.get("gettui_cid", "")),
              ("idfa", cfg["idfa"]), ("token", cfg["token"]),
              ("channel", cfg["channel"]), ("sign", ""),
              ("ip", cfg.get("php_ip", "")), ("logsign", logsign),
              ("os_ver", cfg.get("os_ver", "android_12")),
              ("carrier_name", cfg.get("carrier_name", "无卡")),
              ("net_type", "wifi"), ("os", "android"),
              ("emulator", cfg.get("emulator", "false")),
              ("app_name", "女神轉生"), ("package_name", "com.game.nns.gjx"),
              ("package_version", "1.2.0"), ("now_ver", "v155"),
              ("srv_lock_ver", "v200401"), ("accflag", "1"),
              ("icebird_resp", ""), ("icebird_body", ""), ("password", pw)]
        body = bytearray(struct.pack(">H", len(kv)))
        for k, v in kv:
            kb, vb = k.encode(), str(v).encode()
            body += struct.pack(">H", len(kb)) + kb
            body += struct.pack(">H", len(vb)) + vb
        self.log(f"[*] login account={acct} ts={ts} pw={pw} logsign={logsign}")
        self.send_prev(1110)
        self._send_raw(1110, bytes(body))
        return self.pump(seconds=6.0, until=lambda c: c == 1110)

    def enter(self, rid, srv_id):
        self.send(10102, {"rid": rid, "srv_id": srv_id})
        got = self.pump(seconds=8.0, until=lambda c: c == 10102)
        self.send(10300, {}, sign=False)          # 初始化完成，无签名前置
        return got


# ---------------------------------------------------------------- 日常任务
# 每条: name -> (探测命令, 由回包推导出 (cmd,args) 列表的函数, 说明)
def _status_of(item):
    for k in ("status", "finish", "flag", "is_reward"):
        if k in item:
            return item[k]
    return None


def mail_entries(d):
    """Validate mail identities and attachment state before planning claims."""
    if (not isinstance(d, dict) or d.get("_dec_err") or d.get("_trailing")
            or not isinstance(d.get("mail"), list)):
        raise ValueError("invalid mail list")
    rows = {}
    for row in d["mail"]:
        if (not isinstance(row, dict) or type(row.get("id")) is not int
                or not 0 < row["id"] <= 0xffffffff or not isinstance(row.get("srv_id"), str)
                or not row["srv_id"] or type(row.get("status")) is not int
                or row["status"] not in (0, 1, 2)
                or type(row.get("has_items")) is not int or row["has_items"] not in (0, 1)):
            raise ValueError("invalid mail state")
        key = (row["id"], row["srv_id"])
        if key in rows:
            raise ValueError("duplicate mail identity")
        rows[key] = row
    return rows


def plan_mail(d):
    """10800 -> 一键领取全部附件（10802）。"""
    mails = [row for row in mail_entries(d).values()
             if row["status"] in (0, 1) and row["has_items"] == 1]
    out = []
    if mails:
        out.append((10802, {}, f"{len(mails)} 封邮件 → 一键领取附件"))
    return out


def plan_sign(d):
    """14100 -> status==0 未签到可领。"""
    if d.get("status") == 0:
        return [(14101, {}, "今日未签到")]
    return []


def plan_online(d):
    """10926 -> {time: 累计在线秒, list: 档位秒数[]}

    领取参数不是档位秒数，而是 Config.MiscData.data_get_time_items[i].index
    （onlinegift_window.lua:59 `sender10927(get_time_items[i].index)`）。
    所以这里按 index 领，并用累计在线时间过滤掉还没到的档位。
    """
    from daily_rewards_runtime import online_plan
    return online_plan(d)


def plan_dailytask(d):
    """30101 -> finish==1 的日常任务逐个提交（30103）。"""
    return [(30103, {"id": q["id"]}, f"日常任务 {q['id']}")
            for q in (d.get("quest_list") or []) if q.get("finish") == 1]


# 活跃度宝箱：activity -> 需要活跃度（config/holiday_activity_fjgx_data.lua data_activity_list）
ACTIVITY_BOX = {1: 500, 2: 1000, 3: 1500, 4: 2200, 5: 2500, 6: 3000, 7: 3600}


def plan_activity_box(d):
    """20300 -> activity_box[] 是**已领取**的 activity 值（客户端 on20300 直接
    updateActivityData，没有 status 字段）。

    ★ 修正：原来把 activity_box 里每一项都当成「可领」再发一次 20301，
      等于每轮都重领已领过的箱子。现在按「配置阈值 - 已领集合」算。
    """
    got = {it.get("activity") for it in (d.get("activity_box") or [])}
    act = d.get("activity") or d.get("value") or 0
    return [(20301, {"activity": a}, f"活跃宝箱 activity={a}（需 {need}，当前 {act}）")
            for a, need in sorted(ACTIVITY_BOX.items())
            if a not in got and act >= need]


def plan_dailytask_activity(d):
    """30102 -> 同上，走日常任务那套（30104 {fj_activity}）。"""
    got = {it.get("fj_activity") for it in (d.get("activity_list") or [])}
    act = d.get("activity") or d.get("value") or 0
    return [(30104, {"fj_activity": a}, f"日常活跃宝箱 fj_activity={a}（需 {need}）")
            for a, need in sorted(ACTIVITY_BOX.items())
            if a not in got and act >= need]


def plan_7day(d):
    """21100: native states 1 locked, 2 ready, 3 claimed."""
    from daily_rewards_runtime import login_reward_state
    _, rows = login_reward_state(d)
    return [(21101, {"day": day}, f"七天登录第 {day} 天")
            for day, status in sorted(rows.items()) if status == 2]


def plan_yueka(d):
    """16705 -> cardN_is_reward==1 可领。"""
    from daily_rewards_runtime import month_card_state
    rows = month_card_state(d)
    return [(16706, {"card_type": n}, f"月卡类型 {n}")
            for n in (1, 2) if rows[n]["is_reward"] == 1]


def plan_mainquest(d):
    """10400 -> **只有 finish==1 可提交**。

    ★ 修正长期 bug：原来写 `if q.get("finish")`，把 finish==2（已提交）也当可提交，
      于是每轮拿 4 个已提交任务去撞服务端，回「你並未接受此任務」。
      TaskConst.task_status（task_const.lua:29）：
          0 进行中 / 1 可提交 / 2 已提交 / 3 已过期
    """
    from daily_rewards_runtime import task_reward_state
    from task_feature import QUEST_ACT
    rows = task_reward_state(d)
    return [(10406, {"id": ident}, f"日常任務 {ident}")
            for ident, row in sorted(rows.items()) if row["finish"] == 1 and ident in QUEST_ACT]


def plan_feat(d):
    """16400 -> 同上，finish==1 才提交。"""
    from daily_rewards_runtime import task_reward_state
    rows = task_reward_state(d, achievements=True)
    return [(16402, {"id": ident}, f"成就 {ident}")
            for ident, row in sorted(rows.items()) if row["finish"] == 1]


def plan_7goal(d):
    """13604 -> finish==1 可提交。"""
    from daily_rewards_runtime import seven_goal_state
    _, rows = seven_goal_state(d)
    return [(13606, {"id": ident}, f"征戰日誌/魔盒秘密任務 {ident}")
            for ident, row in sorted(rows.items()) if row["finish"] == 1]


def plan_7goal_lev(d):
    from daily_rewards_runtime import seven_goal_level_state
    seven_goal_level_state(d)
    # This snapshot contains claimed IDs, not ready ones. The verified engine
    # also needs the fresh period and native tier table before planning writes.
    return []


def plan_vipgift(d):
    """24502 -> {id,status,expire_time}

    ★ 24501 是「购买 VIP 特权礼包」（付费），不是领取免费奖励：
      实测 status==1 时 24501 回「已購買該禮包」；status==0 表示未购买。
    自动买付费礼包不属于日常，默认不动。要手动买请用 --cmd 24501。
    """
    return []


def plan_fund(d):
    """24700 -> {ids:[{id,status,show}]}

    24701 = 查基金详情，24702 = 领取。领取条件依赖 24701 返回的 status
    （枚举未从客户端确认），所以默认只查不领，把 status 打出来。
    """
    return [(24701, {"id": it["id"]}, f"基金详情查询 {it['id']}")
            for it in (d.get("ids") or [])]


def plan_vedio_like(d):
    """19906 -> like==0 表示今天还没点赞（点赞命令需要 replay_id，留占位）。"""
    return []


def plan_dailygift(d):
    """21008: status 0 is ready, 1 is claimed (WelfareModel)."""
    from daily_rewards_runtime import daily_gift_state
    if daily_gift_state(d) == 0:
        return [(21009, {}, "每日礼")]
    return []


def plan_drama_reward(d):
    """13008 -> {"list":[{"id":uint8}]} —— 这个 list 是**已领取**的奖励 id。

    客户端逻辑（battle_drama_model.lua:554 `setDramaReward` + `getDramaRewardRedPointInfo`）：
        claimed   = data.list 的 id 集合
        claimable = Config.DungeonData.data_drama_reward 里
                    max_dun_id >= limit_id 且 id 不在 claimed 的项
    所以必须结合配置表算差集，不能盲目对 list 每一项发 13009。
    """
    # ★★ 防御：list 里可能是非 dict（解码异常/字段表不符）
    #   原写法 `{it["id"] for it in ...}` 会抛
    #   AttributeError: 'NoneType' object has no attribute 'get'
    #   或 TypeError ⇒ 整个任务显示「异常」。踩过。
    if (not isinstance(d, dict) or d.get("_dec_err")
            or not isinstance(d.get("list"), list)
            or type(d.get("_max_dun")) is not int or d["_max_dun"] < 0):
        raise ValueError("副本通关进度或领奖状态未确认，未规划领取")
    claimed = set()
    for it in d["list"]:
        if (not isinstance(it, dict) or type(it.get("id")) is not int
                or it["id"] <= 0 or it["id"] in claimed):
            raise ValueError("副本已领奖励列表无效")
        claimed.add(it["id"])
    try:
        from paths import res_path
        with open(res_path("drama_reward_cfg.json"), encoding="utf-8") as stream:
            cfg = json.load(stream)
        if not isinstance(cfg, list) or not cfg:
            raise ValueError("empty reward configuration")
        if any(not isinstance(row, list) or len(row) != 2
               or any(type(value) is not int or value <= 0 for value in row)
               for row in cfg):
            raise ValueError("invalid reward configuration")
    except (OSError, ValueError) as error:
        raise ValueError("副本通关奖励配置缺失或无效，未规划领取") from error
    max_dun = d["_max_dun"]
    out = []
    for rid, limit in cfg:
        if rid in claimed or not limit:
            continue
        if max_dun < limit:
            continue
        out.append((13009, {"id": rid}, f"副本通关奖励 id={rid} (需通关 {limit})"))
    return out


def plan_lucky(d):
    """Legacy planner stays read-only; the registered task uses verified 16640 claims.

    Native 16637.lucky_award contains claimed tier IDs, not reward configuration.
    16642 refreshes the pool; 16638 draws. Neither is a progress reward claim.
    """
    return []


def plan_ts(d):
    """綜合主題活动组的免费升星奖励与免费礼包。

    304xx 依赖主题组配置；panel_type=155 的専屬升星使用292xx，
    不能仅凭 cli_type_name='zhutishengxing' 把两个入口视为同一任务。

    链路：
        30400 {group_id}                -> {end_time}          ← 该 group 活动是否开启
        30401 {group_id}                -> {partner_star, award_list[]{
                                             star, free_itemid, free_num, free_state,
                                             own_award_list[]}}
        30402 {group_id, star}          -> {code,msg}           ← 领取
        30416 {group_id}                -> {gift_list[]{id,limit,cnt,price,rewards[]}}
        30417 {group_id}                -> {code,msg}           ← 领免费礼包（price==0）

    free_state 语义（实测核实）：1=可领，2=已领（再领回「當前狀態不可以領取」），
    0=未达成（回「沒有找到對應星級獎勵」）。与 16604 的 aim status 同约定。
    """
    out = []
    data = d.get("_ts") or {}
    for gid, info in data.items():
        for star in info.get("stars", []):
            out.append((30402, {"group_id": gid, "star": star},
                        f"升星免费奖励 group={gid} star={star}"))
        if info.get("free_gift"):
            out.append((30417, {"group_id": gid}, f"主題免费礼包 group={gid}"))
    return out


def plan_activity_claim(d):
    """活动未领奖励：领取走 16604 {bid, aim, arg}，候选来自 run_daily 预处理好的 d["_aims"]。

    ★ 两条实测规则（都容易踩错）：
      1) `16602` 只列出**部分**活动；必须用 `16601` 的全量列表逐个 `16603 {bid}` 才完整
         （例：bid=991008 成長基金 aim=10 返回 status=1，16602 并未列出它）。
      2) **`status==1` 不等于可领**：bid=991008 `finish=0` 时发 16604 会回
         「購買基金後才能領取哦」。必须 `finish != 0` 且 `status == 1` 才是真可领
         （对照：97002 `finish=2`、aim=1 领取成功）。
    """
    aims = d.get("_aims") or {}
    out = []
    for bid, alist in aims.items():
        for aim in alist:
            out.append((16604, {"bid": bid, "aim": aim, "arg": 0},
                        f"活动奖励 bid={bid} aim={aim}"))
    return out


TASKS = [
    # name            探测(查询)     规划函数                  说明
    ("mail",          10800, plan_mail,              "邮件一键领取"),
    ("sign",          14100, plan_sign,              "每日签到"),
    ("online",        10926, plan_online,            "在线奖励"),
    ("actclaim",      16602, plan_activity_claim,    "活动未领奖励（16602→16603→16604）"),
    ("lucky",         16637, plan_lucky,             "幸運轉盤（核实无可领，仅查）"),
    ("ts",            30400, plan_ts,                "専屬升星免费奖励+免费礼包"),
    ("dramabox",      13008, plan_drama_reward,      "副本通关奖励"),
    ("dailytask",     30101, plan_dailytask,         "日常任务提交"),
    ("dailyactivity", 30102, plan_dailytask_activity, "活动任务活跃奖励"),
    ("actbox",        20300, plan_activity_box,      "活跃度宝箱"),
    ("7day",          21100, plan_7day,              "七天登录"),
    ("yueka",         16705, plan_yueka,             "月卡奖励"),
    ("mainquest",     10400, plan_mainquest,         "日常任務"),
    ("feat",          16400, plan_feat,              "成就"),
    ("7goal",         13604, plan_7goal,             "七日目标"),
    ("7goallev",      13607, plan_7goal_lev,         "七日等级奖励"),
    ("vipgift",       24502, plan_vipgift,           "特权礼包"),
    ("fund",          24700, plan_fund,              "基金"),
    ("dailygift",     21008, plan_dailygift,         "每日礼"),
]

# 进服后要先拉一遍的面板（SysController:requestLoginProtocals 的日常子集）
PROBE_CMDS = [
    (10500, {}), (10501, {}), (10502, {}), (10380, {}), (10905, {}),
    (21100, {}), (14100, {}), (10926, {}), (16705, {}), (16707, {}),
    (10800, {}), (10400, {}), (30101, {}), (16400, {}), (20300, {}),
    (21008, {}), (24700, {}), (21006, {}), (24502, {}), (13604, {}),
    (13607, {}), (16712, {}), (10950, {}), (13008, {}), (24220, {}),
    (20706, {}), (21010, {}), (13030, {}), (10906, {}), (11320, {}),
]


# ---------------------------------------------------------------- 主流程
def load(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def resolve_gateway(cfg, srv_id):
    """从 role.php 服务器列表里取 srv_id -> (ip, port)；列表缺失时用配置里的直连。"""
    p = cfg.get("server_list")
    if p and os.path.exists(p):
        for e in load(p):
            if e.get("srv_id") == srv_id:
                ip = e.get("ip") or e.get("host")
                return ip, int(e["port"])
    g = cfg.get("gateways", {})
    if srv_id in g:
        return g[srv_id]["host"], int(g[srv_id]["port"])
    raise SystemExit(f"找不到 {srv_id} 的网关地址，请在 config.json 里补 gateways")


def play_battle(cli, codec, log, deadline=150.0, combat_type=0, *,
                after=None, stop=None, challenge_cmd=None):
    """Use shared ACKs and matching results (13016 for story, otherwise 20006)."""
    from daily_runtime import wait_battle

    expected = combat_type or None
    current_type = combat_type or 0
    if after is None:
        after = len(cli.frames)

    def on_frame(cmd, body):
        nonlocal current_type
        if cmd not in (10957, 20000, 20027, 20013, challenge_cmd):
            return
        data = body if isinstance(body, dict) else codec.decode(cmd, body)
        if not isinstance(data, dict) or data.get("_dec_err") or data.get("_trailing"):
            log("[battle] 战斗数据无效；未确认结算")
            return False
        if cmd == challenge_cmd:
            if type(data.get("code")) is not int or data["code"] != 1:
                log("[battle] 挑战应答未确认；未重发、速战或退出")
                return False
        elif cmd == 10957:
            cli.send(10958, {"combat_msg": f"[fight_type:{current_type}]"})
        elif expected is None or data.get("combat_type") == expected:
            current_type = data.get("combat_type", current_type)

    return wait_battle(cli, after, timeout=deadline, combat_type=expected,
                       log=log, stop=stop, on_frame=on_frame, idle_timeout=20)


def run_story_battle(cli, codec, log, *, deadline=120, stop=None):
    """One manual story challenge; an unknown outcome never starts quick combat."""
    stopped = stop or (lambda: False)
    if stopped():
        return None
    try:
        cli.send(20030, {})
        replies = cli.pump(seconds=5, until=lambda cmd: cmd == 20030)
        state = next((data for cmd, data in reversed(replies) if cmd == 20030), None)
        if (not isinstance(state, dict) or state.get("_dec_err") or state.get("_trailing")
                or type(state.get("is_in_combat")) is not int
                or state["is_in_combat"] != 0):
            log("[battle] 当前未确认为空闲，未发起新挑战或退出已有战斗")
            return None
        if stopped():
            return None
        after = len(cli.frames)
        cli.send(13003, {"is_auto": 0})
        return play_battle(cli, codec, log, deadline=deadline, combat_type=3,
                           after=after, stop=stop, challenge_cmd=13003)
    except OSError as error:
        log(f"[battle] 通信异常 {type(error).__name__}；结果未知，未重发、速战或退出")
        return None


VERIFIED_DAILY_TASKS = frozenset({
    "mail", "sign", "dailygift", "7day", "yueka", "7goal", "7goallev", "mainquest", "feat",
    "online", "actclaim", "ts", "dramabox"})


def _run_verified_daily(cli, codec, name, args, log):
    import battle_modes as BM
    import task_config as TC
    import task_runner as TR

    bot = BM.Bot(codec, {}, log=log)
    bot.cli = cli
    # This entry owns an authenticated socket; never invoke emulator re-login.
    bot.ensure_conn = lambda force=False: False
    params = getattr(args, "task_params", None)
    if params is None:
        params = TC.load_params()
    return TR.build_tasks()[name].run(
        bot, {"params": params, "log": log, "stop": getattr(args, "stop", None)})


def run_daily(cli, codec, args, log):
    """跑一轮日常：先查状态、再按状态决定领什么。"""
    only = {x.strip() for x in args.only.split(",") if x.strip()}
    unknown = only - {name for name, *_ in TASKS}
    if unknown:
        raise ValueError("未知日常任务：" + ", ".join(sorted(unknown)))
    log("--- 日常开始 ---")
    verified = {}
    by_cmd = {}
    for c, b in cli.frames:
        by_cmd.setdefault(c, []).append(codec.decode(c, b))

    for name, probe, planner, desc in TASKS:
        if only and name not in only:
            continue
        if name in VERIFIED_DAILY_TASKS:
            result = _run_verified_daily(cli, codec, name, args, log)
            verified[name] = result
            log(f"[{name}] {result.status_text}：{result.detail}")
            continue
        # 需要最新状态就重拉一次
        cli.send(probe, {})
        got = cli.pump(seconds=4.0, until=lambda c: c == probe)
        fresh = [d for c, d in got if c == probe] or by_cmd.get(probe, [])
        if not fresh:
            log(f"[{name}] {desc}: 没拿到 {probe} 回包，跳过")
            continue
        d = fresh[-1]
        try:
            plan = planner(d)
        except Exception as e:
            log(f"[{name}] {desc}: 规划失败 {e}")
            continue
        if not plan:
            log(f"[{name}] {desc}: 无可领（{json.dumps(d, ensure_ascii=False)[:160]}）")
            continue
        for cmd, vals, why in plan:
            cli.send(cmd, vals)
            res = cli.pump(seconds=4.0)
            back = [x for c, x in res if c == cmd]
            if back:
                b = back[-1]
                msg = str(b.get("msg", ""))
                if "已領取" in msg or "已领取" in msg:
                    verdict = "已領"
                elif b.get("code") in TRUE_CODES or ("code" not in b and "flag" not in b):
                    verdict = "OK"
                elif b.get("flag") == 1:
                    verdict = "OK"
                else:
                    verdict = "FAIL"
                log(f"[{name}] {why} -> {cmd} {verdict} "
                    f"{json.dumps(b, ensure_ascii=False)[:200]}")
            else:
                log(f"[{name}] {why} -> {cmd} 无回包")
            time.sleep(0.4)
    log("--- 日常结束 ---")
    return verified


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--probe", action="store_true", help="只登录+进服+拉面板")
    ap.add_argument("--daily", action="store_true", help="跑全套日常")
    ap.add_argument("--only", default="", help="逗号分隔的日常名，例如 mail,sign,online")
    ap.add_argument("--srv", default="", help="覆盖 config 里的 srv_id")
    ap.add_argument("--cmd", type=int, default=0, help="只发这一条命令（无参数）")
    ap.add_argument("--dry", action="store_true", help="只打印构造出的包，不联网")
    ap.add_argument("--replay", default="", help="原样回放一份抓到的 1110 body（十六进制或 cmd:hex 文件）")
    ap.add_argument("--replay-frames", default=os.path.join(os.path.dirname(HERE), "device", "real_frames.json"),
                    help="--replay 用到的抓包文件")
    ap.add_argument("--token", default="", help="覆盖 config 里的 token（用于试探）")
    ap.add_argument("--loop", type=int, default=0,
                    help="挂着不掉线：每 N 分钟重跑一次日常，0=跑完就退")
    ap.add_argument("--auto-login", action="store_true",
                    help="全自动取凭据：驱动 App 的 SDK 登录界面抓 code（无需人工点击），随后全程走协议")
    ap.add_argument("--login", default="",
                    help="纯脱机登录：账号:密码（走渠道 SDK 换 code，不需要模拟器）")
    ap.add_argument("--sdk-host", default="", help="覆盖 SDK 接口域名")
    ap.add_argument("--formation", default="", nargs="?", const="read",
                    help="读取布阵；或 type:formation_type:id1,id2,... 下发布阵")
    ap.add_argument("--battle", action="store_true", help="跑一场剧情副本战斗（全自动握手）")
    ap.add_argument("--log", default=LOG_PATH)
    args = ap.parse_args()

    cfg = load(CONFIG_PATH)
    codec = Codec(load(PROTOS_PATH))

    logf = open(args.log, "a", encoding="utf-8")

    def log(msg):
        line = f"{time.strftime('%H:%M:%S')} {msg}"
        print(line)
        logf.write(line + "\n")
        logf.flush()

    # ---- 全自动取凭据：驱动 App 的 SDK 登录界面抓 code ----
    if args.auto_login:
        # ★ 延迟导入：auto_login 只服务模拟器路径，纯脱机模式不需要
        import importlib
        auto_login = importlib.import_module("auto_login")
        log("[*] 自动取凭据（驱动 SDK 登录界面，无需人工点击）…")
        got = auto_login.obtain_code()
        if not got:
            log("[x] 取 code 失败")
            return
        cfg = dict(cfg)
        cfg["account"] = got["account"]
        cfg["token"] = got["token"]
        cfg["_sdk_token32"] = got.get("token32")
        cfg["_sdk_user"] = got.get("username")
        log(f"[+] 拿到凭据 account={cfg['account']} token={cfg['token']} "
            f"(用户 {got.get('username')})")

    # ---- 纯脱机：先用账号密码走渠道 SDK 换 code ----
    if args.login:
        if ":" not in args.login:
            raise SystemExit("--login 格式：账号:密码")
        acct, pw = args.login.split(":", 1)
        import sdk_api
        log(f"[*] 渠道 SDK 登录 {acct} …")
        sdkres = sdk_api.account_login(
            acct, pw, fp=cfg.get("fp", ""),
            host=args.sdk_host or sdk_api.API_HOST)
        if not sdkres.get("ok"):
            log(f"[x] SDK 登录失败：{json.dumps(sdkres, ensure_ascii=False)[:300]}")
            return
        cfg = dict(cfg)
        cfg["account"] = str(sdkres["user_id"])
        cfg["token"] = sdkres["code"]
        cfg["_sdk_user"] = sdkres.get("username")
        cfg["_sdk_token32"] = sdkres.get("token")
        # 客户端在 accountLogin 之后还会用新的 32 位 token 调一次 /api/user/info，
        # 这一步会把 code 与游戏侧关联起来；漏掉它网关会回 code=2。
        try:
            ui = sdk_api.user_info(sdkres["token"], fp=cfg.get("fp", ""),
                                   host=args.sdk_host or sdk_api.API_HOST)
            log(f"[*] user_info -> http={ui.get('http')} "
                f"{(ui.get('plain') or '')[:160]}")
        except Exception as e:
            log(f"[!] user_info 调用失败 {e}")
        log(f"[+] SDK 登录成功 user_id={cfg['account']} code={cfg['token']} "
            f"(用户 {sdkres.get('username')})")

    srv_id = args.srv or cfg.get("srv_id", "ns_414")
    host, port = resolve_gateway(cfg, srv_id)
    log(f"=== 目标 {srv_id} -> {host}:{port} / 账号 {cfg['account']} ===")

    if args.dry:
        c = GameClient(codec, host, port, log=log)
        for cmd, _ in PROBE_CMDS:
            c.send_prev(cmd)
            log(f"[dry] {cmd} body={codec.body(cmd, {}).hex()}")
        return

    cli = GameClient(codec, host, port, log=log)
    try:
        cli.connect()
        if args.replay:
            if args.replay == "auto":
                j = load(args.replay_frames)
                body = bytes.fromhex([h for c, h in j["c2s"] if c == 1110][0])
            else:
                body = bytes.fromhex(args.replay)
            log(f"[*] 原样回放 1110 body {len(body)}B")
            cli.send_prev(1110)
            cli._send_raw(1110, body)
            got = cli.pump(seconds=6.0, until=lambda c: c == 1110)
            for c, d in got:
                log(f"    <- {c} {json.dumps(d, ensure_ascii=False)[:300]}")
            return
        if args.token:
            cfg = dict(cfg)
            cfg["token"] = args.token
        got = cli.login(cfg)
        logins = [d for c, d in got if c == 1110]
        if not logins:
            log("[x] 没收到 1110 回包 —— 登录未通过。检查 account/token/通道是否匹配。")
            cli.pump(seconds=2.0)
            return
        info = logins[-1]
        code = info.get("code")
        roles = info.get("roles") or []
        log(f"[*] 1110 code={code} msg={info.get('msg')!r} 角色数={len(roles)}")
        for r in roles:
            log(f"      rid={r['rid']} srv={r['srv_id']} {r['name']} lev={r['lev']}")
        if code not in TRUE_CODES:
            log("[x] 登录被拒（code 非成功码）。停止。")
            return
        if not roles:
            log("[x] 该账号在本组没有角色。")
            return

        role = next((r for r in roles if r["srv_id"] == srv_id), roles[0])
        log(f"[*] 进入角色 {role['rid']}@{role['srv_id']} ({role['name']})")
        cli.enter(role["rid"], role["srv_id"])
        cli.start_heartbeat()

        if args.cmd:
            cli.send(args.cmd, {})
            cli.pump(seconds=5.0)
            return

        # ---- 布阵：读取各玩法阵容 ----
        if args.formation:
            log("--- 读取布阵 ---")
            cli.send(11213, {"type_list": [{"type": t} for t in range(1, 8)]})
            got = cli.pump(seconds=6.0)
            for c, d in got:
                if c == 11213:
                    log(f"11213 阵容: {json.dumps(d, ensure_ascii=False)[:500]}")
            if args.formation != "read":
                # 形如 type:formation_type:id1,id2,id3...  例 1:1:101,102,103
                try:
                    parts = args.formation.split(":")
                    ftype, fform = int(parts[0]), int(parts[1])
                    ids = [int(x) for x in parts[2].split(",")] if len(parts) > 2 and parts[2] else []
                    pos_info = [{"pos": i + 1, "id": v} for i, v in enumerate(ids)]
                    cli.send(11212, {"type": ftype, "formation_type": fform,
                                     "pos_info": pos_info, "hallows_id": 0})
                    for c, d in cli.pump(seconds=5.0):
                        if c == 11212:
                            log(f"11212 布阵下发 -> {json.dumps(d, ensure_ascii=False)[:200]}")
                except Exception as e:
                    log(f"[!] --formation 参数格式: type:formation_type:id1,id2,... ({e})")
            return

        # ---- 战斗：单次剧情副本 + 正常播报握手 ----
        if args.battle:
            log("--- 战斗：剧情副本 ---")
            res = run_story_battle(cli, codec, log)
            if res:
                log(f"[battle] result={res.get('result')} "
                    f"combat_type={res.get('combat_type')} "
                    f"奖励={json.dumps(res.get('item_rewards'), ensure_ascii=False)[:200]}")
            return

        # 拉面板
        log("--- 拉取面板 ---")
        for cmd, vals in PROBE_CMDS:
            cli.send(cmd, vals)
        cli.pump(seconds=8.0)

        if not args.daily:
            log("[*] --probe 模式结束。加 --daily 跑日常。")
            return

        while True:
            run_daily(cli, codec, args, log)
            if not args.loop:
                break
            log(f"[*] 挂着 {args.loop} 分钟后再跑一轮（心跳线程保持在线）")
            time.sleep(args.loop * 60)
            cli.pump(seconds=2.0)      # 冲掉积压推送
    finally:
        cli.close()
        logf.close()


if __name__ == "__main__":
    try:
        sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
    except Exception:
        pass
    main()
