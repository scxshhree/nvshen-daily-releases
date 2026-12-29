#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""任务参数定义 —— 让每个任务的参数**可配置**（参考工具的「日常设置」）。

## 为什么

参考工具（F:\\leixiaoyi）有 4 个设置对话框：
    配置对战方案 / 其他设置 / 因子关设置 / 日常设置

我之前的实现把参数**全部硬编码**在 task_runner 里：
```python
vals = {"fp_switch": 1, "dj_1": 1, "dj_2": 1, "dj_3": 0, ...}   # 写死
```

⇒ 用户无法调整「点金用哪档」「招募几次」「竞技场打几场」。
   本模块把参数抽出来，GUI 弹对话框编辑，task_runner 读取。

## 参数类型

    bool   复选框
    int    数字框（带 min/max）
    choice 下拉框（options=[(值, 标签), ...])
    text   单行文本
"""
import json
import os

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
PARAMS_FILE = os.path.join(HERE, "task_params.json")


# ============================================================
# 参数定义
# ============================================================
# 结构： {task_key: {"title": str, "params": [ {name, label, type, ...} ]}}
TASK_PARAMS = {
    "lucky": {
        "title": "幸運轉盤",
        "params": [
            {"name": "claim", "label": "领取已达标进度奖励", "type": "bool", "default": True},
            {"name": "max_claim", "label": "每轮最多领取", "type": "int",
             "default": 10, "min": 0, "max": 50},
            {"name": "dry_run", "label": "只查看不操作", "type": "bool", "default": False},
        ],
    },
    "fund": {
        "title": "成長基金",
        "params": [
            {"name": "max_claim", "label": "每轮最多领取", "type": "int",
             "default": 5, "min": 0, "max": 50},
            {"name": "dry_run", "label": "只查看不操作", "type": "bool", "default": False},
        ],
    },
    "vipgift": {
        "title": "特權商城",
        "params": [
            {"name": "dry_run", "label": "只查看不操作", "type": "bool", "default": False},
        ],
    },
    "7goal": {
        "title": "征戰日誌/魔盒秘密任務",
        "params": [
            {"name": "max_claim", "label": "每轮最多领取", "type": "int",
             "default": 5, "min": 0, "max": 50},
            {"name": "dry_run", "label": "只查看不操作", "type": "bool", "default": False},
        ],
    },
    "7goallev": {
        "title": "征戰日誌/魔盒秘密等級獎勵",
        "params": [
            {"name": "max_claim", "label": "每轮最多领取", "type": "int",
             "default": 5, "min": 0, "max": 50},
            {"name": "dry_run", "label": "只查看不操作", "type": "bool", "default": False},
        ],
    },
    "mainquest": {
        "title": "日常任務",
        "params": [
            {"name": "max_claim", "label": "每轮最多领取", "type": "int",
             "default": 5, "min": 0, "max": 50},
            {"name": "dry_run", "label": "只查看不操作", "type": "bool", "default": False},
        ],
    },
    "feat": {
        "title": "成就獎勵",
        "params": [
            {"name": "max_claim", "label": "每轮最多领取", "type": "int",
             "default": 5, "min": 0, "max": 50},
            {"name": "dry_run", "label": "只查看不操作", "type": "bool", "default": False},
        ],
    },
    "7day": {
        "title": "七天登陸",
        "params": [
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "yueka": {
        "title": "月卡",
        "params": [
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "dailygift": {
        "title": "每日禮包",
        "params": [
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "sign": {
        "title": "每日簽到",
        "params": [
            {"name": "dry_run", "label": "只查看不操作", "type": "bool", "default": False},
        ],
    },
    "mail": {
        "title": "郵件",
        "params": [
            {"name": "dry_run", "label": "只查看不操作", "type": "bool", "default": False},
        ],
    },
    "online": {
        "title": "線上獎勵",
        "params": [
            {"name": "dry_run", "label": "只查看不操作", "type": "bool", "default": False},
        ],
    },
    "dramabox": {
        "title": "副本通關獎勵",
        "params": [
            {"name": "dry_run", "label": "只查看不操作", "type": "bool", "default": False},
        ],
    },
    "ts": {
        "title": "升星免費獎勵",
        "params": [
            {"name": "dry_run", "label": "只查看不操作", "type": "bool", "default": False},
        ],
    },
    "actclaim": {
        "title": "活動未領獎勵",
        "params": [
            {"name": "free_pyramid", "label": "盛典祈願 · 仅首次免费",
             "type": "bool", "default": True},
            {"name": "self_select_choices", "label": "零元自选方案（JSON）",
             "type": "text", "default": ""},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    # ---------- 小助手 10980 ----------
    "helper": {
        "title": "小助手设置（10980）",
        "desc": "按保存选项执行；公会副本默认不扫荡，付费点金默认关闭",
        "params": [
            {"name": "fp_switch", "label": "自动赠领友情点",
             "type": "bool", "default": True},
            {"name": "dj_1", "label": "金币点金 · 免费档",
             "type": "bool", "default": True},
            {"name": "dj_2", "label": "金币点金 · 消耗 20 钻",
             "type": "bool", "default": False},
            {"name": "dj_3", "label": "金币点金 · 消耗 50 钻",
             "type": "bool", "default": False},
            {"name": "tower_sweep", "label": "通天塔扫荡次数",
             "type": "int", "default": 1, "min": 0, "max": 10},
            {"name": "guild_dun_sweep", "label": "公会副本扫荡次数",
             "type": "int", "default": 0, "min": 0, "max": 10},
            {"name": "guild_donate", "label": "公会捐献",
             "type": "bool", "default": True},
            {"name": "egg_switch", "label": "自动收取并鉴定科研箱",
             "type": "bool", "default": True},
            {"name": "dungeon_sweep_1", "label": "金币副本 扫荡次数",
             "type": "int", "default": 1, "min": 0, "max": 10},
            {"name": "dungeon_sweep_2", "label": "经验副本 扫荡次数",
             "type": "int", "default": 1, "min": 0, "max": 10},
            {"name": "dungeon_sweep_3", "label": "伙伴副本 扫荡次数",
             "type": "int", "default": 1, "min": 0, "max": 10},
            {"name": "dungeon_sweep_4", "label": "星舰副本 扫荡次数",
             "type": "int", "default": 1, "min": 0, "max": 10},
            {"name": "dungeon_sweep_5", "label": "芯片副本 扫荡次数",
             "type": "int", "default": 1, "min": 0, "max": 10},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 招募 ----------
    "recruit": {
        "title": "招募设置（23201）",
        "desc": "高招 1 次 + 普招 2 次；免费优先，用完自动改用券",
        "params": [
            {"name": "high_times", "label": "高级招募次数（group_id=300）",
             "type": "int", "default": 1, "min": 0, "max": 10},
            {"name": "normal_times", "label": "普通招募次数（group_id=100）",
             "type": "int", "default": 2, "min": 0, "max": 10},
            {"name": "friend_times", "label": "友情招募次数（group_id=200）",
             "type": "int", "default": 0, "min": 0, "max": 10},
            {"name": "allow_gold", "label": "允许用钻石（元宝）招募",
             "type": "bool", "default": False},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 快速作战 ----------
    "fastcombat": {
        "title": "快速作戰",
        "desc": "优先使用免费次数和道具，默认购买50钻档，不购买更高价格档",
        "params": [
            {"name": "times", "label": "执行次数",
             "type": "int", "default": 5, "min": 0, "max": 11},
            {"name": "stop_on_empty", "label": "次数用尽时视为「跳过」而非失败",
             "type": "bool", "default": True},
            {"name": "buy_50", "label": "购买50钻快速作戰",
             "type": "bool", "default": True},
        ],
    },

    # ---------- 竞技场 ----------
    "arena": {
        "title": "竞技场设置（20201/20203）",
        "desc": "20203 需 rid+srv_id+is_auto；对手列表每次刷新，须紧接着挑战",
        "params": [
            {"name": "times", "label": "挑战场次",
             "type": "int", "default": 3, "min": 1, "max": 10},
            {"name": "pick", "label": "选对手策略",
             "type": "choice", "default": "weakest",
             "options": [("weakest", "战力最低"), ("first", "列表第一个"),
                         ("highest", "战力最高")]},
            {"name": "is_auto", "label": "自动战斗",
             "type": "bool", "default": True},
            {"name": "daily_only", "label": "日常达标后停止",
             "type": "bool", "default": True},
            {"name": "max_buy", "label": "最多购买次数",
             "type": "int", "default": 0, "min": 0, "max": 3},
        ],
    },

    # ---------- 公会 Boss ----------
    "guildboss": {
        "title": "公会 Boss 设置（21300/21308）",
        "desc": "只补日常3次；默认允许每天第一次20钻扫荡，不购买后续涨价档。",
        "params": [
            {"name": "buy_limit", "label": "今日最多购买次数（首档20钻）",
             "type": "int", "default": 1, "min": 0, "max": 1},
            {"name": "times", "label": "挑战次数",
             "type": "int", "default": 3, "min": 1, "max": 6},
            {"name": "formation_type", "label": "阵容方案编号",
             "type": "int", "default": 0, "min": 0, "max": 30},
            {"name": "race_sweep", "label": "挑战后顺带用扫荡竞态（21317）",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 工会副本竞态 ----------
    "guildrace": {
        "title": "公会副本竞态设置（21317）",
        # ★★★ 默认走「日常逻辑」（用户指令原文）：
        #   「默认竞态2次打2x6，如果已经把免费的2次用掉了，
        #     就去花20钻石买一次次数，再竞态打一个1x6知道吧」
        "desc": "★ **日常逻辑**（默认）：\n"
                "  ① 免费次数 ≥2 ⇒ 竞态 **2 次 × 6 帧**（2x6）\n"
                "  ② 次数 =1    ⇒ 竞态 1 次 × 6 帧\n"
                "  ③ 次数 =0    ⇒ **花 20 钻买 1 次**（21312）"
                "→ 竞态 1 次 × 6 帧\n"
                "★ 买次数费用（`guild_dun_data.data_buy_count`）："
                "首档 20 钻，之后 30/40/60",
        "params": [
            {"name": "frames", "label": "单段塞入帧数（默认 6）",
             "type": "int", "default": 6, "min": 2, "max": 64},
            {"name": "allow_buy", "label": "★ 次数为 0 时花钻买 1 次",
             "type": "bool", "default": True},
            {"name": "max_buy", "label": "最多买几次",
             "type": "int", "default": 1, "min": 0, "max": 4},
            {"name": "wait_ms", "label": "收包等待（毫秒）",
             "type": "int", "default": 25000, "min": 3000, "max": 60000},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    # ★★★ 万灵图谱（图腾）抽卡 —— 协议从 MuMu 抓包实测
    "totem": {
        "title": "萬靈圖譜（圖騰抽卡）",
        "desc": "主題活動 → 萬靈圖譜。图卡单抽1个、十连10个；"
                "鑽石单抽300、十连2700。兑换日不招募。",
        "params": [
            {"name": "times", "label": "每轮抽取",
             "type": "choice", "default": 1, "options": [(0, "不抽"), (1, "单抽"), (10, "十连")]},
            {"name": "rounds", "label": "最多轮数", "type": "int", "default": 1, "min": 0, "max": 20},
            {"name": "use_type", "label": "消耗类型",
             "type": "choice", "default": 1, "options": [(1, "圖卡"), (2, "鑽石")]},
            {"name": "allow_items", "label": "使用现有圖卡", "type": "bool", "default": False},
            {"name": "allow_diamonds", "label": "允许消耗鑽石", "type": "bool", "default": False},
            {"name": "max_diamonds", "label": "本轮鑽石总预算",
             "type": "int", "default": 0, "min": 0, "max": 100000},
            {"name": "dry_run", "label": "只查看不抽",
             "type": "bool", "default": True},
        ],
    },

    # ★★★ 星神殿 —— 协议 30904
    "stargod": {
        "title": "星神殿（屬性加成）",
        "desc": "★ **协议 30904**（MuMu 抓包实测）：空 body，返回 `partner_list`。\n"
                "  界面：主界面「**星神殿**」图标\n"
                "  等级 237，楼层 4階/5階/6階，星魂 19/30",
        "params": [],
    },

    # ★★★ 星神降臨（星神殿「升級」= 星神抽卡）—— 协议 30200
    "stargodup": {
        "title": "星神殿",
        "desc": "30900 查询等级和待领輝光星石；30901 领奖；30902 按原生配置消耗材料升级。",
        "params": [
            {"name": "claim", "label": "领取已有輝光星石", "type": "bool", "default": True},
            {"name": "upgrade", "label": "消耗輝光星石升级", "type": "bool", "default": True},
            {"name": "rounds", "label": "升级次数",
             "type": "int", "default": 1, "min": 0, "max": 20},
            {"name": "dry_run", "label": "只查看不升级",
             "type": "bool", "default": True},
        ],
    },

    # ★★★ 星神降臨（星願召喚抽卡）—— 协议 29702
    "wish": {
        "title": "模因祈願",
        "desc": "模因祈願。火種源单抽1个、十连10个；"
                "鑽石单抽150、十连1500。不会自动改用另一种消耗。",
        "params": [
            {"name": "times", "label": "每轮抽取",
             "type": "choice", "default": 1, "options": [(0, "不抽"), (1, "单抽"), (10, "十连")]},
            {"name": "use_type", "label": "消耗类型",
             "type": "choice", "default": 1, "options": [(1, "火種源"), (2, "鑽石")]},
            {"name": "allow_items", "label": "使用现有火種源", "type": "bool", "default": False},
            {"name": "allow_diamonds", "label": "允许消耗鑽石", "type": "bool", "default": False},
            {"name": "max_diamonds", "label": "本轮鑽石总预算",
             "type": "int", "default": 0, "min": 0, "max": 100000},
            {"name": "rounds", "label": "重复轮数",
             "type": "int", "default": 1, "min": 0, "max": 20},
            {"name": "dry_run", "label": "只查看不抽",
             "type": "bool", "default": True},
        ],
    },

    # 無盡試煉: actual current hall entry, not the older Lua comment.
    "endless2": {
        "title": "無盡試煉",
        "desc": "默认只核验日常参与，后续战斗由服务端进行，不等待全部波次。\n"
                "★ **三要素**：\n"
                "  ① **阵法 `formation_type` 必须是 1~6**\n"
                "     （`formation_data.lua`：1尖峰/2分兵/3推進/4壓陣/5掠陣/6守護）\n"
                "     传 7/8/9/34/36/93 ⇒ 「相關陣法不存在或未激活」\n"
                "  ② **`pos_info` 的 `owner_id` 必须统一**\n"
                "     （混搭 ⇒ 「支援夥伴不存在」）\n"
                "  ③ **伙伴 `camp_type` 匹配 `select_type` + `bid` 去重**\n"
                "     （select_type=3 ⇒ 暴風隊 camp_type=3；重复 bid ⇒ 「不能上陣重複夥伴」）\n"
                "  ⇒ `23901` code=1 被接受，**战斗由服务器下发（不给跳过）**",
        "params": [
            {"name": "formation", "label": "阵法（1尖峰 2分兵 3推進 4壓陣 5掠陣 6守護）",
             "type": "int", "default": 1, "min": 1, "max": 6},
            {"name": "want", "label": "上陣伙伴数",
             "type": "int", "default": 5, "min": 1, "max": 5},
            {"name": "wait_seconds", "label": "完整战斗追踪时限（仅关闭日常模式时使用）",
             "type": "int", "default": 180, "min": 20, "max": 7200},
            {"name": "battle_speed", "label": "战斗倍速上限",
             "type": "int", "default": 3, "min": 1, "max": 3},
            {"name": "daily_only", "label": "仅完成日常参与",
             "type": "bool", "default": True},
            {"name": "dry_run", "label": "只查看不挑战",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 四个秘境 ----------
    "gemrealm": {
        "title": "宝石秘境设置（30700~30707）",
        "desc": "试炼之门 id=6，60 级开启。开放时间周一 8:00 ~ 周日 23:00。"
                "★ 无 20027 战斗握手（is_skip=true）。"
                "★★ **占领 vs 掠夺**（同一个 `30703`，靠 `rob_type` 区分）：\n"
                "   · `rob_type=2` **占领**（抢收益并占领）\n"
                "   · `rob_type=1` **掠夺**（只抢收益，不占位）",
        "params": [
            {"name": "list_players", "label": "★ 列出玩家列表（外显名 + nemesis_id）",
             "type": "bool", "default": True,
             "hint": "扫 5 房，列出被占坑的玩家；把 nemesis_id 填到下面就能锁头"},
            {"name": "tiers", "label": "★ 只打哪些等级的坑（逗号分隔）",
             "type": "str", "default": "",
             "hint": "填 高级,中级,初级（或 高級,中級,普通）；留空=不限"},
            {"name": "nemesis_id", "label": "★ 只打这个仇人 id（rid）",
             "type": "int", "default": 0, "min": 0,
             "hint": "填玩家的 rid；0=不限。30706 回包里的 rid 字段"},
            {"name": "nemesis_name", "label": "★ 只打这个仇人名字（子串匹配）",
             "type": "str", "default": "",
             "hint": "填玩家名（可部分匹配）；留空=不限"},
            {"name": "max_act", "label": "最多占领/掠夺几次",
             "type": "int", "default": 1, "min": 0, "max": 20},
            {"name": "scan_max", "label": "最多查几个坑位详情（30706）",
             "type": "int", "default": 80, "min": 1, "max": 200},
            {"name": "do_occupy", "label": "★ 占领矿位（30703 type=2）",
             "type": "bool", "default": False},
            {"name": "do_rob", "label": "掠夺（30703 type=1）",
             "type": "bool", "default": False},
            {"name": "buy_rob", "label": "买掠夺次数（30701，每日上限4）",
             "type": "bool", "default": False},
            {"name": "max_buy", "label": "本次最多购买次数",
             "type": "int", "default": 0, "min": 0, "max": 4,
             "hint": "必须同时启用购买；0表示禁止购买"},
            {"name": "show_detail", "label": "查坑位详情（30706，仅查看）",
             "type": "bool", "default": False},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    # ---------- 遺跡探索（25200-25231，48 章） ----------
    # ---------- 盛典活動（元宵冒險，24810-24812） ----------
    "festival": {
        "title": "盛典活躍挑戰设置",
        "desc": "只领取当前活动已完成、未过期的免费任务奖励，不额外挑战或花钻。",
        "params": [
            {"name": "max_claim", "label": "最多提交几条",
             "type": "int", "default": 60, "min": 0, "max": 200},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 活動總領獎（三套协议一次跑完） ----------
    # ---------- 禮包碼兌換（10945） ----------
    "giftcode": {
        "title": "禮包碼兌換设置",
        "desc": "兑换已提供的礼包码；已领取、拒绝与结果未知分别显示。奖励以服务端实际发放为准。",
        "params": [
            {"name": "codes", "label": "额外码（逗号分隔，可空）",
             "type": "str", "default": ""},
            {"name": "codes_file", "label": "码表文件（可空）",
             "type": "str", "default": ""},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": True},
        ],
    },

    # ---------- 每日點金 ----------
    "goldtouch": {
        "title": "每日點金设置",
        "desc": "只领取免费次数，每次领取后独立复查；每日 0:00、9:00、19:00 刷新。",
        "params": [
            {"name": "do_base", "label": "领取免费次数",
             "type": "bool", "default": True},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 跨服天梯（每周六0点-周日23点） ----------
    "crossladder": {
        "title": "跨服天梯设置",
        "desc": "通常周六至周日开放，当前状态以服务端为准。\n"
                "只使用现有挑战次数，从排名更高的非本人对手中优先挑战低战力。\n"
                "每场必须收到结算并独立复查次数和排名；不把挑战受理当胜利。\n"
                "不买次数、不刷新对手、不使用随机挑战、不更改阵容。\n"
                "停止、连接变化或结果未知后，不重发挑战。",
        "params": [
            {"name": "times", "label": "本次最多挑战场数（仅用现有次数）",
             "type": "int", "default": 10, "min": 1, "max": 20},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 跨服競技（周二/四/六） ----------
    "crossarena": {
        "title": "跨服競技设置（25600~25608）",
        "desc": "★ 用户要求：「自动打周二，周四，周六跨服竞技的，"
                "不用管输赢，打满5次就行了，拿那个宝箱」\n"
                "**开放时间**（`arena_cluster_data.lua` "
                "`season_time={2,4,6}`）：**周二 / 周四 / 周六**\n"
                "**开启条件**：玩家 105 级 + 世界等级 110 级\n"
                "**次数宝箱**（`data_daily_award`）：\n"
                "  1 次 → 勇者印記×100\n"
                "  3 次 → 勇者印記×200\n"
                "  5 次 → 勇者印記×200 **+ 高級芯核×1** ★\n"
                "`item 30` = **勇者印記**（跨服积分商店兑换稀有5星伙伴/皮肤）\n"
                "只补足当天累计目标，不计输赢；已领宝箱不重复领。\n"
                "每次消耗现有挑战券 3 张，不买券、不翻付费牌、不改阵容。\n"
                "按本赛季挑战次数判断是否可跳过，未解锁则正常读取战斗。\n"
                "挑战后复查今日次数，领奖后复查已领档位；结果未知即停止，不重发。",
        "params": [
            {"name": "times", "label": "今日累计目标（默认5，已打次数计入）",
             "type": "int", "default": 5, "min": 1, "max": 5},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    # ==================================================================
    # ★★★ A 批次：PVP 三玩法
    #   ★ 三个任务的 dry_run 默认 **True**（写操作必须显式开）
    #   ★ 都带 times（打几次）/ buy（要不要买次数）
    #   ★★ 白名单硬生效：挑对手前过 `whitelist`（别打自己人）
    # ==================================================================

    # ---------- 组队竞技场（合纵连横，周五12点组队 / 周六0点挑战） ----------
    "arenateam": {
        "title": "组队竞技场设置（27220~27256）",
        "desc": "★ 合纵连横 **组队竞技场**，`arena_team_data.lua` 原文：\n"
                "  `open_lev=70`（70级开启）\n"
                "  `start_team_time={5,12,0}` → **周五 12:00 开组队**\n"
                "  `start_match_time={6,0,0}` → **周六 00:00 开挑战**\n"
                "  `end_time={7,23,0}` → 周日 23:00 关闭；"
                "`end_settlement_time={7,23,40}` 结算发奖\n"
                "  次数：初始 3 次、上限 6 次、**每 2 小时恢复 1 次**\n"
                "  组队要 **3 人**且**队长**才能报名（`27240`）\n"
                "**协议**：27220 查主界面 → 27251 匹配对手 → "
                "**27252 {tid,srv_id,is_auto} 挑战** → 27223 排行 → "
                "**27224 {id} 领宝箱**；27250 刷新对手\n"
                "`state`：0=排行榜期 / 1=組隊期 / 2=**挑戰期** / "
                "3=上賽季排行 / 4=結算期\n"
                "★★ **白名单**：对手是队伍，`rival_list[].team_members[]` "
                "里**任一人**是自己人就整队跳过 → `27250` 刷新换一批\n"
                "★ 实测（2026-10-19 周一）：`state=3`、`27250` 回"
                "「當前沒有隊伍」⇒ 任务友好返回「未开放」",
        "params": [
            {"name": "times", "label": "打几次（默认3，次数靠2小时恢复）",
             "type": "int", "default": 3, "min": 1, "max": 6},
            {"name": "dry_run", "label": "只查看不操作（★ 默认开，确认后再关）",
             "type": "bool", "default": True},
            {"name": "buy", "label": "次数用完买次数（本玩法无买次数协议，占位）",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 多人竞技（多人擂臺，55级 / 每天2免费+2付费） ----------
    "arenamany": {
        "title": "多人竞技设置（29000~29035）",
        "desc": "★ **多人擂臺**（`holiday_arena_team_data.lua` 原文）：\n"
                "  `team_open_lev=55`（55级开启）\n"
                "  `team_battle_free=2` **每天 2 次免费**\n"
                "  `team_battle_pay=2`  **每天 2 次付费**\n"
                "  「三局兩勝制」「至多邀請 1 名其它玩家組隊」\n"
                "**协议**：29000 查 → **29016 匹配**（拿 atk/def 两队）→ "
                "**29019 {pos_info:[{rid,sid,pos}]} 发起战斗** → "
                "29025 排行 / 29026 战报 / **29031 {id} 领宝箱** / "
                "29030 买挑战次数\n"
                "★★ **白名单**：`29016` 攻守**双方**任一队员是自己人 ⇒ "
                "不发 29019，改发 `29017` 刷新换对手\n"
                "★ 实测（2026-10-19，ns_472 + ns_414 三个号）：\n"
                "  `29000 -> state=0, count=0, end_time=0`\n"
                "  `29016 -> {\"code\":0,\"msg\":\"活動未開啟\"}`\n"
                "  `29025 -> {rank:0}`　`29026 -> 0 条`\n"
                "  ⇒ 限时活动，没开任务友好返回（不硬打）",
        "params": [
            {"name": "times", "label": "打几次（默认2=每天免费次数）",
             "type": "int", "default": 2, "min": 1, "max": 4},
            {"name": "dry_run", "label": "只查看不操作（★ 默认开，确认后再关）",
             "type": "bool", "default": True},
            {"name": "buy", "label": "次数用完买次数（29030，付费 2 次）",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 精英赛（序列排位/段位賽，90级 / 每日3免费+5可买） ----------
    "elitematch": {
        "title": "序列段位",
        "desc": "只使用现有次数，允许挑战自己的镜像；未确认的战斗先查战报，不重复发起。",
        "params": [
            {"name": "times", "label": "本次最多挑战场数",
             "type": "int", "default": 3, "min": 0, "max": 10},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
            {"name": "buy", "label": "购买次数（需游戏内手动操作）",
             "type": "bool", "default": False},
        ],
    },

    "festivalclaim": {
        "title": "活動總領獎设置",
        "desc": "领取盛典活躍挑戰、当前活动免费奖励和掛機獎勵；逐项复查，不购买或重复发送。",
        "params": [
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
            {"name": "do_festival", "label": "领盛典活躍挑戰",
             "type": "bool", "default": True},
            {"name": "do_holiday", "label": "领当前活动免费奖励",
             "type": "bool", "default": True},
            {"name": "do_hook", "label": "领掛機獎勵",
             "type": "bool", "default": True},
        ],
    },

    "heavenruins": {
        "title": "遺跡探索设置（25200~25231）",
        # ★ 名字出处：`dailyplay_data.data_exerciseactivity[8].name="遺跡探索"`
        "desc": "★ 游戏里叫「**遺跡探索**」（试炼之门 id=8，105 级开启）。\n"
                "**共 48 章**（真服实测 chapter_info 长度=48）。\n"
                "★★★ **只抽免费**：以服务端剩余免费次数为准，共享冷却不重复抽。"
                "优先已开启的戰爭女神，用完就停，**绝不用元宝/道具抽**。",
        "params": [
            {"name": "claim_award", "label": "★ 领章节奖励（25215）",
             "type": "bool", "default": True},
            {"name": "claim_progress", "label": "领取已达标祈禱进度奖",
             "type": "bool", "default": True},
            {"name": "max_claim", "label": "本轮最多领取档位",
             "type": "int", "default": 144, "min": 0, "max": 200},
            {"name": "free_draw", "label": "★ 免费抽神裝（25217，只用免費）",
             "type": "bool", "default": True},
            {"name": "max_draw", "label": "最多抽几组",
             "type": "int", "default": 2, "min": 0, "max": 6},
            {"name": "sweep", "label": "扫荡 3 星关（25208）",
             "type": "bool", "default": False},
            {"name": "max_sweep", "label": "最多扫几关",
             "type": "int", "default": 3, "min": 0, "max": 20},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    "heaven": {
        "title": "天界副本设置（25200~25232）",
        "desc": "游戏内为遺跡探索。领取已达标章节奖及祈禱进度奖，仅免费祈禱；"
                "从章节明细确认三星关后使用已有次数扫荡，不购买、不改阵容。",
        "params": [
            {"name": "do_challenge", "label": "新关挑战（需在游戏内手动操作）",
             "type": "bool", "default": False},
            {"name": "sweep", "label": "扫荡 3 星关（25208）",
             "type": "bool", "default": False},
            {"name": "max_sweep", "label": "最多扫荡几关",
             "type": "int", "default": 3, "min": 0, "max": 20},
            {"name": "claim", "label": "领章节星级奖（25215）",
             "type": "bool", "default": True},
            {"name": "claim_progress", "label": "领取已达标祈禱进度奖",
             "type": "bool", "default": True},
            {"name": "max_claim", "label": "本轮最多领取档位",
             "type": "int", "default": 144, "min": 0, "max": 200},
            {"name": "free_draw", "label": "仅免费祈禱",
             "type": "bool", "default": True},
            {"name": "max_draw", "label": "本轮最多免费祈禱组数",
             "type": "int", "default": 2, "min": 0, "max": 6},
            {"name": "buy_count", "label": "购买次数（需在游戏内手动操作）",
             "type": "bool", "default": False},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "element": {
        "title": "陣營秘境",
        "desc": "90级开启。按本关最低阵营人数搭配六人队；保留对应秘境的神器设置。"
                "战败停止，未知结果不重试。扫荡只在已通关至少10关后执行。",
        "params": [
            {"name": "challenge", "label": "挑战下一关",
             "type": "bool", "default": True,
             "hint": "满足本关阵营最低人数，其余位置补入高战力伙伴"},
            {"name": "max_fight", "label": "本次最多挑战几关",
             "type": "int", "default": 10, "min": 0, "max": 20},
            {"name": "max_challenge", "label": "最多挑战几个阵营",
             "type": "int", "default": 5, "min": 0, "max": 5},
            {"name": "skip_animation", "label": "跳过战斗动画",
             "type": "bool", "default": True},
            {"name": "sweep", "label": "扫荡已通关关卡",
             "type": "bool", "default": False},
            {"name": "max_sweep", "label": "最多扫荡几个",
             "type": "int", "default": 5, "min": 0, "max": 20},
            {"name": "buy_count", "label": "允许购买挑战次数",
             "type": "bool", "default": False},
            {"name": "buy_limit", "label": "本次最多购买次数",
             "type": "int", "default": 0, "min": 0, "max": 8},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "mallbuy": {
        "title": "商城買物（周常）",
        "params": [
            {"name": "dry_run", "label": "只查看不购买", "type": "bool", "default": False},
            {"name": "allow_tokens", "label": "允许现有公會貢獻、競技幣、秘境幣购买", "type": "bool", "default": True},
            {"name": "allow_unlimited", "label": "竞技商店碎片每周购买1份", "type": "bool", "default": False},
            {"name": "max_total", "label": "本轮最多购买份数", "type": "int", "default": 11, "min": 0, "max": 12},
        ],
    },
    "mallbuy_daily": {
        "title": "商城買物（每日）",
        "params": [
            {"name": "dry_run", "label": "只查看不购买", "type": "bool", "default": False},
            {"name": "allow_diamonds", "label": "允许鑽石购买高級芯核", "type": "bool", "default": False},
            {"name": "max_diamonds", "label": "鑽石预算", "type": "int", "default": 0, "min": 0, "max": 25},
            {"name": "max_total", "label": "本轮最多购买份数", "type": "int", "default": 1, "min": 0, "max": 1},
        ],
    },
    "valentine": {
        "title": "限時世界 BOSS",
        "desc": "自动匹配当前开放的限时 BOSS，沿用专属阵容。单项默认不购买；一键日常按日常补买设置执行。",
        "params": [
            {"name": "daily_buy", "label": "一键日常补买（最多 400 鑽石）", "type": "bool", "default": True},
            {"name": "skip_after_first", "label": "首场后允许跳过", "type": "bool", "default": True},
            {"name": "max_fights", "label": "本轮最多挑战", "type": "int", "default": 2, "min": 0, "max": 4},
            {"name": "allow_buy", "label": "允许鑽石购买次数", "type": "bool", "default": False},
            {"name": "max_buy", "label": "本轮最多购买", "type": "int", "default": 0, "min": 0, "max": 2},
            {"name": "max_diamonds", "label": "购买鑽石预算", "type": "int", "default": 0, "min": 0, "max": 400},
            {"name": "dry_run", "label": "只查看不操作", "type": "bool", "default": False},
        ],
    },
    "bossrealm": {
        "title": "BOSS秘境",
        "params": [
            {"name": "realm", "label": "秘境", "type": "choice", "default": 0,
             "options": [(0, "当前开放秘境"), (1, "物理秘境"), (2, "異能秘境"), (3, "均衡秘境")]},
            {"name": "max_fights", "label": "本轮最多挑战", "type": "int", "default": 2, "min": 0, "max": 2},
            {"name": "challenge", "label": "使用现有次数挑战", "type": "bool", "default": True},
            {"name": "claim", "label": "领取已击败领主奖励", "type": "bool", "default": True},
            {"name": "dry_run", "label": "只查看不操作", "type": "bool", "default": False},
        ],
    },
    "guildsecret": {
        "title": "公會秘境",
        "desc": "只用现有次数参与当前讨伐，按已有伤害扫荡并领取已达标阶段奖，不购买次数。"
                "开启讨伐会消耗公会共享活跃，必须明确领主并额外确认；不自动替公会选领主。",
        "params": [
            {"name": "start", "label": "允许设置新讨伐",
             "type": "bool", "default": False},
            {"name": "boss_id", "label": "明确领主ID（0=不代选）",
             "type": "int", "default": 0, "min": 0, "max": 95050},
            {"name": "allow_guild_spend", "label": "确认消耗公会共享活跃开启",
             "type": "bool", "default": False},
            {"name": "challenge", "label": "挑战 Boss（26802）",
             "type": "bool", "default": False},
            {"name": "sweep", "label": "已有伤害记录时优先扫荡",
             "type": "bool", "default": True},
            {"name": "claim", "label": "领取已达标阶段奖励",
             "type": "bool", "default": True},
            {"name": "pursue", "label": "领主击败后仍消耗次数追击",
             "type": "bool", "default": False},
            {"name": "max_actions", "label": "本轮最多参与次数",
             "type": "int", "default": 2, "min": 0, "max": 4},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    # ---------- P0 缺口（COVERAGE.md + 复测验证）----------
    "donate": {
        "title": "公会捐献设置（13523/13524/13574）",
        "desc": "每天最多一次金幣捐獻；宝箱只领取达标且未领取的档位，操作后独立复查。",
        "params": [
            {"name": "do_donate", "label": "执行捐献（13524）",
             "type": "bool", "default": False},
            {"name": "claim", "label": "领捐献宝箱（13574）",
             "type": "bool", "default": True},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "stonedun": {
        "title": "日常副本设置（13030~13032）",
        # ★★★ 名字统一用 **C 端原文**（用户要求）
        #   出处①：`game/stone_dungeon/view/stone_dungeon_window.lua:35`
        #          `:setString(TI18N("日常副本"))`
        #   出处②：`game/activity/view/helper_panel.lua:145-151`
        #          小助手「日常副本模块」面板的 5 个开关标题
        #   出处③：`config/source_data.lua:59-63`（evt_dun_stone 产出表，
        #          等级门 15/18/20/17/70 与 data_type_open 完全一致）
        "desc": "★ 游戏里叫「**日常副本**」。6 种副本（名字用 C 端原文）：\n"
                "    **金幣副本**(15级) / **經驗副本**(17级) / "
                "**夥伴副本**(18级) / **星艦副本**(20级) / "
                "**芯片副本**(70级) / **星神副本**\n"
                "星神副本默认用满当前VIP可用次数，付费每次100鑽石；其他副本仅用2次免费。\n"
                "    依据通关列表和当前战力选关；付费只扫已通关关卡，并遵守每日钻石预算。"
                "异常停止并保留待办，不把失败记成次数用完。",
        "params": [
            {"name": "star_full", "label": "星神副本扫荡拉满（含100鑽石/次付费）",
             "type": "bool", "default": True},
            {"name": "clear_free", "label": "活跃达标后，一键日常仍扫荡免费次数",
             "type": "bool", "default": True},
            {"name": "sweep", "label": "★ 扫荡已通关的（13032）",
             "type": "bool", "default": True},
            {"name": "do_challenge", "label": "★ 没开扫荡时打新关（13031 挑战）",
             "type": "bool", "default": True},
            {"name": "max_sweep", "label": "最多轮数（每轮各类型至多1次，0只查看）",
             "type": "int", "default": 6, "min": 0, "max": 12},
            {"name": "dun_id", "label": "兼容字段（固定1，不参与发包）",
             "type": "int", "default": 1, "min": 1, "max": 1},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "training": {
        "title": "训练营设置（27600~27603）",
        # ★★★ 纠正（用户指出）：
        #   「training 训练营 **无用功能**，提交阵容请到伙伴界面，
        #     右上角那个阵容去提交，这里算是新手教程，没啥用」
        "desc": "⚠️ **这个功能没什么用**（用户确认）—— 它只是**新手教程**。"
                "★ **要提交阵容请去「伙伴」界面，右上角那个「阵容」**。"
                "本任务保留只为完整性，默认不勾选。",
        "params": [
            {"name": "fight", "label": "挑战（27601）",
             "type": "bool", "default": False},
            {"name": "max_fight", "label": "最多挑战几关",
             "type": "int", "default": 3, "min": 0, "max": 8},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": True},
        ],
    },
    "primus": {
        "title": "名人堂设置",
        "desc": "排名达标后最多挑战一场；默认保留已有神位及称号",
        "params": [
            {"name": "fight", "label": "挑战（20702）",
             "type": "bool", "default": False},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
            {"name": "target_pos", "label": "目标神位（0 自动，1 至 6 指定）",
             "type": "int", "default": 0, "min": 0, "max": 6},
            {"name": "allow_replace", "label": "允许替换已有神位（须指定目标）",
             "type": "bool", "default": False},
        ],
    },
    "hallows": {
        "title": "聖器",
        "desc": "领取已完成的聖器及幻化任务奖励，不激活、升级或消耗材料",
        "params": [
            {"name": "submit", "label": "提交已完成任务",
             "type": "bool", "default": True},
            {"name": "max_claim", "label": "本轮提交上限",
             "type": "int", "default": 24, "min": 0, "max": 50},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    "pvp": {
        "title": "競技总览（競技場、精英賽、跨服天梯、公會戰）",
        "desc": "当前开放状态以服务端为准。开启挑战后每类至多一场，"
                "使用现有次数及阵容；不购买次数，不自动领取奖励。",
        "params": [
            {"name": "fight", "label": "每类最多挑战一场",
             "type": "bool", "default": False},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    # ---------- P1 缺口（probe_p1 实测）----------
    "guildbox": {
        "title": "公會寶箱设置",
        "desc": "公會戰宝箱与派遣奖励均复查实际归属或订单消失；"
                "公會副本增益和购买默认关闭，未知结果不重试。",
        "params": [
            {"name": "claim_war", "label": "领公会战宝箱（24221）",
             "type": "bool", "default": True},
            {"name": "claim_voyage", "label": "派遣一鍵領取",
             "type": "bool", "default": True},
            {"name": "add_buff", "label": "加公会Buff（21305）",
             "type": "bool", "default": False},
            {"name": "buy_count", "label": "买公会副本次数（21312）",
             "type": "bool", "default": False},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "homeworld": {
        "title": "家园设置（26001~26021，取自 homeworld_controller.lua）",
        "desc": "协议出处：src_lua/game/homeworld/homeworld_controller.lua "
                "第 25-45 行 registerProtocals()，共 21 条。"
                "26004 形象 = 家园总开关（is_finish=1 才开通）→ "
                "26013 套装奖励 → 26014 领取 / 26016 领家园币 / "
                "26001 房间 / 26003 串门。"
                "★ 真服实测：26004/26009/26010/26013/26019/26020 有回包；"
                "26001 未开通时无回包；26016/26021/26002 回业务门。"
                "★ 开通前置 = 完成【日常任務-進階歷練】领「神秘禮物」，"
                "不是等级（open_lev=70 只是客户端检查）。"
                "★ 26013 回包没有 status 字段，可领档位按 collect 件数判定"
                "（套装 cfg 101~504 需 3/6/10/16 件）。",
        "params": [
            {"name": "claim", "label": "领套装奖励（26014）",
             "type": "bool", "default": True},
            {"name": "claim_coin", "label": "领家园币（26016）",
             "type": "bool", "default": True},
            {"name": "visit", "label": "随机串门（26009→26003，只读）",
             "type": "bool", "default": False},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "guildwar": {
        "title": "公會戰设置",
        "desc": "本期宝箱每人仅一次；出战等待结算并复查次数和据点星数，"
                "未知结果不重试，不自动改打废墟。",
        "params": [
            {"name": "claim_box", "label": "领公会战宝箱（24220→24221）",
             "type": "bool", "default": True},
            {"name": "fight", "label": "出战（24202，需开战中）",
             "type": "bool", "default": False},
            {"name": "difficulty", "label": "攻打难度（1简单/2普通/3困难）",
             "type": "int", "default": 1, "min": 1, "max": 3},
            {"name": "max_fight", "label": "最多打几次",
             "type": "int", "default": 1, "min": 0, "max": 2},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "halidom": {
        "title": "徽章",
        "desc": "注能按原生当前等级消耗金币、对应阵营能量，逐次复查经验等级与消耗。"
                "激活和进阶需要在游戏内选取伙伴，不自动选卡或发送空名单。",
        "params": [
            {"name": "do", "label": "执行注能（消耗金币及能量）",
             "type": "bool", "default": False},
            {"name": "times", "label": "本次最多注能几次（防烧光能量+铜钱）",
             "type": "int", "default": 20, "min": 0, "max": 200},
            {"name": "per_id", "label": "单个徽章最多连点几次",
             "type": "int", "default": 6, "min": 0, "max": 50},
            {"name": "unlock", "label": "激活（需游戏内选卡，自动执行将停止）",
             "type": "bool", "default": False},
            {"name": "advance", "label": "进阶（需游戏内选卡，自动执行将停止）",
             "type": "bool", "default": False},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": True},
        ],
    },

    "friendenergy": {
        "title": "好友友情點设置",
        "desc": "每日必做。13317 一键赠送领取 / 13334 全部同意申请",
        "params": [
            {"name": "onekey", "label": "一键赠送领取（13317）",
             "type": "bool", "default": True},
            {"name": "agree", "label": "全部同意申请（13334）",
             "type": "bool", "default": True},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "homepet": {
        "title": "萌寵",
        "desc": "按当前通知编号处理并独立复查，不喂食、购买或改变行囊",
        "params": [
            {"name": "claim", "label": "领事件奖励（26106）",
             "type": "bool", "default": True},
            {"name": "max_events", "label": "本轮最多处理事件",
             "type": "int", "default": 6, "min": 0, "max": 50},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    # ---------- P1/P2 剩余（probe_p2/probe_p3 实测）----------
    "battlepass": {
        "title": "战令一键领设置",
        "desc": "领取已达标奖励；钻石初级开通受收益与预算限制，不现金充值或抽奖",
        "params": [
            {"name": "claim", "label": "一键领取",
             "type": "bool", "default": True},
            {"name": "meme_only", "label": "僅處理模因戰令",
             "type": "bool", "default": False},
            {"name": "unlock_profitable", "label": "鑽石開通即回本初級戰令",
             "type": "bool", "default": True},
            {"name": "allow_meme_resources", "label": "模因戰令初級資源",
             "type": "bool", "default": True},
            {"name": "max_unlock_cost", "label": "每項開通鑽石上限",
             "type": "int", "default": 200, "min": 0, "max": 10000},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "vediolike": {
        "title": "錄像館",
        "desc": "每日最多点赞3次，逐次核验当天次数；收藏按开关执行并复查，不播放录像",
        "params": [
            {"name": "like", "label": "点赞（19903）",
             "type": "bool", "default": True},
            {"name": "collect", "label": "收藏第一条（19904）",
             "type": "bool", "default": False},
            {"name": "max_like", "label": "本轮最多点赞",
             "type": "int", "default": 3, "min": 0, "max": 20},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "shops": {
        "title": "商店合集（只读浏览）",
        "desc": "16660 活動商城 / 27800 自選禮包 / 26900 公會寶庫 / "
                "30801 奪寶 / 16670 轉盤 / 27000 花火大會 / 16680 砸蛋",
        "params": [],
    },
    "yanfu": {
        "title": "閻浮寶樹设置",
        "desc": "只领当前已解锁、已达标的模因戰令；升级需另行开启并核验金币、材料与星级上限。"
                "不激活、不升星、不掌控、不解锁或购买战令。",
        "params": [
            {"name": "claim", "label": "领取模因戰令奖励",
             "type": "bool", "default": True},
            {"name": "max_claim", "label": "本轮最多领取档位",
             "type": "int", "default": 13, "min": 0, "max": 50},
            {"name": "upgrade", "label": "升级（消耗金币及材料）",
             "type": "bool", "default": False},
            {"name": "max_upgrades", "label": "本轮最多升级次数",
             "type": "int", "default": 3, "min": 0, "max": 50},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "eliteclaim": {
        "title": "精英賽領獎",
        "desc": "仅领取服务器确认可领的段位奖励并逐项复查，不出战或购买",
        "params": [
            {"name": "claim", "label": "领奖（24915）",
             "type": "bool", "default": True},
            {"name": "max_claim", "label": "本轮最多领取",
             "type": "int", "default": 50, "min": 0, "max": 50},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

        # ★★ 活动体系（框架是底座，按刷新周期分门别类）
    "act_weekly": {
        "title": "每周活动设置（7 天周期）",
        "desc": "每周轮换（7 天）—— 结束时对齐周四 0 点。"
                "实测 2026-10-12 有 26 个。引擎：activity_hub",
        "params": [
            {"name": "do", "label": "执行领奖", "type": "bool", "default": True},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "act_biweekly": {
        "title": "双周活动设置（★ 14 天周期）",
        "desc": "★ 每 14 天刷新（与每周批同时开始，但持续两周）。"
                "实测 2026-10-12 有 2 个：樱花妹·阿璃 / 阿璃試煉",
        "params": [
            {"name": "do", "label": "执行领奖", "type": "bool", "default": True},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "act_daily": {
        "title": "每日活动设置（1 天周期）",
        "desc": "每日刷新（1 天）",
        "params": [
            {"name": "do", "label": "执行领奖", "type": "bool", "default": True},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "act_perm": {
        "title": "常驻活动设置",
        "desc": "常驻（`remain_sec==0`，但确实在开 —— 不能当「已结束」）。"
                "实测 7 个：成長基金/積天豪禮/成長自選/神話首充/"
                "週一補給/決勝特權/榮耀特權",
        "params": [
            {"name": "do", "label": "执行领奖", "type": "bool", "default": True},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "act_other": {
        "title": "其他活动设置（周期待确认）",
        "desc": "单快照推不出周期，等配置证据或跨周实测",
        "params": [
            {"name": "do", "label": "执行领奖", "type": "bool", "default": True},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    # ★★ 重置周期体系（非活动系统）
    "reset_daily": {
        "title": "每日重置（一律 00:00）",
        "desc": "★ 用户实测纠正：**都是 0 点刷新** —— 天梯/精英赛/竞技场/无尽/"
                "公会副本/天界/远征/探宝/每日任务/通天塔/许愿/剧情挂机 全部 00:00。"
                "**唯一例外：招募免费次数是 05:00**（用户确认）。"
                "（之前把通天塔/许愿/剧情挂机列成 5 点是照抄配置文本，已纠正）",
        "params": [],
    },
    "reset_2day": {
        "title": "每2天重置",
        "desc": "按服务端当前周期执行星際開拓和隕落迷宮，复用两个单项的设置；"
                "已完成不重新开局，不调用旧位面副本。",
        "params": [
            {"name": "dry_run", "label": "只查看当前进度", "type": "bool", "default": False},
        ],
    },
    "reset_3day": {
        "title": "每3天重置",
        "desc": "无尽挑战新模式轮替（冰海軍—熔岩團—暴風隊—神魔）",
        "params": [],
    },
    "reset_weekly": {
        "title": "每周重置",
        "desc": "天梯（周六00:00开→周日23:00结算）/ 跨服竞技场 / 公会战 / "
                "竞技场赛季 / 五大秘境周轮换（周一 1=周一…7=周日） / "
                "攻城战（周日）/ 元宝争霸（周六）/ 宝石秘境（周一8:00）",
        "params": [],
    },
    "reset_biweekly": {
        "title": "★ 每14天重置",
        "desc": "★★ 这就是「每14天刷新一次」：**阎浮战令** —— "
                "`blastia_activity_order_data.lua:12` "
                "`period_duration={val=14,desc='循环周期的天数'}`，"
                "全配置唯一显式 14 天周期字段（实测归零 2026-10-14 23:59:58）。"
                "另有跨服重组（每2周周一0:00）/ 强强对决赛季（持续两周）",
        "params": [],
    },
    "reset_season": {
        "title": "赛季重置",
        "desc": "精英赛 21 天（9+9+3 三段）/ 段位战令 30 天 / "
                "英雄崛起战令 30 天",
        "params": [],
    },

    # ★★ 活跃度体系（用户要求专开一类）
    "actchain": {
        "title": "★ 活跃一条龙设置",
        "desc": "按设置完成日常、提交任务并领取活跃宝箱；短版一键日常可在最后领取已达成的盛典免费奖励。",
        "params": [
            {"name": "do_gameplay", "label": "先做玩法（推荐）",
             "type": "bool", "default": True,
             "hint": "关掉就只提交已完成的日常任务"},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
            {"name": "claim_festival", "label": "日常结束后领盛典活躍挑戰",
             "type": "bool", "default": True},
        ],
    },
    "actdaily": {
        "title": "一键攒活跃设置（10400/10406）",
        "desc": "★ 活跃度来自 **13 条日常任务**的 {9,N} 奖励（物品9=活跃度）："
                "日常登錄5/好友贈送5/招募10/競技場15/快速作戰15/通天塔10/"
                "公會Boss15/公會捐獻10/無盡試煉10/派遣任務10/日常副本10/"
                "裝備合成15/酒店約會5 = **合计 135 点**（宝箱满档 100）。"
                "★ 10980 小助手**不给**活跃度（实测过）",
        "params": [
            {"name": "dry_run", "label": "只查看不提交",
             "type": "bool", "default": False},
        ],
    },
    "actchest": {
        "title": "活跃度宝箱设置（20300/20301）",
        "desc": "4 档：25 / 50 / 75 / 100（鑽石20/30/50/100）",
        "params": [
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    "equipmake": {
        "title": "裝備合成",
        "desc": "仅最低阶一个；产物、材料和日常进度分别复查，不进行批量或全链合成。",
        "params": [
            {"name": "base_id", "label": "最低阶产物ID（0=自动选择）",
             "type": "int", "default": 0},
            {"name": "num", "label": "合成数量", "type": "int",
             "default": 1, "min": 0, "max": 1},
            {"name": "times", "label": "执行次数",
             "type": "int", "default": 1, "min": 0, "max": 1},
            {"name": "dry_run", "label": "只查看不合成",
             "type": "bool", "default": True},
        ],
    },

    # ---------- 活动期系统（probe_p4 第二轮）----------
    "starup": {
        "title": "升星计划设置（29200~29212）",
        # ★★★ 纠正（用户指出）：
        #   「starup 升星计划 是领奖的，改变伙伴状态的只有升星，
        #     升星计划就单纯领奖」
        #   ⇒ 这个任务**只领奖，不改伙伴状态**。
        #     29202 选伙伴 / 29203 锁定 只是**领奖的前置门**，
        #     不会消耗伙伴、也不会改变伙伴属性。
        "desc": "★ 这是**领奖**任务（**不改伙伴状态**）。"
                "三步链顺序不能跳：29202 选伙伴 → 29203 锁定 → 29204 领免费档。"
                "★ 选伙伴/锁定只是领奖的前置门，不消耗伙伴；"
                "真正改伙伴状态的是「升星」功能（不在这里）。",
        "params": [
            {"name": "do", "label": "执行三步链（选/锁/领）",
             "type": "bool", "default": True},
            {"name": "partner_id", "label": "指定伙伴 id（留空用第一个）",
             "type": "int", "default": 0, "min": 0},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "orderact": {
        "title": "英靈戰令",
        "desc": "提交已完成任务并领取已达标等级奖励；不充值或激活进阶卡",
        "params": [
            {"name": "claim", "label": "领取奖励",
             "type": "bool", "default": True},
            {"name": "submit_tasks", "label": "提交已完成任务",
             "type": "bool", "default": True},
            {"name": "max_claim", "label": "本轮领取上限",
             "type": "int", "default": 50, "min": 0, "max": 50},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "usegift": {
        "title": "使用自选礼包设置（10515）",
        "desc": "★ 会消耗物品！默认只读。"
                "目前仅支持自選信物：聖潔信物17210对应分组1，戰爭信物17211对应分组2。"
                "必须明确选择奖励；每次独立确认礼包扣减及奖励到账。",
        "params": [
            {"name": "use", "label": "★ 真的使用（会消耗）",
             "type": "bool", "default": False},
            {"name": "sub_bid", "label": "奖励物品ID（0表示未选择，禁止使用）",
             "type": "int", "default": 0, "min": 0},
            {"name": "sort_id", "label": "sort_id",
             "type": "int", "default": 1, "min": 0},
            {"name": "max_use", "label": "最多用几个",
             "type": "int", "default": 1, "min": 0, "max": 10},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": True},
        ],
    },

    # ---------- 试炼塔 / 试炼之境 ----------
    "practise": {
        "title": "試煉之塔设置",
        "desc": "使用该玩法的保存阵容挑战下一层；单场结算后独立复查",
        "params": [
            {"name": "fight", "label": "挑战（29101，带真实阵容）",
             "type": "bool", "default": False},
            {"name": "buy_count", "label": "买次数（29104）",
             "type": "bool", "default": False},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },
    "trial": {
        "title": "試煉之境设置",
        "desc": "宝箱仅在可领取时操作并复查；挑战使用专用保存队伍，等待真实结算。"
                "不自动购买次数，未知结果不重试。",
        "params": [
            {"name": "claim", "label": "领奖（25412）",
             "type": "bool", "default": True},
            {"name": "fight", "label": "挑战（25413）",
             "type": "bool", "default": False},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 星际开拓 ----------
    "interstellar": {
        "title": "星際開拓",
        "desc": "每48小时重置，探索至三层通关或本轮伙伴全员阵亡。"
                "根据伙伴生命选择免费回复事件，阵亡位置自动补位；不买商品或使用复活道具。",
        "params": [
            {"name": "do_fight", "label": "自动战斗",
             "type": "bool", "default": True,
             "hint": "关闭时不挑战怪物"},
            {"name": "skip_fight", "label": "跳过战斗动画",
             "type": "bool", "default": True,
             "hint": "服务端直接算结果，快很多"},
            {"name": "floors", "label": "本次层数上限",
             "type": "int", "default": 3, "min": 0, "max": 3},
            {"name": "max_rounds", "label": "最多循环轮数（防卡死）",
             "type": "int", "default": 240, "min": 1, "max": 500},
            {"name": "claim_box", "label": "领本层通关宝箱",
             "type": "bool", "default": True},
            {"name": "claim_order", "label": "领星際戰令奖励",
             "type": "bool", "default": True},
            {"name": "next_floor", "label": "领完自动进下一层",
             "type": "bool", "default": True},
            {"name": "dry_run", "label": "只查询不领取",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 陨落迷宫 ----------
    "labyrinth": {
        "title": "陨落迷宫设置（206xx · adventure）",
        "desc": "试炼之门 id=5，50 级开启。"
                "★★ 每 2 天刷新一次；**阵容在首次进入时固定** —— "
                "想换阵容只能等 2 天刷新后的首次进入。"
                "任务会先查 20604：出战为空才允许上阵（唯一机会）。"
                "★ 扫荡请用 20607 秒杀（20620 action=3 服务端未实现）。\n"
                "★★ **推进房间**（20608）：只有「未锁 + 未完成」的房间能进，"
                "进去后服务端推 20606（本层结算）/ 20620（事件）/ 20630（宝箱）。\n"
                "★★ **神秘商店**（20632 总览 / 20633 购买）："
                "遇到商店会记录到「最后可购买」里。",
        "params": [
            {"name": "advance", "label": "★ 推进房间（20608，打到通关）",
             "type": "bool", "default": True},
            {"name": "max_rooms", "label": "最多进几个房间",
             "type": "int", "default": 3000, "min": 1, "max": 5000},
            {"name": "open_chests", "label": "寶箱使用已有秘寶鑰匙（不补购）",
             "type": "bool", "default": True},
            {"name": "shop", "label": "★ 神秘商店（20632/20633）",
             "type": "bool", "default": False},
            {"name": "shop_buy", "label": "要买的商品 id（逗号分隔，空=按预算全买）",
             "type": "str", "default": ""},
            {"name": "shop_budget", "label": "商店预算（0=不限）",
             "type": "int", "default": 0, "min": 0, "max": 1000000},
            {"name": "set_team", "label": "★ 上阵（20605，仅本轮未开通时有效）",
             "type": "bool", "default": False},
            # ★★★ 猜拳（用户问的：陨落迷宫里赌金币/钻石那个）
            #   权威（`adventure_data.lua` 的 `data_adventure_event` base[3]）：
            #     lose = {{1,50000},{1,200000},{3,50},{3,200}}
            #     ⇒ 档位 1=5万金币 2=20万金币 3=50钻 4=200钻
            #   奖励（describe_mora）：勝1.3x / 平1.1x / 負1.0x（退本金）
            {"name": "mora_bet", "label": "猜拳下注",
             "type": "choice", "default": 4, "options": [
                 (0, "关闭"), (1, "金幣 × 50,000"), (2, "金幣 × 200,000"),
                 (3, "鑽石 × 50"), (4, "最高钻石档（当前鑽石 × 200）")]},
            {"name": "mora_fist", "label": "猜拳出拳",
             "type": "choice", "default": 1, "options": [(1, "石头"), (2, "剪刀"), (3, "布")]},
            {"name": "answer_try", "label": "答题自动选择首个有效答案",
             "type": "bool", "default": True},
            {"name": "claim_box", "label": "领已达标的宝箱（20635）",
             "type": "bool", "default": True},
            {"name": "use_kill", "label": "用驱魂药剂秒杀（20607，等价扫荡）",
             "type": "bool", "default": False},
            {"name": "kill_times", "label": "秒杀几个",
             "type": "int", "default": 3, "min": 0, "max": 20},
            {"name": "dry_run", "label": "只查询不操作",
             "type": "bool", "default": False},
        ],
    },

    # ---------- ★★★ 兑换商店（13403/13407 + 16660/16661） ----------
    "exchange": {
        "title": "兌換商店",
        "desc": "按当前货架及活动兑换清单核对材料、限购和有效期。"
                "全部条目共享保留额与预算，默认仅预览、不花鑽石；"
                "实际兑换逐项复查扣款和全部物品到账，结果不明不重发，不自动刷新。",
        "params": [
            {"name": "items", "label": "兑换清单（type:order，留空=自动）",
             "type": "str", "default": "",
             "hint": "如 2:1,9:3*2  或  evt:993066:8"},
            {"name": "auto", "label": "留空时自动挑（保守模式）",
             "type": "bool", "default": True},
            {"name": "max_items", "label": "自动模式最多买几项",
             "type": "int", "default": 5, "min": 0, "max": 40},
            {"name": "max_qty", "label": "自动模式单项最多买几个",
             "type": "int", "default": 1, "min": 0, "max": 50},
            {"name": "keep", "label": "保留货币下限（如 3:5000）",
             "type": "str", "default": "",
             "hint": "3=鑽石，留 5000 不花"},
            {"name": "allow_diamond", "label": "★ 允许花鑽石",
             "type": "bool", "default": False,
             "hint": "关=绝不花鑽石（推荐）；开=鑽石商店也会买"},
            {"name": "max_diamonds", "label": "本轮鑽石及紅鑽总预算",
             "type": "int", "default": 0, "min": 0, "max": 100000},
            {"name": "dry_run", "label": "★ 只算不发（先小号验证）",
             "type": "bool", "default": True},
        ],
    },

    # ---------- 派遣 ----------
    "dispatch": {
        "title": "派遣设置（23800/23802/23806）",
        "desc": "只接蓝色以上鑽石单及红色任意奖励单，金色非鑽石不接。"
                "伙伴需同时满足全部条件，派出和刷新后均复查真实状态；未知结果不重试。",
        "params": [
            {"name": "claim_only", "label": "仅领取完成订单", "type": "bool", "default": False},
            {"name": "max_orders", "label": "最多派几单",
             "type": "int", "default": 100, "min": 0, "max": 100},
            # ★★ 用户自定义接什么
            {"name": "pick_mode", "label": "★ 订单筛选模式",
             "type": "choice", "default": "default",
             "options": [("default", "默认奖励规则"),
                         ("all", "不限订单ID（仍按奖励规则）"),
                         ("white", "只接勾选的（白名单）"),
                         ("black", "勾选的不接（黑名单）")]},
            {"name": "want_ids", "label": "★ 要接的订单ID（逗号分隔）",
             "type": "str", "default": "",
             "hint": "点下面「选订单…」按钮勾选更方便"},
            {"name": "block_ids", "label": "★ 不接的订单ID（逗号分隔）",
             "type": "str", "default": ""},
            {"name": "quality_min", "label": "最低品质（0普通/1精良/2稀有/3史诗）",
             "type": "int", "default": 0, "min": 0, "max": 5},
            # ★★ 自动刷新
            {"name": "auto_refresh", "label": "★ 自动刷新（刷到有要的订单为止）",
             "type": "bool", "default": True},
            {"name": "refresh_max", "label": "最多刷几次",
             "type": "int", "default": 1000, "min": 0, "max": 1000},
            {"name": "stop_on_coin", "label": "要花钻石就停",
             "type": "bool", "default": False},
            {"name": "unlimited", "label": "派遣钻刷消费不限额",
             "type": "bool", "default": True},
            {"name": "prefer", "label": "选伙伴偏好",
             "type": "choice", "default": "power_asc",
             "options": [("power_asc", "战力最低优先（省伙伴）"),
                         ("power_desc", "战力最高优先"),
                         ("star_asc", "星级最低优先")]},
            {"name": "claim_first", "label": "先一键领取已完成的",
             "type": "bool", "default": True},
            {"name": "refresh_first", "label": "没合适订单就刷新（旧开关）",
             "type": "bool", "default": False},
            {"name": "auto_speedup", "label": "自动加速（花元宝）",
             "type": "bool", "default": False},
            {"name": "dry_run", "label": "只查看不派遣",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 挂机奖励 ----------
    "hangji": {
        "title": "挂机奖励设置（13017/13018）",
        "desc": "13017 查累积挂机时间 → 13018 一键领取。"
                "累积上限 ≈ 12h + VIP 加成（vip_data.afktime）。"
                "「派遣情報」(energy) 在主线副本挂机时获得，"
                "energy + 待领 ≥ energy_max 后不再累积。",
        "params": [
            {"name": "dry_run", "label": "只查询不领取",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 黑市自动购买 ----------
    "blackshop": {
        "title": "黑市自动购买设置",
        "desc": "",
        "params": [
            {"name": "auto_coin", "label": "自动购买金币商品（含进阶石、经验）",
             "type": "bool", "default": True},
            {"name": "coin_budget", "label": "本轮金币支出上限",
             "type": "int", "default": 5000000, "min": 0, "max": 2147483647},
            {"name": "coin_reserve", "label": "最低保留金币",
             "type": "int", "default": 1000000, "min": 0, "max": 2147483647},
            {"name": "items", "label": "额外购买清单",
             "type": "str", "default": ""},
            {"name": "auto_refresh", "label": "自动刷新",
             "type": "bool", "default": True},
            {"name": "max_refresh", "label": "最多刷新次数（0=不刷新）",
             "type": "int", "default": 5, "min": 0, "max": 30},
            {"name": "allow_diamonds", "label": "授权钻石购买清单商品",
             "type": "bool", "default": False},
            {"name": "allow_paid", "label": "授权钻石刷新（每次20钻）",
             "type": "bool", "default": False},
            {"name": "diamond_budget", "label": "本轮钻石支出上限（另受每日预算限制）",
             "type": "int", "default": 200, "min": 0, "max": 10000000},
            {"name": "dry_run", "label": "只查看不购买",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 活跃任务 ----------
    "dailytask": {
        "title": "活跃任务设置（10400/10406）",
        "desc": "900xx 组 13 条，每条给 {9,N}（道具 9 = 活跃度）",
        "params": [
            {"name": "only_ready", "label": "只提交「可提交」的（finish=1）",
             "type": "bool", "default": True},
            {"name": "stop_at", "label": "累计活跃度达到此值后停止",
             "type": "int", "default": 100, "min": 0, "max": 999},
        ],
    },

    # ---------- 活跃宝箱 ----------
    "actbox": {
        "title": "活跃度宝箱设置（20300/20301）",
        "desc": "档位为 50/100/150…；服务端按真实活跃度校验",
        "params": [
            {"name": "claim_upto", "label": "最高领取档位",
             "type": "choice", "default": 100,
             "options": [(50, "50"), (100, "100"), (150, "150"),
                         (200, "200"), (9999, "全部可领")]},
            {"name": "dry_run", "label": "只查询不领取",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 酒吧约会 ----------
    "date": {
        "title": "酒吧约会设置（11023/11024）",
        # ★★★ 纠正（用户指出，我搞错了）：
        #   「酒吧约会这个本来就是花费次数，拿钻石的啊？一直都不需要花钻石的」
        #   真相：`11024 -> rewards=[{3,100}]` 是**收入**！
        #        `dia` 是「每次能拿到多少钻」，不是花费。
        #   ⇒ 一档 200 钻是**收入**，times=5 就是**能拿 1000 钻**。
        #   （原来我写成「会花钻石」并加了预算守卫，是反的，已删）
        "desc": "★ 这个任务是**拿钻石**的（花的是次数，不花钻石）！"
                "每档约 200 钻 × 次数 ⇒ 默认 5 次 ≈ **1000 钻收入**。"
                "partner_bid 必须是 open_love=1 的伙伴（潮汐刺客 10512 实测有效）；"
                "progress 是剧情节点号，必须按 jump 图走。每日 5 次，12 点刷新。",
        "params": [
            {"name": "times", "label": "约会次数",
             "type": "int", "default": 5, "min": 1, "max": 5},
            {"name": "partner", "label": "约会伙伴（须 open_love=1）",
             "type": "choice", "default": 10512,
             "options": [
                 (10512, "潮汐刺客 ★新手可得（实测有效）"),
                 (10503, "正義主教"), (10507, "律令審判"),
                 (10509, "名流侍寵"), (10511, "鐳射蜂鳥"),
                 (20404, "鋼鐵意志"), (20504, "聚變戰姬"),
                 (20505, "光炎舞者"), (20509, "碎星狙神"),
                 (20512, "炎鬼假面"), (20514, "樱花妹·阿璃"),
                 (30405, "超愈甜心"), (30503, "天愈之風"),
                 (30504, "擬態暴熊"), (30507, "必勝誓旗"),
                 (30510, "智械駭客"), (30516, "蝶醫姐姐"),
                 (40504, "天返姬神"), (40505, "鋼鐵聖女"),
                 (50508, "星界死神"), (50509, "深淵鯨鯊"),
                 (50512, "荊棘公主"),
                 (0, "自动挑（优先潮汐刺客）"),
             ]},
            {"name": "plot", "label": "剧情（103/104 各 200 钻）",
             "type": "choice", "default": 103,
             "options": [(103, "103（200 钻，2 个钻石节点）"),
                         (104, "104（200 钻，2 个钻石节点）"),
                         (101, "101（100 钻）"),
                         (102, "102（100 钻）")]},
            {"name": "skip", "label": "使用「跳过」按钮（会少拿钻石）",
             "type": "bool", "default": False},
            {"name": "dry_run", "label": "只查看不领取",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 通天塔 ----------
    "tower": {
        "title": "通天塔设置",
        "desc": "扫荡已通关层；默认只补日常3次，每天最多购买1次（20钻）。不挑战新层。",
        "params": [
            {"name": "times", "label": "本轮最多扫荡次数",
             "type": "int", "default": 3, "min": 0, "max": 3},
            {"name": "max_buy", "label": "今日最多购买次数（0为不购买）",
             "type": "int", "default": 1, "min": 0, "max": 1},
            {"name": "daily_only", "label": "日常达到3次后停止",
             "type": "bool", "default": True},
            {"name": "sweep_to", "label": "扫荡到第几层（0=已通关最高层）",
             "type": "int", "default": 0, "min": 0, "max": 2000},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": False},
        ],
    },

    # ---------- 无尽 ----------
    "endless": {
        "title": "无尽试炼设置（23900/23901）",
        "desc": "23901 需真实阵容；服务端排队结算，需发 20008 冲刷",
        "params": [
            {"name": "type", "label": "试炼类型",
             "type": "choice", "default": 0,
             "options": [(0, "自动（用当前 type）"), (1, "水"), (2, "火"),
                         (3, "风"), (4, "神魔"), (5, "老版")]},
            {"name": "rounds", "label": "挑战轮数",
             "type": "int", "default": 1, "min": 1, "max": 10},
        ],
    },

    # ---------- 副本扫荡 ----------
    "sweep": {
        "title": "副本掃蕩设置",
        "desc": "扫荡已通关剧情Boss；免费优先，不使用钻石。通天塔使用独立入口。",
        "params": [
            {"name": "times", "label": "每次扫荡数量",
             "type": "int", "default": 1, "min": 0, "max": 99},
            {"name": "use_max", "label": "用已通关最高关卡（max_dun_id）",
             "type": "bool", "default": True},
            {"name": "allow_tickets", "label": "免费用完后使用已有扫荡券",
             "type": "bool", "default": False},
            {"name": "dry_run", "label": "只查看不操作",
             "type": "bool", "default": True},
        ],
    },

    # ---------- 新增链路 ----------
    "chains": {
        "title": "新增链路设置",
        "desc": "天界/精英/位面/公会战/精灵/无尽/友情 七条链路",
        "params": [
            {"name": "enable_heaven", "label": "天界 (25208)", "type": "bool",
             "default": True},
            {"name": "enable_element", "label": "精英/阵营 (262xx)",
             "type": "bool", "default": True},
            {"name": "enable_planes", "label": "位面 (24200)", "type": "bool",
             "default": True},
            {"name": "enable_guildwar", "label": "公会战 (24220)", "type": "bool",
             "default": True},
            {"name": "enable_elfin", "label": "精灵/龙珠 (265xx)", "type": "bool",
             "default": True},
            {"name": "enable_friend", "label": "友情点 (23600)", "type": "bool",
             "default": True},
        ],
    },

    # ---------- 资源 / 背包 ----------
    "resources": {
        "title": "资源面板设置（10302）",
        "desc": "10302 只在进服/业务后推送，10300 不会触发重推",
        "params": [
            {"name": "show_zero", "label": "显示数值为 0 的字段",
             "type": "bool", "default": False},
        ],
    },
    "bag": {
        "title": "背包设置",
        "desc": "10500 普通 / 10501 装备 / 10502 / 10503 宠物",
        "params": [
            {"name": "pages", "label": "抓取页数",
             "type": "choice", "default": 4,
             "options": [(1, "仅 10500"), (2, "+ 10501"),
                         (3, "+ 10502"), (4, "全部 4 页")]},
            {"name": "min_num", "label": "只显示数量 ≥ 此值的道具",
             "type": "int", "default": 1, "min": 1, "max": 99999},
        ],
    },
}


# ============================================================
# 读写
# ============================================================
def defaults(key):
    """返回某任务的默认参数字典。"""
    spec = TASK_PARAMS.get(key)
    if not spec:
        return {}
    return {p["name"]: p.get("default") for p in spec["params"]}


def all_defaults():
    return {k: defaults(k) for k in TASK_PARAMS}


# 保存的 dry_run 无法区分旧默认与用户选择，读档不能把只查看改成执行。
_MIGRATE_OLD_DEFAULTS = {
    # ★★★ 派遣「默认选单」（用户要求）：
    #   「默认只自动接**钻石**和**红，金**的任务，
    #     剩下的就是**绿色及以上**的钻石，30 60 120 300 600钻石这种」
    #   ⇒ 老存档存的 `pick_mode=all` / `auto_refresh=False` 会**覆盖**新默认
    #     ⇒ 必须迁移，否则用户升级后默认选单**不生效**。
    "pick_mode": ("all", "default"),
    "auto_refresh": (False, True),
}


def _migrate_params(saved):
    """迁移旧版派遣默认设置（原地改 saved）。"""
    n = 0
    for key, vals in (saved or {}).items():
        if not isinstance(vals, dict):
            continue
        spec = TASK_PARAMS.get(key) or {}
        newdef = {p.get("name"): p.get("default")
                  for p in (spec.get("params") or [])}
        for name, (old, new) in _MIGRATE_OLD_DEFAULTS.items():
            if name in vals and vals[name] == old and newdef.get(name) is new:
                vals[name] = new
                n += 1
    return n


def load_params():
    """读取用户保存的参数（缺失的用默认值补齐）。

    ★ 会顺带做一次参数迁移（见 `_MIGRATE_OLD_DEFAULTS`）。
    """
    data = all_defaults()
    if os.path.exists(PARAMS_FILE):
        try:
            with open(PARAMS_FILE, encoding="utf-8") as source:
                saved = json.load(source)
            n = _migrate_params(saved)
            for k, v in (saved or {}).items():
                if k in data and isinstance(v, dict):
                    data[k].update(v)
            # ★ 迁移有改动就落盘（下次不再重复迁）
            if n:
                try:
                    with open(PARAMS_FILE, "w", encoding="utf-8") as output:
                        json.dump(saved, output, ensure_ascii=False, indent=1)
                except Exception:
                    pass
        except Exception:
            pass
    return data


def save_params(data):
    try:
        with open(PARAMS_FILE, "w", encoding="utf-8") as output:
            json.dump(data, output, ensure_ascii=False, indent=1)
        return True
    except Exception:
        return False


def get(key, params=None):
    """取某任务的参数（带默认值）。

    ★★★ 健壮性修正（真 bug，UX 模拟抓到）：
        原来假设 `params[key]` **一定是 dict**：
        ```python
        p.update(params[key])       # ❌ 可能是 bool / None / str
        ```
        实测崩法（`donate` 任务，参数名与任务 key 撞车）：
        ```
        TypeError: 'bool' object is not iterable
          config_dialog.py:57  cur = TC.get(self.task_key, self.params)
          task_config.py      p.update(params[key])
        ```
        ⇒ 加类型校验：**不是 dict 就忽略**（用默认值兜底），只打警告不崩。
    """
    p = dict(defaults(key))
    if not params or key not in params:
        return p
    v = params.get(key)
    if isinstance(v, dict):
        p.update(v)
    elif v is None:
        pass                       # None ⇒ 用默认值
    else:
        # ★ 传进来的不是参数字典（可能是该任务自己的某个参数值，
        #   或参数名与任务 key 撞车）⇒ 忽略，用默认值，**不崩**
        try:
            import sys as _s
            print(f"[task_config] get({key!r}): params[{key!r}] 是 "
                  f"{type(v).__name__}（期望 dict）⇒ 用默认值",
                  file=_s.stderr)
        except Exception:
            pass
    return p


if __name__ == "__main__":
    import sys
    try:
        sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
    except Exception:
        pass
    d = load_params()
    print(f"可配置任务 {len(TASK_PARAMS)} 个\n")
    for k, spec in TASK_PARAMS.items():
        print(f"  {k:<14} {spec['title']}")
        for p in spec["params"]:
            print(f"      {p['name']:<20} {p['type']:<7} "
                  f"默认={d[k].get(p['name'])!r}")
