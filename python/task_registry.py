#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""统一任务注册表 —— GUI 与 CLI 共用。

把散在 `nvshen_bot.TASKS`（19 个日常）与 `modes_new`（7 条新链路）里的任务
统一成带元数据的条目，供界面展示、分类勾选、逐个执行与回报结果。

## 条目结构

    Task(
        key        : 唯一英文标识（配置文件里用它记录勾选状态）
        name       : 显示名（中文）
        category   : 分类（资源/日常/战斗/活动/公会）
        probe      : 探测命令（查状态，不发消耗）或 None
        run        : callable(bot, ctx) -> TaskResult
        desc       : 说明
        need_team  : 是否需要战斗配置（界面上显示「战斗配置」列）
        default    : 默认是否勾选
    )

## 执行结果

    TaskResult(ok: bool, done: int, detail: str, replies: list)

约定：**所有任务都是「查到可领才动手」**，不盲发消耗包。
"""
import json
import os
import sys
import time

if not getattr(sys, "frozen", False):
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))


class TaskResult:
    """一次任务执行的结果。

    ★★ 三态语义（用户反馈「为什么一堆跳过，不应该是成功嘛」后细化）：
        `完成 N`  —— 真的做了 N 个动作（领到 N 项）
        `已就绪`  —— 检查过、确实没有可做的事（次数用完/无可领/已领过）
                     ★ 这是**正常**结果，不是失败
        `跳过`    —— 参数没配（如黑市没填商品）⇒ 需要用户去设置
        `失败`    —— 真错误（异常/断线）
    """

    def __init__(self, ok=False, done=0, detail="", replies=None,
                 skipped=False, idle=False, manual=False):
        self.ok = ok              # 是否成功
        self.done = done          # 实际执行了几个动作（领了几项）
        self.detail = detail      # 人话说明
        self.replies = replies or []   # 原始回包（供查证）
        self.skipped = skipped    # 是否因「无可领」跳过
        self.idle = idle          # ★ 是否「已就绪」（正常但无事可做）
        self.manual = manual      # 已确认需要手动选择；不等于任务已完成

    @property
    def status_text(self):
        if self.manual:
            return f"待手动（已完成 {self.done}）" if self.done else "待手动"
        if not self.ok and not self.skipped:
            return "失败"
        if self.idle:
            return "已就绪"
        if self.skipped:
            return "跳过"
        if self.done == 0:
            return "已就绪"
        return f"完成 {self.done}"

    def __repr__(self):
        return f"<TaskResult {self.status_text} {self.detail[:40]}>"


class Task:
    def __init__(self, key, name, category, run, probe=None, desc="",
                 need_team=False, default=True):
        self.key = key
        self.name = name
        self.category = category
        self.run = run
        self.probe = probe
        self.desc = desc
        self.need_team = need_team
        self.default = default

    def __repr__(self):
        return f"<Task {self.key} {self.name}>"


def task_result_kind(key, result):
    """Classify task outcomes without adding unlike counts or crediting previews."""
    if getattr(result, "manual", False):
        return "manual"
    if not getattr(result, "ok", False):
        return "unexecuted" if getattr(result, "skipped", False) else "failed"
    if getattr(result, "skipped", False):
        return "skipped"
    if key in ("resources", "bag", "gapscan") or (
            key == "pvp" and getattr(result, "done", 0) == 0
            and any(isinstance(row, dict) and row.get("kind") == "pvp-overview"
                    and row.get("confirmedQueries", 0) > 0 for row in getattr(result, "replies", []))) or (
            key in ("reset_daily", "reset_2day", "reset_3day", "reset_weekly", "reset_biweekly", "reset_season")
            and any(isinstance(row, dict) and row.get("kind") == "reset-query"
                    and row.get("confirmedQueries", 0) > 0 for row in getattr(result, "replies", []))):
        return "queried"
    if getattr(result, "idle", False) or getattr(result, "done", 0) == 0:
        return "ready"
    return "completed"


def task_result_counts(results):
    counts = dict.fromkeys(("completed", "ready", "queried", "skipped", "failed", "unexecuted"), 0)
    for key, result in results.items():
        kind = task_result_kind(key, result)
        counts[kind] = counts.get(kind, 0) + 1
    return counts


def task_result_summary(results):
    counts = task_result_counts(results)
    text = (f"完成 {counts['completed']} / 就绪 {counts['ready']}\n"
            f"跳过 {counts['skipped']} / 失败 {counts['failed']}\n"
            f"未执行 {counts['unexecuted']} / 查询 {counts['queried']}")
    if counts.get("manual"):
        text += f"\n待手动 {counts['manual']}"
    return text


MANUAL_ONLY_TASKS = frozenset({"guildrace"})
TASK_KEY_ALIASES = {"heroexpedit": "interstellar"}


def canonical_task_keys(keys):
    """Resolve saved aliases and avoid running grouped exploration twice."""
    keys = list(keys)
    grouped_exploration = "reset_2day" in keys
    result, seen = [], set()
    targets = set(TASK_KEY_ALIASES.values())
    for key in keys:
        current = TASK_KEY_ALIASES.get(key, key)
        if grouped_exploration and current in ("interstellar", "labyrinth"):
            continue
        if current in targets and current in seen:
            continue
        result.append(current)
        seen.add(current)
    return result


def automatic_task_keys(keys):
    """Preserve workflow order while excluding explicitly manual operations."""
    return [key for key in canonical_task_keys(keys) if key not in MANUAL_ONLY_TASKS]


# ============================================================
# 资源面板定义（10302 的字段 → 客户端显示名）
# ============================================================
RESOURCE_FIELDS = [
    ("gold", "鑽石"), ("gold_acc", "累計鑽石"), ("red_gold", "紅鑽"),
    ("coin", "金幣"), ("silver_coin", "銀幣"), ("energy", "派遣情報"),
    ("energy_max", "派遣情報上限"), ("guild", "公會貢獻"),
    ("hero_soul", "夥伴精魄"), ("hero_exp", "夥伴經驗"),
    ("star_point", "星命點"), ("star_hun", "星魂"),
    ("arena_cent", "競技幣"), ("arena_guesscent", "競猜幣"),
    ("cluster_guess_cent", "跨服競猜"), ("peak_guess_cent", "巔峰競猜"),
    ("sky_coin", "天界幣"), ("elite_coin", "精英幣"),
    ("holy_eqm_coin", "神器幣"), ("expedition_medal", "遠征勳章"),
    ("cluster_coin", "跨服幣"), ("secret_coin", "秘境幣"),
    ("home_coin", "家園幣"), ("skin_debris", "皮膚碎片"),
    ("hallow_refine", "聖物精煉"), ("feather_exchange", "羽毛"),
    ("brave_symbol", "勇者徽記"), ("friend_point", "友情點"),
    ("boss_point", "BOSS點"), ("activity", "活躍度"),
    ("recruit_hero", "普通招募券"), ("recruithigh_hero", "高級招募券"),
    ("acc_recruit_hero", "累計招募券"), ("favor_tool", "好感道具"),
    ("favor_times_tool", "好感次數"), ("play_video_tool", "看片次數"),
    ("play_point", "遊玩點"), ("max_play_point", "遊玩點上限"),
    ("predict_point", "預測點"), ("lev", "等級"), ("exp", "經驗"),
    ("fj_activity", "鳳姬活躍"), ("fish_coin", "星幣"), ("sea_coin", "火種結晶"),
]


def load_config():
    cfg_path = os.path.join(HERE, "config.json")
    return json.load(open(cfg_path, encoding="utf-8"))


def load_saved_choices():
    """读取上次勾选状态（gui_state.json），没有就返回空。"""
    p = os.path.join(HERE, "gui_state.json")
    if os.path.exists(p):
        try:
            with open(p, encoding="utf-8") as source:
                value = json.load(source)
            if isinstance(value, dict) and isinstance(value.get("checked"), list):
                value["checked"] = canonical_task_keys(value["checked"])
            return value
        except Exception:
            return {}
    return {}


def save_choices(checked, account=None):
    p = os.path.join(HERE, "gui_state.json")
    st = load_saved_choices()
    st["checked"] = sorted(checked)
    if account:
        st["account"] = account
    json.dump(st, open(p, "w", encoding="utf-8"), ensure_ascii=False, indent=1)
    return p


class _LiveCli:
    """★ 动态 cli 代理（重连安全）。

    ★ 为什么（真服测试抓到）：
        任务里常见写法 `cli = bot.cli` 会把 cli **存成局部变量**。
        但 `Runner.ensure_alive()` 断线重连是**原地替换 `bot.cli`** ⇒
        局部变量还指着旧 socket ⇒ 重连后任务照样
        `ConnectionAbortedError`（实测：日志显示「[重连] 成功」但任务仍失败）。

    ⇒ 用这个代理：每次访问属性都从 `bot.cli` 取**最新**的那个。
    """

    __slots__ = ("_bot",)

    def __init__(self, bot):
        object.__setattr__(self, "_bot", bot)

    def _cur(self):
        c = getattr(self._bot, "cli", None)
        if c is None:
            raise RuntimeError("bot.cli 为空（连接未建立）")
        return c

    def __getattr__(self, name):
        return getattr(self._cur(), name)

    def __setattr__(self, name, val):
        setattr(self._cur(), name, val)

    def __bool__(self):
        return getattr(self._bot, "cli", None) is not None
