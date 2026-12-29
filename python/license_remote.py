#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""license_remote"""
import hashlib
import hmac
import json
import os
import sys
import time
import urllib.parse
import urllib.request

sys.stdout.reconfigure(encoding="utf-8")

try:
    from paths import APP_DIR as HERE
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

CFG = os.path.join(HERE, "license.json")          # 本地基础配置
CACHE = os.path.join(HERE, "license_remote_cache.json")
STATE = os.path.join(HERE, "license_remote_state.json")

# ★ 远程地址（用户在 GUI / 命令行里填）
#   支持多源：第一个失败自动试下一个
# ★★★ 默认地址：腾讯文档（用户提供，2026-10-18）
#   格式：https://docs.qq.com/doc/<docid>
#   ★ 注意：腾讯文档返回 HTML，正文在 `/dop-api/opendoc` 接口里
#     ⇒ 见 `_fetch_qq_doc()` 专门处理
DEFAULT_URLS = []

# ★ 拉取节流（秒）—— 防止频繁刷
TTL = 300

# ★ HMAC 密钥（若有签名验证需求；留空 = 不校验签名）
#   生成签名：python license_remote.py --sign 文件.json
SECRET = ""

TIMEOUT = 8
_RELEASE_POLICY = None
_RELEASE_TRIED_AT = 0


def managed_release():
    return bool(getattr(sys, "frozen", False))


def _valid_policy(value):
    return (isinstance(value, dict) and type(value.get("enabled")) is bool
            and isinstance(value.get("allow"), list) and isinstance(value.get("deny"), list)
            and all(value.get(key, "fake") in ("pass", "reject", "fake")
                    for key in ("unknown_policy", "deny_policy")))


def _read_json(path):
    try:
        return json.load(open(path, encoding="utf-8"))
    except Exception:
        return None


def _write_json(path, obj):
    try:
        json.dump(obj, open(path, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
        return True
    except Exception:
        return False


def _state():
    return _read_json(STATE) or {}


def _save_state(st):
    _write_json(STATE, st)


def urls():
    """★ 取远程地址列表（配置里 > 内置）。"""
    if managed_release():
        return list(DEFAULT_URLS)
    cfg = _read_json(CFG) or {}
    u = cfg.get("remote_urls")
    if isinstance(u, str) and u.strip():
        return [u.strip()]
    if isinstance(u, list) and u:
        return [str(x).strip() for x in u if str(x).strip()]
    return list(DEFAULT_URLS)


def set_url(url):
    """★ 设置远程地址（写进 license.json）。"""
    if managed_release():
        raise PermissionError("发行版不提供授权管理")
    cfg = _read_json(CFG) or {}
    cfg["remote_urls"] = [url] if isinstance(url, str) else list(url or [])
    _write_json(CFG, cfg)
    _save_state({})       # 清节流，立刻生效
    return True


def _verify_sig(obj):
    """★ 校验签名（SECRET 为空则跳过）。"""
    if not SECRET:
        return True, "未启用签名"
    sig = str(obj.get("sig") or "")
    if not sig:
        return False, "无 sig 字段"
    body = {k: v for k, v in obj.items() if k != "sig"}
    raw = json.dumps(body, ensure_ascii=False, sort_keys=True,
                     separators=(",", ":"))
    want = hmac.new(SECRET.encode(), raw.encode(),
                    hashlib.sha256).hexdigest()
    return hmac.compare_digest(sig, want), "签名校验"



# ---------------- HTML / 云文档提取 ----------------
_HTML_ENT = {
    "&quot;": '"', "&apos;": "'", "&#39;": "'", "&amp;": "&",
    "&lt;": "<", "&gt;": ">", "&nbsp;": " ",
    "&#x27;": "'", "&#x2F;": "/",
}


def _clean_html(s):
    """★ 把 HTML 清成纯文本（保留 JSON 结构）。"""
    import re as _re
    for k, v in _HTML_ENT.items():
        s = s.replace(k, v)
    # 数字实体
    s = _re.sub(r"&#(\d+);", lambda m: chr(int(m.group(1))), s)
    s = _re.sub(r"&#x([0-9a-fA-F]+);",
                lambda m: chr(int(m.group(1), 16)), s)
    # 去 script / style
    s = _re.sub(r"<script[^>]*>.*?</script>", " ", s,
                flags=_re.S | _re.I)
    s = _re.sub(r"<style[^>]*>.*?</style>", " ", s, flags=_re.S | _re.I)
    # 结构化换行
    s = _re.sub(r"<\s*br\s*/?\s*>", "\n", s, flags=_re.I)
    s = _re.sub(r"</\s*(p|div|pre|code|li|tr|h\d)\s*>", "\n", s,
                flags=_re.I)
    # 去标签
    s = _re.sub(r"<[^>]{0,400}>", "", s)
    return s


def _extract_json(txt):
    """★★ 从任意文本（含 HTML）抠出一个 JSON 对象。

    ① 原样 json.loads
    ② 清 HTML 后 json.loads
    ③ 从每个 { 起做括号配平，找第一个能解析的
    """
    import re as _re
    # ① 原样
    s = str(txt or "").strip().lstrip("\ufeff")
    try:
        o = json.loads(s)
        if isinstance(o, dict):
            return o
    except Exception:
        pass
    # ② 清 HTML
    c = _clean_html(s)
    try:
        o = json.loads(c.strip())
        if isinstance(o, dict):
            return o
    except Exception:
        pass
    # ③ 括号配平兜底
    for src in (c, s):
        for m in _re.finditer(r"\{", src):
            st = m.start()
            depth = 0
            in_str = False
            esc = False
            for i in range(st, min(len(src), st + 500000)):
                ch = src[i]
                if in_str:
                    if esc:
                        esc = False
                    elif ch == "\\":
                        esc = True
                    elif ch == '"':
                        in_str = False
                    continue
                if ch == '"':
                    in_str = True
                elif ch == "{":
                    depth += 1
                elif ch == "}":
                    depth -= 1
                    if depth == 0:
                        frag = src[st:i + 1]
                        try:
                            o = json.loads(frag)
                            if isinstance(o, dict):
                                return o
                        except Exception:
                            pass
                        break
    # ④ markdown 代码块 ```json ... ```
    m = _re.search(r"```(?:json)?\s*(\{.*?\})\s*```", s,
                   flags=_re.S | _re.I)
    if m:
        try:
            o = json.loads(m.group(1))
            if isinstance(o, dict):
                return o
        except Exception:
            pass
    return None


def _qq_docid(url):
    """★ 从腾讯文档链接里抠 docid。"""
    import re as _re
    m = _re.search(r"docs\.qq\.com/(?:doc|sheet|slide)/([A-Za-z0-9_-]+)",
                   url or "")
    return m.group(1) if m else ""


def _fetch_qq_doc(docid):
    """★★ 抓腾讯文档正文（走 `/dop-api/opendoc` 接口）。

    ## ★★★ 关键（2026-10-18 踩坑修正）
    腾讯文档有 **两层** 数据：
    ```
    bodyData.padHTML                              -> 常常是空字符串（不可靠）
    clientVars.collab_client_vars
      .initialAttributedText.text[]  -> **base64 编码的正文**  ★ 真正的正文在这
    ```
    `text[]` 里每项是 base64，解码后是 `{...}` JSON + 二进制富文本标记。
    例（用户的实际文档）：
    ```
    b64decode(text[0])[20:] = {
      "enabled": true,
      "allow": [],
      "deny": ["叶落翩然", "踏雪至山巅"],
      "unknown_policy": "fake",
      "deny_policy": "fake",
      "expire": "2099-01-01"
    }
    ```

    Returns: (json_obj_or_None, err)
    """
    import re as _re
    import base64

    url = ("https://docs.qq.com/dop-api/opendoc"
           "?u=&id=%s&normal=1&outformat=1&noEscape=1"
           "&commandsFormat=1&doc_chunk_version=3&preview_token="
           "&doc_chunk_flag=1&callback=cb&xsrf=" % docid)
    req = urllib.request.Request(url, headers={
        "User-Agent": ("Mozilla/5.0 (Windows NT 10.0; Win64; x64) "
                       "AppleWebKit/537.36 (KHTML, like Gecko) "
                       "Chrome/120.0 Safari/537.36"),
        "Accept": "*/*",
        "Referer": "https://docs.qq.com/doc/" + docid,
    })
    with urllib.request.urlopen(req, timeout=TIMEOUT) as resp:
        raw = resp.read()
    txt = raw.decode("utf-8", errors="replace")
    # 剥回调包装 clientVarsCallback({...})
    mm = _re.match(r"^\s*\w+\((.*)\)\s*;?\s*$", txt, _re.S)
    body = mm.group(1) if mm else txt
    try:
        obj = json.loads(body)
    except Exception as e:
        return None, "opendoc 返回不是 JSON（%s）" % str(e)[:40]

    cv = obj.get("clientVars") or {}
    bd = obj.get("bodyData") or {}
    title = str(cv.get("title") or bd.get("initialTitle") or "")

    # ---- ① padHTML（有就用）----
    html = str(bd.get("padHTML") or "")
    cand = _extract_json(html) if html.strip() else None
    if cand:
        return cand, ""

    # ---- ② ★ initialAttributedText.text[] → base64 解码 ----
    ccv = cv.get("collab_client_vars") or {}
    iat = ccv.get("initialAttributedText") or {}
    texts = iat.get("text") or []
    for b64 in texts:
        if not isinstance(b64, str) or len(b64) < 8:
            continue
        try:
            raw2 = base64.b64decode(b64)
        except Exception:
            continue
        s = raw2.decode("utf-8", errors="replace")
        c2 = _extract_json(s)
        if c2:
            return c2, ""

    # ---- ③ 兜底：整个 JSON 里搜（有些版本直接内联）----
    whole = json.dumps(obj, ensure_ascii=False)
    c3 = _extract_json(whole)
    if c3 and ("allow" in c3 or "deny" in c3 or "enabled" in c3):
        return c3, ""

    return None, "腾讯文档里没找到 JSON（标题：%s，text 段数 %d）" % (
        title, len(texts))


def _fetch_one(url, log=None):
    """★ 拉一个 URL，返回 (ok, obj, err)。"""
    log = log or (lambda s: None)
    try:
        # ★★★ 腾讯文档分支（用户提供：docs.qq.com/doc/xxx）
        #   腾讯文档网页是 SPA 外壳，正文在 /dop-api/opendoc 接口
        _qid = _qq_docid(url)
        if _qid:
            # ★ _fetch_qq_doc 现在直接返回 (json_obj, err)
            _obj, _e = _fetch_qq_doc(_qid)
            if _obj is None:
                if "为空" in str(_e) or "没找到" in str(_e):
                    return True, {"_empty": True, "_note": _e}, ""
                return False, None, _e
            _ok2, _why2 = _verify_sig(_obj)
            if not _ok2:
                return False, None, "签名失败（%s）" % _why2
            return True, _obj, ""
        # ★ 支持 file:// 和本地路径（便于离线/内网/自建共享盘）
        if url.startswith("file://") or (
                len(url) > 2 and url[1] == ":" and "://" not in url):
            if url.startswith("file://"):
                path = url[7:]
                # ★ file:///G:/xxx -> G:/xxx（去掉多余的前导斜杠）
                while path.startswith("/") and len(path) > 2 \
                        and path[2] == ":":
                    path = path[1:]
                path = urllib.parse.unquote(path)
            else:
                path = url
            raw = open(path, "rb").read()
        else:
            # ★ 加时间戳破缓存（笔记站 CDN 可能缓存）
            sep = "&" if "?" in url else "?"
            full = f"{url}{sep}_t={int(time.time())}"
            # ★ 云文档对 UA / Accept 敏感 ⇒ 伪装成浏览器
            req = urllib.request.Request(full, headers={
                "User-Agent": ("Mozilla/5.0 (Windows NT 10.0; Win64; "
                               "x64) AppleWebKit/537.36 (KHTML, like "
                               "Gecko) Chrome/120.0 Safari/537.36"),
                "Accept": ("text/html,application/json,"
                           "application/xhtml+xml,*/*;q=0.8"),
                "Accept-Language": "zh-CN,zh;q=0.9,en;q=0.8",
                "Cache-Control": "no-cache",
            })
            with urllib.request.urlopen(req, timeout=TIMEOUT) as resp:
                raw = resp.read()
        # 编码：优先 utf-8，退化 gbk
        try:
            txt = raw.decode("utf-8")
        except Exception:
            txt = raw.decode("gbk", errors="replace")
        # ★★★ 云文档适配（用户要求：直接贴 XX 云文档链接）
        #   腾讯文档 / 飞书 / 语雀 / Notion / 石墨 / 金山等返回的是 **HTML**，
        #   JSON 被包在 <pre>/<code>/<p> 里，或被 HTML 实体转义。
        #   ⇒ 这里做三层提取：
        #     ① 原样试 JSON
        #     ② 转义/标签清理后再试
        #     ③ 从大括号里抠（兜底）
        obj = None
        cand = _extract_json(txt)
        if cand is not None:
            obj = cand
        if obj is None:
            raise ValueError("响应里找不到合法 JSON")
        if not isinstance(obj, dict):
            return False, None, "不是 JSON 对象"
        ok, why = _verify_sig(obj)
        if not ok:
            return False, None, f"签名失败（{why}）"
        return True, obj, ""
    except Exception as e:
        return False, None, f"{type(e).__name__}: {str(e)[:60]}"


def fetch(log=None, force=False):
    """★★ 拉取远程配置（带节流/降级）。

    Returns:
        `(cfg, source)` —— source ∈ {"remote", "cache", "default"}
    """
    log = log or (lambda s: None)
    if managed_release():
        global _RELEASE_POLICY, _RELEASE_TRIED_AT
        if not force and _RELEASE_TRIED_AT and time.monotonic() - _RELEASE_TRIED_AT < TTL:
            return (dict(_RELEASE_POLICY), "memory") if _RELEASE_POLICY is not None else ({}, "unavailable")
        _RELEASE_TRIED_AT = time.monotonic()
        for url in DEFAULT_URLS:
            ok, policy, _ = _fetch_one(url, lambda _: None)
            if ok and _valid_policy(policy):
                _RELEASE_POLICY = policy
                log("[授权] 状态已更新")
                return dict(policy), "remote"
        if _RELEASE_POLICY is not None:
            return dict(_RELEASE_POLICY), "memory"
        log("[授权] 暂未获取授权状态")
        return {}, "unavailable"
    st = _state()
    now = time.time()
    # ① 节流
    if not force and (now - float(st.get("last_try") or 0)) < TTL:
        c = cached()
        if c:
            return c, "cache"
    st["last_try"] = now
    _save_state(st)

    us = urls()
    if not us:
        c = cached()
        return (c, "cache") if c else ({}, "default")
    for u in us:
        ok, obj, err = _fetch_one(u, log)
        if ok:
            obj["_fetched_at"] = time.strftime("%Y-%m-%d %H:%M:%S")
            obj["_source_url"] = u
            _write_json(CACHE, obj)
            st["last_ok"] = now
            st["last_err"] = ""
            st["ok_url"] = u
            _save_state(st)
            log(f"[授权] 远程配置已更新（{len(obj.get('allow') or [])} 白 / "
                f"{len(obj.get('deny') or [])} 黑）")
            return obj, "remote"
        log(f"[授权] 远程拉取失败 {u[:40]}… {err}")
        st["last_err"] = err
    _save_state(st)
    # ② 降级到缓存
    c = cached()
    if c:
        log("[授权] 用上次缓存")
        return c, "cache"
    log("[授权] 无缓存，用内置默认")
    return {}, "default"


def cached():
    """★ 只读缓存（不联网）。"""
    if managed_release():
        return dict(_RELEASE_POLICY) if _RELEASE_POLICY is not None else None
    return _read_json(CACHE) or None


def clear():
    for p in (CACHE, STATE):
        try:
            os.remove(p)
        except Exception:
            pass


def sign_file(path, secret=None):
    """★ 给一个 json 文件生成签名（写回该文件）。"""
    sec = secret or SECRET
    if not sec:
        print("  ⚠️ 未配置 SECRET，无法签名")
        return False
    obj = _read_json(path)
    if not obj:
        print("  ❌ 读不到", path)
        return False
    body = {k: v for k, v in obj.items() if k != "sig"}
    raw = json.dumps(body, ensure_ascii=False, sort_keys=True,
                     separators=(",", ":"))
    obj["sig"] = hmac.new(sec.encode(), raw.encode(),
                          hashlib.sha256).hexdigest()
    _write_json(path, obj)
    print("  ✅ 已签名:", obj["sig"][:32], "…")
    return True


def status():
    st = _state()
    c = cached()
    print("=" * 74)
    print("★ 远程配置状态")
    print("=" * 74)
    us = urls()
    print(f"  远程地址  : {us or '（未设置）'}")
    print(f"  节流      : {TTL}s")
    print(f"  签名校验  : {'开' if SECRET else '关'}")
    print()
    if c:
        print(f"  缓存      : ✅ 有（拉取于 {c.get('_fetched_at')}）")
        print(f"    白名单  : {len(c.get('allow') or [])} 条")
        print(f"    黑名单  : {len(c.get('deny') or [])} 条")
        print(f"    来源    : {str(c.get('_source_url') or '')[:60]}")
    else:
        print("  缓存      : ❌ 无")
    print()
    print(f"  上次成功  : {time.strftime('%Y-%m-%d %H:%M:%S', time.localtime(st.get('last_ok') or 0)) if st.get('last_ok') else '—'}")
    if st.get("last_err"):
        print(f"  上次错误  : {st.get('last_err')}")


def main():
    if "--url" in sys.argv:
        i = sys.argv.index("--url")
        if i + 1 < len(sys.argv):
            set_url(sys.argv[i + 1])
            print("  ✅ 已设置:", sys.argv[i + 1])
            return
    if "--cache" in sys.argv:
        c = cached()
        print(json.dumps(c, ensure_ascii=False, indent=1) if c else "  无缓存")
        return
    if "--clear" in sys.argv:
        clear()
        print("  ✅ 已清缓存")
        return
    if "--sign" in sys.argv:
        i = sys.argv.index("--sign")
        if i + 1 < len(sys.argv):
            sign_file(sys.argv[i + 1])
            return
    if "--status" in sys.argv or len(sys.argv) == 1:
        status()
        if len(sys.argv) == 1:
            print()
            print("  拉取一次…")
            cfg, src = fetch(force=True, log=print)
            print(f"  ⇒ 来源 {src}：白名单 {len(cfg.get('allow') or [])} / "
                  f"黑名单 {len(cfg.get('deny') or [])}")
        return
    print("用法:")
    print("  python license_remote.py                     # 状态 + 拉取")
    print("  python license_remote.py --url https://x.json # 设置地址")
    print("  python license_remote.py --cache             # 看缓存")
    print("  python license_remote.py --clear             # 清缓存")
    print("  python license_remote.py --sign a.json       # 签名")


if __name__ == "__main__":
    main()
