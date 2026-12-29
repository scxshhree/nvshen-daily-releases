#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""offline_login3"""
import json
import gzip
import io
import os
import re
import socket
import struct
import sys
import time
import urllib.parse
import urllib.request
import weakref
import zlib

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

import sdk_api as S
import channels as CH
from nvshen_bot import (Codec, GameClient, HERE, md5, LOGSIGN_SALT, valid_asset_snapshot)


WEB_FALLBACKS = ["http://api.ybwk.xyz", "http://api.ruianbazhen.mobi",
                 "http://159.138.24.187:8010", "http://121.91.171.186:8010",
                 "http://124.70.211.11:8010"]
UA = "Dalvik/2.1.0 (Linux; U; Android 12; PHY110 Build/dde1634.10)"

BASE_INFO_MESSAGES = {
    "mapped-identity": "身份已确认",
    "h365-direct-token": "H365令牌直连，等待网关核验",
    "request-failed": "登录换票请求未确认",
    "invalid-table": "登录换票回包不是完整数据表",
    "outer-rejected": "登录换票服务返回失败状态",
    "invalid-data": "登录换票回包缺少业务数据",
    "invalid-business-code": "登录换票回包的业务状态格式无效",
    "business-rejected": "服务端未批准换票",
    "invalid-identity-data": "登录换票回包缺少身份数据",
    "identity-missing": "登录换票回包未提供身份",
    "identity-invalid": "登录换票回包的身份格式无效",
    "identity-mismatch": "登录换票返回身份与当前账号不符",
    "h365-credentials-unconfirmed": "H365直连所需的SDK凭据未确认",
}


class _HttpResult(tuple):
    def __new__(cls, status, body, **diagnostics):
        result = super().__new__(cls, (status, body))
        result.diagnostics = diagnostics
        return result


def _http(url, method="GET", timeout=20, ua=UA):
    deadline = time.monotonic() + timeout
    phase, received = "connect", 0
    try:
        req = urllib.request.Request(url, headers={
            "User-Agent": ua, "Accept-Encoding": "gzip",
            "Content-Type": "application/x-www-form-urlencoded"})
        if method == "POST":
            req.data = b""
        with urllib.request.urlopen(req, timeout=timeout) as r:
            phase, chunks = "body", []
            encoding = r.headers.get("Content-Encoding", "").strip().lower()
            if encoding not in ("", "identity", "gzip"):
                raise ValueError("Unsupported HTTP content encoding")
            # urllib's socket timeout is per read, not a whole-response budget.
            sock = getattr(getattr(getattr(r, "fp", None), "raw", None), "_sock", None)
            while not r.isclosed():
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError("HTTP response deadline exceeded")
                if sock is not None:
                    sock.settimeout(remaining)
                chunk = r.read1(64 * 1024)
                if not chunk:
                    break
                chunks.append(chunk)
                received += len(chunk)
                if received > 4 * 1024 * 1024:
                    raise ValueError("HTTP response too large")
            unread = getattr(r, "length", None)
            if type(unread) is int and unread > 0:
                raise ConnectionError("Incomplete HTTP response")
            if time.monotonic() > deadline:
                raise TimeoutError("HTTP response deadline exceeded")
            payload = b"".join(chunks)
            if encoding == "gzip":
                with gzip.GzipFile(fileobj=io.BytesIO(payload)) as compressed:
                    payload = compressed.read(4 * 1024 * 1024 + 1)
            if len(payload) > 4 * 1024 * 1024:
                raise ValueError("Decoded HTTP response too large")
            body = payload.decode("utf-8", "replace")
            return _HttpResult(r.status, body, phase=phase, receivedBytes=received,
                               contentEncoding=encoding or "identity",
                               decodedBytes=len(payload))
    except Exception as e:
        reason = getattr(e, "reason", None)
        failure = ("invalid-response" if isinstance(e, (ValueError, gzip.BadGzipFile, EOFError, zlib.error))
                   else "timeout" if isinstance(e, (TimeoutError, socket.timeout))
                   or isinstance(reason, (TimeoutError, socket.timeout))
                   else "dns" if isinstance(reason, socket.gaierror)
                   else "http-status" if isinstance(getattr(e, "code", None), int)
                   else "connection")
        return _HttpResult(getattr(e, "code", -1), type(e).__name__,
                           failure=failure, exceptionType=type(e).__name__,
                           reasonType=type(reason).__name__ if reason is not None else "",
                           phase=phase, receivedBytes=received)


def _lua(txt, key):
    m = re.search(r"\['%s'\]\s*=\s*\[\[(.*?)\]\]" % re.escape(key), txt)
    return m.group(1) if m else None


def _literal_table(body):
    from parse_proto_mate import parse
    if not isinstance(body, str) or not body.strip() or len(body) > 4 * 1024 * 1024:
        raise ValueError("登录目录响应无效")
    value, end = parse(body)
    if not isinstance(value, dict) or body[end:].strip():
        raise ValueError("登录目录不是完整数据表")
    return value


def _base_info_rejection(value, uid, channel):
    """Classify an already rejected exchange using fixed labels, never its values."""
    if value.get("error") != "success":
        return "outer-rejected"
    data = value.get("data")
    if not isinstance(data, dict):
        return "invalid-data"
    code = data.get("code")
    if type(code) is not int:
        return "invalid-business-code"
    inner = data.get("data")
    if code != 0:
        if channel == "h365" and code == 1 and isinstance(inner, dict) and inner.get("openId") == "":
            return "h365-credentials-unconfirmed"
        return "business-rejected"
    if not isinstance(inner, dict):
        return "invalid-identity-data"
    identity = inner.get("openId")
    if identity is None or identity == "":
        return "identity-missing"
    if type(identity) not in (int, str):
        return "identity-invalid"
    return "identity-mismatch" if str(identity) != uid else "identity-unconfirmed"


def server_directory(body):
    """Parse a complete literal response without joining adjacent or cached rows."""
    import ipaddress
    value = _literal_table(body)
    data = value.get("data")
    rows = data.get("server_list") if isinstance(data, dict) else None
    if not isinstance(rows, dict) or not rows:
        raise ValueError("区服目录为空或缺失")
    result = {}
    for row in rows.values():
        if not isinstance(row, dict):
            raise ValueError("区服条目无效")
        ident, host, port, name = (row.get(key) for key in ("srv_id", "ip", "erl_port", "srv_name"))
        if (not isinstance(ident, str) or not re.fullmatch(r"[a-z][a-z0-9]*_[1-9][0-9]*", ident)
                or ident in result or not isinstance(host, str)
                or type(port) is not int or not 1 <= port <= 65535
                or not isinstance(name, str) or not name.strip()):
            raise ValueError("区服身份、地址、端口或名称无效或重复")
        ipaddress.ip_address(host)
        result[ident] = {"ip": host, "port": port, "name": name}
    return result


def role_server_hints(body):
    """Read server hints only; the gateway must still verify the roles."""
    value = _literal_table(body)
    data = value.get("data")
    rows = data.get("role_list") if isinstance(data, dict) else None
    if value.get("msg") != "info" or not isinstance(rows, dict):
        raise ValueError("角色目录无效")
    result = []
    for row in rows.values():
        if not isinstance(row, dict):
            raise ValueError("角色目录条目无效")
        sid = row.get("srv_id")
        if not isinstance(sid, str) or not re.fullmatch(r"[a-z][a-z0-9]*_[1-9][0-9]*", sid):
            raise ValueError("角色目录区服无效")
        if sid not in result:
            result.append(sid)
    return result


class OfflineLogin:
    """纯脱机登录器。一次实例可复用（缓存 cdn 盐与区服表）。

    ★ 多渠道支持：`channel` 参数接受渠道 id（"gjx" / "h365" / …）、
      中文名（"女神转生" / "绝区女神"）或别名。不传则用默认渠道 gjx。
    """

    def __init__(self, account, password, log=print, cfg=None,
                 channel=None):
        self.account = account
        self.password = password
        self.log = log
        self.cfg = cfg or json.load(open(os.path.join(HERE, "config.json"),
                                         encoding="utf-8"))
        # ★★★ 每号独立设备指纹（用户指正：模拟器同步器十几号并跑不限流）
        #
        #   之前所有号共用 config.json 的同一份
        #     device_id = OPPO_pangu(PHY110)
        #     idfa      = 79951afd69e0a8aa
        #   按账号派生稳定独立指纹；不据此推断服务端是否按IP限流。
        try:
            import device_fp as _DFP
            self.cfg = _DFP.patch_config(self.cfg, account)
        except Exception:
            pass
        # ★ 渠道：显式参数 > config.json 的 channel > 默认 gjx
        ch_key = channel if channel is not None else self.cfg.get("channel")
        self.ch = CH.get_channel(ch_key)
        self.web = None
        self.salt = None
        self.uid = None
        self.code = None
        self.token32 = None
        self.servers = {}
        self.last_error = ""      # ★ 最近一次失败原因（供调用方判断）
        self.gateway_attempts = []
        self.directory_attempts = []
        self.http_attempts = []
        self.assets = {}
        self._asset_cli = None
        self._asset_frame_start = 0

    # ---------- ① SDK ----------
    def sdk_login(self):
        import h365_sdk
        provider = h365_sdk if h365_sdk.is_h365(self.ch) else S
        self.uid, self.code, self.token32 = None, None, None
        if self.ch.id not in ("gjx", "h365"):
            return False, "该渠道只有登记信息，尚未接入独立 SDK"
        if not provider.SDK_CONFIGURED:
            return False, "社区源码版未配置渠道 SDK，无法登录"
        # ★★★ h365（绝区女神）走**独立 SDK**（用户指正 + 模拟器实测）
        #
        #   p18 系（gjx 等）: POST {tcgap.nszsapi.top}/api/user/login
        #                     {username, password, pf, app_ver, app_id}
        #   h365 系:          POST {api.zuczxt.cn}/api/v1/user/login
        #                     {userEmail, password, merchantId=BOYU, serviceId=GDZ}
        #   两者的**域名、路径、字段名都不同** ⇒ 之前 h365 号一直报「密碼錯誤」。
        #
        #   完整链路（`GameSdkActivity.java:37-71`）：
        #     login  → token
        #     get-user-info → uuid（= openid，进游戏用）
        #     GameHelper.callLuaFunction("sdkBackLogin", 1,
        #         uuid + "#name#" + token + "##")
        try:
            import h365_sdk as H365
            if H365.is_h365(self.ch):
                self.log(f"[SDK] h365 渠道 → {H365.API_DOMAINS[0]}")
                hr = H365.login_full(self.account, self.password)
                if hr.get("ok") and S.login_credentials_valid({
                        "user_id": hr.get("uuid"), "code": hr.get("token"),
                        "token": hr.get("token")}):
                    # ★ uid = uuid（openid），token 用 SDK token
                    self.uid = str(hr.get("uuid") or "")
                    self.code = hr.get("token")
                    self.token32 = hr.get("token")
                    self.h365_uuid = hr.get("uuid")
                    self.h365_user_sn = hr.get("user_sn")
                    self.log("[SDK] h365 账号身份已确认")
                    return True, ""
                self.log(f"[SDK] ❌ h365 登录失败: {hr.get('msg')}")
                return False, hr.get("msg") or "h365 登录失败或凭据不完整"
        except Exception as e:
            if self.ch.id == "h365":
                message = f"渠道 SDK 初始化或登录失败（{type(e).__name__}）"
                self.log(f"[SDK] {message}；未改用其它渠道")
                return False, message
        # ★★★ 传每号专属的 fp（HTTP header `fp:`）—— 用户指正的关键
        #
        #   之前 `account_login(account, password)` **没传 fp**
        #   当前Plus18传递账号专属fp；H365保持其独立原生登录协议。
        _fp = (self.cfg or {}).get("idfa") or ""
        r = S.account_login(self.account, self.password, fp=_fp, channel=self.ch)
        if (not isinstance(r, dict) or r.get("ok") is not True
                or not S.login_credentials_valid(r)):
            if not isinstance(r, dict):
                return False, "渠道登录回包格式无效，未连接游戏网关"
            if r.get("error"):
                return False, str(r["error"])
            raw = r.get("raw")
            msg = raw
            if isinstance(raw, str):
                try:
                    msg = json.loads(raw).get("message", raw[:80])
                except Exception:
                    msg = raw[:80]
            return False, str(msg or "渠道登录凭据不完整，未连接游戏网关")
        self.uid = str(r.get("user_id"))
        self.code = r.get("code")
        self.token32 = r.get("token")
        self.log(f"[SDK] ✅ user_id={self.uid} code=[redacted]")
        return True, ""

    # ---------- ② cdn 盐 ----------
    def _request(self, stage, url, method="GET", timeout=6):
        # Only public configuration/directory reads may retry a transport failure.
        attempts = 2 if stage in ("cdn", "directory") else 1
        for index in range(attempts):
            request_timeout = timeout if index == 0 else min(timeout, 6)
            status, body = self._request_once(stage, url, method, request_timeout)
            record = self.http_attempts[-1]
            record["attempt"] = index + 1
            if (status != -1 or record.get("failure") not in ("timeout", "connection")
                    or index + 1 == attempts):
                return status, body
            record["retryScheduled"] = True
            label = "区服目录" if stage == "directory" else "登录配置"
            reason = "超时" if record["failure"] == "timeout" else "连接中断"
            self.log(f"[登录目录] {label}{reason}，只读补试一次")
        return status, body

    def _request_once(self, stage, url, method, timeout):
        started = time.monotonic()
        response = _http(url, method, timeout=timeout)
        status, body = response
        record = {
            "stage": stage, "status": status,
            "seconds": round(time.monotonic() - started, 3),
            "characters": len(body) if isinstance(body, str) else 0,
            "failure": "" if status == 200 else "http-status" if status > 0 else "transport",
            "outcome": "received" if status == 200 else "request-failed",
        }
        record.update(getattr(response, "diagnostics", {}))
        if not hasattr(self, "http_attempts"):
            self.http_attempts = []
        self.http_attempts.append(record)
        return status, body

    def fetch_cdn(self, web=None):
        # ★ 渠道自己的 web_url 优先（jgg 用独立域名）
        webs = [web] if web else self._web_candidates()
        self.web, self.salt, self.servers = None, None, {}
        for web in webs:
            st, body = self._request("cdn", f"{web}/api.php/local/local/cdn/"
                                    f"?channel={self.ch.chanle_id}")
            s = _lua(body, "cdn3")
            record = self.http_attempts[-1]
            record["outcome"] = "invalid-salt" if st == 200 else "request-failed"
            if st == 200 and isinstance(s, str) and 0 < len(s) <= 256 and s.strip() == s:
                record["outcome"] = "confirmed"
                self.web = web
                self.salt = s
                self.log(f"[cdn] ✅ {web} cdn3=[redacted] "
                         f"(渠道 {self.ch.id})")
                return True
        return False

    # ---------- ③ base_info（关键）----------
    def base_info(self):
        self.base_info_mode = "unconfirmed"
        if not (self.web and self.code):
            return False, "缺 web/code"
        query = urllib.parse.urlencode({"code": self.code})
        st, body = self._request("base-info", f"{self.web}/api.php/pf/sdk/base_info?{query}",
                                "POST")
        record = self.http_attempts[-1]
        record["outcome"] = "identity-unconfirmed" if st == 200 else "request-failed"
        record["exchangeReason"] = "request-failed" if st != 200 else "invalid-table"
        try:
            value = _literal_table(body)
            data = value.get("data")
            inner = data.get("data") if isinstance(data, dict) else None
            open_id = inner.get("openId") if isinstance(inner, dict) else None
            ok = (st == 200 and value.get("error") == "success" and isinstance(data, dict)
                  and type(data.get("code")) is int and data["code"] == 0
                  and type(open_id) in (int, str) and str(open_id) == self.uid)
            if ok:
                self.base_info_mode = "mapped-identity"
            # H365's authenticated UUID/token is checked by 1110 directly.
            # Its compatibility endpoint explicitly returns code1/empty openId.
            if (not ok and self.ch.id == "h365" and st == 200
                    and value.get("error") == "success" and isinstance(data, dict)
                    and type(data.get("code")) is int and data["code"] == 1
                    and open_id == "" and getattr(self, "h365_uuid", None) == self.uid
                    and S.login_credentials_valid(
                        {"user_id": self.uid, "code": self.code, "token": self.token32})):
                ok = True
                self.base_info_mode = "h365-direct-token"
            record["exchangeReason"] = (
                self.base_info_mode if ok else "request-failed" if st != 200
                else _base_info_rejection(value, self.uid, self.ch.id))
        except (ValueError, IndexError, AssertionError, RecursionError):
            if st == 200:
                record["outcome"] = "invalid-table"
            ok = False
        if ok:
            record["outcome"] = self.base_info_mode
        self.log(f"[base_info] {'✅' if ok else '❌'} code={st} "
                 f"{BASE_INFO_MESSAGES.get(record['exchangeReason'], '身份未确认')}")
        return ok, body

    # ---------- ④ 区服表 ----------
    def fetch_servers(self, srv_id="ns_471"):
        self.servers = {}
        if not self.web:
            return False
        query = urllib.parse.urlencode({"account": self.uid, "platform": "demo",
                                        "chanleId": self.ch.chanle_id, "srvid": srv_id})
        # The current complete directory is ~300 KB and can take over 9 seconds.
        st, body = self._request("directory", f"{self.web}/api/role.php?{query}",
                                "POST", timeout=12)
        record = self.http_attempts[-1]
        try:
            if st != 200:
                raise ValueError("区服目录请求失败")
            self.servers = server_directory(body)
        except (ValueError, IndexError, AssertionError, RecursionError):
            record["outcome"] = "invalid-directory" if st == 200 else "request-failed"
            self.last_error = "区服目录缺失或不完整，未使用旧缓存"
            reason = {"timeout": "读取超时", "connection": "连接中断",
                      "dns": "域名解析失败", "http-status": "HTTP请求失败"}.get(
                          record["failure"], "目录格式无效")
            self.log(f"[role.php] 区服目录未确认（HTTP={st}，{reason}，"
                     f"{record['seconds']:.2f}s），未连接网关")
            return False
        record["outcome"] = "confirmed"
        record["servers"] = len(self.servers)
        self.log(f"[role.php] ✅ 已确认 {len(self.servers)} 个区服")
        return True

    def _web_candidates(self):
        return list(dict.fromkeys([self.ch.web_url] + WEB_FALLBACKS))

    def prepare_directory(self, srv_id):
        self.directory_attempts = []
        self.http_attempts = []
        for web in self._web_candidates():
            attempt = {"web": web, "target": srv_id, "servers": 0, "outcome": "cdn-unavailable"}
            self.directory_attempts.append(attempt)
            if not self.fetch_cdn(web):
                continue
            attempt["outcome"] = "invalid-directory"
            if not self.fetch_servers(srv_id):
                continue
            attempt["servers"] = len(self.servers)
            if srv_id and srv_id not in self.servers:
                attempt["outcome"] = "target-missing"
                self.log(f"[目录] 当前地址没有指定区服{srv_id}，未连接其网关，尝试下一地址")
                continue
            attempt["outcome"] = "authorization-rejected"
            if not self.base_info()[0]:
                # An explicit identity failure is not retried against other authorities.
                self.web, self.salt, self.servers = None, None, {}
                latest = self.http_attempts[-1] if self.http_attempts else {}
                reason = (latest.get("exchangeReason") if latest.get("stage") == "base-info"
                          and latest.get("outcome") in (
                              "request-failed", "invalid-table", "identity-unconfirmed") else None)
                message = BASE_INFO_MESSAGES.get(reason)
                self.last_error = (message + "，未连接网关" if message else
                                   "登录换票请求未确认，未连接网关"
                                   if latest.get("outcome") == "request-failed" else
                                   "登录换票失败或身份不符，未连接网关")
                return False
            attempt["outcome"] = "selected"
            attempt["baseInfoMode"] = self.base_info_mode
            self.last_error = ""
            return True
        self.web, self.salt, self.servers = None, None, {}
        self.last_error = "所有登录地址均未确认指定区服目录，未连接网关"
        return False

    def fetch_role_server_hints(self):
        if not self.web or not self.uid:
            return []
        query = urllib.parse.urlencode({"account": self.uid, "app_route": self.ch.chanle_id})
        status, body = self._request(
            "role-list", f"{self.web}/api/role_list.php?{query}", "POST", timeout=6)
        record = self.http_attempts[-1]
        try:
            if status != 200:
                raise ValueError("角色目录请求失败")
            hints = role_server_hints(body)
        except (ValueError, IndexError, AssertionError, RecursionError):
            record["outcome"] = "invalid-role-list" if status == 200 else "request-failed"
            self.log("[角色目录] 查询失败，将使用本地区服线索")
            return []
        record["outcome"] = "confirmed"
        record["servers"] = len(hints)
        self.log(f"[角色目录] 找到 {len(hints)} 个角色区服，等待网关核验")
        return hints

    # ---------- ⑤ 网关 ----------
    def _account_session_lease(self):
        from session_lease import Lease
        reference = getattr(self, "_session_lease_ref", None)
        current = reference() if reference is not None else None
        if current is not None and current._handle is not None:
            return current
        current = Lease.account(self.account, self.ch.id)
        self._session_lease_ref = weakref.ref(current)
        return current

    def gateway_login(self, srv_id="ns_471", timeout=8.0):
        attempt = {"server": srv_id, "replyReceived": False, "roleCount": 0}
        if not hasattr(self, "gateway_attempts"):
            self.gateway_attempts = []
        self.gateway_attempts.append(attempt)
        cli = None
        if not (self.uid and self.code and self.salt):
            attempt["outcome"] = "missing-credentials"
            self.last_error = "网关登录凭据不完整，未连接"
            return None, []
        try:
            lease = self._account_session_lease()
            host, port = self._gw(srv_id)
            cli = GameClient(self._codec(), host, port, log=lambda m: None)
            cli._account_session_lease = lease
            cli.connect()
            ts = str(int(time.time()))
            pw = md5(self.uid + ts + self.salt)
            # ★ 渠道字段全部来自渠道表（原先是硬编码 gjx）
            chid = self.ch.chanle_id
            logs = ("sszg" + self.uid + self.cfg["device_id"]
                    + self.cfg["idfa"] + chid + "" + "false" + "")
            logsign = md5(logs + LOGSIGN_SALT)
            kv = [("account", self.uid), ("timestamp", ts),
                  ("enter_srv_id", srv_id), ("platform", "demo"),
                  ("device_id", self.cfg["device_id"]),
                  ("device_type", "android"), ("gettui_cid", ""),
                  ("idfa", self.cfg["idfa"]), ("token", self.code),
                  ("channel", chid), ("sign", ""), ("ip", ""),
                  ("logsign", logsign), ("os_ver", "android_12"),
                  ("carrier_name", "无卡"), ("net_type", "wifi"),
                  ("os", "android"), ("emulator", "false"),
                  ("app_name", self.ch.app_name),
                  ("package_name", self.ch.package),
                  ("package_version", "1.2.0"), ("now_ver", "v155"),
                  ("srv_lock_ver", "v200401"), ("accflag", "1"),
                  ("icebird_resp", ""), ("icebird_body", ""),
                  ("password", pw)]
            body = bytearray(struct.pack(">H", len(kv)))
            for k, v in kv:
                kb, vb = k.encode(), str(v).encode()
                body += struct.pack(">H", len(kb)) + kb
                body += struct.pack(">H", len(vb)) + vb
            cli.send_prev(1110)
            cli._send_raw(1110, bytes(body))
            cli.pump(seconds=timeout, until=lambda c: c == 1110)
            d = None
            for c, b in cli.frames:
                if c == 1110:
                    attempt["replyReceived"] = True
                    d = self._codec().decode(1110, b)
            if not attempt["replyReceived"]:
                attempt["outcome"] = "no-reply"
                self.last_error = "网关未返回角色查询应答（1110）"
                cli.close()
                return None, []
            from query_runtime import validate_fields
            try:
                validate_fields(self._codec().recv["1110"], d)
            except ValueError:
                attempt["outcome"] = "invalid-reply"
                self.last_error = "网关角色查询应答不完整或格式无效，未选角"
                cli.close()
                return None, []
            attempt["code"] = d["code"]
            attempt["roleCount"] = len(d["roles"])
            roles = d["roles"] if d["code"] == 1 else []
            attempt["outcome"] = ("roles-returned" if roles else
                                  "empty-roles" if d["code"] == 1 else "rejected")
            self.last_error = ("" if roles else "该区服未返回角色" if d["code"] == 1
                               else f"网关拒绝角色查询（code={d['code']}）")
            self.log(f"[网关] {'✅✅' if roles else '❌'} code={(d or {}).get('code')} "
                     f"roles={len(roles)}")
            for x in roles[:6]:
                self.log(f"        {x.get('srv_id'):9} {x.get('name'):16} "
                         f"lev={x.get('lev')}")
            return cli, roles
        except Exception as e:
            attempt["outcome"] = "exception"
            attempt["exceptionType"] = type(e).__name__
            self.last_error = f"网关登录发生异常（{type(e).__name__}）"
            self.log(f"[网关] ⚠️ {self.last_error}")
            try:
                if cli is not None:
                    cli.close()
            except Exception:
                pass
            return None, []

    # ---------- ⑥ 进服 ----------
    def enter(self, cli, rid, srv_id):
        self.last_error = ""
        self.assets = {}
        self._asset_cli = cli
        self._asset_frame_start = len(cli.frames)
        try:
            from session_lease import Lease
            previous_role = getattr(cli, "_role_session_identity", None)
            if previous_role != (rid, srv_id):
                if previous_role is not None:
                    raise RuntimeError("同一连接不能更换已占用角色，请先断开")
                cli._role_session_lease = Lease.role(rid, srv_id)
                cli._role_session_identity = (rid, srv_id)
            cli.send(10102, {"rid": rid, "srv_id": srv_id})
            deadline = time.monotonic() + 12.0
            while time.monotonic() < deadline:
                replies = cli.pump(
                    seconds=min(3.0, max(0, deadline - time.monotonic())),
                    until=lambda command: command == 10102)
                hit = next(((i, data) for i, (command, data) in enumerate(replies)
                            if command == 10102), None)
                if hit is not None:
                    index, reply = hit
                    if (not isinstance(reply, dict) or reply.get("_dec_err")
                            or not isinstance(reply.get("code"), int)):
                        self.last_error = "进服应答无效；未启动任务"
                        break
                    if reply["code"] != 1:
                        self.last_error = str(reply.get("msg") or "服务器拒绝进服")
                        break
                    self.log("[进服] ✅ 已确认角色进服")
                    self._asset_frame_start = (
                        len(cli.frames) - len(replies) + index + 1)
                    # Always notify initialization, even when assets share the
                    # acknowledgement's TCP read. Pre-ACK assets are not fresh.
                    cli.send(10300, {})
                    for command, data in replies[index + 1:]:
                        if command == 10302 and self._valid_assets(data):
                            self.assets = data
                    if not self.assets:
                        self._wait_assets(cli, 8.0)
                    if not self.assets:
                        self.last_error = "进服后未获得有效的新资产推送（10302）"
                        break
                    self.log(f"[资产] ✅ 10302 到手 "
                             f"activity={self.assets.get('activity')} "
                             f"金幣={self.assets.get('coin')}")
                    return True
                if getattr(cli, "sock", True) is None:
                    self.last_error = "进服等待时连接已断开"
                    break
            self.last_error = self.last_error or "进服应答超时（10102）"
        except Exception as e:
            self.last_error = f"进服通信失败（{type(e).__name__}）"
        self.assets = {}
        self._asset_frame_start = len(cli.frames)
        self.log(f"[进服] ⚠️ {self.last_error}")
        return False

    @staticmethod
    def _valid_assets(data):
        return valid_asset_snapshot(data)

    def _wait_assets(self, cli, wait):
        deadline = time.monotonic() + max(0, wait)
        while time.monotonic() < deadline:
            replies = cli.pump(
                seconds=min(2.0, max(0, deadline - time.monotonic())),
                until=lambda command: command == 10302)
            for command, data in reversed(replies):
                if command == 10302 and self._valid_assets(data):
                    self.assets = data
                    return data
            if getattr(cli, "sock", True) is None:
                break
        return {}

    # ---------- 资产（10302 是推送，必须靠 10300 触发）----------
    def get_assets(self, cli, wait=6.0):
        """读资产。已在缓存里就直接返回，否则发 10300 触发。"""
        if getattr(self, "_asset_cli", None) is not cli:
            self.assets = {}
            self._asset_cli = cli
            self._asset_frame_start = len(cli.frames)
        for c, d in reversed(cli.frames[self._asset_frame_start:]):
            if c == 10302:
                try:
                    data = d if isinstance(d, dict) else cli.codec.decode(10302, d)
                    if self._valid_assets(data):
                        self.assets = data
                        return data
                except Exception:
                    pass
        if self._valid_assets(self.assets):
            return self.assets
        try:
            cli.send(10300, {})
        except Exception:
            return {}
        return self._wait_assets(cli, wait)

    # ---------- 端到端 ----------
    def fetch_roles(self, srv_id=None):
        try:
            lease = self._account_session_lease()
        except (OSError, ValueError, RuntimeError):
            self.last_error = "该账号正在其他窗口中使用或占用信息无效，未登录"
            return []
        # Own the account across SDK refresh and every temporary discovery gateway.
        self._discovery_lease = lease
        try:
            return self._fetch_roles_owned(srv_id)
        finally:
            self._discovery_lease = None

    def _fetch_roles_owned(self, srv_id=None):
        self.last_error = ""
        discover_all = srv_id is None
        self._role_gateways = {}
        self._pending_role_keys = set()
        self.discovery_complete = False
        self.gateway_attempts = []
        self.directory_attempts = []
        self.http_attempts = []
        previous = getattr(self, "_pending_cli", None)
        self._pending_cli = None
        if previous is not None:
            previous.close()
        self.assets = {}
        self._asset_cli = None
        ok, err = self.sdk_login()
        if not ok:
            self.last_error = err or "SDK 登录失败"
            return []
        if not self.prepare_directory(srv_id or "ns_471"):
            self.log("[登录] " + self.last_error)
            return []
        # ★★★★★★★ 2026-10-25 修：**區服留空會回 roles=0**
        #

        #   ```
        #   srv='ns_414'  -> roles=3  ✅
        #   srv=''        -> roles=0  ❌
        #   srv=None      -> roles=0  ❌
        #   ```
        #   ⇒ 部分號必須顯式指定區服，留空會失敗
        #
        #   ## 修法
        #   ① 先用傳入的 srv_id試
        #   ② 回 roles=0 時，**自動把 role.php 列出的所有區服逐個試**
        #   ⇒ GUI 留空也能登上
        _try_srv = []
        if srv_id:
            _try_srv.append(srv_id)
                # ★ 優先用「all_roles.json」裡記錄的區服（最快）
        #

        #   ```
        #   srv='ns_414'  -> roles=3  ✅
        #   srv=''/None   -> roles=0  ❌
        #   ```
        #   ⇒ 部分號必須顯式指定區服
        #   ⇒ `all_roles.json` 裡已有每個號的所有角色+區服
        #   ⇒ 直接讀它，不依賴任何 GUI 模組
        _srv_cands = []
        try:
            import os as _os, json as _json
            from paths import app_path
            _p = app_path("all_roles.json")
            if _os.path.exists(_p):
                with open(_p, encoding="utf-8") as _f:
                    _ar = _json.load(_f) or {}
                # ★ self.uid 在 sdk_login 之前是 None ⇒ 用安全取值
                # ★★ 實測：`self.uid` 是 SDK 數字 ID（'9671531'）

                #   ⇒ 必須優先用 `self.account`
                _acc_key = (getattr(self, "account", None)
                            or self.uid
                            or getattr(self, "_account", None)
                            or "")
                _ent = _ar.get(str(_acc_key)) or {}
                if not _ent:
                    # 降級：遍去找有此角色的條目（防帳號名差異）
                    for _k, _v in _ar.items():
                        if str(_k).strip() == str(_acc_key).strip():
                            _ent = _v
                            break
                for _r in (_ent.get("roles") or []):
                    _s = str(_r.get("srv") or "").strip()
                    if _s and _s not in _srv_cands:
                        _srv_cands.append(_s)
        except Exception as _ex:
            self.log(f"[!] 讀 all_roles.json 失敗 {type(_ex).__name__}")
        for _s in _srv_cands:
            if _s not in _try_srv:
                _try_srv.append(_s)
        if _srv_cands:
            self.log(f"[角色池] 優先試 {_srv_cands[:3]}")
        if discover_all or not _srv_cands:
            hints = self.fetch_role_server_hints()
            if discover_all and hints:
                # Live account hints precede stale local cache; never scan the
                # complete game directory when account-specific hints exist.
                _try_srv = list(dict.fromkeys(hints + _try_srv))
            for _s in hints:
                if _s in self.servers and _s not in _srv_cands:
                    _srv_cands.append(_s)
                    if _s not in _try_srv:
                        _try_srv.append(_s)
        # ★★ 2026-10-25：**不能把 791 個區服全部試**（要 537 秒）
        #   實測：fetch_servers 解析出 servers=791 個
        #        每個 gateway_login ~1.2s ⇒ 791 × 1.2 = 950s
        #   ⇒ 只試前 6 個（角色池的已經在最前）
        _MAX_TRY = 6
        # Cached role candidates are hints, never gateway authority. Do not scan
        # unrelated shards when the account already has known role servers.
        for _s in ([] if _srv_cands else list(self.servers)):
            if len(_try_srv) >= _MAX_TRY:
                break
            if _s and _s not in _try_srv:
                _try_srv.append(_s)
        _try_srv = [sid for sid in _try_srv if sid in self.servers]
        if not discover_all or not _srv_cands:
            _try_srv = _try_srv[:_MAX_TRY]

        cli, roles = None, []
        found = {}
        failed_servers = []
        for _si, _srv in enumerate(_try_srv):
            cancelled = getattr(self, "cancelled", None)
            if callable(cancelled) and cancelled():
                if cli:
                    cli.close()
                self.last_error = "已取消角色查询"
                return []
            if discover_all:
                self.log(f"[角色查询] {_si + 1}/{len(_try_srv)}：{_srv}")
            if _si > 0:
                self.log(f"[\u91cd\u8a66] \u6539\u8a66\u5340\u670d {_srv}\u2026")
            try:
                _cli, _roles = self.gateway_login(_srv)
            except Exception as _e:
                self.last_error = f"网关登录发生异常（{type(_e).__name__}）"
                self.log(f"  \u7f51\u95dc\u7570\u5e38 {type(_e).__name__}")
                failed_servers.append(_srv)
                continue
            if _roles:
                if cli is not None and cli is not _cli:
                    cli.close()
                cli, roles = _cli, _roles
                self._pending_role_keys = {(row["rid"], row["srv_id"]) for row in _roles}
                for row in _roles:
                    key = row["rid"], row["srv_id"]
                    found[key] = row
                    self._role_gateways[key] = _srv
                self.last_error = ""
                if _si > 0:
                    self.log(f"[\u91cd\u8a66] \u2605 \u5340\u670d {_srv} \u62ff\u5230 {len(_roles)} \u500b\u89d2\u8272")
                if not discover_all:
                    break
                continue
            # 沒角\u8272 \u21d2 \u95dc掉這個\u9023\u63a5
            if _cli:
                try:
                    _cli.close()
                except Exception:
                    pass
            outcome = self.gateway_attempts[-1].get("outcome") if self.gateway_attempts else None
            if outcome != "empty-roles":
                failed_servers.append(_srv)
        if discover_all:
            roles = list(found.values())
            self.discovery_complete = not failed_servers
            self.log(f"[角色查询] 已查询{len(_try_srv)}个区服，找到{len(roles)}个角色"
                     + (f"；{len(failed_servers)}个区服未确认，列表可能不完整"
                        if failed_servers else ""))
        self._pending_cli = cli if roles else None
        if not roles:
            outcomes = [item.get("outcome") for item in self.gateway_attempts]
            if "no-reply" in outcomes and "empty-roles" in outcomes:
                self.last_error = "部分区服没有角色，其他区服未返回查询应答，请重试"
            else:
                self.last_error = self.last_error or "未能获取角色列表（已尝试 {} 个区服）".format(len(_try_srv))
        return roles

    def connect(self, role, srv_id=None):
        """用 fetch_roles 的会话直接进服，返回 Bot 包装。"""
        cli = getattr(self, "_pending_cli", None)
        if not cli:
            self.last_error = "没有可用的角色登录会话，请重新登录"
            return None
        srv = srv_id or role.get("srv_id")
        key = role.get("rid"), srv
        gateways = getattr(self, "_role_gateways", {})
        if gateways and key not in gateways:
            self.last_error = "所选角色不在本次已核验列表中，未进服"
            return None
        if gateways and key not in self._pending_role_keys:
            cli.close()
            self._pending_cli = None
            self._pending_role_keys = set()
            self.log(f"[进服] 重新核验所选角色：{srv}")
            cli, fresh_roles = self.gateway_login(gateways[key])
            matches = [row for row in fresh_roles if
                       (row.get("rid"), row.get("srv_id")) == key
                       and row.get("name") == role.get("name")]
            if len(matches) != 1 or cli is None:
                if cli:
                    cli.close()
                self.last_error = "所选角色未通过目标区服复查，未进入其他角色"
                return None
            self._pending_cli = cli
            self._pending_role_keys = {(row["rid"], row["srv_id"]) for row in fresh_roles}
            role = matches[0]
        if not self.enter(cli, role["rid"], srv):
            return None
        from login_explicit import ExplicitBot
        class _Wrap:
            pass
        b = _Wrap()
        b.cli = cli
        b.role = role
        b.codec = self._codec()
        b.log = self.log
        b.cred = {"account": self.uid, "token": self.code}
        b.close = lambda: b.cli.close()
        # 把 OfflineLogin 自身挂上，方便调用方读 assets / get_assets
        b.ol = self
        from spending import BudgetGate
        cli._requires_budget = True
        cli._budget_gate = BudgetGate(self.account, self.ch.id, role, cli.now)
        b.assets = getattr(self, "assets", None)
        b.settle = []          # BM.Bot.fight 需要
        b.cfg = self.cfg
        # 复用 task_runner / battle_modes 需要的方法
        import battle_modes as BM
        for name in ("ask", "formation", "fight"):
            if hasattr(BM.Bot, name):
                setattr(b, name, BM.Bot.__dict__[name].__get__(b, _Wrap))
        # ★★ 修正（实测踩坑）：原来这里是
        #       b.ensure_conn = lambda *a, **k: False
        #   把 battle_modes 的重连**彻底废掉**了 —— 断线后
        #   `ask()` 里 `if self.ensure_conn(force=True)` 永远为假，
        #   于是任务继续用死连接，连挂好几个。
        #
        #   ⇒ 改成**真能重连**的实现：重新走一遍登录（fetch_roles 会建新
        #     连接并刷新 `_pending_cli`），再把新 cli 换到当前 bot 上。
        def _ensure_conn(force=False):
            cli_now = getattr(b, "cli", None)
            sock = getattr(cli_now, "sock", None) if cli_now else None
            if not force and sock is not None:
                return False                 # 连接还在，不用重连
            self.log("[重连] battle_modes 检测到断线，重登…")
            try:
                if cli_now is not None:
                    cli_now.close()
            except Exception:
                pass
            try:
                roles = self.fetch_roles(role.get("srv_id") or "ns_471")
                if not roles:
                    self.log("[重连] 重登失败（无角色）")
                    return False
                pick = next((x for x in roles
                             if x.get("rid") == role.get("rid")
                             and x.get("srv_id") == role.get("srv_id")), None)
                if pick is None:
                    self.log("[重连] 原角色不在返回列表中；未进入其它角色")
                    return False
                nb = self.connect(pick)
                if not nb or not getattr(nb, "cli", None):
                    self.log("[重连] connect 失败")
                    return False
                b.cli = nb.cli               # ★ 原地替换
                b.role = getattr(nb, "role", role)
                if getattr(nb, "assets", None):
                    b.assets = nb.assets
                # 清掉断线记录
                try:
                    import task_feature as _TF
                    del _TF._TRANSPORT_ERRORS[:]
                    del _TF._ENCODE_ERRORS[:]
                except Exception:
                    pass
                self.log("[重连] 成功")
                return True
            except Exception as e:
                self.log(f"[重连] 异常 {type(e).__name__}: {e}")
                return False

        b.ensure_conn = _ensure_conn
        return b

    # ---------- 工具 ----------
    def _codec(self):
        if not hasattr(self, "_c"):
            self._c = Codec(json.load(open(os.path.join(HERE, "protos.json"),
                                           encoding="utf-8")))
        return self._c

    def _gw(self, srv_id):
        row = self.servers.get(srv_id)
        if not isinstance(row, dict) or not row.get("ip") or not row.get("port"):
            raise ValueError("指定区服没有已确认网关，未使用硬编码或历史地址")
        return row["ip"], row["port"]


if __name__ == "__main__":
    acc = sys.argv[1] if len(sys.argv) > 1 else "demo_user"
    pw = sys.argv[2] if len(sys.argv) > 2 else "demo_user"
    ol = OfflineLogin(acc, pw)
    roles = ol.fetch_roles()
    if roles:
        top = max(roles, key=lambda r: r.get("lev") or 0)
        print(f"\n★ 登录成功，{len(roles)} 个角色，最高 {top['name']} lev={top['lev']}")
        b = ol.connect(top)
        print(f"  进服: {'✅' if b else '❌'}")
        if b:
            b.close()
