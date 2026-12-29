#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""whitelist"""
import glob
import json
import os
import re
import sys

if sys.stdout is not None and hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8")

from paths import APP_DIR as HERE
CFG = os.path.join(HERE, "whitelist.json")
ROLES = os.path.join(HERE, "all_roles.json")

# ★ 默认关键词（命中即视为自己人）
DEFAULT_NAME_KEYS = []

# ★ 默认白名单结构
DEFAULT = {
    "_说明": "PvP 打人白名单 —— 命中就跳过不打（别打自己人）",
    "enabled": True,
    # ① 精确 (rid + srv_id)
    "rids": [],
    # ② 角色名（精确）
    "names": [],
    # ③ 角色名关键词（包含即命中）
    "name_keywords": DEFAULT_NAME_KEYS,
    # ④ 公会名（同会不打）
    "gnames": [],
    # ⑤ 服务区前缀（如 ns_472 全不打）
    "srv_prefixes": [],
    # ⑥ 自动把 all_roles.json 里的角色加入白名单
    "auto_from_roles": True,
    # ⑦ 机器人一律可打（True = 打机器人不检查）
    "allow_robots": True,
}

_CACHE = {"cfg": None, "names": None, "rids": None}

ROBOT_SRV = {"robot", "robots", "npc", ""}

def owned_roles():
    """Read saved role identities independently of optional whitelist settings."""
    paths = (os.path.join(HERE, "all_roles.json"), os.path.join(HERE, "accounts_saved.json"))
    names, identities, found = set(), set(), False

    def add(row):
        if not isinstance(row, dict):
            raise ValueError("已保存角色记录无效，未选择对手")
        name, rid = row.get("name"), row.get("rid")
        srv = row.get("srv_id") or row.get("srv")
        if isinstance(name, str) and name.strip():
            names.add(name)
        if type(rid) is int and rid > 0 and isinstance(srv, str) and srv:
            identities.add((rid, srv))

    if os.path.exists(paths[0]):
        with open(paths[0], encoding="utf-8-sig") as stream:
            roles = json.load(stream)
        if not isinstance(roles, dict):
            raise ValueError("已保存角色列表无效，未选择对手")
        for entry in roles.values():
            if not isinstance(entry, dict) or not isinstance(entry.get("roles"), list):
                raise ValueError("已保存角色列表不完整，未选择对手")
            for row in entry["roles"]:
                add(row)
        found = True
    if os.path.exists(paths[1]):
        with open(paths[1], encoding="utf-8-sig") as stream:
            accounts = json.load(stream)
        if isinstance(accounts, dict):
            accounts = accounts.get("accounts")
        if not isinstance(accounts, list):
            raise ValueError("已保存账号列表无效，未选择对手")
        for row in accounts:
            if not isinstance(row, dict):
                raise ValueError("已保存账号列表不完整，未选择对手")
            if row.get("primary_role") is not None:
                add(row["primary_role"])
        found = True
    if not found or not names and not identities:
        raise ValueError("未找到可确认的本人角色列表，未选择对手")
    return names, identities


def is_owned_role(row, owned):
    names, identities = owned
    return (row.get("name") in names
            or (row.get("rid"), row.get("srv_id")) in identities)


def _ensure_cfg():
    """★ 首次调用时创建 whitelist.json。"""
    if os.path.exists(CFG):
        return
    try:
        json.dump(DEFAULT, open(CFG, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
    except Exception:
        pass


def load():
    """★ 载入白名单（合并配置 + all_roles.json）。"""
    _ensure_cfg()
    cfg = dict(DEFAULT)
    try:
        user = json.load(open(CFG, encoding="utf-8"))
        if isinstance(user, dict):
            cfg.update({k: v for k, v in user.items()
                        if not k.startswith("_")})
    except Exception:
        pass
    names = set(cfg.get("names") or [])
    rids = set()
    for x in (cfg.get("rids") or []):
        if isinstance(x, dict):
            rids.add((int(x.get("rid") or 0), str(x.get("srv_id") or "")))
        elif isinstance(x, (list, tuple)) and len(x) >= 2:
            rids.add((int(x[0]), str(x[1])))
        elif isinstance(x, int):
            rids.add((x, ""))
    # ★ 自动从 all_roles.json 收
    if cfg.get("auto_from_roles", True):
        try:
            d = json.load(open(ROLES, encoding="utf-8"))
            for acc, v in (d or {}).items():
                for r in (v.get("roles") or []):
                    if not isinstance(r, dict):
                        continue
                    nm = r.get("name")
                    if nm:
                        names.add(str(nm))
                    rid = r.get("rid")
                    srv = r.get("srv")
                    if rid:
                        rids.add((int(rid), str(srv or "")))
        except Exception:
            pass
    _CACHE["cfg"] = cfg
    _CACHE["names"] = names
    _CACHE["rids"] = rids
    return cfg


def reload():
    _CACHE["cfg"] = None
    return load()


def is_friend(rid=None, srv=None, name=None, gname=None, log=None):
    """★ 判断对手是不是自己人。

    Returns:
        `(bool, str)` —— (是否自己人, 原因)
    """
    cfg = _CACHE["cfg"] or load()
    if not cfg.get("enabled", True):
        return False, ""
    srv = str(srv or "")
    # ★ 机器人可打
    #
    # ★★★ 修（PVP 三玩法实测抓到）：原来只判 `srv` 就 return False，
    #   而 `ROBOT_SRV` 里含**空串** ⇒ 只要调用方没传 srv（例如只想按
    #   `name` 查一次），就被当成机器人**直接放行**，白名单彻底失效。


    #   ⇒ 只有**明确给了 srv 且 srv 是机器人标记**时才放行；
    #     光有 name 时照常走名字/关键词判定。
    _srv_is_robot = srv.lower() in (ROBOT_SRV - {""})
    if cfg.get("allow_robots", True) and _srv_is_robot:
        return False, ""
    # ① rid + srv 精确
    if rid is not None:
        try:
            key = (int(rid), srv)
            if key in (_CACHE.get("rids") or set()):
                return True, f"rid={rid}/{srv} 在白名单"
            # 只按 rid 匹配（srv 空时）
            if (int(rid), "") in (_CACHE.get("rids") or set()):
                return True, f"rid={rid} 在白名单"
        except Exception:
            pass
    # ② 服务区前缀
    for p in (cfg.get("srv_prefixes") or []):
        if p and srv.startswith(str(p)):
            return True, f"区服 {srv} 命中前缀 {p}"
    # ③ 名字精确
    nm = str(name or "")
    if nm and nm in (_CACHE.get("names") or set()):
        return True, f"角色名「{nm}」在白名单"
    # ④ 名字关键词
    for kw in (cfg.get("name_keywords") or []):
        if kw and kw in nm:
            return True, f"角色名含关键词「{kw}」"
    # ⑤ 公会名
    gn = str(gname or "")
    if gn:
        for g in (cfg.get("gnames") or []):
            if g and g in gn:
                return True, f"公会「{gn}」在白名单"
    return False, ""


def pick_target(f_list, log=None, key_fn=None):
    """★★ 从对手列表里挑一个「不是自己人」的。

    Args:
        f_list: `24301` / `25601` 的 `f_list`
        key_fn: 把一项转成 (rid, srv, name, gname) 的函数（默认自动猜）

    Returns:
        `(target, skipped)` —— target 为 None 表示全被白名单跳过
    """
    cfg = _CACHE["cfg"] or load()
    skipped = []
    for x in (f_list or []):
        if not isinstance(x, dict):
            continue
        if key_fn:
            rid, srv, name, gname = key_fn(x)
        else:
            rid = x.get("rid")
            srv = x.get("srv_id") or x.get("srv")
            name = x.get("name")
            gname = x.get("gname")
        bad, why = is_friend(rid=rid, srv=srv, name=name, gname=gname)
        if bad:
            skipped.append({"rid": rid, "srv": srv, "name": name,
                            "why": why})
            if log:
                log(f"      ⛔ 跳过自己人 {name}(rid={rid}/{srv}): {why}")
            continue
        return x, skipped
    return None, skipped


def main():
    """★ 命令行：查看 / 添加 / 移除白名单。"""
    if len(sys.argv) < 2 or sys.argv[1] in ("show", "-s"):
        cfg = load()
        print("=" * 72)
        print("★ 白名单（PvP 不打的人）")
        print("=" * 72)
        print(f"  启用        : {cfg.get('enabled')}")
        print(f"  允许打机器人: {cfg.get('allow_robots')}")
        print(f"  自动收角色  : {cfg.get('auto_from_roles')}")
        print()
        print(f"  精确 rid    : {len(_CACHE.get('rids') or [])} 条")
        print(f"  角色名      : {len(_CACHE.get('names') or [])} 个")
        for n in sorted(_CACHE.get("names") or [])[:20]:
            print(f"      {n}")
        print(f"  名字关键词  : {cfg.get('name_keywords')}")
        print(f"  公会        : {cfg.get('gnames')}")
        print(f"  区服前缀    : {cfg.get('srv_prefixes')}")
        print()
        print(f"  配置文件: {CFG}")
        return
    cmd = sys.argv[1]
    cfg = json.load(open(CFG, encoding="utf-8")) if os.path.exists(CFG) \
        else dict(DEFAULT)
    if cmd == "add-name" and len(sys.argv) > 2:
        cfg.setdefault("names", [])
        for n in sys.argv[2:]:
            if n not in cfg["names"]:
                cfg["names"].append(n)
        json.dump(cfg, open(CFG, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
        reload()
        print(f"  ✅ 加了 {len(sys.argv)-2} 个角色名")
    elif cmd == "add-kw" and len(sys.argv) > 2:
        cfg.setdefault("name_keywords", [])
        for n in sys.argv[2:]:
            if n not in cfg["name_keywords"]:
                cfg["name_keywords"].append(n)
        json.dump(cfg, open(CFG, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
        reload()
        print(f"  ✅ 加了 {len(sys.argv)-2} 个关键词")
    elif cmd in ("on", "off"):
        cfg["enabled"] = (cmd == "on")
        json.dump(cfg, open(CFG, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
        reload()
        print(f"  ✅ 白名单 {'启用' if cmd == 'on' else '关闭'}")
    else:
        print("用法:")
        print("  python whitelist.py                  # 查看")
        print("  python whitelist.py add-name 张三    # 加角色名")
        print("  python whitelist.py add-kw demo_user      # 加关键词")
        print("  python whitelist.py on|off           # 开关")


if __name__ == "__main__":
    main()
