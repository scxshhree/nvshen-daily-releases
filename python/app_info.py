#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""版本与发行信息（单一来源）。

所有模块从这里读版本号，避免多处硬编码不一致。
"""
import os
import sys

# ---- 版本 ----
APP_NAME = "女神转生 · 脱机日常"
APP_NAME_EN = "GoddessInvasion Offline Daily"
VERSION = "1.2.2"
BUILD = "20261102-native-core-protection"
UPDATE_SEQUENCE = 202611021602
UPDATE_MANIFEST_URL = "https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/latest.json"
CHANNEL = "dev"          # release / beta / dev

# ---- 目标游戏（默认渠道）----
GAME_NAME = "女神转生"
GAME_NAME_ALT = "Goddess Invasion"
PACKAGE = "com.game.nns.gjx"
CHANNEL_SDK = "Plus18 Games (p18)"

# ---- 支持的渠道（★ 多渠道）----
# 同一套游戏按渠道分发成多个 APK：登录链相同，渠道标识/包名不同。
SUPPORTED_CHANNELS = [
    ("gjx", "女神转生", "com.game.nns.gjx", "Plus18 Games（p18）"),
    ("h365", "绝区女神", "com.game.nns.h365", "H365"),
    ("lsj", "老司机", "com.game.nns.lsj", "老司机"),
    ("jgg", "OP18", "com.game.nns.jgg", "OP18（独立域名）"),
    ("gk", "GK", "com.game.nns.gk", "GK"),
    ("erolabs", "Erolabs", "com.game.nns.erolabs", "Erolabs"),
    ("jsgame", "JoysGames", "com.game.nns.jsgame", "JoysGames"),
    ("g18", "G18", "com.game.nns.g18", "G18"),
    ("xigu", "西瓜", "com.game.nns.xigu", "西瓜"),
]

# ---- 路径 ----
try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
CONFIG = os.path.join(HERE, "config.json")
PROTOS = os.path.join(HERE, "protos.json")
PARAMS = os.path.join(HERE, "task_params.json")
ACCOUNTS = os.path.join(HERE, "accounts_saved.json")
STATE = os.path.join(HERE, "gui_state.json")
SERVERS = os.path.join(HERE, "server_list.json")
LOG_DIR = os.path.join(HERE, "logs")


def version_string():
    return f"{APP_NAME} v{VERSION} ({BUILD})"


def about_text():
    ch_lines = "\n".join(
        f"    · {cn:<10} {cid:<9} {pkg:<24} {sdk}"
        for cid, cn, pkg, sdk in SUPPORTED_CHANNELS)
    return f"""{APP_NAME}
{APP_NAME_EN}

版本    : v{VERSION}  ({BUILD}, {CHANNEL})
目标游戏: {GAME_NAME} / {GAME_NAME_ALT}
默认包名: {PACKAGE}
默认渠道: {CHANNEL_SDK}

★ 支持 {len(SUPPORTED_CHANNELS)} 个渠道（同一套游戏的不同发行包）：
{ch_lines}

本工具为**纯协议脱机实现**：
  · 不需要模拟器
  · 不需要抓包工具
  · 账号密码 → 角色列表 → 进服 → 一键日常
  · 渠道在界面上直接切换（登录前选）

仅供学习与自有账号管理使用。
"""


if __name__ == "__main__":
    try:
        sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
    except Exception:
        pass
    print(version_string())
    print()
    print(about_text())
