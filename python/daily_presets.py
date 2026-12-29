#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 日常预设 —— 把「一整套日常流程」做成可一键套用的预设。

## 用户要求（原话）
> 「把你这套做成预设写到 gui 里面，比如预设1，里面配置就是我这套流程，
>   比如除了红只拿蓝色以上的钻石一样，预设2 就是之前那个，这里只是示例，
>   预设是要你走日常全流程的，不只有这个，你还可以回忆回忆我给你做了什么，
>   这些也都可以算预设」

## 设计
预设 = **一套完整的日常流程**，包含三部分：
  ① `tasks`     —— 要跑哪些任务（有序）
  ② `params`    —— 每个任务的参数覆盖（相对 task_params.json 的增量）
  ③ `notes`     —— 这套预设的来历 / 用户哪次要求 / 实测结论

套用预设 = 把 `tasks` 写进 `task_runner` 的流程清单 + 把 `params` 合并进
`task_params.json`。两个动作都可逆（提供 `revert` 快照）。

## 内置预设（来自实际对话历史）

| 预设 | 名字 | 来历 | 特点 |
|---|---|---|---|
| `preset1` | ★ 刷钻石优先 | 2026-10-19 用户：没钻石了，派遣只要蓝+钻石 | 派遣只接蓝/紫/金/红钻石单 + 红单全接；金非钻不接 |
| `preset2` | 日常全量（旧默认） | 2026-10-18 首次要求「所有号都要领挂机+点金+日常」 | 派遣绿钻也接；金单全接；兜底补满 3 单 |
| `preset3` | 周末重活 | 周六/周日可用 | 加组队竞技场 + 精英赛 + 公会战 |
| `preset4` | 只领不花 | 钻石见底时 | 全 dry_run，只领挂机/签到/邮件 |

## 用法
```python
import daily_presets as DP
DP.list_presets()                    # 列出全部
DP.apply("preset1")                  # 套用（会备份 task_params.json）
DP.revert()                          # 撤销上一次套用
DP.render_text("preset1")            # 给人看的说明
```

## 数据文件
`daily_presets.json` —— 用户自定义/覆盖的预设（内置的也写进去，方便 GUI 编辑）。
"""
import json
import os
import shutil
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

PRESETS_FILE = os.path.join(HERE, "daily_presets.json")
PARAMS_FILE = os.path.join(HERE, "task_params.json")
BACKUP_FILE = os.path.join(HERE, "_params_backup_before_preset.json")


# ======================================================================
# 一、内置预设（从真实对话历史还原）
# ======================================================================

def _builtin():
    """内置预设定义。

    `tasks` 的顺序就是执行顺序（先便宜的、再耗时的、最后花资源的）。
    `params` 只写「和 task_params.json 不同的部分」。
    """
    return {
        # ---------------------------------------------------------------
        "preset1": {
            "name": "★ 刷钻石优先",
            "icon": "💎",
            "desc": "没钻石时用。派遣只要蓝色以上钻石单，红单全接，金非钻不接。",
            "origin": (
                "2026-10-19 用户原话：\n"
                "「没钻石了，记得领一下挂机的收益，做一下日常，然后特化一下，\n"
                "  派遣拿钻石刷钻石，只要蓝色以上的钻石，其他任何东西都不要，\n"
                "  除了刷到红色任务，金色的非钻石任务也不要了」"
            ),
            "notes": [
                "派遣排除绿钻(20/30)和灰钻(10/15)，只接蓝(40/60)/紫(120)/金(300)/红(600)",
                "红单(不朽)不限奖励全接 —— 因为红单本身稀缺",
                "金单(传说)非钻石不接 —— 只给材料，不符合刷钻目标",
                "关掉「兜底补满3单」，宁可少派也不乱派",
            ],
            "tasks": [
                # —— 零消耗，先做 ——
                "hangji",        # 挂机收益（13017→13018）
                "sign",          # 每日签到
                "mail",          # 邮件领取
                "actdaily",      # 活跃度提交 + 宝箱
                # —— 免费次数，优先用掉 ——
                "goldtouch",     # 每日点金（只用免费档）
                "endless2",      # 无尽试炼（130 活跃主力）
                "guildboss",     # 公会 Boss
                # —— 有次数就做 ——
                "arena",         # 竞技场
                "fastcombat",    # 速战
                "stonedun",      # 日常副本扫荡
                "tower",         # 爬塔
                # —— 秘境三件套（用户 2026-10-19 点名）——
                "element",       # 陣營秘境（Boss秘境）
                "heavenruins",   # 遺跡探索（25200，2 次）
                "labyrinth",     # 隕落迷宮
                "interstellar",  # 星際開拓（28600 走格子）
                # —— 派遣最后（按蓝钻规则）——
                "dispatch",
            ],
            "params": {
                "dispatch": {
                    "dry_run": False,
                    "max_orders": 3,
                    "pick_mode": "default",
                    "quality_min": 2,       # ★ 蓝色起
                    "auto_refresh": True,   # ★ 刷新找蓝钻
                    "refresh_max": 8,
                    "stop_on_coin": True,
                    "claim_first": True,
                },
                "totem": {"dry_run": False, "times": 10},
                "stargodup": {"dry_run": False, "rounds": 60},
                "gemrealm": {"do_occupy": True, "vip_gate": 5},
                "recruit": {"allow_gold": False, "high_times": 1, "normal_times": 2},
            },
        },

        # ---------------------------------------------------------------
        "preset2": {
            "name": "日常全量（旧默认）",
            "icon": "📋",
            "desc": "最全的一套。派遣绿钻也接、金单全接、兜底补满 3 单。",
            "origin": (
                "2026-10-18 用户首次要求：\n"
                "「所有的号都要记得领挂机奖励和每天的免费点金，顺便把日常做了」\n"
                "以及「默认只自动接钻石和红，金的任务，剩下的就是绿色及以上的钻石」"
            ),
            "notes": [
                "派遣接绿钻(20/30)及以上 + 红单 + 金单（旧规则）",
                "兜底补满 3 单 —— 保证 90020 派遣任务 target=3",
                "适合活跃度优先、不在乎订单品质的场景",
            ],
            "tasks": [
                "hangji", "sign", "mail", "actdaily",
                "goldtouch", "endless2", "guildboss",
                "arena", "fastcombat", "stonedun", "tower",
                "element", "heavenruins", "labyrinth", "interstellar",
                "dispatch",
            ],
            "params": {
                "dispatch": {
                    "dry_run": False,
                    "max_orders": 3,
                    "pick_mode": "default",
                    "quality_min": 0,
                    "auto_refresh": False,
                    "refresh_max": 3,
                    "stop_on_coin": True,
                    "claim_first": True,
                },
                "totem": {"dry_run": False, "times": 10},
                "stargodup": {"dry_run": False, "rounds": 60},
                "gemrealm": {"do_occupy": True, "vip_gate": 5},
                "recruit": {"allow_gold": False, "high_times": 1, "normal_times": 2},
            },
        },

        # ---------------------------------------------------------------
        "preset3": {
            "name": "周末重活",
            "icon": "🔥",
            "desc": "周六/周日用。加组队竞技场、精英赛、公会战（这些只在周末开）。",
            "origin": (
                "2026-10-19 实测：\n"
                "· 组队竞技场 27220 state=3（周一非赛期，周五12:00开组队/周六00:00开挑战）\n"
                "· 精英赛 24900 state=3 day_combat_count=6/6（每天 6 次，全链路已通）\n"
                "· 多人竞技 29000 state=0（限时活动，未开启）"
            ),
            "notes": [
                "精英赛 24903 结算要 22~29 秒，代码已把超时改 60 秒",
                "组队竞技场是队伍制，用 team_is_friend() 整队跳自己人",
                "多人竞技现在全服 state=0，等开期",
            ],
            "tasks": [
                "hangji", "sign", "mail", "actdaily",
                "goldtouch", "endless2", "guildboss",
                "arena", "fastcombat", "stonedun", "tower",
                "element", "heavenruins", "labyrinth", "interstellar",
                # —— 周末专属 ——
                "elitematch",    # 精英赛（每天 6 次）
                "arenateam",     # 组队竞技场（周五~周日）
                "arenamany",     # 多人竞技（限时）
                "guildwar",      # 公会战（周三/周六）
                "dispatch",
            ],
            "params": {
                "dispatch": {
                    "quality_min": 2, "auto_refresh": True,
                    "refresh_max": 8, "dry_run": False,
                },
                "elitematch": {"dry_run": False, "times": 6},
                "arenateam": {"dry_run": False},
                "arenamany": {"dry_run": False},
                "guildwar": {"fight": False, "dry_run": False},
            },
        },

        # ---------------------------------------------------------------
        "preset4": {
            "name": "只领不花",
            "icon": "🛡",
            "desc": "钻石见底时用。全部 dry_run，只领挂机/签到/邮件这些白给的。",
            "origin": "节省钻石预设",
            "notes": [
                "所有消耗类任务 dry_run=True，一个包都不发写操作",
                "只做挂机/签到/邮件/活跃度提交（这四个不花钱）",
                "适合「今天不想动，只保底」",
            ],
            "tasks": [
                "hangji", "sign", "mail", "actdaily",
            ],
            "params": {
                "totem": {"dry_run": True},
                "stargodup": {"dry_run": True},
                "wish": {"dry_run": True},
                "equipmake": {"dry_run": True},
                "halidom": {"dry_run": True},
                "dispatch": {"dry_run": True},
                "recruit": {"dry_run": True},
                "blackshop": {"dry_run": True},
                "exchange": {"dry_run": True},
                "elitematch": {"dry_run": True},
                "arenateam": {"dry_run": True},
                "arenamany": {"dry_run": True},
            },
        },
    }


# ======================================================================
# 二、读写
# ======================================================================

def load_all():
    """读 `daily_presets.json`；不存在则用内置并落盘。"""
    if os.path.exists(PRESETS_FILE):
        try:
            with open(PRESETS_FILE, encoding="utf-8") as stream:
                d = json.load(stream)
            if isinstance(d, dict) and d:
                return d
        except Exception:
            pass
    d = _builtin()
    try:
        json.dump(d, open(PRESETS_FILE, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
    except Exception:
        pass
    return d


def save_all(d):
    try:
        json.dump(d, open(PRESETS_FILE, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
        return True
    except Exception:
        return False


def list_presets():
    """返回 `[(key, name, icon, 任务数, desc)]`（给 GUI 下拉用）。"""
    from task_registry import automatic_task_keys
    d = load_all()
    out = []
    for k in sorted(d.keys()):
        v = d[k] or {}
        out.append((k, v.get("name") or k, v.get("icon") or "",
                    len(automatic_task_keys(v.get("tasks") or [])),
                    v.get("desc") or ""))
    return out


def get(key):
    from task_registry import automatic_task_keys

    preset = (load_all() or {}).get(key)
    if not isinstance(preset, dict):
        return preset
    return {**preset, "tasks": automatic_task_keys(preset.get("tasks") or [])}


# ======================================================================
# 三、套用 / 撤销
# ======================================================================

def apply(key, log=None):
    """★★ 套用预设：合并 params 到 `task_params.json`。

    Args:
        key: 预设 key（如 `"preset1"`）
        log: 日志回调

    Returns:
        `{"ok":, "key":, "tasks":, "params_changed":, "backup":, "msg":}
    """
    log = log or (lambda s: None)
    p = get(key)
    if not p:
        return {"ok": False, "msg": f"预设 {key} 不存在"}
    # ① 备份
    bak = ""
    try:
        if os.path.exists(PARAMS_FILE):
            shutil.copy2(PARAMS_FILE, BACKUP_FILE)
            bak = BACKUP_FILE
            log(f"  已备份 task_params.json -> {os.path.basename(BACKUP_FILE)}")
    except Exception as e:
        log(f"  备份失败 {type(e).__name__}")
    # ② 合并 params
    try:
        import task_config as TC
        cur = TC.load_params()
    except Exception:
        cur = {}
    changed = []
    for tk, tv in (p.get("params") or {}).items():
        if not isinstance(tv, dict):
            continue
        if tk not in cur or not isinstance(cur[tk], dict):
            cur[tk] = {}
        for pk, pv in tv.items():
            old = cur[tk].get(pk)
            if old != pv:
                changed.append(f"{tk}.{pk}: {old} -> {pv}")
                cur[tk][pk] = pv
    try:
        json.dump(cur, open(PARAMS_FILE, "w", encoding="utf-8"),
                  ensure_ascii=False, indent=1)
    except Exception as e:
        return {"ok": False, "msg": f"写参数失败 {type(e).__name__}"}
    for c in changed:
        log("  · " + c)
    log(f"  ★ 套用「{p.get('name')}」：{len(changed)} 项参数变更，"
        f"{len(p.get('tasks') or [])} 个任务")
    return {"ok": True, "key": key, "tasks": p.get("tasks") or [],
            "params_changed": changed, "backup": bak,
            "msg": f"已套用 {p.get('name')}"}


def revert(log=None):
    """★ 撤销上一次套用（从备份还原 `task_params.json`）。"""
    log = log or (lambda s: None)
    if not os.path.exists(BACKUP_FILE):
        return {"ok": False, "msg": "没有备份可还原"}
    try:
        shutil.copy2(BACKUP_FILE, PARAMS_FILE)
        log("  已从备份还原 task_params.json")
        return {"ok": True, "msg": "已还原"}
    except Exception as e:
        return {"ok": False, "msg": f"还原失败 {type(e).__name__}"}


# ======================================================================
# 四、渲染
# ======================================================================

def render_text(key):
    """渲染成给人看的说明文本（GUI 里显示用）。"""
    p = get(key)
    if not p:
        return f"预设 {key} 不存在"
    L = []
    L.append(f"{p.get('icon','')} {p.get('name')}  ({key})")
    L.append("")
    L.append(f"说明：{p.get('desc')}")
    L.append("")
    L.append("【来历】")
    for line in str(p.get("origin") or "").splitlines():
        L.append("  " + line)
    L.append("")
    L.append("【要点】")
    for n in (p.get("notes") or []):
        L.append("  · " + n)
    L.append("")
    L.append(f"【流程】{len(p.get('tasks') or [])} 个任务（按顺序）")
    for i, t in enumerate(p.get("tasks") or [], 1):
        L.append(f"  {i:2d}. {t}")
    L.append("")
    L.append(f"【参数覆盖】{len(p.get('params') or {})} 个任务")
    for tk, tv in (p.get("params") or {}).items():
        L.append(f"  {tk}: {tv}")
    return "\n".join(L)


def render_all():
    """全部预设的简报。"""
    L = ["=" * 68, "★ 日常预设一览", "=" * 68]
    for k, nm, ic, n, desc in list_presets():
        L.append(f"  {ic} {nm:<18} ({k})  {n} 个任务")
        L.append(f"      {desc}")
    return "\n".join(L)


if __name__ == "__main__":
    if len(sys.argv) >= 2:
        arg = sys.argv[1]
        if arg in ("-l", "--list"):
            print(render_all())
        elif arg == "--revert":
            print(revert(log=print))
        else:
            print(render_text(arg))
    else:
        print(render_all())
        print()
        print("用法: python daily_presets.py preset1     # 看详情")
        print("      python daily_presets.py -l          # 列全部")
        print("      python daily_presets.py --revert    # 撤销上次套用")
