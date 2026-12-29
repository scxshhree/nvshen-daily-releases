#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""license_guard"""
import json
import os
import sys
import time

sys.stdout.reconfigure(encoding="utf-8")

try:
    from paths import APP_DIR as HERE
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

CFG = os.path.join(HERE, "license.json")

# ★ 默认配置（首次运行自动生成）
DEFAULT = {
    "_说明": "授权门禁 —— 防止工具被白嫖/敌对使用。改完重启或点「重新加载」生效",
    "_模式": {
        "pass": "正常跑",
        "reject": "直接拒绝（任务失败）",
        "fake": "★ 假完成（假装成功，实际不发真实协议）",
    },
    # 总开关
    "enabled": True,
    # ★ 只允许这些角色真跑（空 = 不限制，全部放行）
    "allow": [],
    # ★ 这些角色一律拒绝/喂假（优先级最高）
    "deny": [],
    # ★ 不在 allow 名单里的怎么处理
    "unknown_policy": "fake",
    # ★ 名单里命中的处理
    "deny_policy": "fake",
    # 是否把命中记录写进日志文件（用于抓内鬼）
    "log_hits": True,
}

HITS = os.path.join(HERE, "license_hits.jsonl")

_CACHE = {"cfg": None, "mtime": 0}


class LicenseDenied(Exception):
    """授权被拒（任务会立即失败，并把原因写进日志）。"""


def _merge_remote(cfg):
    """★★ 合并远程配置（用户要求：改文档就生效，不用重发版）。

    优先级：远程 > 本地 license.json > 内置默认。
    远程拉取失败 → 用上次缓存（**绝不能断网=全放行**）。
    """
    try:
        import license_remote as LR
        if not LR.urls() and not LR.cached():
            return cfg, "local"
        rem, src = LR.fetch(log=None)
        if rem:
            for k in ("enabled", "allow", "deny", "unknown_policy",
                      "deny_policy", "log_hits", "expire"):
                if k in rem:
                    cfg[k] = rem[k]
            cfg["_remote_src"] = src
            cfg["_remote_at"] = rem.get("_fetched_at") or ""
            return cfg, src
    except Exception:
        pass
    return cfg, "local"


def _expired(cfg):
    """★ 检查 expire（到期后全部按 deny_policy 处理）。"""
    ex = str(cfg.get("expire") or "").strip()
    if not ex:
        return False
    for fmt in ("%Y-%m-%d", "%Y-%m-%d %H:%M", "%Y/%m/%d"):
        try:
            t = time.mktime(time.strptime(ex[:len("2026-01-01")]
                                          if fmt == "%Y-%m-%d" else ex, fmt))
            return time.time() > t + 86400
        except Exception:
            continue
    return False


def load(force=False):
    """★ 载入配置（远程优先 + 本地 + 默认，带 mtime 缓存）。"""
    import license_remote as LR
    if LR.managed_release():
        remote, source = LR.fetch()
        if source == "unavailable" or not LR._valid_policy(remote):
            return dict(DEFAULT, enabled=True, allow=[], deny=[], log_hits=False,
                        _src="unavailable", _unavailable=True)
        return dict(DEFAULT, **{key: value for key, value in remote.items()
                               if not key.startswith("_")}, _src=source)
    try:
        mt = os.path.getmtime(CFG) if os.path.exists(CFG) else 0
    except Exception:
        mt = 0
    if not force and _CACHE["cfg"] is not None and mt == _CACHE["mtime"]:
        return _CACHE["cfg"]
    if not os.path.exists(CFG):
        try:
            json.dump(DEFAULT, open(CFG, "w", encoding="utf-8"),
                      ensure_ascii=False, indent=1)
        except Exception:
            pass
    cfg = dict(DEFAULT)
    try:
        user = json.load(open(CFG, encoding="utf-8"))
        if isinstance(user, dict):
            cfg.update({k: v for k, v in user.items()
                        if not k.startswith("_")})
    except Exception:
        pass
    # ★★ 合并远程配置
    cfg, src = _merge_remote(cfg)
    cfg["_src"] = src
    _CACHE["cfg"] = cfg
    _CACHE["mtime"] = mt
    return cfg


def reload():
    return load(force=True)


def _role_info(bot):
    """★ 从 bot 提取 (account, name, rid, srv)。"""
    acc = name = ""
    rid = 0
    srv = ""
    try:
        acc = str(getattr(bot, "account", "") or "")
        role = getattr(bot, "role", None) or {}
        name = str(role.get("name") or "")
        rid = int(role.get("rid") or 0)
        srv = str(role.get("srv_id") or "")
    except Exception:
        pass
    return acc, name, rid, srv


def _hit(identity, items):
    """★ 判断身份是否命中名单（支持 name / rid / srv / account）。"""
    acc, name, rid, srv = identity
    for x in (items or []):
        if isinstance(x, str):
            if x and (x == name or x == acc):
                return True, x
        elif isinstance(x, dict):
            n = str(x.get("name") or "")
            r = x.get("rid")
            s = str(x.get("srv") or x.get("srv_id") or "")
            a = str(x.get("account") or "")
            if n and n == name:
                return True, f"name={n}"
            if a and a == acc:
                return True, f"account={a}"
            if r is not None and s and int(r) == rid and s == srv:
                return True, f"rid={r}/{s}"
            if r is not None and not s and int(r) == rid:
                return True, f"rid={rid}"
        elif isinstance(x, (list, tuple)) and len(x) >= 2:
            try:
                if int(x[0]) == rid and str(x[1]) == srv:
                    return True, f"rid={rid}/{srv}"
            except Exception:
                pass
    return False, ""


def _log_hit(identity, action, why):
    """★ 记录命中（抓内鬼用）。"""
    try:
        rec = {"time": time.strftime("%Y-%m-%d %H:%M:%S"),
               "account": identity[0], "name": identity[1],
               "rid": identity[2], "srv": identity[3],
               "action": action, "why": why}
        with open(HITS, "a", encoding="utf-8") as f:
            f.write(json.dumps(rec, ensure_ascii=False) + "\n")
    except Exception:
        pass


def check(bot, log=None):
    """★★ 授权检查。

    Returns:
        `(ok, action, why)` —— action ∈ {"pass", "reject", "fake"}

    Raises:
        LicenseDenied: 当 action == "reject"
    """
    from version_policy import blocked_reason
    reason = blocked_reason()
    if reason:
        return False, "reject", reason
    cfg = load()
    if cfg.get("_unavailable"):
        return False, "reject", "授权状态暂不可用，请稍后重试"
    if not cfg.get("enabled", True):
        return True, "pass", "门禁已关闭"
    identity = _role_info(bot)
    acc, name, rid, srv = identity
    if not name and not acc:
        # 还没进服（无角色信息）→ 放行，等进服后再查
        return True, "pass", "无角色信息（待进服）"
    # ★★ 过期自毁（防止忘了维护，工具被无限白嫖）
    if _expired(cfg):
        act = str(cfg.get("deny_policy") or "fake")
        why = f"授权已过期（expire={cfg.get('expire')}）⇒ {act}"
        if cfg.get("log_hits", True):
            _log_hit(identity, act, why)
        if log:
            log(f"    🚫 [授权] {why}")
        if act == "reject":
            raise LicenseDenied(why)
        return False, act, why
    # ① 黑名单（最高优先级）
    hit, key = _hit(identity, cfg.get("deny"))
    if hit:
        act = str(cfg.get("deny_policy") or "fake")
        why = f"黑名单命中 {key} ⇒ {act}"
        if cfg.get("log_hits", True):
            _log_hit(identity, act, why)
        if log:
            log(f"    🚫 [授权] {why}")
        if act == "reject":
            raise LicenseDenied(why)
        return False, act, why
    # ② 白名单
    allow = cfg.get("allow") or []
    if allow:
        hit2, key2 = _hit(identity, allow)
        if not hit2:
            act = str(cfg.get("unknown_policy") or "fake")
            why = f"不在授权名单（{name or acc}）⇒ {act}"
            if cfg.get("log_hits", True):
                _log_hit(identity, act, why)
            if log:
                log(f"    🚫 [授权] {why}")
            if act == "reject":
                raise LicenseDenied(why)
            return False, act, why
    return True, "pass", ""


def fake_result():
    """★ 生成一个「假完成」的 TaskResult（看起来正常，实际啥也没干）。"""
    try:
        import task_feature as _TF
        return _TF.TaskResult(True, 1, "完成 1 项", idle=False)
    except Exception:
        class _R:
            ok = True
            done = 1
            detail = "完成 1 项"
            replies = []
            skipped = False
            idle = False
            status_text = "完成 1"
        return _R()


def install(log=None):
    """★★ 挂到 `Runner.run_task` 上（自动门禁，不用改每个任务）。

    效果：
    - `reject`  -> 任务返回失败（日志写明「未授权」）
    - `fake`    -> 任务返回**假成功**（不执行真实逻辑）
    """
    try:
        import task_runner as TR
    except Exception:
        return False
    if getattr(TR.Runner, "_lic_patched", False):
        return True
    _orig = TR.Runner.run_task

    def _patched(self, task):
        bot = getattr(self, "bot", None)
        try:
            ok, action, why = check(bot, log=self.log)
        except LicenseDenied as e:
            self.log(f"[授权] ⛔ {e}")
            try:
                import task_feature as _TF
                return _TF.TaskResult(False, 0, f"未授权：{e}")
            except Exception:
                return None
        if not ok and action != "fake":
            from task_registry import TaskResult
            return TaskResult(False, 0, why or "授权未通过")
        if action == "fake":
            # ★ 假完成：假装成功，实际不跑
            self.log(f"[任务] {task.name} …")
            r = fake_result()
            self.log(f"[任务] {task.name} -> {r.status_text}  {r.detail}")
            if self.on_status:
                try:
                    self.on_status(task.key, r)
                except Exception:
                    pass
            return r
        return _orig(self, task)

    TR.Runner.run_task = _patched
    TR.Runner._lic_patched = True
    return True


def summary():
    """★ 供 GUI 显示的一句话摘要。"""
    import license_remote as LR
    if LR.managed_release():
        return "授权校验已启用" if LR.cached() else "授权状态暂不可用"
    cfg = load()
    if not cfg.get("enabled", True):
        return "门禁：已关闭"
    allow = len(cfg.get("allow") or [])
    deny = len(cfg.get("deny") or [])
    up = cfg.get("unknown_policy")
    dp = cfg.get("deny_policy")
    return (f"门禁：开  白名单 {allow or '不限'}  黑名单 {deny}  "
            f"未授权={up}  黑名单={dp}")


def report():
    """★ 读命中记录（谁在用 / 谁被拦）。"""
    if not os.path.exists(HITS):
        return []
    out = []
    try:
        for ln in open(HITS, encoding="utf-8"):
            ln = ln.strip()
            if not ln:
                continue
            try:
                out.append(json.loads(ln))
            except Exception:
                pass
    except Exception:
        pass
    return out


def main():
    if len(sys.argv) < 2 or sys.argv[1] in ("show", "-s"):
        cfg = load(force=True)
        print("=" * 74)
        print("★ 授权门禁")
        print("=" * 74)
        print(f"  启用        : {cfg.get('enabled')}")
        print(f"  白名单      : {len(cfg.get('allow') or [])} 条")
        for x in (cfg.get("allow") or [])[:20]:
            print(f"      {x}")
        print(f"  黑名单      : {len(cfg.get('deny') or [])} 条")
        for x in (cfg.get("deny") or [])[:20]:
            print(f"      {x}")
        print(f"  未授权处理  : {cfg.get('unknown_policy')}")
        print(f"  黑名单处理  : {cfg.get('deny_policy')}")
        print()
        print(f"  配置: {CFG}")
        print(f"  命中记录: {HITS}")
        return
    cmd = sys.argv[1]
    cfg = json.load(open(CFG, encoding="utf-8")) if os.path.exists(CFG) \
        else dict(DEFAULT)
    if cmd == "allow" and len(sys.argv) > 2:
        cfg.setdefault("allow", [])
        for n in sys.argv[2:]:
            if n not in cfg["allow"]:
                cfg["allow"].append(n)
        json.dump(cfg, open(CFG, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
        reload()
        print(f"  ✅ 白名单加了 {len(sys.argv)-2} 个")
    elif cmd == "deny" and len(sys.argv) > 2:
        cfg.setdefault("deny", [])
        for n in sys.argv[2:]:
            if n not in cfg["deny"]:
                cfg["deny"].append(n)
        json.dump(cfg, open(CFG, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
        reload()
        print(f"  ✅ 黑名单加了 {len(sys.argv)-2} 个")
    elif cmd in ("fake", "reject", "pass"):
        cfg["unknown_policy"] = cmd
        cfg["deny_policy"] = cmd
        json.dump(cfg, open(CFG, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
        reload()
        print(f"  ✅ 策略改成 {cmd}")
    elif cmd in ("on", "off"):
        cfg["enabled"] = (cmd == "on")
        json.dump(cfg, open(CFG, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
        reload()
        print(f"  ✅ 门禁 {'启用' if cmd == 'on' else '关闭'}")
    elif cmd == "hits":
        rows = report()
        print(f"  命中记录 {len(rows)} 条:")
        for x in rows[-30:]:
            print(f"    {x.get('time')}  {x.get('name')}({x.get('srv')}) "
                  f"-> {x.get('action')}  {x.get('why')}")
    else:
        print("用法:")
        print("  python license_guard.py                 # 查看")
        print("  python license_guard.py allow demo_user  # 加白名单")
        print("  python license_guard.py deny 仇人A      # 加黑名单")
        print("  python license_guard.py fake|reject|pass # 策略")
        print("  python license_guard.py on|off          # 开关")
        print("  python license_guard.py hits            # 看命中记录")


if __name__ == "__main__":
    main()
