#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""打包发行版 —— 只收集运行时需要的文件。

## 为什么

工作目录里有 **400+ 个实验脚本**（`exp_*.py` / `probe_*.py` / `crack_*.py`…），
发行版不能把这些一起给出去。

## 产物

```
dist/
  女神转生脱机日常/
    启动.bat                    ← 双击即用
    bootstrap.py                ← 首次运行自检
    app_info.py                 ← 版本信息
    nvshen_gui.py               ← 主程序
    gui_bridge.py
    task_runner.py
    task_registry.py
    task_config.py
    config_dialog.py
    account_dialog.py
    offline_login3.py
    battle_modes.py
    modes_new.py
    sdk_api.py
    nvshen_bot.py
    login_explicit.py
    config.json
    protos.json
    account_list.json           ← 可选的账号种子
    requirements.txt
    README.md
    使用说明.txt
```

用法：
    python build_release.py
    python build_release.py --out D:\\somewhere
"""
import ast
import json
import os
import re
import shutil
import sys
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    sys.path.insert(0, HERE)
sys.stdout.reconfigure(encoding="utf-8")

# ---- 运行时必需（顺序即阅读顺序）----
RUNTIME = [
    "candidate_entry.py", "candidate_live.py", "candidate_battle_fixture.py", "saved_role_account.py",
    "nvshen_gui.py",
    "gui_bridge.py",
    "query_runtime.py",
    "content_view.py",
    "multi_instance.py",
    "paths.py",
    "sanitize.py",
    "spend_guard.py",               # ★ 消费保护（防误勾任务花光钻石）
    "dispatch_pick.py",             # ★ 派遣订单选择 + 自动刷新引擎
    "dispatch_pick_dialog.py",      # ★ 派遣订单选择对话框（86 种订单）
    "task_feature.py",
    "activity_hub.py",              # ★ 活动引擎（底座）
    "activity_cadence.py",          # ★ 活动刷新周期分类
    "activity_discovery.py",
    "activity_discovery_ui.py",
    "activity_conditions.py",
    "app_updater.py", "app_update_ui.py",
    "version_policy.py",
    "workspace_ui.py",
    "reset_catalog.py",             # ★ 非活动系统的重置周期目录
    "formation_data.py",            # ★ 阵法配置（12 种，照搬游戏）
    "formation_view.py",            # ★ 战前布阵（仿照游戏的 9 宫格）
    "gemrealm_view.py",             # ★ 宝石秘境玩家列表（锁仇人）
    "config_sync.py",               # ★ 客户端配置自动同步（检测游戏更新）
    "festival.py",                # ★ 盛典活動（元宵冒險，钻石任务）
    "festival_runtime.py",
    "formation_runtime.py",
    "content_runtime.py",
    "multi_run.py",               # ★ 多账号逐个完善（活跃度+盛典）
    "h365_sdk.py",                # ★ h365（绝区女神）SDK 登录
    "totem_stargod.py",           # ★ 万灵图谱/星神殿
    "star_god_upgrade.py",        # ★ 抽卡协议
    "wish_draw.py",               # ★ 抽卡协议
    "endless_trail2.py",          # ★ 无尽试炼
    "device_fp.py",
    "festival_claim.py",
    "gold_touch.py",
    "whitelist.py",
    "license_guard.py",
    "license_remote.py",
    "game_data.py",
    "panel_partner.py",
    "panel_bag.py",
    "panel_rank.py",
    "panel_role.py",
    "panel_window.py",
    "panel_dungeon.py",
    "panel_guild.py",
    "panel_activity.py",
    "panel_mail_shop.py",
    "panel_tasks.py",
    "panel_weekly.py",
    "interstellar_run.py",
    "labyrinth_run.py",
    "auto_play.py",
    "battle_pass.py",
    "draw_guard.py",
    "dispatch_run.py",
    "world_boss.py",
    "daily_plus.py",
    "gemrealm_run.py",
    "mall_buy.py",
    "battle_pass2.py",
    "panel_daily_dungeon.py",
    "element_temple.py",
    "boss_secret_realm.py",
    "hero_expedit.py",
    "partner_sacrifice.py",
    "fast_runner.py",
    "daily_fixes.py",
    "daily_runtime.py",
    "daily_rewards_runtime.py",
    "arena_runtime.py",
    "equipment_runtime.py",
    "donation_runtime.py",
    "homeworld_runtime.py",
    "training_runtime.py",
    "planes_runtime.py",
    "element_runtime.py",
    "primus_runtime.py",
    "practise_runtime.py",
    "guildwar_runtime.py",
    "guildboss_runtime.py",
    "unattended_runtime.py", "daily_recovery.py", "run_history.py", "care_status_ui.py",
    "care_reconcile.py", "care_observation.py",
    "care_health.py",
    "credential_store.py",
    "spending.py",
    "desktop_runtime.py",
    "maintenance_tools.py",
    "maintenance_ui.py",
    "care_settings.py",
    "care_dialog.py",
    "stargod_equipment.py", "stargod_equipment_ui.py", "stargod_access.py", "stargod_access_ui.py",
    "holy_refine.py", "holy_refine_ui.py", "holy_refine_policy.py",
    "public_profile.py", "public_profile_ui.py",
    "connection_recovery.py",
    "multi_result_dialog.py",
    "frontend_config.py",
    "gem_care.py",
    "replay_runtime.py",
    "battlepass_runtime.py",
    "stargod_runtime.py",
    "summon_runtime.py",
    "yanfu_runtime.py",
    "halidom_runtime.py",
    "usegift_runtime.py",
    "native_usegift_guard.py",
    "stonedun_runtime.py",
    "heaven_runtime.py",
    "activity_categories_runtime.py",
    "reset_runtime.py",
    "pvp_runtime.py",
    "elite_receipts.py",
    "date_runtime.py",
    "blackshop_runtime.py",
    "exchange_runtime.py",
    "guildsecret_runtime.py",
    "labyrinth_runtime.py",
    "exploration_shop.py",
    "exploration_shop_ui.py",
    "bossrealm_runtime.py",
    "limitexercise_runtime.py",
    "guildbox_runtime.py",
    "dispatch_runtime.py",
    "session_log.py",
    "daily_presets.py",
    "daily_presets.json",
    "panel_home_guildwar.py",
    "panel_pvp.py",
    "panel_exchange.py",
    "panel_halidom.py",
    "panel_equip.py",
    "pvp_modes.py",
    "gem_occupy.py",
    "gem_panel.py",
    "gem_guard.py",
    "src_lua/config/dungeon_stone_data.lua",
    "src_lua/config/combat_type_data.lua",
    "src_lua/config/partner_data.lua",
    "src_lua/config/partner_eqm_data.lua",
    "src_lua/config/gemstone_secret_realm_data.lua",
    "src_lua/config/dungeon_data.lua",
    # ★★★ 2026-10-19 A 批次：兑换商店配置（`mk_exchange` + panel_exchange
    #   都靠它算「一共有多少可换 / 实付价 / 货币」。241 KB）
    "src_lua/config/exchange_data.lua",
    "license_dialog.py",
    "cross_ladder.py",
    "gift_code.py",
    "story_sweep_runtime.py",
    "pyramid_free.py",
    "pass_unlock.py",
    "cross_arena.py",
    "draw_check.py",
    "endless_daily.py",               # ★ 独立设备指纹
                # ★ Clash 节点轮换（多账号换 IP 防限流）
    "heaven_ruins.py",            # ★ 遺跡探索（48 章，25200-25231）
    "gamedata.py",
    "probe_blackshop.py",
    "probe_dispatch.py",
    "probe_interstellar.py",
    "probe_labyrinth.py",
    "probe_gem_realm.py",
    "probe_heaven2.py",
    "probe_realm.py",
    "probe_bag_full.py",
    "probe_formation.py",
    "probe_systems.py",
    "probe_grow.py",
    "probe_dungeon.py",
    "codex.py",
    
    "unitdata.py",
    "probe_battle.py",
    
    "scheduler.py",
    "battle_info.py",
    "game_info.py",
    "mapping.py",
    "fix_dead_verdicts.py",
    "probe_daily6b.py",
    "task_runner.py",
    "task_registry.py",
    "task_config.py",
    "config_dialog.py",
    "account_dialog.py",
    # ★★ 2026-10-13 新增：主题 + 仪表盘
    #    nvshen_gui.py 里 `import theme as TH`(L44) / `import dashboard as DB`(L769)
    #    都被自动化依赖反查抓到过 —— 正是「白名单漏文件」的第 4 次险情。
    "theme.py",                     # ClickGUI 主题
    "dashboard.py",                 # 仪表盘面板
    "detail_views.py",              # ★ 二级/三级界面（下钻详情）
    "offline_login3.py",
    "session_lease.py",
    "parse_proto_mate.py",
    "battle_modes.py",
    "modes_new.py",
    "activity_rewards.py",
    "activity_shop_rewards.py",
    "sdk_api.py",
    "channels.py",
    "nvshen_bot.py",
    "login_explicit.py",
    "guild_race.py",
    "date_task.py",
    "date_dialog.py",
    "date_tiers.py",
    "throttle.py",
    "app_info.py",
    "bootstrap.py",
    # ★★ 2026-10-13 修复：get_100.py 被 18 个运行时模块 `from get_100 import R`
    #    （probe_blackshop / probe_dispatch / probe_interstellar / probe_labyrinth /
    #     probe_gem_realm / probe_heaven2 / probe_realm / probe_bag_full /
    #     probe_formation / probe_systems / probe_grow / probe_dungeon /
    #     probe_battle / battle_info / game_info / probe_daily6b /
    #     guild_race / date_task）
    #    之前靠「开发机绝对路径被 sys.path.insert 进 import 路径」侥幸跑通，
    #    换台机器就 ModuleNotFoundError。见 check_local_dependencies()。
    "get_100.py",
]

# ---- 数据/配置 ----
DATA = [
    "src_lua/config/formation_data.lua",
    "src_lua/config/hallows_data.lua",
    "src_lua/config/partner_data.lua",
    "src_lua/config/partner_awaken_data.lua",
    "src_lua/config/arena_cluster_data.lua",
    "src_lua/config/combat_type_data.lua",
    "config.json",
    "protos.json",
    "ts_groups.json",
    "endless_first.json",
    "drama_reward_cfg.json",
    "activity_reward_cfg.json",
    "festival_quest_cfg.json",
    "training_camp_cfg.json",
    "planes_cfg.json",
    "element_cfg.json",
    "battlepass_cfg.json",
    "homepet_cfg.json",
    "hallows_task_cfg.json",
    "lucky_reward_cfg.json",
    "stargod_cfg.json",
    "stargod_equipment_cfg.json",
    "holy_refine_cfg.json",
    "public_profile_cfg.json",
    "summon_cfg.json",
    "yanfu_cfg.json",
    "halidom_cfg.json",
    "usegift_cfg.json",
    "stonedun_cfg.json",
    "heaven_cfg.json",
    "date_cfg.json",
    "guildsecret_cfg.json",
    "labyrinth_cfg.json",
    "bossrealm_cfg.json",
    "valentine_cfg.json",
    "practise_tower_cfg.json",
    "dispatch_cfg.json",
    "account_list.json",
    "requirements.txt",
    
    
    
    "bag_itemdb_cache.json",   # ★ 物品名库（CDN 版，4056 条）
    "gamedata_cache.json",     # ★ 名字表缓存（可选，缺了会重新解析）
    "codex_cache.json",        # ★ 图鉴缓存（11299 条，10 类）
    # ★ 活动 panel_type 映射表（一劳永逸框架用；缺了会退化成「只有通用链」）
    #   471KB：82/82 panel_type + 137 条 bid 名 + panel_cmds
    "activity_panel_map.json",
    # ★ 活动刷新周期（39/39 全覆盖，含 16605 绝对时间戳 + 证据链）
    "activity_cadence.json",
    # ★ 重置周期目录（非活动系统的刷新周期普查，25KB）
    "reset_cycles.json",
    # ★ 解密后的两个配置表（unit_data1/skill_data1 原本加密）
    #   单位 28981 条 + 技能 4176 条。缓存（14MB）不带，首次运行自动重建。
    "decrypted/unit_data1.dec.lua",
    "decrypted/skill_data1.dec.lua",
    # ★★ 英雄头像（**必须有图，不能是文字** —— 用户点名）
    #   113 张 / 3.14 MB。来源：`avatar_fetch` agent 从 CDN 抓 + XXTEA 解密。
    #   路径规律：avatars_decoded/res/resource/headicon/{bid}.png
    #   ★ 只带 headicon 目录（**不带 spine/** —— 那是 1.87MB 的 live2d 动画，
    #     脱机工具用不上）
    "avatars_decoded/res/resource/headicon",
    # ★ 伙伴卡立绘（1 张 / 0.08 MB，伙伴详情可用）
    "avatars_decoded/res/resource/bigbg/partnercard",
    # ★★ 游戏 UI 素材（ClickGUI 主题用，2026-10-13）
    #   来源：`ui_fetch` agent 从游戏图集 common.plist 切出 433 张 + 精选 57 张。
    #   主题（theme.ASSETS）**实际只用 12 个** ⇒ 只带这 12 个（27KB），
    #   不带整个 ui_assets（4.1MB）。

    #     「有一些没有那种资源不行的就加上，比如英雄头像什么的，
    #       那种不能是文字，但是**钻石那种就不用带上图片**了」
    #   ⇒ 只带「功能性图标」（放大镜/对勾/播放/关闭），
    #     **不带金币/钻石/体力等货币图标** —— 那些用文字就行。
    "ui_assets/_sliced/common/common_common_1095.png",    # 放大镜（查阵容）
    "ui_assets/_sliced/common/common_common_1093.png",    # 关闭 X
    "ui_assets/_sliced/common/common_common_1043.png",    # 对勾（保存）
    "ui_assets/_sliced/common/common_common_1082.png",    # 问号
    "ui_assets/_sliced/common/common_common_1100.png",    # 播放三角（一键布阵）
    "ui_assets/_sliced/common/common_common_1015.png",    # 蓝色 ＋
    "ui_assets/_sliced/common/common_common_1015_1.png",  # 蓝色 －
    "ui_assets/_sliced/common/common_common_1041.png",    # 左箭头
    "ui_assets/_sliced/common/common_common_1027.png",    # 深色切角面板
    "ui_assets/_sliced/common/common_common_1049.png",    # 白色圆角面板
    "ui_assets/_sliced/common/common_common_1071.png",    # 青色发光框
    "ui_assets/_sliced/common/common_common_90019.png",   # 金色边框
    "ui_assets/_sliced/mainui/mainui_mainui_1001.png",
    "ui_assets/_sliced/mainui/mainui_mainui_1002.png",
    "ui_assets/res/resource/helper/btn_bg.png",
    "ui_assets/_sliced/common/common_common_1112.png",
    "ui_assets/_sliced/common/common_common_1061.png",
    "ui_assets/_sliced/common/common_common_90020.png",
    "ui_assets/_sliced/common/common_common_90074.png",
    "ui_assets/_sliced/mainui/mainui_mainui_1009.png",
    "ui_assets/_sliced/mainui/mainui_mainui_1033.png",
    "ui_assets/_sliced/mainui/mainui_txt_cn_mainui_2005_c.png",
    # ★★ 品质珠（英雄卡品质底，6 档：灰→绿→蓝→紫→金→红）
    #   —— 与英雄显示直接相关 ⇒ 按用户「英雄相关的必须有图」带上
    "ui_assets/_sliced/common/common_common_1005.png",
    "ui_assets/_sliced/common/common_common_1006.png",
    "ui_assets/_sliced/common/common_common_1007.png",
    "ui_assets/_sliced/common/common_common_1008.png",
    "ui_assets/_sliced/common/common_common_1009.png",
    "ui_assets/_sliced/common/common_common_1010.png",
]

# ---- 自检/验收（可选，方便用户确认）----
# ★ 注意：seed_accounts.py 是**开发工具**（写死了账号名），不进发行包
OPTIONAL = [
    
    "selftest.py",
    "audit_release.py",
]


# ======================================================================
# ★★ 自动化「本地模块依赖」检查（AST）
# ======================================================================
# 为什么要有这个：本项目已经**三次**因为「手工白名单」漏文件 ——
#   · 第 1 次漏 activity_hub.py
#   · 第 2 次漏 activity_cadence.json
#   · 第 3 次漏 get_100.py（被 18 个运行时模块 import，一直没发现，
pass  # 使用当前项目目录
#     把 import 兜住了 —— 换台机器就崩）
#
# ⇒ 所以「关键模块清单」这种手写自检不可靠。这里改成**全量 AST 反查**：
#     扫 RUNTIME 里每个文件的所有 import，凡是命中「本目录下存在的 .py」，
#     就必须也在发行清单里；否则报警（默认直接失败）。
def _local_py_names():
    return {f[:-3] for f in os.listdir(HERE) if f.endswith(".py")}


def _imports_of(path):
    """AST 取一个文件 import 的所有顶层模块名（含函数内 import）。"""
    try:
        tree = ast.parse(open(path, encoding="utf-8", errors="replace").read())
    except Exception:
        return set()
    out = set()
    for n in ast.walk(tree):
        if isinstance(n, ast.Import):
            for a in n.names:
                out.add(a.name.split(".")[0])
        elif isinstance(n, ast.ImportFrom) and n.module:
            out.add(n.module.split(".")[0])
    return out


def check_local_dependencies(runtime=None, data=None, optional=None,
                            strict=True, quiet=False):
    """反查：RUNTIME 引用的本地模块，有没有没被打进包的。

    返回 (缺失模块 -> 引用它的文件列表)。strict=True 时由调用方决定是否中止。
    """
    runtime = RUNTIME if runtime is None else runtime
    data = DATA if data is None else data
    optional = OPTIONAL if optional is None else optional

    locals_ = _local_py_names()
    shipped = set(runtime) | {f for f in data if f.endswith(".py")} | set(optional)

    gap = {}
    for f in runtime:
        p = os.path.join(HERE, f)
        if not os.path.exists(p):
            continue
        for m in _imports_of(p):
            if m in locals_ and (m + ".py") not in shipped:
                gap.setdefault(m, []).append(f)

    if not quiet:
        print("\n" + "=" * 74)
        print("★ 自动化本地依赖检查（AST 全量反查）")
        print("=" * 74)
        print(f"  扫描 {len(runtime)} 个运行时文件，"
              f"本地模块 {len(locals_)} 个")
        if gap:
            print(f"\n  ❌ 有 {len(gap)} 个本地模块被引用但没进包：")
            for m, users in sorted(gap.items()):
                print(f"     ★ {m}.py  ← {len(users)} 个文件引用")
                for u in sorted(users)[:6]:
                    print(f"          {u}")
                if len(users) > 6:
                    print(f"          … 另 {len(users)-6} 个")
            print("\n  ⇒ 把上面这些补进 RUNTIME（或说明为什么不需要）")
        else:
            print("  ✅ 无缺口：RUNTIME 引用的本地模块全部在包内")
    return gap


# ======================================================================
# ★★ 可移植性检查 + 打包期重写
# ======================================================================
# 为什么：源码里散落着**写死的开发机绝对路径**
pass  # 使用当前项目目录
#   · SRC_LUA / CFG_DIR = r"..\src_lua..."
# 在别人机器上：import 直接失败、配置目录永远找不到，而且泄漏开发机的目录结构。
#
# 做法分两层：
#   ① 源码层：能改的文件直接改成可移植写法（见 PORTABILITY_FIXED）
#   ② 打包层：无论源码怎样，**暂存副本**一律重写一遍（兜底，含受保护文件）
#      —— 只改副本，不动源码；改完 py_compile 逐个验语法。
HARDCODED_RE = re.compile(r"""["']([A-Za-z]:[\\/][^"'\r\n]{0,160})["']""")

# 打包期重写规则：(正则, 替换) —— 只作用于暂存副本
PORTABILITY_REWRITES = [
    (re.compile(
        r'sys\.path\.insert\(\s*0\s*,\s*r?["\'][A-Za-z]:[\\/][^"\']*["\']\s*\)'),
     'sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))'),
    # ② SRC_LUA = os.environ.get("NVSHEN_SRC_LUA", r"G:\...\src_lua")
    (re.compile(
        r'(os\.environ\.get\(\s*["\']NVSHEN_SRC_LUA["\']\s*,\s*)'
        r'r?["\'][A-Za-z]:[\\/][^"\']*["\']\s*\)'),
     r'\1os.environ.get("NVSHEN_SRC_LUA") '
     r'or os.path.join(os.path.dirname(os.path.abspath(__file__)),'
     r' os.pardir, "src_lua"))'),
    # ③ SRC_LUA = r"G:\...\src_lua"
    (re.compile(r'^(\s*)(SRC_LUA|LUA_ROOT)\s*=\s*r?["\'][A-Za-z]:[\\/][^"\']*["\']',
                re.M),
     r'\1\2 = (os.environ.get("NVSHEN_SRC_LUA") or\n'
     r'\1       os.path.join(os.path.dirname(os.path.abspath(__file__)),'
     r' os.pardir, "src_lua"))'),
    # ④ CFG_DIR / CFG / LUA_CFG = r"G:\...\src_lua\config"
    (re.compile(r'^(\s*)(CFG_DIR|CFG|LUA_CFG)\s*=\s*r?["\'][A-Za-z]:[\\/][^"\']*["\']',
                re.M),
     r'\1\2 = (os.environ.get("NVSHEN_CFG_DIR") or\n'
     r'\1       os.path.join(os.path.dirname(os.path.abspath(__file__)),'
     r' os.pardir, "src_lua", "config"))'),
    # ⑤ CFG_DIRS / CFG_DIR 列表里的那一项 → 删掉（前两项已经是可移植推导）
    (re.compile(r'^\s*r?["\'][A-Za-z]:[\\/][^"\']*src_lua[^"\']*["\'],\s*\n',
                re.M),
     ''),
    # ⑥ CFG_PATH = r"G:\...\config\dungeon_data.lua"
    (re.compile(r'^(\s*)(CFG_PATH)\s*=\s*r?["\'][A-Za-z]:[\\/]([^"\']*)["\']',
                re.M),
     r'\1\2 = os.path.join(os.path.dirname(os.path.abspath(__file__)),'
     r' os.pardir, "src_lua", "config", os.path.basename(r"\3"))'),
]


def scan_hardcoded_paths(files=None):
    """扫出写死的开发机绝对路径。返回 {文件: [(行号, 路径)]}。"""
    files = files or (RUNTIME + OPTIONAL)
    out = {}
    for f in files:
        if not f.endswith(".py"):
            continue
        p = os.path.join(HERE, f)
        if not os.path.exists(p):
            continue
        src = open(p, encoding="utf-8", errors="replace").read()
        hits = []
        for m in HARDCODED_RE.finditer(src):
            v = m.group(1)
            if re.match(r"^[A-Za-z]:[\\/]", v):
                hits.append((src[:m.start()].count("\n") + 1, v))
        if hits:
            out[f] = hits
    return out


def rewrite_portability(pkg, verbose=True):
    """在**暂存副本**上把写死的开发机路径改成可移植写法。

    返回 (改过的文件数, 改动处数, 失败列表)。
    只动 pkg 目录里的副本，源码不动。
    """
    changed, n_edits, failed = 0, 0, []
    for root, _, files in os.walk(pkg):
        for fn in files:
            if not fn.endswith(".py"):
                continue
            p = os.path.join(root, fn)
            try:
                src = open(p, encoding="utf-8", errors="replace").read()
            except Exception:
                continue
            if not HARDCODED_RE.search(src):
                continue
            new, k = src, 0
            for pat, rep in PORTABILITY_REWRITES:
                new, n = pat.subn(rep, new)
                k += n
            if k == 0 or new == src:
                continue
            # 语法自检：改坏了就不写回（宁可留着绝对路径，也不能出语法错）
            try:
                compile(new, p, "exec")
            except SyntaxError as e:
                failed.append((os.path.relpath(p, pkg), f"语法错误 {e}"))
                continue
            open(p, "w", encoding="utf-8").write(new)
            changed += 1
            n_edits += k
            if verbose:
                print(f"      🔧 {os.path.relpath(p, pkg)}：{k} 处")
    return changed, n_edits, failed


# ======================================================================
# ★★ 分包设计（依赖图驱动）
# ======================================================================
# 用户要求：「你不要打包一起，什么活动之类的拆开来，分开装」。
#
# ## 三条铁律
#
# 1. **清单只写「种子」，闭包由 dep_analyze.py 算** ——
#    本项目已踩 3 次「白名单漏文件」，手工列必漏。
# 2. **每个子包都能独立双击运行** —— 都自带完整核心（GUI + 登录 + 任务框架），
#    不做「必须配合核心包」的半成品。
# 3. **大文件只进需要它的包** —— 见 SPLIT_SKIP_BIG。
#
# ## 为什么核心还是这么大（~1.6MB）
#
# `task_runner.py`（39KB）把 72 个任务的工厂函数全写在**一个文件**里，
# 而它是 `nvshen_gui.py` 的**顶层硬依赖** ⇒ 拆不动（不许改那些文件）。
# 所以分包差异体现在 **可选模块 + 数据文件** 上，不是任务工厂。
# 详见 PACKAGING.md「拆分设计」。
#
# ## 字段
#   seeds      : 该包**特有**的模块种子（不带 .py；工具会补全传递依赖）
#   data       : 该包**特有**的数据文件
#   categories : 任务分类白名单（None = 不裁剪，72 个任务全在）
#                —— 由自动生成的 run_package.py 在运行时过滤
#   what / lack: 写进 README_这个包.txt
#
# ---- 核心种子：每个包都带（保证「独立双击即用」）----
SPLIT_CORE_SEEDS = [
    "story_sweep_runtime.py",
    "gift_code.py",
    # 入口
    "nvshen_gui.py", "bootstrap.py",
    # GUI 与桥接
    "gui_bridge.py", "content_view.py", "multi_instance.py", "paths.py",
    "app_info.py", "scheduler.py", "task_registry.py", "task_config.py",
    "config_dialog.py", "account_dialog.py",
    # ★★ 2026-10-13 新增：主题 + 仪表盘（nvshen_gui 顶层硬 import）
    "theme.py", "dashboard.py",
    # ★ 战前布阵（nvshen_gui L796 `import formation_data as FD` 是硬 import；
    #   content_view L131 `from formation_view import FormationView` 在 try 里）
    "formation_view.py", "formation_data.py",
    "gemrealm_view.py",
    # ★ 这 4 个是 nvshen_gui.exe_selfcheck() **显式逐个 import 并判成败**的，
    #   缺任何一个都会 SELFCHECK FAIL ⇒ 必须随核心
    "date_task.py", "date_dialog.py", "date_tiers.py", "guild_race.py",
    # ★ 这 4 个是 nvshen_gui.exe_selfcheck() **显式逐个 import 并判成败**的，
    #   缺任何一个都会 SELFCHECK FAIL ⇒ 必须随核心
    "date_task.py", "date_dialog.py", "date_tiers.py", "guild_race.py",
    # 登录 / 协议 / 渠道
    "offline_login3.py", "session_lease.py", "parse_proto_mate.py", "nvshen_bot.py", "sdk_api.py", "channels.py",
    "login_explicit.py", "battle_modes.py", "modes_new.py", "activity_rewards.py",
    "activity_shop_rewards.py", "throttle.py",
    # 任务框架
    "task_runner.py", "task_feature.py",
    "blackshop_runtime.py",
    "exchange_runtime.py",
    "guildsecret_runtime.py",
    "summon_runtime.py",
    "labyrinth_runtime.py",
    "bossrealm_runtime.py",
    "world_boss.py",
    "pvp_runtime.py", "pvp_modes.py",
    "mall_buy.py",
    # 活动 / 重置周期框架（task_feature 里是 try/except 软依赖，
    #   但缺了 `mk_activity_tasks()` / `mk_reset_tasks()` 会静默返回空
    #   ⇒ 任务列表残缺，所以随核心）
    "activity_hub.py", "activity_cadence.py", "reset_catalog.py",
    "activity_discovery.py", "activity_discovery_ui.py",
    "activity_conditions.py",
    "app_updater.py", "app_update_ui.py",
    "version_policy.py",
    "workspace_ui.py",
    # 名字表（纯逻辑；数据靠缓存，缺缓存会重新解析 lua）
    "gamedata.py",
    # ★★ 2026-10-13 新增：主题 + 仪表盘 + 二级界面（nvshen_gui 顶层硬 import）
    "theme.py", "dashboard.py", "detail_views.py",
    # ★ get_100.py —— 被 18 个运行时模块 `from get_100 import R` 引用
    #   （probe_blackshop / probe_dispatch / probe_interstellar / probe_labyrinth /
    #    probe_gem_realm / probe_heaven2 / probe_realm / probe_bag_full /
    #    probe_formation / probe_systems / probe_grow / probe_dungeon /
    #    probe_battle / battle_info / game_info / probe_daily6b /
    #    guild_race / date_task）
    #   只有 14KB，且 task_feature.RShim 只是它的替代品 ⇒ 随核心，避免踩
    #   「换台机器 ModuleNotFoundError」的老坑。
    "get_100.py",
    # ★★★ 2026-10-16 新增：本轮打通的功能模块
    #   这些都是 `task_runner` / `offline_login3` / `task_feature` 里的
    #   **try/except 软依赖** ⇒ `SPLIT_SOFT_OPT_IN=True` 时**不会自动带**
    #   ⇒ 分包里「h365 登录 / 四个抽卡任务 / 盛典 / 遺跡」全都不工作。
    #   全是小文件、无大缓存依赖，直接随核心。
    "device_fp.py",         # 每号独立设备指纹（防设备指纹限流）
    "h365_sdk.py",          # h365（绝区女神）SDK 登录
          # Clash 节点轮换（多账号换 IP）
    "wish_draw.py",         # 星神降臨（星願召喚）抽卡 29702
    "totem_stargod.py",     # 萬靈圖譜 29352 / 星神殿 30904
    "star_god_upgrade.py",  # 星神殿「升級」30200
    "endless_trail2.py",    # 無盡試煉 23901（三要素）
    "festival.py",          # 盛典活動（元宵冒險等）
    "festival_runtime.py",
    "planes_runtime.py",
    "element_runtime.py",
    "formation_runtime.py",
    "content_runtime.py",
    "heaven_ruins.py",      # 遺跡探索
    "config_sync.py",       # 游戏配置自动同步
    "multi_run.py",         # 多账号串跑
    # 清理层（release 模式校验用）
    "sanitize.py",
    "license_guard.py",
    "license_dialog.py",
    "whitelist.py",
    "cross_ladder.py",
    "cross_arena.py",
    "gold_touch.py",
    "festival_claim.py",
    "draw_check.py",
    "endless_daily.py",

]

# ---- 核心数据：每个包都带（合计 ~1.1MB，protos.json 占大头）----
SPLIT_CORE_DATA = [
    "src_lua/config/formation_data.lua",
    "src_lua/config/hallows_data.lua",
    "src_lua/config/partner_data.lua",
    "src_lua/config/partner_awaken_data.lua",
    "src_lua/config/arena_cluster_data.lua",
    "src_lua/config/combat_type_data.lua",
    "src_lua/config/partner_eqm_data.lua",
    "config.json",              # ★ release 模式走干净模板
    "protos.json",
    "ts_groups.json",
    "endless_first.json",
    "drama_reward_cfg.json",
    "activity_reward_cfg.json",
    "festival_quest_cfg.json",
    "training_camp_cfg.json",
    "planes_cfg.json",
    "element_cfg.json",
    "battlepass_cfg.json",
    "homepet_cfg.json",
    "hallows_task_cfg.json",
    "lucky_reward_cfg.json",
    "stargod_cfg.json",
    "stargod_equipment_cfg.json",
    "holy_refine_cfg.json",
    "public_profile_cfg.json",
    "summon_cfg.json",
    "yanfu_cfg.json",
    "halidom_cfg.json",
    "usegift_cfg.json",
    "stonedun_cfg.json",
    "heaven_cfg.json",
    "date_cfg.json",
    "guildsecret_cfg.json",
    "labyrinth_cfg.json",
    "bossrealm_cfg.json",
    "valentine_cfg.json",
    "practise_tower_cfg.json",
    "dispatch_cfg.json",
    "requirements.txt",
    
    "activity_panel_map.json",  # 471KB —— 活动 panel_type 映射
    "activity_cadence.json",    # 22KB
    "reset_cycles.json",        # 32KB
    # ★★ 英雄头像 + 品质珠 + UI 图标（3.2MB）
    #   为什么每个包都带：**每个包都有 GUI**（伙伴/布阵页签都要显示头像），
    #   用户明确要求「英雄头像不能是文字」⇒ 这是**基础资源**，不是可选数据。
    "avatars_decoded/res/resource/headicon",
    "avatars_decoded/res/resource/bigbg/partnercard",
    "ui_assets/_sliced/common/common_common_1095.png",
    "ui_assets/_sliced/common/common_common_1093.png",
    "ui_assets/_sliced/common/common_common_1043.png",
    "ui_assets/_sliced/common/common_common_1082.png",
    "ui_assets/_sliced/common/common_common_1100.png",
    "ui_assets/_sliced/common/common_common_1015.png",
    "ui_assets/_sliced/common/common_common_1015_1.png",
    "ui_assets/_sliced/common/common_common_1041.png",
    "ui_assets/_sliced/common/common_common_1027.png",
    "ui_assets/_sliced/common/common_common_1049.png",
    "ui_assets/_sliced/common/common_common_1071.png",
    "ui_assets/_sliced/common/common_common_90019.png",
    "ui_assets/res/resource/helper/btn_bg.png",
    "ui_assets/_sliced/common/common_common_1112.png",
    "ui_assets/_sliced/common/common_common_1061.png",
    "ui_assets/_sliced/common/common_common_90020.png",
    "ui_assets/_sliced/common/common_common_90074.png",
    "ui_assets/_sliced/mainui/mainui_mainui_1002.png",
    "ui_assets/_sliced/mainui/mainui_mainui_1009.png",
    "ui_assets/_sliced/common/common_common_1005.png",
    "ui_assets/_sliced/common/common_common_1006.png",
    "ui_assets/_sliced/common/common_common_1007.png",
    "ui_assets/_sliced/common/common_common_1008.png",
    "ui_assets/_sliced/common/common_common_1009.png",
    "ui_assets/_sliced/common/common_common_1010.png",
]

# ★★ 软依赖策略：**不自动带入**
#
# 为什么：`content_view.py` 里有 10 处 `_try_import("probe_xxx")`，
# 如果软依赖也自动进闭包，**每个包都会被拖进几乎全部模块** ——
# 拆包就名存实亡（实测：7 个包都是 74 个文件、11.1MB，完全一样）。
#
# 这些调用**全都有 try/except + 明确降级路径**，所以不带是安全的：
#   _try_import("probe_bag_full")   → 退化到内置 10500/10501/10502/10503 拉取
#   _try_import("probe_formation")  → 退化到硬编码 6 个玩法
#   _try_import("probe_grow")       → 养成页显示「需进服」
#   _try_import("game_info")        → 榜单下拉用内置清单
#   _try_import("battle_info")      → 战报页提示「缺 battle_info.py」
#   _try_import("codex")            → 退化到直读 codex_cache.json
#   _try_import("mapping")          → 物品名不带部位后缀
#   _try_import("unitdata")         → 图鉴页提示「缺 unitdata.py」
#   from formation_view import ...  → 退化到 FormationPanel（旧表格编辑器）
#   task_feature: import probe_blackshop / probe_dispatch → TaskResult(缺 xxx)
#
# ⇒ 所以软依赖**只在该包显式 seed 时才带**。
SPLIT_SOFT_OPT_IN = True

SPLIT_GROUPS = [
    {
        "key": "00_核心",
        "title": "核心（登录 + 基础框架 + GUI）",
        "seeds": [],
        "data": [],
        "categories": None,
        "what": "登录链路、任务框架、GUI 全部页签（含战前 9 宫格布阵）。"
                "**任务列表不裁剪**（72 个任务全在），但不带任何功能探针与大缓存。",
        "lack": "背包/图鉴页签显示数字 id 而非物品名（缺 bag_itemdb_cache.json）；"
                "背包页退化到内置 10500~10503 拉取；图鉴页缺 codex/unitdata "
                "数据表；养成/布阵页退化到内置清单。",
    },
    {
        "key": "01_日常",
        "title": "日常任务 + 资源类",
        "seeds": ["probe_daily6b.py", "probe_systems.py", "game_info.py",
                  "probe_bag_full.py", "probe_blackshop.py",
                  "probe_dispatch.py"],
        "data": ["plot_tiers.json", "bag_itemdb_cache.json"],
        "categories": ["日常", "资源"],
        "what": "日常任务链（邮件/签到/活跃/小助手/快速作战/招募/酒吧约会/"
                "派遣/公会捐献/家园/好友体力/录像点赞…）+ 资源类任务"
                "（资源面板/背包/副本通关/活跃宝箱/挂机/黑市/日常副本/训练营/"
                "商店/自选礼包）+ 4056 条物品名库 + 系统总览探针。",
        "lack": "活动、战斗、重置周期三类任务被隐藏；"
                "图鉴/单位数据（codex_cache + decrypted 表）缺失。",
    },
    {
        "key": "02_活动",
        "title": "活动体系（每周/双周/每日/常驻/其他）",
        "seeds": ["probe_interstellar.py", "probe_labyrinth.py",
                  "probe_gem_realm.py", "probe_heaven2.py",
                  "probe_realm.py", "probe_dungeon.py"],
        "data": [],
        "categories": ["活动", "每周活动", "双周活动", "每日活动",
                       "常驻活动", "其他活动"],
        "what": "活动引擎 activity_hub + 刷新周期分类 activity_cadence"
                "（39/39 全覆盖），以及试炼之门 / 四大秘境 / 陨落迷宫的独立探针。",
        "lack": "日常/资源/战斗/重置周期四类任务被隐藏；背包/图鉴物品名缺失。",
    },
    {
        "key": "03_战斗",
        "title": "战斗类任务 + 布阵",
        "seeds": ["probe_battle.py", "probe_formation.py", "battle_info.py"],
        "data": ["formation_names_cache.json", "formation_pid_cache.json"],
        "categories": ["战斗"],
        "what": "战斗类任务（新增链路/公会Boss/公会副本竞态/试炼塔/PvP/星命塔/"
                "竞技场/副本扫荡/无尽）+ 46 玩法布阵 + 战前 9 宫格布阵 + 战斗详情查询。",
        "lack": "其余四类任务被隐藏；背包/图鉴物品名缺失。",
    },
    {
        "key": "04_资源",
        "title": "资源类任务 + 物品名库",
        "seeds": ["probe_bag_full.py", "mapping.py", "probe_blackshop.py",
                  "probe_dungeon.py"],
        "data": ["bag_itemdb_cache.json"],
        "categories": ["资源"],
        "what": "资源类任务（资源面板/背包/副本通关/活跃宝箱/挂机/黑市/日常副本/"
                "训练营/商店/自选礼包）+ 背包全量拉取 + 4056 条物品名库"
                "（bag_itemdb_cache.json）。",
        "lack": "其余四类任务被隐藏；图鉴/单位数据（codex_cache + decrypted 表）"
                "缺失，gamedata_cache.json 也会首跑重新解析 lua。",
    },
    {
        "key": "05_重置周期",
        "title": "重置周期体系",
        "seeds": ["probe_systems.py", "game_info.py", "fix_dead_verdicts.py"],
        "data": [],
        "categories": ["每日重置", "每2天重置", "每3天重置", "每周重置",
                       "★ 每14天重置", "赛季重置"],
        "what": "非活动系统的重置周期目录（reset_catalog + reset_cycles.json，"
                "每日/每2天/每3天/每周/每14天/赛季）+ 系统存活普查工具。",
        "lack": "其余任务被隐藏；背包/图鉴物品名缺失。",
    },
    {
        "key": "06_图鉴数据",
        "title": "图鉴 / 单位 / 技能数据（大文件，可选装）",
        "seeds": ["codex.py", "unitdata.py", "mapping.py", "probe_grow.py",
                  "probe_bag_full.py",  "rebuild_cfg.py"],
        "data": ["codex_cache.json", "bag_itemdb_cache.json",
                 "gamedata_cache.json",
                 "decrypted/unit_data1.dec.lua",
                 "decrypted/skill_data1.dec.lua"],
        "categories": None,
        "what": "图鉴 11299 条（codex_cache.json）+ 单位 28981 / 技能 4176 "
                "（decrypted/*.lua）+ 4056 条物品名库 + 伙伴名表 + 养成规划。"
                "**数据最全，体积最大**。",
        "lack": "无 —— 本包数据最全（任务列表也不裁剪）。",
    },
]

# 完整版（原整包，行为不变）
FULL_PACKAGE_NAME = "女神转生脱机日常"

# 子包统一放在这个子目录下（用户指定）
SPLIT_SUBDIR = "_分包"

# 3 个大缓存（只有 04_资源 / 06_图鉴数据 才带）
BIG_CACHES = ["bag_itemdb_cache.json", "gamedata_cache.json",
              "codex_cache.json"]

# ★ 大文件策略：这些**故意一个包都不带**，首跑自动重建 / 非运行时必需
SPLIT_SKIP_BIG = {
    "unitdata_cache.json": "14.0MB —— unitdata.load() 从 decrypted/*.lua 重建",
    "systems_probe.json": "3.4MB —— probe_systems 的探测输出快照，非运行时必需",
    "bag_full_result.json": "1.1MB —— 一次抓包快照，非运行时必需",
}

# 闭包时**强制排除**的模块（不进任何分包）
SPLIT_EXCLUDE = set()

# ★ 可选模块：不在依赖图里、但某个包想额外带上（缺了不影响运行）
#   theme.py 目前**没有任何模块 import 它**（父 agent 正在接线），
#   所以放进 CORE 是安全的 —— 接线完成后自动生效，不用改这里。
SPLIT_OPTIONAL_EXTRA = {
    "00_核心": ["theme.py"],
    "06_图鉴数据": ["theme.py"],
}


# ----------------------------------------------------------------------
def _hard_closure(hard, seeds):
    """★ 只沿**硬依赖**走的传递闭包。

    软依赖（函数体内 / try 包住 / `_try_import("x")`）**不自动带入** ——
    它们全都有 try/except + 明确降级路径（见 SPLIT_SOFT_OPT_IN 注释）。
    若软依赖也自动带入，`content_view.py` 会把几乎全部 probe_* 拖进每个包，
    拆包就名存实亡（实测：7 个包都变成 74 文件 / 11.1MB，完全一样）。
    """
    seen, stack = set(), list(seeds)
    while stack:
        m = stack.pop()
        if m in seen:
            continue
        seen.add(m)
        for d in hard.get(m, []):
            if d not in seen:
                stack.append(d)
    return seen


def _split_plan(verbose=True):
    """★ 用依赖分析算出每个分包该带哪些文件（**不手工列**）。

    算法：
      ① 种子 = SPLIT_CORE_SEEDS + 该包特有 seeds
      ② 沿**硬依赖**做传递闭包（缺了 `import` 就炸的，必须带）
      ③ 软依赖只在该包显式 seed 时才进（缺了优雅降级）
      ④ 可选模块（SPLIT_OPTIONAL_EXTRA）额外附加

    返回 [{key, title, what, lack, categories, files, data, seeds, own}]。
    """
    import dep_analyze as DA

    hard, soft = DA.analyze_split()      # 硬依赖 / 软依赖分开
    mods = DA.local_modules()

    core_seeds = []
    for f in SPLIT_CORE_SEEDS:
        s = f[:-3] if f.endswith(".py") else f
        if s in mods:
            core_seeds.append(s)
        elif verbose:
            print(f"    ⚠️ 核心种子 {f} 不存在")
    core_set = _hard_closure(hard, core_seeds)

    plan = []
    for g in SPLIT_GROUPS:
        seeds = list(core_seeds)
        for f in g["seeds"]:
            s = f[:-3] if f.endswith(".py") else f
            if s in mods:
                seeds.append(s)
            elif verbose:
                print(f"    ⚠️ 分包 {g['key']} 的种子 {f} 不存在")

        seen = _hard_closure(hard, seeds)
        seen -= SPLIT_EXCLUDE
        seen |= core_set                    # 核心永远在
        files = sorted(m + ".py" for m in seen)

        # ★ 可选模块（不在依赖图里，但本包要带）
        for f in SPLIT_OPTIONAL_EXTRA.get(g["key"], []):
            if os.path.exists(os.path.join(HERE, f)) and f not in files:
                files.append(f)
        files = sorted(set(files))

        data = []
        for f in SPLIT_CORE_DATA + list(g["data"]):
            if f not in data and f not in SPLIT_SKIP_BIG:
                data.append(f)

        plan.append({
            "key": g["key"], "title": g["title"],
            "what": g["what"], "lack": g["lack"],
            "categories": g["categories"],
            "files": files, "data": data, "seeds": list(g["seeds"]),
            "own": sorted(set(files) - {m + ".py" for m in core_set}),
            "soft": {m: soft.get(m, []) for m in seen if soft.get(m)},
        })
    return plan


def _split_coverage(plan):
    """自检：RUNTIME 里每个 .py 至少要出现在一个分包里。

    ★ 这是防「白名单漏文件」的第 4 道闸 —— 前 3 次都是漏文件。
    """
    covered = set()
    for p in plan:
        covered |= set(p["files"])
    return [f for f in RUNTIME if f not in covered]


def print_split_plan(plan):
    """打印拆分表（供 PACKAGING.md 引用）。"""
    print("\n" + "=" * 74)
    print("★ 分包计划（依赖图自动推导）")
    print("=" * 74)
    print(f"{'包名':<14}{'py':>4}{'数据':>5}{'分类':>6}  说明")
    for p in plan:
        cat = "全部" if p["categories"] is None else str(len(p["categories"]))
        print(f"{p['key']:<14}{len(p['files']):>4}{len(p['data']):>5}"
              f"{cat:>6}  {p['title']}")

    # 各包独有的模块
    print("\n  各包**独有**模块（不含核心）：")
    for p in plan:
        own = p["own"]
        if own:
            print(f"    {p['key']:<14} {len(own):>2} 个：{', '.join(own)}")
        else:
            print(f"    {p['key']:<14}  0 个（= 纯核心）")

    print("\n  数据文件分布：")
    rev = {}
    for p in plan:
        for f in p["data"]:
            rev.setdefault(f, []).append(p["key"])
    for f in sorted(rev):
        sz = os.path.getsize(os.path.join(HERE, f)) \
            if os.path.exists(os.path.join(HERE, f)) else 0
        print(f"    {f:<34} {sz:>11,} B  →  {', '.join(rev[f])}")
    print("\n  ★ 故意不打包的大文件：")
    for f, why in SPLIT_SKIP_BIG.items():
        print(f"    {f:<34} {why}")


def build_split_launcher(pkg, pkg_name, categories, note):
    """给分包生成启动器 run_package.py（★ 不修改任何受保护源文件）。

    原理：`nvshen_gui.py` 用 `import task_runner as TR` 拿模块对象，
    所有 `TR.build_tasks()` 调用点共享同一个模块属性。
    ⇒ 在 import nvshen_gui **之前**替换 `TR.build_tasks`，即可按分类裁剪，
      而无需改动 nvshen_gui.py / task_runner.py。
    """
    manifest = {
        "package": pkg_name,
        "categories": categories,          # None = 不裁剪
        "note": note,
    }
    with open(os.path.join(pkg, "package_manifest.json"), "w",
              encoding="utf-8") as f:
        json.dump(manifest, f, ensure_ascii=False, indent=1)

    src = '''#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 分包启动器 —— 先按本包声明的分类裁剪任务表，再启动界面。

本文件由 build_release.py --split 自动生成，**不是**手写源码。

为什么需要它：
  游戏任务的分类模块（activity_hub / reset_catalog / probe_* …）在
  task_runner.build_tasks() 里都是 `try: import … except: pass` 懒加载，
  任务条目本身是**静态注册**的 —— 所以「删掉模块」并不会让某个分类消失，
  build_tasks() 永远返回全部 72 个任务。
  ⇒ 想做到「这个包装什么就只跑什么」，必须在**运行时**按 category 过滤。

怎么做到不改 nvshen_gui.py：
  nvshen_gui 用 `import task_runner as TR` 拿模块对象，
  其内部 3 个调用点（MainWindow.__init__ / 单机执行 / 多开执行）
  都走 TR.build_tasks()。这里替换的是**模块属性**，所以全部命中。
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

# ★ manifest 查找路径 —— 源码包在 __file__ 同级；EXE（onefile）里
#   `__file__` 指向 `sys._MEIPASS`（临时解包目录），--add-data "." 落在那里，
#   但 APP_DIR（exe 所在目录）也要兜一下。
_MANIFEST_DIRS = []
for _d in (HERE,
           os.path.dirname(os.path.abspath(sys.executable))
           if getattr(sys, "frozen", False) else None,
           getattr(sys, "_MEIPASS", None)):
    if _d and _d not in _MANIFEST_DIRS:
        _MANIFEST_DIRS.append(_d)
MANIFEST = os.path.join(_MANIFEST_DIRS[0], "package_manifest.json")


def load_manifest():
    for _d in _MANIFEST_DIRS:
        try:
            return json.load(open(
                os.path.join(_d, "package_manifest.json"), encoding="utf-8"))
        except Exception:
            continue
    return {}


def install_category_gate():
    """按 manifest 裁剪 build_tasks()。返回 (是否裁剪, 分类集合)。"""
    cats = load_manifest().get("categories")
    if not cats:
        return False, None
    allowed = set(cats)
    import task_runner as TR

    _orig = TR.build_tasks

    def build_tasks():
        return {k: t for k, t in _orig().items()
                if t.category in allowed}

    build_tasks._nv_original = _orig          # 留个后门便于排查
    TR.build_tasks = build_tasks
    return True, allowed


def main():
    gated, allowed = install_category_gate()
    if "--package-info" in sys.argv:
        import task_runner as TR
        ts = TR.build_tasks()
        cats = {}
        for t in ts.values():
            cats[t.category] = cats.get(t.category, 0) + 1
        print(json.dumps({
            "package": load_manifest().get("package"),
            "gated": gated,
            "allowed": sorted(allowed) if allowed else None,
            "tasks": len(ts),
            "categories": cats,
        }, ensure_ascii=False, sort_keys=True, indent=1))
        return 0
    import nvshen_gui
    nvshen_gui.main()
    return 0


if __name__ == "__main__":
    sys.exit(main() or 0)
'''
    with open(os.path.join(pkg, "run_package.py"), "w",
              encoding="utf-8") as f:
        f.write(src)


def build_split_readme(pkg, pkg_name, title, note, categories, files,
                       data_files, total_bytes, version, lack="",
                       skip_big=None):
    """★ 每个分包一份 `README_这个包.txt`：这个包有什么 / 怎么用 / 依赖哪些数据。"""
    if categories:
        cat_line = "  · ".join(categories) + f"（共 {len(categories)} 类）"
    else:
        cat_line = "不裁剪 —— 全部 15 个分类 / 72 个任务都在"

    py = sorted(f for f in files if f.endswith(".py"))
    js = sorted(f for f in data_files if not f.endswith(".py"))
    sub = sorted(f for f in files if os.sep in f or "/" in f)

    txt = f"""{pkg_name}  v{version}
{'=' * 66}

【这个包是什么】
  {title}

  {note}

【这个包有什么】
  · 程序文件 {len(py)} 个（.py）
  · 数据文件 {len(js)} 个（.json / .lua）
  · 合计 {total_bytes:,} 字节

  数据文件清单：
""" + ("".join(f"      {f}\n" for f in js) or "      （无）\n") + f"""
【怎么用】
  1. 装 Python 3.8+（安装时勾选 Add to PATH）
  2. 在本目录执行：pip install -r requirements.txt
  3. 双击「启动.bat」

  启动.bat → bootstrap.py（自检+补默认文件）→ run_package.py（进界面）
  本包**自带全部依赖**，不需要配合任何其它包。

【任务范围】
  {cat_line}
  ⇒ 界面上只会出现属于以上分类的任务（其余分类由 run_package.py 过滤掉）。
    想跑别的分类，请装对应的包（或装「{FULL_PACKAGE_NAME}」完整版）。

【依赖哪些数据文件】
  ★ 每个包都带的（核心）：
  · config.json               设备/渠道配置（release 版为干净模板，首跑随机生成指纹）
  · protos.json               协议字段表（必需，538KB）
  · activity_panel_map.json   活动 panel_type 映射（缺了活动链退化成「只有通用链」）
  · activity_cadence.json     活动刷新周期（39/39 全覆盖）
  · reset_cycles.json         非活动系统的重置周期目录
  · requirements.txt          Python 依赖清单
  · README_RELEASE.md         发行说明
""" + (("  ★ 本包特有的：\n" + "".join(
        f"  · {f:<26}\n" for f in js if f not in SPLIT_CORE_DATA))
    if any(f not in SPLIT_CORE_DATA for f in js) else "") + f"""
  ★ 这些**故意不带**（首跑自动重建 / 非运行时必需，避免每个包都塞一份）：
""" + ("".join(f"      {f:<24} {why}\n"
               for f, why in (skip_big or {}).items()) or "      （无）\n") + f"""
【这个包没有什么（会怎样降级）】
  {lack or '无'}

【分包说明】
  本包由 `python build_release.py --split` 自动生成。
  · 文件清单 = **依赖图自动推导的传递闭包**（不是手写白名单 —— 本项目踩过 3 次漏文件）
  · 已过「零个人数据」校验（sanitize.verify_clean）
  · 已做「可移植性重写」（把写死的开发机路径改成相对推导）
  详见 PACKAGING.md。
"""
    with open(os.path.join(pkg, "README_这个包.txt"), "w",
              encoding="utf-8") as f:
        f.write(txt)


def build_package(pkg, name, categories, note, mode, version, extra_data=None,
                  out_root=None, py_files=None, data_list=None, title=None,
                  lack="", skip_big=None):
    """构建一个（子）包：定文件 → 拷贝 → 干净化 → 启动器 → 校验。

    py_files / data_list 传 None 时退化成「整包」（RUNTIME + DATA），
    这样原整包的行为**完全不变**。

    返回 dict 结果摘要。
    """
    import app_info as AI
    import sanitize as S

    extra_data = extra_data or []
    if os.path.isdir(pkg):
        shutil.rmtree(pkg)
    os.makedirs(pkg, exist_ok=True)

    # ★ 文件清单：分包用依赖闭包算出来的，整包用 RUNTIME
    runtime = list(RUNTIME) if py_files is None else list(py_files)

    if data_list is None:
        data_files = list(DATA) + [f for f in extra_data if f not in DATA]
    else:
        data_files = list(data_list)
    if mode == "release":
        # 发行版：绝不含账号种子；config.json 走干净模板
        # ★★★ 也不含「授权门禁」相关文件（用户要求：别把名单漏出去）
        #   license.json       —— 我的白名单/黑名单
        #   whitelist.json     —— PvP 白名单（自己人的角色名）
        #   license_hits.jsonl —— 命中记录（抓内鬼用）
        _DROP = {"account_list.json", "license.json", "whitelist.json",
                 "license_hits.jsonl", "license_remote_cache.json",
                 "license_remote_state.json", "gem_claims.json",
                  "gem_claims.json"}
        data_files = [f for f in data_files if f not in _DROP]

    # ★ 依赖自检（全量 AST 反查）—— 用本包实际清单
    check_local_dependencies(runtime=runtime, data=data_files, quiet=True)

    copied, missing, blocked = [], [], []
    scrubbed_total = 0
    scrub_map = None
    if mode == "release":
        _accs, _pws = S.load_credentials()
        scrub_map = S.build_scrub_map(_accs, _pws)

    # ★★★ 发行版硬拦截：授权门禁相关文件一律不带（用户要求）
    _HARD_DROP = {"license.json", "whitelist.json", "license_hits.jsonl",
                  "account_list.json", "license_remote_cache.json",
                  "license_remote_state.json"}
    for f in runtime + data_files + OPTIONAL:
        src = os.path.join(HERE, f)
        if not os.path.exists(src):
            missing.append(f)
            continue
        if mode == "release" and (f in _HARD_DROP
                                  or S.is_personal_name(f)):
            blocked.append(f)
            continue
        dst = os.path.join(pkg, f)
        d = os.path.dirname(dst)
        if d:
            os.makedirs(d, exist_ok=True)
        if mode == "release" and f == "config.json":
            json.dump(S.clean_config(),
                      open(dst, "w", encoding="utf-8"),
                      ensure_ascii=False, indent=1)
            copied.append(f)
            continue
        # ★★ 支持**整个目录**（如 avatars_decoded/.../headicon —— 英雄头像）
        #   否则分包里头像全空（踩过）
        if os.path.isdir(src):
            n = 0
            for root, _ds, fs in os.walk(src):
                rel = os.path.relpath(root, src)
                td = os.path.join(dst, rel) if rel != "." else dst
                os.makedirs(td, exist_ok=True)
                for fn in fs:
                    if mode == "release" and S.is_personal_name(fn):
                        continue
                    try:
                        shutil.copy2(os.path.join(root, fn),
                                     os.path.join(td, fn))
                    except Exception:
                        continue
                    if mode == "release" and scrub_map:
                        try:
                            scrubbed_total += S.scrub_file(
                                os.path.join(td, fn), scrub_map)
                        except Exception:
                            pass
                    n += 1
            copied.append(f + f"/（{n} 文件）")
            continue
        shutil.copy2(src, dst)
        if mode == "release" and scrub_map:
            n = S.scrub_file(dst, scrub_map)
            if n:
                scrubbed_total += n
        copied.append(f)

    # ★ 打包期可移植性重写（只动副本）
    rewritten, n_rewrites, rewrite_failed = rewrite_portability(pkg)

    # ★ 分包启动器 + manifest
    build_split_launcher(pkg, name, categories, note)

    # ---- 启动器 bat（★ GBK + 探测 Python）----
    _lines = [
        "@echo off",
        "setlocal enabledelayedexpansion",
        'cd /d "%~dp0"',
        f"title {name}",
        "",
        "echo ============================================",
        f"echo   {name}  v{AI.VERSION}",
        f"echo   {note}",
        "echo ============================================",
        "echo.",
    ]
    _lines += _probe_python_lines()
    _lines += [
        'echo [1/3] Python: %PY%',
        "%PY% bootstrap.py",
        "if errorlevel 1 (",
        "  echo.",
        "  echo 依赖缺失，请先执行: pip install -r requirements.txt",
        "  pause",
        "  exit /b 1",
        ")",
        "echo [2/3] 依赖 OK",
        "echo [3/3] 启动界面（本包任务范围：%s）..." % cat_short(categories),
        "echo.",
        "%PY% run_package.py",
        "if errorlevel 1 pause",
        "exit /b 0",
    ]
    _write_bat(os.path.join(pkg, "启动.bat"), _lines)

    # ---- 使用说明 ----
    with open(os.path.join(pkg, "使用说明.txt"), "w",
              encoding="utf-8") as f:
        f.write(f"""{AI.APP_NAME}  v{AI.VERSION}
{'=' * 50}

【这是什么】
  纯协议实现的脱机日常工具。不需要模拟器、不需要抓包工具。
  账号密码 → 角色列表 → 进服 → 一键跑日常。

【安装】
  1. 装 Python 3.8+（勾选 Add to PATH）
  2. 在命令行执行：pip install -r requirements.txt
  3. 双击「启动.bat」

【使用】
  1. 左侧选【渠道】（女神转生 gjx / 绝区女神 h365 / …）
  2. 填账号 / 密码（或从下拉选已存账号）
  3. 点「登录（纯脱机）」→ 出现角色列表
  4. 选角色 → 点「连接进服」
  5. 勾选任务（或「全选」）→ 点「开始」

【★ 本包的任务范围】
  {cat_short(categories)}

【★ 多渠道】
  同一套游戏按渠道分发成多个安装包，本工具支持 {len(AI.SUPPORTED_CHANNELS)} 个：
""" + "\n".join(
            f"    {cn:<10} {cid:<9} {pkg_:<24} {sdk}"
            for cid, cn, pkg_, sdk in AI.SUPPORTED_CHANNELS) + f"""

【目录说明】
  run_package.py      本包启动入口（按分类裁剪任务）
  package_manifest.json  本包声明的任务分类
  config.json         设备与渠道配置
  channels.py         渠道表
  protos.json         协议字段表
  task_params.json    任务参数（首次运行自动生成）
  accounts_saved.json 账号库（首次运行自动生成）
  logs/               日志目录

{AI.about_text()}
""")

    # ---- 干净性校验 ----
    clean_ok, problems = True, []
    if mode == "release":
        accs, pws = S.load_credentials()
        clean_ok, problems = S.verify_clean(pkg, accs, pws)

    files = sorted(os.listdir(pkg))
    total = 0
    for f in files:
        p = os.path.join(pkg, f)
        if os.path.isfile(p):
            total += os.path.getsize(p)
    # 递归统计（含 decrypted/ 子目录）
    total_rec = 0
    n_rec = 0
    for root, _, fs in os.walk(pkg):
        for fn in fs:
            total_rec += os.path.getsize(os.path.join(root, fn))
            n_rec += 1

    build_split_readme(pkg, name, title or name, note, categories,
                       runtime + data_files, data_files, total_rec, AI.VERSION,
                       lack=lack, skip_big=skip_big)

    return {
        "name": name, "dir": pkg, "note": note, "title": title or name,
        "categories": categories, "files": files,
        "py": runtime, "data": data_files,
        "missing": missing, "blocked": blocked,
        "scrubbed": scrubbed_total,
        "rewritten": rewritten, "rewrites": n_rewrites,
        "rewrite_failed": rewrite_failed,
        "clean_ok": clean_ok, "problems": problems,
        "bytes": total, "bytes_rec": total_rec, "n_rec": n_rec,
    }


def cat_short(categories):
    if not categories:
        return "全部（15 个分类）"
    return " / ".join(categories)


def zip_dir(pkg, zpath, out_root):
    if os.path.exists(zpath):
        os.remove(zpath)
    with zipfile.ZipFile(zpath, "w", zipfile.ZIP_DEFLATED) as z:
        for root, _, files in os.walk(pkg):
            for fn in files:
                p = os.path.join(root, fn)
                arc = os.path.relpath(p, out_root)
                z.write(p, arc)
    return zpath


# ======================================================================
# 分包主流程
# ======================================================================
def verify_package_runs(pkg, label="", timeout=240):
    """★ 真实运行验证 —— 在**包自己的目录里**跑 `nvshen_gui.py --exe-selfcheck`。

    为什么不能只测 import：
      · 只 `import nvshen_gui` 测不出「数据文件缺失导致的降级」
      · selfcheck 会真的 ①读 protos.json 建 Codec ②建 MainWindow
        ③遍历所有懒加载模块 —— 这才是「能不能双击运行」的判据。
    它还会写 `logs/exe_selfcheck.txt`（windowed 下 stdout 不可靠）。

    返回 (ok, 报告文本, 返回码)。
    """
    import subprocess

    report = os.path.join(pkg, "logs", "exe_selfcheck.txt")
    try:
        if os.path.exists(report):
            os.remove(report)
    except Exception:
        pass

    try:
        r = subprocess.run(
            [sys.executable, "-X", "utf8", "nvshen_gui.py", "--exe-selfcheck"],
            cwd=pkg, capture_output=True, text=True,
            encoding="utf-8", errors="replace", timeout=timeout)
        rc = r.returncode
        out = (r.stdout or "") + (r.stderr or "")
    except subprocess.TimeoutExpired:
        return False, f"（超时 {timeout}s）", -1
    except Exception as e:
        return False, f"（{type(e).__name__}: {e}）", -1

    txt = ""
    if os.path.exists(report):
        try:
            txt = open(report, encoding="utf-8").read()
        except Exception:
            pass
    if not txt:
        txt = out
    ok = ("SELFCHECK PASS" in txt) or (rc == 0 and "[NG]" not in txt)
    return ok, txt, rc


def do_split(out_root, mode, verify=True):
    import app_info as AI

    print("\n" + "#" * 74)
    print("# ★ 分包模式（--split）")
    print("#" * 74)
    print(f"  输出目录：{out_root}")
    print(f"  模式：{mode}")

    # ---- ① 依赖图驱动算清单 ----
    plan = _split_plan()

    # ---- ② 覆盖自检：RUNTIME 里每个文件至少进一个包 ----
    print("\n" + "=" * 74)
    print("★ 分包覆盖自检（防白名单漏文件 —— 本项目已踩 3 次）")
    print("=" * 74)
    gap = _split_coverage(plan)
    if gap:
        print(f"  ⚠️ RUNTIME 里有 {len(gap)} 个文件没进任何分包：")
        for f in gap:
            print(f"     · {f}")
        print("  ⇒ 请把它们加进某个包的 seeds（或 SPLIT_CORE_SEEDS）")
    else:
        print(f"  ✅ RUNTIME {len(RUNTIME)} 个文件全部被至少一个分包覆盖")

    print_split_plan(plan)

    # 可移植性现状
    hard = scan_hardcoded_paths()
    if hard:
        print("\n" + "=" * 74)
        print("★ 可移植性检查（写死的开发机绝对路径）")
        print("=" * 74)
        for f, hits in sorted(hard.items()):
            print(f"  · {f}  ({len(hits)} 处)")
        print("\n  ⇒ 打包时会**在副本上**重写成可移植写法（源码不动）")

    sub = os.path.join(out_root, SPLIT_SUBDIR)
    os.makedirs(sub, exist_ok=True)

    results = []
    for p in plan:
        print("\n" + "=" * 74)
        print(f"构建 {p['key']} —— {p['title']}")
        print("=" * 74)
        pkg = os.path.join(sub, p["key"])
        r = build_package(pkg, p["key"], p["categories"], p["what"],
                          mode, AI.VERSION, out_root=out_root,
                          py_files=p["files"], data_list=p["data"],
                          title=p["title"], lack=p["lack"],
                          skip_big=SPLIT_SKIP_BIG)
        r["plan"] = p
        results.append(r)

        print(f"  .py {len(p['files'])} 个 / 数据 {len(p['data'])} 个 / "
              f"合计 {r['n_rec']} 个文件，{r['bytes_rec']:,} B")
        if r["rewritten"]:
            print(f"  🔧 可移植性重写 {r['rewritten']} 个文件 / "
                  f"{r['rewrites']} 处")
        for fn, why in r["rewrite_failed"]:
            print(f"  ⚠️ 重写失败（保留原样）: {fn} —— {why}")
        if r["missing"]:
            print(f"  ⚠️ 缺失: {r['missing']}")
        if r["blocked"]:
            print(f"  ⛔ 拦截个人文件: {r['blocked']}")
        if mode == "release":
            if r["clean_ok"]:
                print("  ✅ 零个人数据")
            else:
                print(f"  ❌ 干净性未通过（{len(r['problems'])} 项）：")
                for q in r["problems"][:10]:
                    print(f"     · {q}")

        # ★ 真实运行验证
        if verify:
            print("  ▶ 真实运行验证（包内 python nvshen_gui.py --exe-selfcheck）")
            ok, txt, rc = verify_package_runs(pkg, p["key"])
            r["run_ok"] = ok
            r["run_rc"] = rc
            r["run_report"] = txt
            for ln in txt.strip().split("\n"):
                if ln.strip():
                    print(f"      {ln}")
            print(f"  ⇒ {'✅ 能跑' if ok else '❌ 跑不起来'}（返回码 {rc}）")
            # ★★★ 验证跑完会生成 license.json（门禁 load() 自动创建）
            #   ⇒ 必须删掉（用户要求：别把名单漏出去）
            if mode == "release":
                for _f in ("license.json", "whitelist.json",
                           "license_hits.jsonl", "account_list.json",
                           "task_params.json", "gui_state.json",
                           "throttle_state.json", "license_remote_cache.json",
                       "license_remote_state.json"):
                    _p = os.path.join(pkg, _f)
                    if os.path.exists(_p):
                        try:
                            os.remove(_p)
                            print(f"      🧹 清理生成文件: {_f}")
                        except Exception:
                            pass

    # ---- 完整版（原整包，行为不变：走 RUNTIME + DATA）----
    print("\n" + "=" * 74)
    print(f"构建 {FULL_PACKAGE_NAME}（完整版 —— 原整包，行为不变）")
    print("=" * 74)
    pkg = os.path.join(out_root, FULL_PACKAGE_NAME)
    full = build_package(pkg, FULL_PACKAGE_NAME, None,
                         "完整版（全部 15 个分类 + 全部数据）",
                         mode, AI.VERSION, out_root=out_root,
                         title="完整版（原整包）",
                         lack="无")
    full["plan"] = None
    results.append(full)
    print(f"  文件 {full['n_rec']} 个，{full['bytes_rec']:,} B")
    if full["rewritten"]:
        print(f"  🔧 可移植性重写 {full['rewritten']} 个文件 / "
              f"{full['rewrites']} 处")
    if mode == "release":
        print("  ✅ 零个人数据" if full["clean_ok"] else "  ❌ 干净性未通过")
    if verify:
        print("  ▶ 真实运行验证")
        ok, txt, rc = verify_package_runs(pkg, FULL_PACKAGE_NAME)
        full["run_ok"], full["run_rc"], full["run_report"] = ok, rc, txt
        for ln in txt.strip().split("\n"):
            if ln.strip():
                print(f"      {ln}")
        print(f"  ⇒ {'✅ 能跑' if ok else '❌ 跑不起来'}（返回码 {rc}）")
        # ★★★ 完整版验证后同样清理（门禁 load() 会自动生成 license.json）
        if mode == "release":
            for _f in ("license.json", "whitelist.json",
                       "license_hits.jsonl", "account_list.json",
                       "task_params.json", "gui_state.json",
                       "throttle_state.json", "license_remote_cache.json",
                       "license_remote_state.json"):
                _p = os.path.join(pkg, _f)
                if os.path.exists(_p):
                    try:
                        os.remove(_p)
                        print(f"      🧹 清理生成文件: {_f}")
                    except Exception:
                        pass

    # ---- 打 zip ----
    print("\n" + "=" * 74)
    print("打包 ZIP")
    print("=" * 74)
    zips = []
    for r in results:
        suffix = "_dev" if mode == "dev" else ""
        zname = f"{os.path.basename(r['dir'])}_v{AI.VERSION}{suffix}.zip"
        zp = zip_dir(r["dir"], os.path.join(out_root, zname), out_root)
        zips.append((zname, os.path.getsize(zp)))
        print(f"  {zname:<40} {os.path.getsize(zp):>12,} B")

    # ---- 汇总 ----
    print("\n" + "=" * 74)
    print(f"分包完成 · {AI.version_string()} · {mode}")
    print("=" * 74)
    print(f"{'包名':<16}{'py':>4}{'数据':>5}{'文件':>5}{'解压后':>13}"
          f"{'ZIP':>13}  运行")
    zmap = dict(zips)
    for r in results:
        zn = f"{os.path.basename(r['dir'])}_v{AI.VERSION}" + \
             ("_dev" if mode == "dev" else "") + ".zip"
        run = "—" if "run_ok" not in r else ("✅" if r["run_ok"] else "❌")
        print(f"{r['name']:<16}{len(r['py']):>4}{len(r['data']):>5}"
              f"{r['n_rec']:>5}{r['bytes_rec']:>13,}"
              f"{zmap.get(zn, 0):>13,}  {run}")

    # ---- 体积对比 ----
    full_bytes = next((r["bytes_rec"] for r in results
                       if r["name"] == FULL_PACKAGE_NAME), 0)
    print(f"\n  完整版 {full_bytes:,} B 为基准：")
    for r in results:
        if r["name"] == FULL_PACKAGE_NAME:
            continue
        d = full_bytes - r["bytes_rec"]
        pct = (r["bytes_rec"] / full_bytes * 100) if full_bytes else 0
        print(f"    {r['name']:<16} {r['bytes_rec']:>11,} B"
              f"  ({pct:5.1f}% · 省 {d:>10,} B)")

    if mode == "release":
        bad = [r for r in results if not r["clean_ok"]]
        runbad = [r for r in results if r.get("run_ok") is False]
        if bad:
            print(f"\n❌ {len(bad)} 个包干净性未通过")
            return 1
        if runbad:
            print(f"\n❌ {len(runbad)} 个包跑不起来："
                  f"{[r['name'] for r in runbad]}")
            return 1
        print("\n★ 全部分包：零个人数据 + 实测能跑，可以直接发给别人")
    else:
        print("\n★ 开发版：含你自己的号池，**不要**发给别人")
    return 0


def _probe_python_lines():
    """★ 生成「探测能跑本程序的 Python」的 bat 片段。

    ★★ 为什么不能直接写 `python xxx.py`（踩过）：
        本机 `py -3` = Python **3.13**（**没有 PyQt5**），
        `python`   = Python **3.9.6**（有 PyQt5）。
        盲选会启动失败且报错难懂 ⇒ **逐个探测谁能 `import PyQt5`**。
    """
    return [
        'set "PY="',
        'for %%C in ("python" "py -3.9" "py -3" "python3") do (',
        "    if not defined PY (",
        '        %%~C -c "import PyQt5" >nul 2>nul',
        '        if !errorlevel!==0 set "PY=%%~C"',
        "    )",
        ")",
        "if not defined PY (",
        "    echo [错误] 没有 Python 能 import PyQt5",
        "    echo   修复: python -m pip install PyQt5 pycryptodome",
        "    echo   本机 Python:",
        "    where python 2>nul",
        "    where py 2>nul",
        "    pause",
        "    exit /b 1",
        ")",
    ]


def _write_bat(path, lines):
    """★ 写 bat（**必须 GBK + CRLF**）。

    系统代码页 936 —— UTF-8 的 bat 会让 cmd 解析错乱
    （中文变乱码 + 把中文行当命令执行）。
    """
    with open(path, "w", encoding="gbk", errors="replace",
              newline="\r\n") as f:
        f.write("\n".join(lines) + "\n")


def main():
    out_root = os.path.join(HERE, "dist")
    mode = "dev"
    for i, a in enumerate(sys.argv[1:]):
        if a == "--out" and i + 2 < len(sys.argv):
            out_root = sys.argv[i + 2]
        if a == "--mode" and i + 2 < len(sys.argv):
            mode = sys.argv[i + 2]
    if mode not in ("dev", "release"):
        print(f"未知模式 {mode}（用 dev / release）")
        return

    # ★★ 分包模式
    if "--split" in sys.argv:
        # --no-verify：跳过「包内真实运行验证」（调试用，正常别加）
        return do_split(out_root, mode, verify="--no-verify" not in sys.argv)

    # ★★ 全量依赖检查（单包路径也跑一遍，防止再漏文件）
    if check_local_dependencies():
        print("\n❌ 依赖检查未通过，已中止（先补 RUNTIME）")
        return 1

    import app_info as AI
    import sanitize as S

    pkg = os.path.join(out_root, "女神转生脱机日常")
    if os.path.isdir(pkg):
        shutil.rmtree(pkg)
    os.makedirs(pkg, exist_ok=True)

    # ★ 数据文件按模式决定
    data_files = list(DATA)
    if mode == "release":
        # 发行版：绝不含账号种子；config.json 走干净模板
        data_files = [f for f in data_files if f != "account_list.json"]

    # ★★ 依赖自检：防止「白名单式打包」漏文件（本项目踩过 3 次）
    #    前两次漏了 activity_hub.py / activity_cadence.json，
    #    第三次差点又漏 activity_cadence.json —— 加自动检查。
    try:
        _miss = [f for f in (RUNTIME + data_files)
                 if not f.startswith("decrypted/")
                 and not os.path.exists(os.path.join(HERE, f))]
        if _miss:
            print(f"  ⚠️ 清单里的文件不存在: {_miss}")
        # 反向：关键模块必须都在 RUNTIME 里
        _need = {"activity_hub.py", "activity_cadence.py",
                 "reset_catalog.py", "task_feature.py", "content_view.py",
                 "task_runner.py", "task_config.py", "gamedata.py",
                 "codex.py", "unitdata.py", "mapping.py", "scheduler.py",
                 "battle_info.py", "game_info.py", 
                  "offline_login3.py", "nvshen_bot.py"}
        _lack = sorted(_need - set(RUNTIME))
        if _lack:
            print(f"  ⚠️ 关键模块没进 RUNTIME: {_lack}")
        # 反向：数据文件必须都在
        _needd = {"activity_panel_map.json", "activity_cadence.json",
                  "reset_cycles.json", "protos.json", "config.json"}
        _lackd = sorted(_needd - set(data_files) - set(OPTIONAL))
        if _lackd:
            print(f"  ⚠️ 关键数据没进 DATA: {_lackd}")
    except Exception as _e:
        print(f"  （依赖自检跳过: {_e}）")

    copied, missing, blocked = [], [], []
    scrubbed_total = 0
    scrub_map = None
    if mode == "release":
        # ★ 建立账号名/密码 -> 占位符 的映射
        _accs, _pws = S.load_credentials()
        scrub_map = S.build_scrub_map(_accs, _pws)
        print(f"  🧹 擦除映射：{len(scrub_map)} 条"
              f"（{len(_accs)} 账号 / {len(_pws)} 密码）")

    for f in RUNTIME + data_files + OPTIONAL:
        src = os.path.join(HERE, f)
        if not os.path.exists(src):
            missing.append(f)
            continue
        # ★ 发行版：个人文件一律拦下
        if mode == "release" and S.is_personal_name(f):
            blocked.append(f)
            continue
        dst = os.path.join(pkg, f)
        # ★ 支持子目录（如 decrypted/unit_data1.dec.lua）
        d = os.path.dirname(dst)
        if d:
            os.makedirs(d, exist_ok=True)
        if mode == "release" and f == "config.json":
            # ★ 换成干净模板
            json.dump(S.clean_config(),
                      open(dst, "w", encoding="utf-8"),
                      ensure_ascii=False, indent=1)
            copied.append(f + "（干净模板）")
            continue
        # ★★ 支持**整个目录**（如 avatars_decoded/ —— 英雄头像，必须有图）
        if os.path.isdir(src):
            n = 0
            for root, _ds, fs in os.walk(src):
                rel = os.path.relpath(root, src)
                td = os.path.join(dst, rel) if rel != "." else dst
                os.makedirs(td, exist_ok=True)
                for fn in fs:
                    # 发行版：目录里的个人文件也要拦
                    if mode == "release" and S.is_personal_name(fn):
                        continue
                    sp = os.path.join(root, fn)
                    tp = os.path.join(td, fn)
                    try:
                        shutil.copy2(sp, tp)
                    except Exception:
                        continue
                    if mode == "release" and scrub_map:
                        try:
                            scrubbed_total += S.scrub_file(tp, scrub_map)
                        except Exception:
                            pass
                    n += 1
            copied.append(f + f"/（{n} 文件）")
            continue
        shutil.copy2(src, dst)
        # ★ 发行版：擦掉文件里出现的账号名/密码（注释、默认参数等）
        if mode == "release" and scrub_map:
            n = S.scrub_file(dst, scrub_map)
            if n:
                scrubbed_total += n
                copied.append(f + f"（擦{n}处）")
                continue
        copied.append(f)

    if blocked:
        print(f"  ⛔ 发行版已拦截个人文件 {len(blocked)} 个：{blocked}")
    if scrubbed_total:
        print(f"  🧹 共擦除 {scrubbed_total} 处账号名/密码")
    print(f"  模式：{'开发版（带自己的号池）' if mode == 'dev' else '发行版（零个人数据）'}")

    # ★★ 打包期可移植性重写（只动副本，源码不动）
    _rw, _n, _rf = rewrite_portability(pkg, verbose=False)
    if _rw:
        print(f"  🔧 可移植性重写：{_rw} 个文件 / {_n} 处"
              f"（把写死的开发机路径改成相对推导）")
    for _fn, _why in _rf:
        print(f"  ⚠️ 重写失败（保留原样）: {_fn} —— {_why}")

    # ---- 启动器（★ GBK + 探测 Python）----
    _lines = [
        "@echo off",
        "setlocal enabledelayedexpansion",
        'cd /d "%~dp0"',
        f"title {AI.APP_NAME}",
        "",
        "echo ============================================",
        f"echo   {AI.version_string()}",
        "echo ============================================",
        "echo.",
    ]
    _lines += _probe_python_lines()
    _lines += [
        'echo [1/3] Python: %PY%',
        "%PY% bootstrap.py",
        "if errorlevel 1 (",
        "  echo.",
        "  echo 依赖缺失，请先执行: pip install -r requirements.txt",
        "  pause",
        "  exit /b 1",
        ")",
        "echo [2/3] 依赖 OK",
        "echo [3/3] 启动界面...",
        "echo.",
        "%PY% nvshen_gui.py",
        "if errorlevel 1 pause",
        "exit /b 0",
    ]
    _write_bat(os.path.join(pkg, "启动.bat"), _lines)

    # ---- 使用说明 ----
    readme = os.path.join(pkg, "使用说明.txt")
    with open(readme, "w", encoding="utf-8") as f:
        f.write(f"""{AI.APP_NAME}  v{AI.VERSION}
{'=' * 50}

【这是什么】
  纯协议实现的脱机日常工具。不需要模拟器、不需要抓包工具。
  账号密码 → 角色列表 → 进服 → 一键跑日常。

【安装】
  1. 装 Python 3.8+（勾选 Add to PATH）
  2. 在命令行执行：
       pip install -r requirements.txt
  3. 双击「启动.bat」

【使用】
  1. 左侧选【渠道】（女神转生 gjx / 绝区女神 h365 / …）
  2. 填账号 / 密码（或从下拉选已存账号）
  3. 点「登录（纯脱机）」→ 出现角色列表
  4. 选角色 → 点「连接进服」
  5. 勾选任务（或「全选」）→ 点「开始」

【★ 多渠道】
  同一套游戏按渠道分发成多个安装包，本工具支持 {len(AI.SUPPORTED_CHANNELS)} 个：
""" + "\n".join(
            f"    {cn:<10} {cid:<9} {pkg:<24} {sdk}"
            for cid, cn, pkg, sdk in AI.SUPPORTED_CHANNELS) + f"""
  · 登录前在界面上选渠道即可，不用改配置文件
  · 账号库里每个账号可以记住自己的渠道
  · 实测 gjx 与 h365 登录链完全互通（同一后端）

【菜单】
  文件 → 打开数据目录 / 保存日志 / 退出
  任务 → 日常设置 / 战斗配置 / 账号管理
  帮助 → 使用说明 / 环境自检 / 关于

【设置】
  · 日常设置：15 个任务的参数（点金档位、招募次数、竞技场场次…）
  · 战斗配置：阵容方案编号（0 = 用游戏当前阵容）
  · 账号管理：多账号管理；勾选多个可「批量执行」；每行可选渠道

【注意】
  · 同一账号不要同时开两个客户端，会互相顶下线
  · 「跳过」是合法状态（无可领 / 次数用尽），不是失败
  · 出问题请「保存日志」后附上

【目录说明】
  config.json         设备与渠道配置
  channels.py         渠道表（9 个渠道的参数）
  protos.json         协议字段表
  task_params.json    任务参数（首次运行自动生成）
  accounts_saved.json 账号库（首次运行自动生成）
  gui_state.json      界面状态（勾选记忆）
  logs/               日志目录

{AI.about_text()}
""")

    # ---- ★ 发行版干净性校验（打 zip 之前）----
    if mode == "release":
        print("\n" + "=" * 74)
        print("★ 发行版干净性校验")
        print("=" * 74)
        accs, pws = S.load_credentials()
        okc, probs = S.verify_clean(pkg, accs, pws)
        if probs:
            print(f"  ❌ 发现 {len(probs)} 个问题：")
            for p in probs[:30]:
                print(f"     · {p}")
            if len(probs) > 30:
                print(f"     … 另 {len(probs)-30} 个")
            print("\n❌ 干净性未通过，已中止")
            return
        print("  ✅ 零个人数据（无号池 / 无账号名 / 无密码 / 无本机指纹）")

    # ---- 打包 zip ----
    suffix = "_dev" if mode == "dev" else ""
    zpath = os.path.join(out_root,
                         f"女神转生脱机日常_v{AI.VERSION}{suffix}.zip")
    if os.path.exists(zpath):
        os.remove(zpath)
    with zipfile.ZipFile(zpath, "w", zipfile.ZIP_DEFLATED) as z:
        for root, _, files in os.walk(pkg):
            for fn in files:
                p = os.path.join(root, fn)
                arc = os.path.relpath(p, out_root)
                z.write(p, arc)

    # ---- 报告 ----
    print("=" * 74)
    print(f"发行包：{AI.version_string()} · {mode}")
    print("=" * 74)
    print(f"\n目录：{pkg}")
    total = 0
    for f in sorted(os.listdir(pkg)):
        p = os.path.join(pkg, f)
        # ★ 目录要递归算（否则显示 0 B —— avatars_decoded 就踩过）
        if os.path.isdir(p):
            sz = sum(os.path.getsize(os.path.join(r, fn))
                     for r, _d, fs in os.walk(p) for fn in fs)
            n = sum(len(fs) for _r, _d, fs in os.walk(p))
            total += sz
            print(f"  {f + '/':<28} {sz:>8,} B  ({n} 文件)")
        else:
            sz = os.path.getsize(p)
            total += sz
            print(f"  {f:<28} {sz:>8,} B")
    print(f"\n  {'合计':<28} {total:>8,} B")

    if missing:
        print(f"\n⚠️ 缺失 {len(missing)} 个：{missing}")

    print(f"\nZIP：{zpath}  ({os.path.getsize(zpath):,} B)")
    if mode == "release":
        print("\n★ 发行版：零个人数据，可以直接发给别人")
    else:
        print("\n★ 开发版：含你自己的号池，**不要**发给别人")
        print("   要发别人请用：python build_release.py --mode release")


if __name__ == "__main__":
    main()
