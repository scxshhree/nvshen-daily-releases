#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""h365_sdk"""
import json

SDK_CONFIGURED = False
import sys
import urllib.error
import urllib.parse
import urllib.request

try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

# ★ 域名池（模拟器 H365DomainSettings.xml 实测，按可用性排序）
API_DOMAINS = [
    "https://api.zuczxt.cn",
    "https://api.bjoewz.cn",
    "https://api.iqie.top",
    "https://api.h365.games",
]
MERCHANT_ID = "BOYU"      # ★ GameSdkActivity.java:23
SERVICE_ID = "GDZ"        # ★ 绝区女神
API_VER = "/api/v1"       # ★ PlatformDomain.java:525

# ★ 所有 h365 系渠道（共用同一套 SDK）
H365_CHANNELS = ("h365",)


def is_h365(ch):
    """★ 判断是否是 h365 系渠道（渠道对象或字符串）。"""
    cid = getattr(ch, "id", ch)
    return str(cid).lower() in H365_CHANNELS


def _req(url, method="GET", body=None, token=None, timeout=15):
    if not SDK_CONFIGURED:
        raise RuntimeError("社区源码版未配置渠道 SDK")
    data = json.dumps(body).encode("utf-8") if body is not None else None
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Content-Type", "application/json; charset=utf-8")
    req.add_header("User-Agent", "okhttp/4.9.0")
    if token:
        req.add_header("Authorization", "Bearer " + token)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, r.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", "replace")
    except Exception as e:
        return None, f"{type(e).__name__}: {str(e)[:120]}"


def login(email, password, domains=None, timeout=15):
    """h365_sdk"""
    out = {"ok": False, "token": None, "user_sn": None, "email": email,
           "domain": None, "raw": None, "msg": ""}
    for dom in (domains or API_DOMAINS):
        st, txt = _req(dom + API_VER + "/user/login", "POST", {
            "userEmail": email, "password": password,
            "merchantId": MERCHANT_ID, "serviceId": SERVICE_ID,
        }, timeout=timeout)
        if st is None:
            out["msg"] = f"{dom}: 不可达（{txt[:60]}）"
            continue
        try:
            j = json.loads(txt)
        except Exception:
            out["msg"] = f"{dom}: [{st}] {txt[:100]}"
            continue
        if st in (200, 201) and j.get("data"):
            out["ok"] = True
            out["domain"] = dom
            out["token"] = j["data"]
            out["raw"] = j
            out["msg"] = j.get("message") or "登入成功"
            # ★ 顺便拿 userSn（进游戏要用）
            st2, t2 = _req(dom + API_VER + "/user", "GET",
                           token=out["token"], timeout=timeout)
            if st2 == 200:
                try:
                    d2 = json.loads(t2).get("data") or {}
                    out["user_sn"] = d2.get("userSn")
                    out["user"] = d2
                except Exception:
                    pass
            return out
        out["msg"] = f"{dom}: [{st}] {txt[:120]}"
    return out


def authenticate(token, domains=None, timeout=15):
    """★★★ `validate`（`POST /api/v1/user/authentication`）→ 拿 `uuid`（= openid）。

    ## 权威依据（`GameSdkActivity.java:51-71` 原文）
    ```java
    public void onGetPlayerInfo(final String str) {
        sdk.validate(str, new HttpCallback() {
            public void onCallback(HttpResult httpResult) {
                JSONObject jSONObject = new JSONObject(
                    new JSONObject(httpResult.data).getString("data"));
                str2 = jSONObject.getString("uuid");    // ★ uuid = openid
                GameSdkActivity.mopenid = str2;
                GameHelper.callLuaFunction("sdkBackLogin", 1,
                    str2 + "#name#" + str + "##");      // ★ 传给 Lua：uuid + token
            }
        });
    }
    ```
    `AuthenticationResponse.parse`：`code == 0` ⇒ SUCCESS
    （-1 merchantId 错 / -2 serviceId 错 / -3 uuid 错 / -4 session 错）

    Returns:
        `{"ok": bool, "uuid": str, "token": str, "raw": dict, "msg": str}`
    """
    out = {"ok": False, "uuid": None, "token": token, "raw": None, "msg": ""}
    for dom in (domains or API_DOMAINS):
        st, txt = _req(dom + API_VER + "/user/authentication", "POST", {
            "merchantId": MERCHANT_ID, "serviceId": SERVICE_ID,
        }, token=token, timeout=timeout)
        if st is None:
            out["msg"] = f"{dom}: 不可达"
            continue
        try:
            j = json.loads(txt)
        except Exception:
            out["msg"] = f"{dom}: [{st}] {txt[:100]}"
            continue
        if st in (200, 201) and j.get("code") == 0:
            out["ok"] = True
            out["msg"] = j.get("message") or "驗證成功"
            # ★ data 是**再一层 JSON 字符串**（GameSdkActivity 里 new JSONObject(data)）
            data = j.get("data")
            if isinstance(data, str):
                try:
                    data = json.loads(data)
                except Exception:
                    pass
            out["raw"] = j
            if isinstance(data, dict):
                out["uuid"] = data.get("uuid")
                out["user"] = data
            return out
        out["msg"] = f"{dom}: [{st}] {txt[:140]}"
    return out


def get_user_info(token, domains=None, timeout=15):
    """★★★ `GET /api/v1/user/get-user-info?merchantId=&serviceId=` → 拿 **`uuid`**（openid）。

    ## 权威依据（`AuthProvider.validate` 原文）
    ```java
    public void validate(String str, String str2, HttpCallback cb) {
        JSONObject jSONObject = ...;
        String string = jSONObject.getString("uuid");     // ★ uuid
        ...
        PlatformAPI.getUserInfo(str, str2, jSONObject, httpCallback2);
    }
    // PlatformAPI.getUserInfo:
    ApiUtility.send(str, "user/get-user-info", hashMap, str2, null, GET, cb);
    ```
    ⇒ **`merchantId`/`serviceId` 走 query，token 走 `Authorization: Bearer`**

    ## ★ 实测（两个新号，uuid 与模拟器 H365SDK 里存的 USERID 完全一致）
    ```
    demo@example.invalid     -> userSn=27434358 uuid=ca25034c-51f0-440c-92f2-be2bee9a005a
    ```

    Returns:
        `{"ok": bool, "uuid": str, "user_sn": str, "data": dict, "msg": str}`
    """
    out = {"ok": False, "uuid": None, "user_sn": None, "data": None,
           "msg": ""}
    q = urllib.parse.urlencode({"merchantId": MERCHANT_ID,
                                "serviceId": SERVICE_ID})
    for dom in (domains or API_DOMAINS):
        st, txt = _req(f"{dom}{API_VER}/user/get-user-info?{q}", "GET",
                       token=token, timeout=timeout)
        if st is None:
            out["msg"] = f"{dom}: 不可达"
            continue
        try:
            j = json.loads(txt)
        except Exception:
            out["msg"] = f"{dom}: [{st}] {txt[:100]}"
            continue
        if st == 200 and j.get("code") == 0 and j.get("data"):
            d = j["data"]
            out["ok"] = True
            out["data"] = d
            out["uuid"] = d.get("uuid")
            out["user_sn"] = d.get("userSn")
            out["msg"] = "ok"
            return out
        out["msg"] = f"{dom}: [{st}] {txt[:140]}"
    return out


def login_full(email, password, domains=None, timeout=15):
    """★★★★★ 完整链路：`user/login` → `user/get-user-info`（拿 uuid）。

    ## 对应客户端（`GameSdkActivity.java:37-71` 原文）
    ```java
    sdk.login(cb)              → token          (POST user/login)
    sdk.validate(token, cb)    → uuid           (GET user/get-user-info)
    GameHelper.callLuaFunction("sdkBackLogin", 1,
        uuid + "#name#" + token + "##");        // ★ 传给 Lua：uuid + token
    ```

    Returns:
        `{"ok":, "token":, "uuid":, "user_sn":, "domain":, "user":, ...}`
        **`uuid` 就是游戏侧要的 openid**（`sdkBackLogin` 第一个参数）
    """
    r = login(email, password, domains=domains, timeout=timeout)
    if not r.get("ok"):
        return r
    u = get_user_info(r["token"], domains=domains, timeout=timeout)
    r["info_ok"] = u.get("ok")
    r["uuid"] = u.get("uuid")
    r["user_sn"] = u.get("user_sn") or r.get("user_sn")
    r["info_msg"] = u.get("msg")
    r["user"] = u.get("data") or r.get("user")
    return r


