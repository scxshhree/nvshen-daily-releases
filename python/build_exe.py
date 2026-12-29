#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 把工具打包成免安装 EXE（PyInstaller）。

## 产物

```
dist_exe/
  ├── 女神转生脱机日常.exe          ← 单文件，双击即用（约 45~60 MB）
  └── 女神转生脱机日常_v1.1.0_exe.zip
```

## 解决的两个坑（见 paths.py）

1. **`HERE` 指向临时目录** → 改成 `paths.APP_DIR`（exe 所在目录）
2. **windowed 模式无 stdout** → `sys.stdout.reconfigure` 加守卫

## 动态导入的处理

这些模块是**运行时才 import** 的（在函数/try 里），
PyInstaller 静态分析抓不到，必须写进 `hiddenimports`：

```
guild_race / date_task / date_dialog / date_tiers / config_dialog
task_config / channels / throttle / task_runner / offline_login3 / app_info
```

## 用法

    python build_exe.py              # 完整打包
    python build_exe.py --console    # 带控制台（调试用）
    python build_exe.py --no-zip     # 不压 zip
    python build_exe.py --test       # 只测已有的 exe
    python build_exe.py --split      # ★ 按功能拆成多个 EXE（见下）

## ★ --split（按功能拆多个 EXE）

和 `build_release.py --split` 同一套分包定义（`SPLIT_GROUPS`），
每个包出一个独立 EXE，放在 `dist_exe/<mode>/_分包/<包名>/`。

**为什么每个 EXE 都带全部 hiddenimports**：
PyInstaller 是**静态**分析 —— 它看不到 `content_view._try_import("probe_grow")`
这类字符串式惰性 import，所以只能靠 `--hidden-import` 全量喂进去。
**但是**「打包进去」≠「运行时会用」：分包 EXE 靠
`run_package.py`（同 `build_release.py` 的 category gate）在运行时裁剪任务表，
所以用户看到的功能范围仍然是按包划分的。

**代价**：每个 EXE 都要跑一遍完整 PyInstaller（约 1~3 分钟），
7 个包 ≈ 10~25 分钟，且每个约 45~60MB（PyQt5 占大头，无法按包裁剪）。
⇒ 若只要「按功能分开装」，用 `build_release.py --split` 的源码包更划算。
"""
import json
import os
import shutil
import subprocess
import sys
import time
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.stdout.reconfigure(encoding="utf-8")

import app_info as AI           # noqa: E402

# 打包名用 ASCII（避免 PyInstaller 处理中文路径的兼容问题），
# 打完再重命名成中文。
EXE_ASCII = "NvshenOffline"
BASE_NAME = AI.APP_NAME.replace(" · ", "_").replace(" ", "")


def out_dir():
    """★ 输出目录按模式分开 —— 否则两个版本会共用运行时文件
    （dev 的 config.json 会被 release 的 exe 读到，测试就不干净了）。"""
    return os.path.join(HERE, "dist_exe", MODE)



# ★ 双版本模式
#   dev     = 自己用：带自己的号池 + 自己的 config.json，名字带 _dev
#   release = 给别人：零个人数据，干净 config.json，随机设备指纹
MODE = "dev"


def work_dir():
    return os.path.join(HERE, f"build_exe_work_{MODE}")


def exe_name():
    """输出 exe 名（dev 带 _dev 后缀，便于区分）。"""
    if MODE == "dev":
        return f"{BASE_NAME}_v{AI.VERSION}_dev"
    return f"{BASE_NAME}_v{AI.VERSION}"


# ---- 打包进去的只读资源 ----
# 开发版：带自己的东西
DEV_DATAS = [
    ("src_lua/config/formation_data.lua", "src_lua/config"),
    ("src_lua/config/hallows_data.lua", "src_lua/config"),
    ("src_lua/config/partner_data.lua", "src_lua/config"),
    ("src_lua/config/partner_awaken_data.lua", "src_lua/config"),
    ("src_lua/config/arena_cluster_data.lua", "src_lua/config"),
    ("src_lua/config/combat_type_data.lua", "src_lua/config"),
    ("src_lua/config/partner_eqm_data.lua", "src_lua/config"),
    ("protos.json", "."),
    ("ts_groups.json", "."),
    ("endless_first.json", "."),
    ("drama_reward_cfg.json", "."),
    ("activity_reward_cfg.json", "."),
    ("festival_quest_cfg.json", "."),
    ("training_camp_cfg.json", "."),
    ("practise_tower_cfg.json", "."),
    ("dispatch_cfg.json", "."),
    ("seven_goal_cfg.json", "."),
    ("planes_cfg.json", "."),
    ("element_cfg.json", "."),
    ("battlepass_cfg.json", "."),
    ("homepet_cfg.json", "."),
    ("hallows_task_cfg.json", "."),
    ("lucky_reward_cfg.json", "."),
    ("stargod_cfg.json", "."),
    ("stargod_equipment_cfg.json", "."),
    ("holy_refine_cfg.json", "."),
    ("public_profile_cfg.json", "."),
    ("summon_cfg.json", "."),
    ("yanfu_cfg.json", "."),
    ("halidom_cfg.json", "."),
    ("usegift_cfg.json", "."),
    ("stonedun_cfg.json", "."),
    ("heaven_cfg.json", "."),
    ("date_cfg.json", "."),
    ("guildsecret_cfg.json", "."),
    ("labyrinth_cfg.json", "."),
    ("bossrealm_cfg.json", "."),
    ("valentine_cfg.json", "."),
    ("config.json", "."),          # ★ 自己的（含指纹）
    ("account_list.json", "."),    # ★ 自己的号池
    ("README_RELEASE.md", "."),
    ("PITFALLS.md", "."),
    ("AGENTS.md", "."),
    ("使用说明_EXE.txt", "."),
    # ★★★ 2026-10-19 A 批次：兑换商店配置（`mk_exchange` + panel_exchange
    #   都靠它算「一共有多少可换 / 实付价 / 货币名」）。
    #   ★ 踩坑提醒：`task_feature._exch_cfg_path()` 找的是
    #     `bot/src_lua/config/exchange_data.lua`（发行包内嵌优先），
    #     所以这里必须打进去，否则发行包里配置表读不到，
    #     任务会降级成「只靠服务端货架」，752 条商品全看不到。
    ("src_lua/config/exchange_data.lua", "src_lua/config"),
]

# 发行版：只带干净数据（account_list.json 绝不带）
RELEASE_DATA_FILES = [
    "protos.json",
    "ts_groups.json",
    "endless_first.json",
    "drama_reward_cfg.json",
    "activity_reward_cfg.json",
    "festival_quest_cfg.json",
    "training_camp_cfg.json",
    "practise_tower_cfg.json",
    "dispatch_cfg.json",
    "seven_goal_cfg.json",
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
    "src_lua/config/formation_data.lua",
    "src_lua/config/hallows_data.lua",
    "src_lua/config/partner_data.lua",
    "src_lua/config/partner_awaken_data.lua",
    "src_lua/config/arena_cluster_data.lua",
    "src_lua/config/combat_type_data.lua",
    "README_RELEASE.md",
    "使用说明_EXE.txt",
    "bag_itemdb_cache.json",   # ★ 物品名库（4056 条）
    "gamedata_cache.json",
    "codex_cache.json",        # ★ 图鉴缓存（11299 条）
    # ★★★ 2026-10-19 A 批次：兑换商店配置（241 KB）
    #   不打包 ⇒ 发行版里 `mk_exchange` 只能看服务端 7 家货架，
    #   面板「配置表」Tab 空白，752 条商品 / 32 家商店全丢。
    "src_lua/config/exchange_data.lua",
    # ★★★ 2026-10-19 装备合成 / 宝石秘境 / 副本配置
    #   partner_eqm_data.lua   -> mk_equipmake + panel_equip 的 64 条合成链
    #   gemstone_secret_realm_data.lua -> mk_gem 的种植规则
    #   dungeon_data.lua       -> mk_stonedun / mk_fastcombat 的快速战斗配置
    "src_lua/config/partner_eqm_data.lua",
    "src_lua/config/gemstone_secret_realm_data.lua",
    "src_lua/config/dungeon_data.lua",
    # ★ 活动 panel_type 映射表（一劳永逸框架用）
    "activity_panel_map.json",
    # ★ 活动刷新周期（39/39 全覆盖）
    "activity_cadence.json",
    # ★ 重置周期目录（非活动系统刷新周期普查）
    "reset_cycles.json",
    # ★★ 游戏 UI 素材（ClickGUI 主题用，12 个图标/边框，27KB）
    #   来源：ui_fetch agent 从游戏图集 common.plist 切出；theme.ASSETS 只用这些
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
    # ★★ 品质珠（英雄卡品质底，6 档）—— 英雄显示相关，必须有图
    "ui_assets/_sliced/common/common_common_1005.png",
    "ui_assets/_sliced/common/common_common_1006.png",
    "ui_assets/_sliced/common/common_common_1007.png",
    "ui_assets/_sliced/common/common_common_1008.png",
    "ui_assets/_sliced/common/common_common_1009.png",
    "ui_assets/_sliced/common/common_common_1010.png",
    # ★★ 英雄头像（**必须有图，不能是文字** —— 用户点名）
    #   113 张 / 3.14 MB。只带 headicon（不带 spine 动画 1.87MB）。
    #   ★ 用目录形式（`_resolve_datas` 会展开成 PyInstaller 的 --add-data）
    "avatars_decoded/res/resource/headicon",
    # 伙伴卡立绘（1 张）
    "avatars_decoded/res/resource/bigbg/partnercard",
]

# ---- 运行时才 import 的模块（静态分析抓不到）----
HIDDEN = [
    "candidate_entry", "candidate_live", "candidate_battle_fixture", "saved_role_account",
    "paths", "channels", "throttle",
    "multi_instance",
    "task_runner", "task_registry", "task_config",
    "config_dialog", "account_dialog",
    "date_dialog", "date_task", "date_tiers",
    "guild_race",
    "offline_login3", "session_lease", "parse_proto_mate", "nvshen_bot", "sdk_api",
    "battle_modes", "modes_new", "activity_rewards", "activity_shop_rewards", "login_explicit",
    "app_info", "bootstrap",
    "selftest", "verify_release",
    "sanitize", "task_feature", "gamedata",
    "spend_guard",               # ★ 消费保护（date_task/nvshen_gui 动态 import）
    "dispatch_pick",             # ★ 派遣订单选择 + 自动刷新引擎
    "dispatch_pick_dialog",      # ★ 派遣订单选择对话框（config_dialog 动态 import）
    "activity_hub",              # ★ 活动引擎（底座）
    "activity_cadence",          # ★ 活动刷新周期分类
    "activity_discovery",
    "activity_discovery_ui",
    "activity_conditions",
    "app_updater", "app_update_ui",
    "version_policy",
    "workspace_ui",
    "reset_catalog",             # ★ 非活动系统的重置周期目录
    "formation_data",            # ★ 阵法配置（12 种）
    "formation_view",            # ★ 战前布阵（9 宫格）
    "gemrealm_view",             # ★ 宝石秘境玩家列表（扫 5 房 + 锁仇人）
    "config_sync",                # ★ 客户端配置自动同步
    "festival",                   # ★ 盛典活動（元宵冒險）
    "multi_run",                  # ★ 多账号逐个完善
    "h365_sdk",                   # ★ h365（绝区女神）SDK 登录
    "totem_stargod",              # ★ 万灵图谱/星神殿
    "star_god_upgrade",           # ★ 抽卡协议
    "wish_draw",                  # ★ 抽卡协议
    "endless_trail2",             # ★ 无尽试炼
    "device_fp",
    "festival_claim",
    "gold_touch",
    "whitelist",
    "license_guard",
    "license_remote",
    "game_data",
    "panel_partner",
    "panel_bag",
    "panel_rank",
    "panel_role",
    "panel_window",
    "panel_dungeon",
    "panel_guild",
    "panel_activity",
    "panel_mail_shop",
    "panel_tasks",
    "panel_weekly",
    "interstellar_run",
    "labyrinth_run",
    "auto_play",
    "battle_pass",
    "draw_guard",
    "dispatch_run",
    "world_boss",
    "daily_plus",
    "gemrealm_run",
"mall_buy",
    "battle_pass2",
    "panel_daily_dungeon",
    "element_temple",
    "boss_secret_realm",
    "hero_expedit",
    "partner_sacrifice",
    "fast_runner",
    "daily_fixes",
    "daily_runtime",
    "daily_rewards_runtime",
    "arena_runtime",
    "equipment_runtime",
    "donation_runtime",
    "homeworld_runtime",
    "training_runtime",
    "planes_runtime",
    "element_runtime",
    "primus_runtime",
    "practise_runtime",
    "guildwar_runtime",
    "guildboss_runtime",
    "unattended_runtime",
    "daily_recovery", "run_history", "care_status_ui",
    "care_reconcile", "care_observation",
    "care_health",
    "credential_store",
    "spending",
    "desktop_runtime",
    "maintenance_tools",
    "maintenance_ui",
    "care_settings",
    "care_dialog",
    "stargod_equipment", "stargod_equipment_ui", "stargod_access", "stargod_access_ui",
    "holy_refine", "holy_refine_ui", "holy_refine_policy",
    "public_profile", "public_profile_ui",
    "connection_recovery",
    "multi_result_dialog",
    "frontend_config",
    "gem_care",
    "replay_runtime",
    "battlepass_runtime",
    "stargod_runtime",
    "summon_runtime",
    "yanfu_runtime",
    "halidom_runtime",
    "usegift_runtime",
    "native_usegift_guard",
    "stonedun_runtime",
    "heaven_runtime",
    "activity_categories_runtime",
    "reset_runtime",
    "pvp_runtime",
    "elite_receipts",
    "date_runtime",
    "blackshop_runtime",
    "exchange_runtime",
    "guildsecret_runtime",
    "labyrinth_runtime",
    "exploration_shop",
    "exploration_shop_ui",
    "bossrealm_runtime",
    "limitexercise_runtime",
    "guildbox_runtime",
    "dispatch_runtime",
    "festival_runtime",
    "formation_runtime",
    "content_runtime",
    "session_log",
    "daily_presets",
    "daily_presets.json",
    "panel_home_guildwar",
    "panel_pvp",
    "panel_exchange",
    "panel_halidom",
    "panel_equip",
    "pvp_modes",
    "gem_occupy",
    "gem_panel",
    "gem_guard",
    "license_dialog",
    "cross_ladder",
    "gift_code",
    "story_sweep_runtime",
    "pyramid_free",
    "pass_unlock",
    "cross_arena",
    "draw_check",
    "endless_daily",                  # ★ 独立设备指纹
    "clash_rotate",               # ★ Clash 节点轮换
    "heaven_ruins",               # ★ 遺跡探索（48 章）
    # ★★ 2026-10-13 补：这些在 build_release.RUNTIME 里但 HIDDEN 漏了
    #   （agent 报告的「缺陷 B：两份清单漂移」）——
    #   PyInstaller 静态分析抓不到它们（只被软依赖引用）⇒ EXE 里会缺。
    "content_view",              # 游戏内容 9 页签
    "dashboard",                 # ★ 首页仪表盘
    "detail_views",              # ★ 二级/三级界面
    "theme",                     # ★ ClickGUI 主题
    "gui_bridge",                # 任务 worker 桥
    "query_runtime",
    "nvshen_gui",                # 主窗口（入口，显式带上更稳）
    "probe_daily6b",             # 日常 6b 探针
    # ★★ 2026-10-13 补：8 个运行时模块顶层 `from get_100 import R`
    #   （probe_blackshop / probe_dispatch / probe_gem_realm / probe_heaven2 /
    #    probe_interstellar / probe_labyrinth / probe_realm / probe_daily6b）
    #   而 EXCLUDES 曾把它排掉 ⇒ EXE 里黑市自动购买等任务静默失效。只有 14KB。
    "get_100",
    "probe_blackshop", "probe_dispatch",
    "probe_interstellar", "probe_labyrinth",
    "probe_gem_realm", "probe_heaven2",
    "probe_realm", "probe_bag_full", "probe_formation",
    "probe_systems", "probe_grow", "probe_dungeon",
    "codex", "decrypt_cfg", "unitdata", "probe_battle", "rebuild_cfg",
    "scheduler", "battle_info", "game_info", "probe_timer",
    "mapping", "fix_dead_verdicts",
]

# ★ 只在开发版里打包的模块（发行版不带）
#   seed_accounts.py 是开发工具，里面写死了账号名
DEV_ONLY_HIDDEN = ["seed_accounts"]

# ---- 排除的大块无用模块（显著减小体积）----
EXCLUDES = [
    # Qt 里没用到的
    "PyQt5.QtWebEngineCore", "PyQt5.QtWebEngineWidgets",
    "PyQt5.QtWebEngine", "PyQt5.QtQml", "PyQt5.QtQuick",
    "PyQt5.QtQuickWidgets", "PyQt5.QtMultimedia",
    "PyQt5.QtMultimediaWidgets", "PyQt5.QtBluetooth",
    "PyQt5.QtNfc", "PyQt5.QtPositioning", "PyQt5.QtLocation",
    "PyQt5.QtSensors", "PyQt5.QtSerialPort", "PyQt5.QtSql",
    "PyQt5.QtTest", "PyQt5.QtDesigner", "PyQt5.QtHelp",
    "PyQt5.QtWebSockets", "PyQt5.QtXml", "PyQt5.QtXmlPatterns",
    "PyQt5.QtDBus", "PyQt5.QtOpenGL", "PyQt5.QtPrintSupport",
    "PyQt5.QtSvg",
    # 科学计算 / 图像（没用到）
    "numpy", "scipy", "pandas", "matplotlib", "PIL",
    "cv2", "sklearn", "sympy",
    # 其它
    "tkinter", "unittest", "pydoc", "doctest", "pdb",
    "setuptools", "pip", "wheel", "pkg_resources",
    "test", "tests", "lib2to3",
    "IPython", "jupyter", "notebook",
    "Crypto.SelfTest",
    # 只在开发脚本里用的
    # ★★ 2026-10-13 修：**不能排除 `get_100`**！
    #   8 个运行时模块在**顶层**（非 try 块）`from get_100 import R`：
    #     probe_blackshop / probe_daily6b / probe_dispatch / probe_gem_realm /
    #     probe_heaven2 / probe_interstellar / probe_labyrinth / probe_realm
    #   排除后 EXE 里 `import probe_blackshop` 抛 ModuleNotFoundError，
    #   被 task_feature 的 try/except 吞掉 ⇒ **黑市自动购买等任务静默失效**。
    #   （源码分包没这问题 —— get_100.py 在包里）
    #   只有 14KB，且 task_feature.RShim 只是它的替代品 ⇒ 必须随包。
    "auto_login",
]


def log(s):
    print(s, flush=True)


# ------------------------------------------------------------------ 检查
def preflight():
    """打包前检查。"""
    log("=" * 74)
    log("打包前检查")
    log("=" * 74)
    ok = True

    # PyInstaller
    try:
        import PyInstaller
        log(f"  ✅ PyInstaller {PyInstaller.__version__}")
    except Exception as e:
        log(f"  ❌ PyInstaller 缺失: {e}")
        log("     装：pip install pyinstaller")
        return False

    # paths.py 存在
    if not os.path.exists(os.path.join(HERE, "paths.py")):
        log("  ❌ 缺 paths.py（EXE 路径适配层）")
        ok = False
    else:
        log("  ✅ paths.py")

    # EXE 补丁是否已打
    try:
        import paths
        n_patched = 0
        for fn in HIDDEN:
            p = os.path.join(HERE, fn + ".py")
            if not os.path.exists(p):
                continue
            t = open(p, encoding="utf-8").read()
            if "from paths import APP_DIR" in t or "paths" in t:
                n_patched += 1
        log(f"  ✅ EXE 补丁已应用（{n_patched} 个模块引用 paths）")
        if n_patched < 10:
            log("     ⚠️ 补丁似乎没打全，先跑：python patch_for_exe.py --apply")
    except Exception as e:
        log(f"  ⚠️ 检查补丁失败: {e}")

    # 资源文件
    log(f"\n  模式：{'开发版（带自己的号池）' if MODE == 'dev' else '发行版（零个人数据）'}")
    if MODE == "release":
        import sanitize
        files, keys = sanitize.audit_dir(HERE)
        log(f"  已识别的个人文件 {len(files)} 个（发行版一律不带）")
        log(f"  个人文件示例：{files[:4]}")
        log("  ⚙️  config.json → 将替换为干净模板（随机设备指纹）")
        log("  ⛔ account_list.json → 不打包（含明文密码）")
        for f in RELEASE_DATA_FILES:
            p = os.path.join(HERE, f)
            if os.path.exists(p):
                log(f"  ✅ {f}  ({os.path.getsize(p):,} B)")
            else:
                log(f"  ⚠️ 缺 {f}（会跳过）")
    else:
        for f, _ in DEV_DATAS:
            p = os.path.join(HERE, f)
            if os.path.exists(p):
                log(f"  ✅ {f}  ({os.path.getsize(p):,} B)")
            else:
                log(f"  ⚠️ 缺 {f}（会跳过）")

    # 能否 import GUI
    try:
        import PyQt5  # noqa
        log("  ✅ PyQt5")
    except Exception as e:
        log(f"  ❌ PyQt5: {e}")
        ok = False
    try:
        import Crypto  # noqa
        log("  ✅ pycryptodome")
    except Exception as e:
        log(f"  ❌ pycryptodome: {e}")
        ok = False

    return ok


# ------------------------------------------------------------------ 打包
def _stop_owned_process(process):
    """Stop only the process tree launched by this test, never an image name."""
    if process.poll() is not None:
        return
    if os.name == "nt":
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(process.pid)],
                       capture_output=True, timeout=20)
    else:
        process.terminate()
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=10)


def _run_selfcheck(exe, timeout=240, flags=("--exe-selfcheck",)):
    process = subprocess.Popen([exe, *flags], stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, text=True,
                               encoding="utf-8", errors="replace")
    try:
        stdout, stderr = process.communicate(timeout=timeout)
        return subprocess.CompletedProcess(process.args, process.returncode, stdout, stderr)
    except BaseException:
        _stop_owned_process(process)
        raise


def _resolve_datas(staging_dir=None):
    """按模式决定要打包的数据文件（源绝对路径, 目标目录）。"""
    if MODE == "dev":
        # ★ 开发版：直接用自己目录里的（含号池）
        pairs = [(os.path.join(HERE, src), dst)
                 for src, dst in DEV_DATAS
                 if os.path.exists(os.path.join(HERE, src))]
        bundled = {os.path.normcase(os.path.abspath(src)) for src, _ in pairs}
        # Both modes use the same UI assets; directory data keeps its own path.
        for relative in RELEASE_DATA_FILES:
            if not relative.startswith(("ui_assets/", "avatars_decoded/")):
                continue
            src = os.path.join(HERE, relative)
            if not os.path.exists(src) or os.path.normcase(os.path.abspath(src)) in bundled:
                continue
            dst = (os.path.normpath(relative) if os.path.isdir(src)
                   else os.path.dirname(os.path.normpath(relative)) or ".")
            pairs.append((src, dst))
            bundled.add(os.path.normcase(os.path.abspath(src)))
        return pairs

    # ★ 发行版：干净数据目录（config.json 换成模板，不带号池）
    import sanitize
    clean_dir = staging_dir or os.path.join(work_dir(), "clean_data")
    if staging_dir is not None and os.path.exists(clean_dir):
        raise FileExistsError("Candidate staging directory already exists")
    if os.path.isdir(clean_dir):
        shutil.rmtree(clean_dir, ignore_errors=True)
    clean = sanitize.make_clean_data_dir(
        clean_dir,
        extra=[f for f in RELEASE_DATA_FILES if f != "config.json"])
    import release_privacy
    release_privacy.scrub_data(clean_dir)
    return [(path, os.path.normpath(relative) if os.path.isdir(path)
             else os.path.dirname(os.path.normpath(relative)) or ".")
            for relative, path in clean.items()]


def build(console=False, *, name=None, outdir=None, workdir=None,
          datas_override=None, hidden_extra=(), entry=None, label=None,
          isolated=False):
    """跑一遍 PyInstaller。

    默认参数 = 原整包行为（完全不变）。
    --split 时通过关键字参数覆盖 name / outdir / workdir / datas / entry。
    """
    tag = f" · {label}" if label else ""
    log("\n" + "=" * 74)
    log(f"开始打包（{'控制台版' if console else '无控制台 GUI 版'}）"
        f" · 模式 {MODE}{tag}")
    log("=" * 74)

    # ★★ 清单漂移自检（agent 报告的「缺陷 B」）
    #   `build_exe.HIDDEN` 与 `build_release.RUNTIME` 是**两份手工清单**，
    #   一定会漂移 —— 本项目「白名单漏文件」已踩 4 次。
    #   这里构建前**自动比对**，缺了就报出来。
    try:
        import re as _re
        with open(os.path.join(HERE, "build_release.py"), encoding="utf-8") as stream:
            _br = stream.read()
        _i = _br.find("RUNTIME = [")
        _j = _br.find("]", _i)
        _runtime = set(x[:-3] for x in
                       _re.findall(r'"([\w\.]+\.py)"', _br[_i:_j]))
        _hid = set(HIDDEN)
        _miss = sorted(_runtime - _hid)
        if _miss:
            log(f"  ⚠️ HIDDEN 比 RUNTIME 少 {len(_miss)} 个模块（EXE 里可能缺）:")
            log(f"     {_miss}")
        # ★ EXCLUDES 不能排除 RUNTIME 需要的
        _bad = sorted(x for x in EXCLUDES if x in _runtime)
        if _bad:
            log(f"  ❌ EXCLUDES 误排除了 RUNTIME 需要的模块: {_bad}")
            log("     （会让那些功能在 EXE 里静默失效）")
    except Exception as _e:
        log(f"  （清单漂移自检跳过: {_e}）")

    if isolated and (not name or name == EXE_ASCII or not outdir or not workdir
                     or datas_override is None
                     or os.path.abspath(outdir) == os.path.abspath(out_dir())
                     or os.path.abspath(workdir) == os.path.abspath(work_dir())):
        raise ValueError("Isolated builds require unique name, output, work and staged data")
    name = name or EXE_ASCII
    outdir = outdir or out_dir()
    wd = workdir or work_dir()
    if isolated and os.path.exists(os.path.join(outdir, name + ".exe")):
        raise FileExistsError("Candidate executable already exists")
    os.makedirs(outdir, exist_ok=True)
    os.makedirs(wd, exist_ok=True)

    # ★ add-data 的源路径必须用绝对路径 —— 相对路径是相对 specpath 解析的
    pairs = _resolve_datas() if datas_override is None else datas_override
    datas = [f"{src}{os.pathsep}{dst}" for src, dst in pairs]
    source_dir = HERE
    build_entry = entry or os.path.join(HERE, "nvshen_gui.py")
    if MODE == "release":
        import release_privacy
        import uuid
        source_dir = os.path.join(wd, "public_sources_" + uuid.uuid4().hex[:8])
        import build_release
        modules = set(HIDDEN) | set(hidden_extra) | {os.path.splitext(name)[0] for name in build_release.RUNTIME}
        modules.add(os.path.splitext(os.path.basename(build_entry))[0])
        modules.difference_update(DEV_ONLY_HIDDEN + ["license_dialog"])
        count = release_privacy.prepare_sources(HERE, source_dir, modules=modules)
        if os.path.dirname(os.path.abspath(build_entry)) != os.path.abspath(HERE):
            raise ValueError("Public release requires a sanitized local entry point")
        build_entry = os.path.join(source_dir, os.path.basename(build_entry))
        log(f"  Public source staging: {count} modules; no private stores bundled")

    cmd = [
        sys.executable, "-m", "PyInstaller",
        "--noconfirm", "--clean",
        "--onefile",
        "--name", name,
        "--distpath", outdir,
        "--workpath", wd,
        "--specpath", wd,
        "--paths", source_dir,
        # 无控制台（GUI 程序）
        *(["--console"] if console else ["--windowed"]),
        # 图标（有就用）
        *(["--icon", os.path.join(HERE, "app.ico")]
          if os.path.exists(os.path.join(HERE, "app.ico")) else []),
    ]
    for d in datas:
        cmd += ["--add-data", d]
    hidden = list(HIDDEN) + list(hidden_extra)
    if MODE == "dev":
        hidden += DEV_ONLY_HIDDEN      # ★ 开发版才带 seed_accounts
    else:
        hidden = [module for module in hidden if module != "license_dialog"]
    for h in hidden:
        cmd += ["--hidden-import", h]
    excludes = list(EXCLUDES)
    if MODE == "release":
        excludes += DEV_ONLY_HIDDEN + ["license_dialog"]
    for e in excludes:
        cmd += ["--exclude-module", e]
    cmd.append(build_entry)

    log("  命令：")
    log("    " + " ".join(f'"{c}"' if " " in c else c for c in cmd[3:]))
    log("\n  编译中（首次约 1~3 分钟）…")

    t0 = time.time()
    r = subprocess.run(cmd, cwd=source_dir, capture_output=True, text=True,
                       encoding="utf-8", errors="replace")
    with open(os.path.join(wd, "pyinstaller.log"), "w", encoding="utf-8") as stream:
        stream.write((r.stdout or "") + "\n" + (r.stderr or ""))
    dt = time.time() - t0
    log(f"  耗时 {dt:.0f}s，返回码 {r.returncode}")

    if r.returncode != 0:
        log("\n  ❌ 打包失败，末尾输出：")
        tail = (r.stdout or "")[-3000:] + "\n" + (r.stderr or "")[-3000:]
        log(tail)
        return None

    exe = os.path.join(outdir, name + ".exe")
    if not os.path.exists(exe):
        log(f"  ❌ 找不到产物 {exe}")
        return None
    log(f"  ✅ 生成 {exe}  ({os.path.getsize(exe):,} B)")

    # 重命名成中文（带重试，防句柄未释放）—— 只有整包才改中文名
    if name != EXE_ASCII:
        return exe
    final = os.path.join(outdir, exe_name() + ".exe")
    for attempt in range(6):
        try:
            if os.path.exists(final):
                os.remove(final)
            os.rename(exe, final)
            log(f"  ✅ 重命名 -> {os.path.basename(final)}")
            return final
        except Exception as e:
            if attempt >= 5:
                log(f"  ⚠️ 重命名失败（保留 ASCII 名）: {e}")
                return exe
            time.sleep(1.0)
    return exe


# ------------------------------------------------------------------ 测试
def test_exe(exe):
    log("\n" + "=" * 74)
    log("测试 EXE")
    log("=" * 74)
    if not exe or not os.path.exists(exe):
        log("  ❌ 找不到 exe")
        return False

    # ★ windowed exe 的 stdout 重定向不可靠 —— 读它写的报告文件
    #   ★ 分包模式：EXE 放在 `_分包/<包名>/`，报告写在**同级** logs/
    #     （paths.APP_DIR = exe 所在目录），不能写死 out_dir()
    exe_dir = os.path.dirname(os.path.abspath(exe))
    report = os.path.join(exe_dir, "logs", "exe_selfcheck.txt")
    try:
        if os.path.exists(report):
            os.remove(report)
    except Exception:
        pass

    log("  [1] 自检（--exe-selfcheck）")
    t0 = time.time()
    try:
        r = _run_selfcheck(exe)
        dt = time.time() - t0
        log(f"      返回码 {r.returncode}，耗时 {dt:.1f}s")
    except subprocess.TimeoutExpired:
        log("      ⚠️ 超时")
        r = None
    except Exception as e:
        log(f"      ⚠️ {type(e).__name__}: {e}")
        r = None

    # 优先读报告文件
    txt = ""
    if os.path.exists(report):
        try:
            txt = open(report, encoding="utf-8").read()
            log("      （读 logs/exe_selfcheck.txt）")
        except Exception:
            pass
    if not txt and r is not None:
        txt = (r.stdout or "") or ""
    for ln in txt.strip().split("\n")[:28]:
        if ln.strip():
            log(f"      {ln}")

    passed = r is not None and r.returncode == 0 and "SELFCHECK PASS" in txt
    if MODE == "release" and "[OK] import seed_accounts" in txt:
        log("      ❌ 发行候选能加载开发账号模块，不能通过隔离检查")
        passed = False
    if txt:
        log(f"      ⇒ {'✅ 自检通过' if passed else '❌ 自检未通过'}")

    # 2) 裸启动测试
    log("  [2] 裸启动测试（3 秒后仅结束自建进程树）")
    alive = False
    p = None
    try:
        p = subprocess.Popen([exe], stdout=subprocess.PIPE,
                             stderr=subprocess.PIPE)
        time.sleep(3.0)
        alive = p.poll() is None
        if alive:
            log("      ✅ 进程存活；这不等于窗口或按钮验收通过")
        else:
            log(f"      ❌ 秒退，返回码 {p.returncode}")
            try:
                o, e = p.communicate(timeout=5)
                for ln in (e or "").decode("utf-8", "replace").split("\n")[:12]:
                    if ln.strip():
                        log(f"      [err] {ln}")
            except Exception:
                pass
            # 看崩溃日志
            cd = os.path.join(exe_dir, "logs")
            if os.path.isdir(cd):
                for f in sorted(os.listdir(cd)):
                    if f.startswith("crash_"):
                        log(f"      崩溃日志: logs/{f}")
                        try:
                            for ln in open(os.path.join(cd, f),
                                           encoding="utf-8").read().split("\n")[:14]:
                                if ln.strip():
                                    log(f"        {ln}")
                        except Exception:
                            pass
    except Exception as e:
        log(f"      ⚠️ {type(e).__name__}: {e}")
        alive = False
    finally:
        if p is not None:
            _stop_owned_process(p)

    log(f"  ⇒ EXE 测试完成（自检 {'通过' if passed else '未确认'}）")
    return passed and alive


def test_exe_online(exe, acc, pw, channel="gjx"):
    """★ 真实联网验证 EXE：登录 → 进服 → 跑任务。"""
    log("\n" + "=" * 74)
    log(f"EXE 联网验证（渠道 {channel}，账号 {acc}）")
    log("=" * 74)
    if not exe or not os.path.exists(exe):
        log("  ❌ 找不到 exe")
        return False
    report = os.path.join(out_dir(), "logs", "exe_selfcheck.txt")
    try:
        if os.path.exists(report):
            os.remove(report)
    except Exception:
        pass

    t0 = time.time()
    try:
        subprocess.run([exe, "--exe-selfcheck",
                        "--account", acc, "--password", pw,
                        "--channel", channel],
                       capture_output=True, text=True,
                       encoding="utf-8", errors="replace", timeout=420)
    except Exception as e:
        log(f"  ⚠️ {type(e).__name__}: {e}")

    txt = ""
    if os.path.exists(report):
        try:
            txt = open(report, encoding="utf-8").read()
        except Exception:
            pass
    for ln in txt.strip().split("\n"):
        if ln.strip():
            log(f"  {ln}")
    ok = "SELFCHECK PASS" in txt
    log(f"\n  ⇒ {'★ EXE 联网验证通过' if ok else '⚠️ 未通过'} "
        f"（{time.time()-t0:.0f}s）")
    return ok


# ------------------------------------------------------------------ 收尾
# 测试会在输出目录里生成运行时文件（含账号名），交付前必须清掉
TEST_RESIDUE = [
    "throttle_state.json",     # ★ 含账号名
    "accounts_saved.json",     # ★ 账号库
    "gui_state.json",          # ★ 含上次登录的账号
    "task_params.json",
    "server_list.json",
    "date_found.json",
    "logs",                    # ★ 自检报告 + 崩溃日志
    "config.json",             # 运行时释放的（EXE 里有）
    "protos.json",
    "account_list.json",
]


def clean_output():
    """★ 交付前清掉测试残留 —— 只留 exe 和 zip。

    `throttle_state.json` / `accounts_saved.json` / `logs/` 里
    都带账号名，混在交付目录里等于泄漏。
    """
    log("\n" + "=" * 74)
    log("清理测试残留")
    log("=" * 74)
    d = out_dir()
    removed = []
    for name in TEST_RESIDUE:
        p = os.path.join(d, name)
        if os.path.isdir(p):
            shutil.rmtree(p, ignore_errors=True)
            removed.append(name + "/")
        elif os.path.exists(p):
            try:
                os.remove(p)
                removed.append(name)
            except Exception:
                pass
    if removed:
        log(f"  已清理 {len(removed)} 项：{removed}")
    else:
        log("  无残留")
    left = [f for f in sorted(os.listdir(d))
            if not f.endswith(".exe") and not f.endswith(".zip")]
    if left:
        log(f"  ⚠️ 仍有非交付文件：{left}")
    else:
        log("  ✅ 交付目录只剩 exe / zip")
    return not left


def make_zip(exe):
    if not exe:
        return None
    log("\n" + "=" * 74)
    log("打包 zip")
    log("=" * 74)
    zp = os.path.join(out_dir(), f"{exe_name()}_exe.zip")
    readme = os.path.join(HERE, "使用说明_EXE.txt")
    with zipfile.ZipFile(zp, "w", zipfile.ZIP_DEFLATED) as z:
        z.write(exe, os.path.basename(exe))
        if os.path.exists(readme):
            z.write(readme, "使用说明.txt")
    log(f"  ✅ {zp}  ({os.path.getsize(zp):,} B)")
    return zp


# ------------------------------------------------------------------ 干净性校验
def verify_release_clean():
    """★ 发行版最后一道防线：确认打包进去的数据文件零个人内容。

    做法：检查 `_resolve_datas()` 的结果 ——
      ① 文件名不能是个人文件
      ② config.json 里不能有个人键
    """
    log("\n" + "=" * 74)
    log("★ 发行版干净性校验")
    log("=" * 74)
    import sanitize
    problems = []
    datas = _resolve_datas()
    log(f"  将要打包的数据文件 {len(datas)} 个：")
    for src, dst in datas:
        name = os.path.basename(src)
        log(f"    · {name}  ({os.path.getsize(src):,} B)")
        if sanitize.is_personal_name(name):
            problems.append(f"含个人文件 {name}")
        if name == "config.json":
            try:
                cfg = json.load(open(src, encoding="utf-8"))
                for k in sanitize.audit_config(cfg):
                    v = cfg.get(k)
                    if v in (None, "", [], {}):
                        continue
                    problems.append(f"config.json 含个人键 {k}={str(v)[:40]}")
            except Exception as e:
                problems.append(f"config.json 读不了: {e}")

    if problems:
        log(f"\n  ❌ 发现 {len(problems)} 个问题：")
        for p in problems:
            log(f"     · {p}")
        return False
    log("\n  ✅ 零个人数据（无号池、无账号、无本机指纹）")
    return True


# ==================================================================
# ★★ --split：按功能拆多个 EXE
# ==================================================================
def _load_split_groups():
    """从 build_release.py 复用同一套分包定义（单一事实来源）。

    为什么复用而不是在这里再写一份：
      两份清单一定会漂移 —— 这正是本项目「白名单漏文件」踩 3 次的老病根。
    """
    import importlib.util
    p = os.path.join(HERE, "build_release.py")
    spec = importlib.util.spec_from_file_location("_br_split", p)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


def do_split_exe(console=False, only=None):
    """★ 每个分包出一个独立 EXE，放 dist_exe/<mode>/_分包/<包名>/。

    每个 EXE 都喂**全部** hiddenimports（PyInstaller 静态分析看不到
    `_try_import("probe_grow")` 这类字符串式惰性 import，只能全量给）。
    运行时的功能范围由 run_package.py 的 category gate 裁剪。
    """
    import zipfile

    br = _load_split_groups()
    plan = br._split_plan()

    base = out_dir()
    sub = os.path.join(base, "_分包")
    os.makedirs(sub, exist_ok=True)

    log("\n" + "#" * 74)
    log("# ★ EXE 分包模式（--split）")
    log("#" * 74)
    log(f"  输出目录：{sub}")
    log(f"  模式：{MODE}  包数：{len(plan)}")
    log("  ⚠️ 每个 EXE 都要跑一遍完整 PyInstaller（约 1~3 分钟），"
        "7 个包 ≈ 10~25 分钟")

    # ★★ 每个包一个**独立的**暂存目录
    #
    # 为什么不能共用一个 `clean_data/`：
    #   ① 实测踩坑 —— `make_clean_data_dir()` 只复制**存在**的文件，
    #      共用目录时若另一个进程（或另一轮构建）先跑过，目录里会缺
    #      `requirements.txt`，PyInstaller 直接
    #      `Unable to find '...\clean_data\requirements.txt'` 失败。
    #   ② 更根本的：共用目录 = 并发/重入不安全，两个包会互相踩。
    #   ⇒ 每包一个 `stage_<包名>/`，自己造自己的数据。
    import sanitize

    def _stage_for(p):
        """给一个包生成独立暂存目录，返回 [(绝对路径, 目标目录)]。"""
        d = os.path.join(work_dir(), "stage_" + p["key"])
        shutil.rmtree(d, ignore_errors=True)
        os.makedirs(d, exist_ok=True)
        # 干净 config（随机设备指纹、无号池）
        cfg = os.path.join(d, "config.json")
        with open(cfg, "w", encoding="utf-8") as f:
            json.dump(sanitize.clean_config(), f,
                      ensure_ascii=False, indent=1)
        pairs = [(cfg, ".")]
        # 核心数据 + 该包特有数据
        for f in p["data"]:
            src = os.path.join(HERE, f)
            if not os.path.exists(src):
                log(f"    ⚠️ 缺数据文件 {f}（跳过）")
                continue
            if sanitize.is_personal_name(f):
                log(f"    ⛔ 拦截个人文件 {f}")
                continue
            # ★ 保留子目录（如 decrypted/unit_data1.dec.lua）——
            #   unitdata._resolve() 是按相对路径找的，压平到根目录会找不到
            rel = f.replace("\\", "/")
            dst_dir = os.path.dirname(rel) or "."
            dst = os.path.join(d, rel)
            os.makedirs(os.path.dirname(dst), exist_ok=True)
            shutil.copy2(src, dst)
            pairs.append((dst, dst_dir))
        # ★★ 必须把 package_manifest.json 打进 EXE ——
        #   run_package.py 靠它拿 categories 做 category gate。
        #   实测踩坑：第一版忘了打，gate 读不到 manifest 就 `gated=false`
        #   静默放行 ⇒ 7 个 EXE 全都显示 72 个任务（功能没裁剪）。
        br.build_split_launcher(d, p["key"], p["categories"], p["what"])
        mf = os.path.join(d, "package_manifest.json")
        pairs.append((mf, "."))
        # ★ 自检：暂存目录里的文件必须真的在（防 PyInstaller 找不到）
        for src, _ in pairs:
            if not os.path.exists(src):
                raise SystemExit(f"暂存文件不存在：{src}")
        return pairs

    results = []
    for p in plan:
        if only and p["key"] not in only:
            continue
        name = f"Nvshen_{p['key'].split('_')[0]}"     # ASCII，避开中文路径坑
        pkgdir = os.path.join(sub, p["key"])
        os.makedirs(pkgdir, exist_ok=True)

        pairs = _stage_for(p)
        log(f"  暂存数据 {len(pairs)} 个："
            f"{[os.path.basename(s) for s, _ in pairs]}")

        # ★ 生成 run_package.py（category gate），作为 EXE 入口
        staging = os.path.join(work_dir(), "entry_" + p["key"])
        shutil.rmtree(staging, ignore_errors=True)
        os.makedirs(staging, exist_ok=True)
        br.build_split_launcher(staging, p["key"], p["categories"], p["what"])
        entry = os.path.join(staging, "run_package.py")

        exe = build(console=console, name=name, outdir=pkgdir,
                    workdir=os.path.join(work_dir(), "w_" + p["key"]),
                    datas_override=pairs, entry=entry,
                    label=f"{p['key']} {p['title']}")
        if not exe:
            log(f"  ❌ {p['key']} 打包失败")
            results.append({"key": p["key"], "exe": None})
            continue

        # ★ 自检
        ok = test_exe(exe)
        # 打包 zip
        zp = None
        if "--no-zip" not in sys.argv:
            zp = os.path.join(pkgdir, f"{p['key']}_v{AI.VERSION}_exe.zip")
            with zipfile.ZipFile(zp, "w", zipfile.ZIP_DEFLATED) as z:
                z.write(exe, os.path.basename(exe))
                rp = os.path.join(staging, "package_manifest.json")
                if os.path.exists(rp):
                    z.write(rp, "package_manifest.json")
        results.append({"key": p["key"], "exe": exe, "zip": zp, "ok": ok,
                        "bytes": os.path.getsize(exe)})

    # ---- 汇总 ----
    log("\n" + "=" * 74)
    log(f"EXE 分包完成 · {MODE}")
    log("=" * 74)
    log(f"{'包名':<16}{'EXE':>14}{'ZIP':>14}  自检")
    for r in results:
        if not r["exe"]:
            log(f"{r['key']:<16}{'失败':>14}")
            continue
        zsz = os.path.getsize(r["zip"]) if r.get("zip") else 0
        log(f"{r['key']:<16}{r['bytes']:>14,}{zsz:>14,}  "
            f"{'✅' if r.get('ok') else '❌'}")
    log(f"\n  目录：{sub}")
    return 0 if all(r.get("ok") for r in results if r["exe"]) else 1


def main():
    if "--help" in sys.argv or "-h" in sys.argv:
        print("Usage: python build_exe.py [--mode dev|release] "
              "[--console] [--no-zip] [--test] [--split] [--only keys]")
        return
    global MODE
    for i, a in enumerate(sys.argv[1:]):
        if a == "--mode" and i + 2 < len(sys.argv):
            MODE = sys.argv[i + 2]
    if MODE not in ("dev", "release"):
        log(f"未知模式 {MODE}（用 dev / release）")
        return

    # ★★ EXE 分包模式
    if "--split" in sys.argv:
        if not preflight():
            log("\n❌ 检查未通过，先修上面标 ❌ 的项")
            return
        only = None
        if "--only" in sys.argv:
            i = sys.argv.index("--only")
            if i + 1 < len(sys.argv):
                only = set(sys.argv[i + 1].split(","))
                log(f"  只打这些包：{sorted(only)}")
        return do_split_exe(console="--console" in sys.argv, only=only)

    if "--test" in sys.argv:
        exe = os.path.join(out_dir(), exe_name() + ".exe")
        if not os.path.exists(exe):
            exe = os.path.join(out_dir(), EXE_ASCII + ".exe")
        test_exe(exe)
        # 传了账号就做联网验证
        acc = pw = None
        ch = "gjx"
        for flag in ("--account", "--password", "--channel"):
            if flag in sys.argv:
                i = sys.argv.index(flag)
                if i + 1 < len(sys.argv):
                    v = sys.argv[i + 1]
                    if flag == "--account":
                        acc = v
                    elif flag == "--password":
                        pw = v
                    else:
                        ch = v
        if acc and pw:
            test_exe_online(exe, acc, pw, ch)
        return

    console = "--console" in sys.argv
    if not preflight():
        log("\n❌ 检查未通过，先修上面标 ❌ 的项")
        return

    # ★ 发行版：打包前先验干净性（有问题就别打）
    if MODE == "release" and not verify_release_clean():
        log("\n❌ 干净性校验未通过，已中止打包")
        return

    os.makedirs(out_dir(), exist_ok=True)
    exe = build(console=console)
    if not exe:
        return
    passed = test_exe(exe)

    # ★ 有账号就做真实联网验证
    acc = pw = None
    ch = "gjx"
    for flag in ("--account", "--password", "--channel"):
        if flag in sys.argv:
            i = sys.argv.index(flag)
            if i + 1 < len(sys.argv):
                v = sys.argv[i + 1]
                if flag == "--account":
                    acc = v
                elif flag == "--password":
                    pw = v
                else:
                    ch = v
    if acc and pw:
        test_exe_online(exe, acc, pw, ch)

    if "--no-zip" not in sys.argv:
        make_zip(exe)

    # ★ 交付前清掉测试残留（含账号名的 throttle_state / logs 等）
    clean_output()

    log("\n" + "=" * 74)
    log(f"完成 · {MODE}")
    log("=" * 74)
    log(f"  EXE : {exe}")
    log(f"  大小: {os.path.getsize(exe):,} B "
        f"({os.path.getsize(exe)/1024/1024:.1f} MB)")
    log(f"  目录: {out_dir()}")
    if MODE == "release":
        log("\n  ★ 发行版：零个人数据，可以直接发给别人")
    else:
        log("\n  ★ 开发版：含你自己的号池，**不要**发给别人")
        log("     要发别人请用：python build_exe.py --mode release")


if __name__ == "__main__":
    main()
