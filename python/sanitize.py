#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""sanitize"""
import json
import os
import random
import shutil
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass


# ======================================================================
# 个人数据判定
# ======================================================================
# ★ config.json 里**绝对不允许**出现的键（真个人数据）
FORBIDDEN_CONFIG_KEYS = [
    "account",        # 个人账号
    "token",          # 会话凭据
    "srv_id",         # 上次进的区（个人行为）
    "enter_srv_id",
    "_备用账号",       # 个人账号
    "_禁用",           # 个人账号
    "_抓包时间",       # 抓包记录
]

# ★ 干净模板里**允许**出现的键（都是非个人的）
ALLOWED_CONFIG_KEYS = [
    "_说明", "channel", "platform", "device_id", "device_type",
    "idfa", "gettui_cid", "emulator", "php_ip", "os_ver",
    "carrier_name", "server_list", "gateways",
]

# 绝不进发行包的文件
NEVER_SHIP = [
    "_params_backup_before_preset.json",
    "gem_claims.json",     # 坑位认领表（含账号名）
    "license_remote_cache.json",   # 远程配置缓存（含名单）
    "license_remote_state.json",   # 拉取状态
    # ★★★ 授权门禁相关（用户要求：别把名单漏出去）
    "license.json",         # 我的白名单/黑名单
    "whitelist.json",       # PvP 白名单（自己人角色名）
    "license_hits.jsonl",   # 命中记录（抓内鬼用）

    "account_list.json",       # ★ 账号种子（含明文密码）
    "accounts_saved.json",     # 账号库
    "seed_accounts.py",        # ★ 开发工具：写死了账号名
    "throttle_state.json",     # 节流状态（含账号名）
    "gui_state.json",          # 界面状态（含上次登录的账号）
    "task_params.json",        # 运行时生成即可
    "date_found.json",         # 含账号名
    "crack_11024_result.json",
    "date_breakthrough.json",
    "date_breakthrough_evidence.json",
    "date_breakthrough_full.json",
    "date_full_result.json",
    "date_minimal_ok.json",
    "date_all_roles.json",
    "census_date.json",
    "sdk_login_result.json",
    "auto_code.json",
    "fresh_login.json",
    "botcap.pcap",
]

# 绝不进发行包的目录
NEVER_SHIP_DIRS = ["logs", "__pycache__", ".git", "dist", "dist_exe",
                   "build_exe_work", "build"]

# 文件名里含这些词的，一律不进发行包（开发记录/抓包/实验）
NEVER_SHIP_PATTERNS = [
    "ROUND",           # 开发轮次记录（含账号名）
    "EXP_", "EXPORT_",
    "_lab_",
    ".pcap",
    ".log",
    "_result.json",
    "_found.json",
    "_state.json",
]


def is_personal_name(name):
    """按文件名判断是否属于个人/开发数据。"""
    n = name
    if n in NEVER_SHIP:
        return True
    for pat in NEVER_SHIP_PATTERNS:
        if pat in n:
            return True
    return False


def audit_config(cfg):
    """返回 config 里**不该出现**的个人数据键。"""
    if not isinstance(cfg, dict):
        return []
    bad = [k for k in FORBIDDEN_CONFIG_KEYS if k in cfg]
    # server_list 不能是本机绝对路径
    sl = str(cfg.get("server_list") or "")
    if sl and os.path.isabs(sl):
        bad.append("server_list(绝对路径)")
    return bad


# ======================================================================
# ★ 账号名 / 密码 / 角色名 擦除
# ======================================================================
# 已知的游戏内角色名（也是个人数据，出现在文档示例里）
CHARACTER_NAMES = []


def build_scrub_map(accounts, passwords=(), characters=None):
    """sanitize"""
    m = {}
    for i, a in enumerate(sorted(set(str(x) for x in accounts if x)), 1):
        m[a] = f"player{i:02d}"
    for i, p in enumerate(sorted(set(str(x) for x in passwords if x)), 1):
        if p not in m:
            m[p] = f"Passw0rd{i}" if i > 1 else "Passw0rd!"

    chars = CHARACTER_NAMES if characters is None else characters
    cn = "甲乙丙丁戊己庚辛壬癸"
    for i, c in enumerate(sorted(set(chars), key=len, reverse=True)):
        if c and c not in m:
            m[c] = f"角色{cn[i % len(cn)]}" + (str(i // len(cn)) if i >= len(cn) else "")
    return m


def scrub_text(t, scrub_map):
    """把文本里的账号名/密码替换成占位符。返回 (新文本, 替换次数)。"""
    n = 0
    # 长串优先，避免 player1 覆盖 player12 之类
    for k in sorted(scrub_map, key=len, reverse=True):
        if not k or len(k) < 3:
            continue
        if k in t:
            n += t.count(k)
            t = t.replace(k, scrub_map[k])
    return t, n


def scrub_file(path, scrub_map):
    """就地擦除一个文本文件。返回替换次数。"""
    if not path.endswith((".py", ".json", ".txt", ".md", ".bat")):
        return 0
    try:
        t = open(path, encoding="utf-8", errors="ignore").read()
    except Exception:
        return 0
    nt, n = scrub_text(t, scrub_map)
    if n:
        try:
            open(path, "w", encoding="utf-8").write(nt)
        except Exception:
            return 0
    return n


def load_credentials(seed_path=None):
    """从账号种子读出 (账号列表, 密码列表)。"""
    seed_path = seed_path or os.path.join(HERE, "account_list.json")
    accs, pws = [], []
    try:
        raw = json.load(open(seed_path, encoding="utf-8"))
        for u, p in raw.items():
            accs.append(str(u))
            if isinstance(p, str):
                pws.append(p)
    except Exception:
        pass
    return accs, pws


def audit_dir(path=None):
    """审计一个目录，返回 (个人文件列表, config 里的个人键)。"""
    path = path or HERE
    files = []
    for fn in sorted(os.listdir(path)):
        p = os.path.join(path, fn)
        if os.path.isdir(p):
            if fn in NEVER_SHIP_DIRS:
                files.append(fn + "/")
            continue
        if is_personal_name(fn):
            files.append(fn)
    keys = []
    cp = os.path.join(path, "config.json")
    if os.path.exists(cp):
        try:
            keys = audit_config(json.load(open(cp, encoding="utf-8")))
        except Exception:
            pass
    return files, keys


# ======================================================================
# 干净配置
# ======================================================================
# 设备指纹池（发行版首次运行时随机取一个，避免所有用户共用同一指纹）
DEVICE_POOL = [
    ("Samsung", "SM-G9980"), ("Xiaomi", "M2102J2SC"),
    ("OPPO", "PGT110"), ("vivo", "V2145A"),
    ("HUAWEI", "ELS-AN00"), ("OnePlus", "LE2120"),
    ("realme", "RMX3366"), ("Google", "Pixel 6"),
    ("HONOR", "ANY-AN00"), ("Meizu", "M2182"),
]


def gen_device():
    """生成一组随机设备指纹。"""
    brand, model = random.choice(DEVICE_POOL)
    did = f"{brand}_{model}"
    idfa = "".join(random.choice("0123456789abcdef") for _ in range(16))
    return did, idfa


def clean_config(fill_device=True):
    """发行版用的干净 config（不含任何个人数据）。

    fill_device=True 时直接填一组随机指纹；
    False 时留空，由 bootstrap 首次运行时生成。
    """
    did, idfa = gen_device() if fill_device else ("", "")
    return {
        "_说明": "首次运行会自动补全设备指纹。此文件不含任何账号信息。",
        "channel": "gjx",
        "platform": "demo",
        "device_id": did,
        "device_type": "android",
        "idfa": idfa,
        "gettui_cid": "",
        "emulator": "false",
        "php_ip": "",
        "os_ver": "android_12",
        "carrier_name": "无卡",
        "server_list": "server_list.json",
        "gateways": {},
    }


def ensure_device(cfg_path):
    """给一个 config 补全设备指纹（首次运行时调）。

    返回 (是否修改, 新指纹)。
    """
    try:
        cfg = json.load(open(cfg_path, encoding="utf-8"))
    except Exception:
        return False, None
    did = str(cfg.get("device_id") or "").strip()
    idfa = str(cfg.get("idfa") or "").strip()
    if did and idfa:
        return False, (did, idfa)
    nd, ni = gen_device()
    cfg["device_id"] = did or nd
    cfg["idfa"] = idfa or ni
    # 顺手清理遗留的个人字段
    for k in ("account", "token", "_备用账号", "_禁用", "_抓包时间"):
        cfg.pop(k, None)
    if not cfg.get("server_list") or os.path.isabs(str(cfg.get("server_list"))):
        cfg["server_list"] = "server_list.json"
    try:
        json.dump(cfg, open(cfg_path, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
    except Exception:
        return False, None
    return True, (cfg["device_id"], cfg["idfa"])


# ======================================================================
# 目录清理
# ======================================================================
def stage_release(src, dst, runtime_files=(), data_files=(),
                  optional_files=(), scrub_map=None, verbose=True):
    """把 src 里的**指定文件**清理后复制到 dst（发行版）。

    只复制白名单里的文件 —— 不做"复制全部再删"，
    避免漏删导致个人数据泄漏。

    scrub_map: {账号: 占位符} —— 复制后把文件里的账号名/密码替换掉。
               传 None 时自动从 account_list.json 生成。

    返回 (复制数, 跳过数, 擦除次数)。
    """
    os.makedirs(dst, exist_ok=True)
    copied, skipped, scrubbed = 0, 0, 0

    def log(s):
        if verbose:
            print(s)

    if scrub_map is None:
        accs, pws = load_credentials()
        scrub_map = build_scrub_map(accs, pws)

    # ---- 运行时代码 ----
    for fn in list(runtime_files) + list(optional_files):
        p = os.path.join(src, fn)
        if not os.path.exists(p):
            skipped += 1
            continue
        if is_personal_name(fn):
            skipped += 1
            log(f"  ⛔ 跳过个人文件 {fn}")
            continue
        dp = os.path.join(dst, fn)
        shutil.copy2(p, dp)
        n = scrub_file(dp, scrub_map)
        if n:
            log(f"  🧹 {fn} 擦除 {n} 处账号/密码")
        scrubbed += n
        copied += 1

    # ---- 数据文件 ----
    for fn in data_files:
        p = os.path.join(src, fn)
        if not os.path.exists(p):
            skipped += 1
            continue
        if is_personal_name(fn):
            skipped += 1
            log(f"  ⛔ 跳过个人数据 {fn}")
            continue
        dp = os.path.join(dst, fn)
        if fn == "config.json":
            # ★ 换成干净配置
            cfg = clean_config()
            json.dump(cfg, open(dp, "w", encoding="utf-8"),
                      ensure_ascii=False, indent=1)
            copied += 1
            log(f"  ⚙️  {fn} → 干净模板（设备指纹已随机化，"
                f"device_id={cfg['device_id']}）")
            continue
        shutil.copy2(p, dp)
        n = scrub_file(dp, scrub_map)
        if n:
            log(f"  🧹 {fn} 擦除 {n} 处账号/密码")
        scrubbed += n
        copied += 1

    log(f"  发行版暂存：复制 {copied}，跳过 {skipped}，擦除 {scrubbed} 处")
    return copied, skipped, scrubbed


def make_clean_data_dir(dst, extra=None):
    """生成一个只含"干净数据文件"的目录（给 EXE 打包用）。

    返回 {文件名: 绝对路径}。
    """
    os.makedirs(dst, exist_ok=True)
    out = {}
    # 干净 config
    cp = os.path.join(dst, "config.json")
    json.dump(clean_config(), open(cp, "w", encoding="utf-8"),
              ensure_ascii=False, indent=1)
    out["config.json"] = cp
    # 其它非个人数据（原样复制）
    for fn in (extra or []):
        src = os.path.join(HERE, fn)
        if not os.path.exists(src) or is_personal_name(fn):
            continue
        dp = os.path.join(dst, fn)
        # ★★ 支持**整个目录**（如 avatars_decoded/res/resource/headicon）
        #   —— 英雄头像必须有图，用目录形式比列 113 个文件稳
        if os.path.isdir(src):
            n = 0
            for root, _ds, fs in os.walk(src):
                rel = os.path.relpath(root, src)
                td = os.path.join(dp, rel) if rel != "." else dp
                os.makedirs(td, exist_ok=True)
                for f2 in fs:
                    if is_personal_name(f2):
                        continue
                    try:
                        shutil.copy2(os.path.join(root, f2),
                                     os.path.join(td, f2))
                        n += 1
                    except Exception:
                        continue
            out[fn] = dp
            continue
        # ★★ 支持**带子目录的路径**（如 ui_assets/_sliced/common/x.png）
        #   —— 不建父目录会 FileNotFoundError（踩过）
        _pd = os.path.dirname(dp)
        if _pd:
            os.makedirs(_pd, exist_ok=True)
        shutil.copy2(src, dp)
        out[fn] = dp
    return out


def verify_clean(path, accounts=(), passwords=()):
    """验证一个发行目录是否干净。返回 (ok, 问题列表)。"""
    problems = []
    for fn in sorted(os.listdir(path)):
        p = os.path.join(path, fn)
        if os.path.isdir(p):
            if fn in NEVER_SHIP_DIRS:
                problems.append(f"含目录 {fn}/")
            continue
        if is_personal_name(fn):
            problems.append(f"含个人文件 {fn}")
    cp = os.path.join(path, "config.json")
    if os.path.exists(cp):
        try:
            cfg = json.load(open(cp, encoding="utf-8"))
            for k in audit_config(cfg):
                problems.append(f"config.json 含个人键 {k}")
            # 反向检查：干净模板该有的键都在吗
            missing = [k for k in ("device_id", "idfa", "channel")
                       if not cfg.get(k)]
            if missing:
                problems.append(f"config.json 缺字段 {missing}（首跑会补）")
        except Exception as e:
            problems.append(f"config.json 读不了: {e}")

    # ★ 最后一道防线：全文搜账号名与密码
    if accounts or passwords:
        hits = scan_for_secrets(path, accounts, passwords)
        for f, s, kind in hits:
            problems.append(f"{f} 里出现{kind} {s}")
    return (not problems), problems


def scan_for_secrets(path, accounts=(), passwords=()):
    """在目录的所有文本文件里搜账号名/密码。

    返回 [(相对路径, 命中的串, '账号'|'密码')]。
    """
    hits = []
    # 密码要过滤掉太短/太通用的（避免误报）
    pw = [p for p in passwords if isinstance(p, str) and len(p) >= 6]
    for root, dirs, files in os.walk(path):
        dirs[:] = [d for d in dirs if d not in ("__pycache__",)]
        for fn in files:
            if not fn.endswith((".py", ".json", ".txt", ".md", ".bat")):
                continue
            p = os.path.join(root, fn)
            try:
                if os.path.getsize(p) > 6_000_000:
                    continue
                t = open(p, encoding="utf-8", errors="ignore").read()
            except Exception:
                continue
            rel = os.path.relpath(p, path)
            for a in accounts:
                if a and a in t:
                    hits.append((rel, a, "账号"))
            for q in pw:
                if q in t:
                    hits.append((rel, q[:3] + "***", "密码"))
    return hits


# 兼容旧名
def scan_for_accounts(path, accounts):
    return [(f, s) for f, s, _ in scan_for_secrets(path, accounts, [])]


# ======================================================================
def main():
    if "--audit" in sys.argv:
        print("=" * 74)
        print(f"审计目录：{HERE}")
        print("=" * 74)
        files, keys = audit_dir(HERE)
        print(f"\n个人/开发文件 {len(files)} 个（发行版必须排除）：")
        for f in files:
            print(f"  · {f}")
        print(f"\nconfig.json 里的个人键 {len(keys)} 个：")
        for k in keys:
            print(f"  · {k}")
        return

    if "--show-clean" in sys.argv:
        print(json.dumps(clean_config(), ensure_ascii=False, indent=1))
        return

    print(__doc__)


if __name__ == "__main__":
    main()
