#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""历史渠道登记表。可选并不表示可以登录，适配现状见 docs/channels.md。"""
import os
import sys

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)


class Channel:
    """一个渠道的完整配置。"""

    __slots__ = ("id", "name", "name_cn", "package", "app_name",
                 "chanle_id", "pay_id", "web_url", "cdn_url",
                 "sdk_host", "sdk_app_id", "note", "login_logo")

    def __init__(self, id, name, name_cn, package, app_name, chanle_id,
                 pay_id=101, web_url="http://api.ybwk.xyz",
                 cdn_url="http://cdn.ybwk.xyz/ns",
                 sdk_host="https://tcgap.nszsapi.top",
                 sdk_app_id="160031", note="", login_logo=None):
        self.id = id
        self.name = name                # 内部标识（= chanleId）
        self.name_cn = name_cn          # 中文名
        self.package = package          # Android 包名
        self.app_name = app_name        # 1110 里的 app_name
        self.chanle_id = chanle_id      # role.php 的 chanleId
        self.pay_id = pay_id            # 支付渠道号
        self.web_url = web_url
        self.cdn_url = cdn_url
        self.sdk_host = sdk_host
        self.sdk_app_id = sdk_app_id
        self.note = note
        self.login_logo = login_logo or f"res/resource/login/{id}/txt_cn_logo.png"

    def to_dict(self):
        return {k: getattr(self, k) for k in self.__slots__}

    def __repr__(self):
        return (f"<Channel {self.id} {self.name_cn} "
                f"pkg={self.package}>")


# ======================================================================
# ★ 渠道表
# ======================================================================
# 实测依据：
#   · 区服表/cdn 盐/app_id  → probe_h365.py + decode_sdkconfig.py
#   · pay_id              → src_lua/cocos/framework/device.lua:169
#   · package_name        → verify_with_known_account.py + APK 清单
#   · login_logo          → md5list（各渠道有独立 logo）
#   · web_url 例外        → exc_config_decoded.lua: jgg 用 ruianbazhen
# ======================================================================

CHANNELS = {
    # ---------- 历史独立登录分支 ----------
    "gjx": Channel(
        id="gjx", name="gjx", name_cn="Plus18",
        package="com.game.nns.gjx", app_name="女神轉生",
        chanle_id="gjx", pay_id=101,
        note="Plus18 Games（p18）。曾验证，当前公开源码不含生产配置。"
         "★ 用户确认（2026-10-17）：「老的 gjx 就是 plus18 来着」"
         "⇒ 显示名统一叫 **Plus18**，内部 id 仍是 `gjx`。",
    ),
    "h365": Channel(
        id="h365", name="h365", name_cn="绝区女神",
        package="com.game.nns.h365", app_name="絕區女神",
        chanle_id="h365", pay_id=203000,
        note="H365。独立 SDK，旧接口出现连接重置，待重新验证。",
    ),

    # ---------- 同一后端，参数已知 ----------
    "lsj": Channel(
        id="lsj", name="lsj", name_cn="老司机",
        package="com.game.nns.lsj", app_name="女神轉生",
        chanle_id="lsj", pay_id=205000,
        note="同后端。",
    ),
    "jgg": Channel(
        id="jgg", name="jgg", name_cn="OP18",
        package="com.game.nns.jgg", app_name="女神轉生",
        chanle_id="jgg", pay_id=103,
        web_url="http://api.ruianbazhen.mobi",
        cdn_url="http://cdn.ruianbazhen.mobi/ns",
        note="★ 唯一有独立 WEB_URL 的渠道（exc_config 实测）。",
    ),
    "gk": Channel(
        id="gk", name="gk", name_cn="GK",
        package="com.game.nns.gk", app_name="女神轉生",
        chanle_id="gk", pay_id=104,
        note="同后端。",
    ),
    "erolabs": Channel(
        id="erolabs", name="erolabs", name_cn="Erolabs",
        package="com.game.nns.erolabs", app_name="女神轉生",
        chanle_id="erolabs", pay_id=101,
        note="同后端。",
    ),
    "jsgame": Channel(
        id="jsgame", name="jsgame", name_cn="JoysGames",
        package="com.game.nns.jsgame", app_name="女神轉生",
        chanle_id="jsgame", pay_id=101,
        note="同后端。",
    ),
    "g18": Channel(
        id="g18", name="g18", name_cn="G18",
        package="com.game.nns.g18", app_name="女神轉生",
        chanle_id="g18", pay_id=101,
        note="同后端。",
    ),
    "xigu": Channel(
        id="xigu", name="xigu", name_cn="西瓜",
        package="com.game.nns.xigu", app_name="女神轉生",
        chanle_id="xigu", pay_id=101,
        note="同后端。",
    ),
}

# 默认渠道（向后兼容：老代码不传渠道时用 gjx）
DEFAULT = "gjx"

# 渠道别名（用户可能输入中文名或大小写变体）
ALIASES = {
    "女神转生": "gjx", "女神轉生": "gjx", "nvshen": "gjx",
    "p18": "gjx", "plus18": "gjx",
    # ★ 修正（用户指正）：plus18 就是 gjx（见本文件开头表格）。
    #   g18 是**另一个**渠道（G18），不能当 plus18 的别名。
    "g18": "g18",
    "绝区女神": "h365", "絕區女神": "h365", "juequ": "h365",
    "h365game": "h365",
    "老司机": "lsj", "op18": "jgg", "op-18": "jgg",
    "joysgames": "jsgame", "西瓜": "xigu",
}


def get_channel(key=None):
    """按 id / 中文名 / 别名取渠道；找不到返回默认。"""
    if key is None or key == "":
        return CHANNELS[DEFAULT]
    k = str(key).strip()
    if k in CHANNELS:
        return CHANNELS[k]
    low = k.lower()
    if low in CHANNELS:
        return CHANNELS[low]
    if k in ALIASES:
        return CHANNELS[ALIASES[k]]
    if low in ALIASES:
        return CHANNELS[ALIASES[low]]
    raise ValueError("未知渠道，请检查渠道标识")


def list_channels():
    """返回渠道列表（默认渠道排第一）。"""
    out = [CHANNELS[DEFAULT]]
    out += [c for k, c in CHANNELS.items() if k != DEFAULT]
    return out


def channel_choices():
    """给 GUI 下拉用的 [(id, 显示名), ...]。"""
    return [(c.id, f"{c.name_cn}（{c.id} · {c.package}）")
            for c in list_channels()]


def display_name(value):
    """Display known channel names without guessing a default for unknown input."""
    key = value.strip() if isinstance(value, str) else ""
    canonical = ALIASES.get(key, ALIASES.get(key.lower(), key.lower()))
    channel = CHANNELS.get(canonical)
    return channel.name_cn if channel is not None else key


def detect_from_package(pkg):
    """按包名反查渠道。"""
    for c in CHANNELS.values():
        if c.package == pkg:
            return c
    return None


if __name__ == "__main__":
    try:
        sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
    except Exception:
        pass
    if len(sys.argv) > 1:
        c = get_channel(sys.argv[1])
        print(f"渠道 {c.id}")
        print("=" * 60)
        for k, v in c.to_dict().items():
            print(f"  {k:14} = {v}")
    else:
        print(f"共 {len(CHANNELS)} 个渠道\n")
        print(f"  {'id':<10} {'中文名':<12} {'包名':<26} {'pay_id':<8} 说明")
        print("  " + "-" * 82)
        for c in list_channels():
            mk = "★" if c.id == DEFAULT else " "
            print(f"{mk} {c.id:<10} {c.name_cn:<12} {c.package:<26} "
                  f"{c.pay_id:<8} {c.note[:28]}")
        print(f"\n  别名: {ALIASES}")
