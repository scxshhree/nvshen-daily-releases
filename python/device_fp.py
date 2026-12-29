#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""device_fp"""
import hashlib
import json
import os
import sys

try:
    from paths import APP_DIR as HERE
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

# ★ 设备型号池（模拟真实机型分布）
DEVICES = [
    ("OPPO", "pangu", "PHY110"),
    ("Xiaomi", "sagit", "M2102K1C"),
    ("samsung", "o1s", "SM-G991B"),
    ("HUAWEI", "HWLGE", "LGE-AN00"),
    ("vivo", "PD2183", "V2183A"),
    ("OnePlus", "OP5943", "LE2100"),
    ("realme", "RMX3301", "RMX3301"),
    ("HONOR", "HNBVE", "ANY-AN00"),
    ("motorola", "edge", "XT2201-2"),
    ("google", "redfin", "Pixel 5"),
    ("asus", "ASUS_I005D", "ASUS_I005D"),
    ("nubia", "NX669J", "NX669J"),
]

_SALT = "nszs-device-2026"     # ★ 固定盐（保证同账号每次同指纹）


def fp_for(account):
    """★ 按账号派生 `{device_id, idfa, device_type}`（同账号恒定）。"""
    h = hashlib.md5(f"{_SALT}:{account}".encode("utf-8")).hexdigest()
    brand, device, model = DEVICES[int(h[:4], 16) % len(DEVICES)]
    return {
        "device_id": f"{brand}_{device}({model})-{h[:8]}",
        "idfa": h[8:24],
        "device_type": "android",
    }


def patch_config(cfg, account):
    """返回账号专属配置副本，不修改共享 cfg。"""
    fp = fp_for(account)
    cfg = dict(cfg or {})
    cfg.update(fp)
    return cfg


def load_patched(account, cfg_path=None):
    """★ 读 config.json + 按账号打指纹。"""
    p = cfg_path or os.path.join(HERE, "config.json")
    cfg = json.load(open(p, encoding="utf-8"))
    return patch_config(cfg, account)


def main():
    if len(sys.argv) < 2:
        print("用法: python device_fp.py <账号> [账号2 ...]")
        print()
        print("  给每个账号派生独立的 device_id / idfa（解决设备指纹限流）")
        return
    for acc in sys.argv[1:]:
        fp = fp_for(acc)
        print(f"  {acc:<28} device_id={fp['device_id']}")
        print(f"  {'':<28} idfa={fp['idfa']}")


if __name__ == "__main__":
    main()
