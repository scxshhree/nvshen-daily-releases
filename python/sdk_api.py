"""历史 SDK 适配器。社区版仅用于离线开发。"""
import base64
import hashlib
import json

SDK_CONFIGURED = False
import random
import ssl
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

from Crypto.Cipher import AES
from Crypto.Util.Padding import pad, unpad

AES_KEY = b"demo-key-offline"

GAME_ID = "160031"          # 默认 app_id（CONFIG.xml 的 user_info 实测）
GAME_VER = "3.0.0"
API_HOST = "https://tcgap.nszsapi.top"
API_HOST_BAK = "https://tcgap.kdxwz.top"

# ★ 渠道覆盖：渠道表里的 sdk_host / sdk_app_id 优先。
#   实测各渠道的 app_id 都是 160031、域名都是 tcgap.nszsapi.top，
#   但保留覆盖能力以防某渠道不同。
_CH = None


def use_channel(ch):
    """绑定一个渠道（channels.Channel 或渠道 id）。返回实际用的渠道。"""
    global _CH
    try:
        import channels as _C
        _CH = _C.get_channel(ch) if not hasattr(ch, "sdk_host") else ch
    except Exception:
        _CH = None
    return _CH


def _host():
    return getattr(_CH, "sdk_host", None) or API_HOST


def _app_id():
    return getattr(_CH, "sdk_app_id", None) or GAME_ID

CTX = ssl.create_default_context()
CTX.check_hostname = False
CTX.verify_mode = ssl.CERT_NONE
UA = "okhttp/3.8.0"


# ---------------------------------------------------------------- 算法
def encode(plain: str) -> str:
    """GameExt.encode：AES-128-ECB + PKCS7，返回 base64。"""
    ct = AES.new(AES_KEY, AES.MODE_ECB).encrypt(pad(plain.encode(), 16))
    return base64.b64encode(ct).decode()


def decode(b64: str) -> str:
    """GameExt.decode：base64 → AES-128-ECB 解密 → 去 PKCS7。"""
    ct = base64.b64decode(b64)
    return unpad(AES.new(AES_KEY, AES.MODE_ECB).decrypt(ct), 16).decode()


def get_hash_value(s: str) -> str:
    """GameExt.getHashValue：SHA1 十六进制。"""
    return hashlib.sha1(s.encode()).hexdigest()


def make_t(ms: int = None) -> str:
    """`t` = 当前毫秒时间戳的分段重排（从 hook 数据反推并验证）。

    13 位 ms 拆成 1|7914|81030|333，t 取后三段倒序：333 + 81030 + 7914。
    服务端按同样的规则还原 ms，所以 t 自带时效性 —— 这也是 403 的真正原因。
    """
    m = str(int(time.time() * 1000) if ms is None else ms)
    if len(m) < 13:
        m = m.rjust(13, "0")
    return m[10:13] + m[5:10] + m[1:5]


def make_r() -> str:
    """`r` = 5 位随机数，**范围 [10000, 20000)**。

    实证依据：抓包里 28 条客户端 URL 的 r 全部落在 [10781, 19769]，
    从未超过 20000。若真是 random(10000,100000)，28 个样本全 <20000 的概率约 10^-27。
    对应客户端 Lua 里的 `math.random(10000, 20000)`。
    """
    return str(random.randint(10000, 19999))


def signed_url(path: str, host: str = API_HOST) -> str:
    """拼出 ?r=&t=&s= 的完整 URL。s = sha1(r + t)。"""
    r = make_r()
    t = make_t()
    return f"{host}{path}?r={r}&t={t}&s={get_hash_value(r + t)}"


# 服务端限流：响应里出现「操作頻繁，10秒後再試」（err_code 500）。
# 不做无条件等待（会拖慢正常流程），命中限流时按提示等待后重试一次。
RATE_LIMIT_MARK = "操作頻繁"
RATE_LIMIT_WAIT = 10.5


def _is_rate_limited(raw: str) -> bool:
    return RATE_LIMIT_MARK in (raw or "")


# ---------------------------------------------------------------- HTTP
def _request(path, body_obj=None, form=None, fp="", host=API_HOST, tmo=25, retry=True):
    if not SDK_CONFIGURED:
        raise RuntimeError("社区源码版未配置渠道 SDK")
    url = signed_url(path, host)
    headers = {
        "User-Agent": UA,
        "pf": "0",
        "Game-App-Ver": GAME_VER,
        "Game-App-Name": "NSZS",
        "fp": fp or "",
        "ckid": "0",
        "Keep-Alive": "300",
        "Connection": "Keep-Alive",
        "Cache-Control": "no-cache",
    }
    if form is not None:
        headers["Content-Type"] = "application/x-www-form-urlencoded"
        data = urllib.parse.urlencode(form).encode()
    elif body_obj is not None:
        headers["Content-Type"] = "application/json; charset=utf-8"
        data = json.dumps(body_obj).encode()
    else:
        data = None
    req = urllib.request.Request(url, data=data, headers=headers,
                                 method="POST" if data else "GET")
    try:
        resp = urllib.request.urlopen(req, timeout=tmo, context=CTX)
        raw = resp.read().decode("utf-8", "replace")
        return resp.status, raw
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", "replace")
    except Exception as e:
        return -1, f"{type(e).__name__}: {e}"


def _post_encrypted(path, plain, fp="", host=API_HOST, as_form=True):
    if not SDK_CONFIGURED:
        raise RuntimeError("社区源码版未配置渠道 SDK")
    """把明文 JSON 加密后发给 SDK 接口。"""
    blob = encode(plain)
    if as_form:
        st, raw = _request(path, form={"data": blob}, fp=fp, host=host)
    else:
        st, raw = _request(path, body_obj={"data": blob}, fp=fp, host=host)
    return st, raw


def _decrypt_envelope(raw):
    """解 {result, data} 信封。"""
    try:
        j = json.loads(raw)
    except Exception:
        return None, raw
    if not isinstance(j, dict):
        return None, raw
    if j.get("result") is not True:
        return None, j
    d = j.get("data")
    if not d:
        return None, j
    try:
        return decode(d), j
    except Exception as e:
        return None, f"decode fail: {e}"


# ---------------------------------------------------------------- 业务
def login_credentials_valid(value):
    if not isinstance(value, dict):
        return False
    user = value.get("user_id")
    valid_user = (type(user) is int and user > 0 or isinstance(user, str)
                  and user == user.strip() and user.lower() not in ("", "none", "null", "0"))
    return bool(valid_user and all(
        isinstance(value.get(key), str) and value[key] == value[key].strip()
        and 0 < len(value[key].encode("utf-8")) <= 65535
        and not any(character in value[key] for character in ("\0", "\r", "\n"))
        for key in ("code", "token")))


def _login_response_error(value, account, password):
    message = value.get("message") or value.get("msg") if isinstance(value, dict) else None
    if not isinstance(message, str) or not message.strip():
        return "渠道登录未返回完整有效的登录凭据，未连接游戏网关"
    for private in (account, password, *(value.get(key) for key in
                    ("user_id", "code", "token", "username"))):
        if isinstance(private, (str, int)) and not isinstance(private, bool) and str(private):
            message = message.replace(str(private), "[private]")
    return "渠道登录失败：" + " ".join(message.split())[:160]


def account_login(account, password, fp="", host=None, channel=None):
    """sdk_api"""
    # Snapshot the caller's channel before throttle can yield to another worker.
    selected = _CH
    if channel is not None:
        import channels
        selected = (channel if hasattr(channel, "sdk_host")
                    else channels.get_channel(channel))
    if host is None:
        host = getattr(selected, "sdk_host", None) or API_HOST
    app_id = getattr(selected, "sdk_app_id", None) or GAME_ID
    try:
        import throttle as _TH
        _TH.wait(account)
    except Exception:
        _TH = None

    plain = json.dumps({
        "password": password,
        "pf": "0",
        "app_ver": GAME_VER,
        "app_id": app_id,
        "username": account,
    }, separators=(",", ":"), ensure_ascii=False)
    st, raw = _post_encrypted("/api/user/login", plain, fp=fp, host=host, as_form=True)
    if st != 200:
        res = {"ok": False, "http": st, "raw": raw}
        if _TH:
            try:
                _TH.report(account, False)
            except Exception:
                pass
        return res
    dec, env = _decrypt_envelope(raw)
    if dec is None:
        res = {"ok": False, "http": st,
               "raw": env if isinstance(env, str) else json.dumps(env, ensure_ascii=False)}
        if _TH:
            try:
                _TH.report(account, False)
            except Exception:
                pass
        return res
    try:
        info = json.loads(dec)
    except Exception:
        res = {"ok": False, "http": st, "raw": dec}
        if _TH:
            try:
                _TH.report(account, False)
            except Exception:
                pass
        return res
    valid = login_credentials_valid(info)
    if _TH:
        try:
            _TH.report(account, valid)
        except Exception:
            pass
    if not valid:
        error = _login_response_error(info, account, password)
        return {"ok": False, "http": st, "error": error, "raw": error,
                "responseType": type(info).__name__}
    info["ok"] = True
    info["http"] = st
    info["raw_plain"] = dec
    info["aes_key"] = AES_KEY.decode()
    return info


def user_info(token, app_id=GAME_ID, fp="", host=API_HOST):
    """用 token（32 hex）查资料。"""
    plain = json.dumps({"app_id": app_id, "token": token},
                       separators=(",", ":"), ensure_ascii=False)
    st, raw = _post_encrypted("/api/user/info", plain, fp=fp, host=host, as_form=False)
    dec, env = _decrypt_envelope(raw)
    return {"http": st, "plain": dec, "env": env}


def get_code(token, app_id=GAME_ID, fp="", host=API_HOST):
    """用 token 再换一个 code（客户端在登出流程里会调）。"""
    plain = json.dumps({"pf": "0", "app_ver": GAME_VER, "app_id": app_id, "token": token},
                       separators=(",", ":"), ensure_ascii=False)
    st, raw = _post_encrypted("/api/user/get_code", plain, fp=fp, host=host, as_form=True)
    dec, env = _decrypt_envelope(raw)
    return {"http": st, "plain": dec, "env": env}


def red_dots(token, app_id=GAME_ID, fp="", host=API_HOST):
    """客户端在 login 之后立刻调用它（携带新 token）—— 这是登录链的一环。"""
    plain = json.dumps({"app_id": app_id, "token": token},
                       separators=(",", ":"), ensure_ascii=False)
    st, raw = _post_encrypted("/api/tab/red_dots", plain, fp=fp, host=host, as_form=False)
    dec, env = _decrypt_envelope(raw)
    return {"http": st, "plain": dec, "env": env}


def logout(token, fp="", host=API_HOST):
    plain = json.dumps({"pf": "0", "app_ver": GAME_VER, "token": token},
                       separators=(",", ":"), ensure_ascii=False)
    st, raw = _post_encrypted("/api/user/logout", plain, fp=fp, host=host, as_form=True)
    dec, env = _decrypt_envelope(raw)
    return {"http": st, "plain": dec, "env": env}


def full_login(account, password, fp="", host=API_HOST, do_red_dots=True):
    """完整复刻客户端的登录序列，返回可直接喂给游戏网关的凭据。

    客户端序列（实测抓包）：
        [可选] logout(旧token)     -> {"result":false,"message":"未登錄"}
        [可选] get_code(旧token)   -> 同上
        [可选] red_dots(旧token)   -> 同上
        login(username, password)  -> token(32hex) + code(21位)
        red_dots(新token)          -> 红点数据
        → 连游戏网关，1110 里 account=user_id, token=code
    """
    res = account_login(account, password, fp=fp, host=host)
    if not res.get("ok"):
        return res
    out = dict(res)
    if do_red_dots and res.get("token"):
        try:
            rd = red_dots(res["token"], app_id=res.get("app_id", GAME_ID), fp=fp, host=host)
            out["red_dots"] = {"http": rd.get("http"), "plain": rd.get("plain")}
        except Exception as e:
            out["red_dots"] = {"error": str(e)}
    # 网关侧需要的两个字段
    out["gateway_account"] = str(res.get("user_id"))
    out["gateway_token"] = res.get("code")
    return out


