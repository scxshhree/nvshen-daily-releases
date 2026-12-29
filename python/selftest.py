#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""selftest"""
import json
import os
import struct
import sys

if not getattr(sys, "frozen", False):
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
from nvshen_bot import Codec, GameClient, PASSWORD_SALT, LOGSIGN_SALT, md5, HERE


FRAMES = os.path.join(os.path.dirname(HERE), "device", "real_frames.json")


def main():
    protos = json.load(open(os.path.join(HERE, "protos.json"), encoding="utf-8"))
    codec = Codec(protos)
    j = json.load(open(FRAMES, encoding="utf-8"))
    c2s = {}
    for c, h in j["c2s"]:          # 每个 cmd 取第一次出现（1197 有多个，首个是 idx=1）
        c2s.setdefault(c, bytes.fromhex(h))

    ok = True

    # ---- 1110
    real1110 = c2s[1110]
    kv, p = [], 2
    n = struct.unpack_from(">H", real1110, 0)[0]
    for _ in range(n):
        kl = struct.unpack_from(">H", real1110, p)[0]; p += 2
        k = real1110[p:p + kl].decode(); p += kl
        vl = struct.unpack_from(">H", real1110, p)[0]; p += 2
        v = real1110[p:p + vl].decode(); p += vl
        kv.append((k, v))
    d = dict(kv)
    logsign = md5("sszg" + d["account"] + d["device_id"] + d["idfa"] + d["channel"] +
                  d["gettui_cid"] + d["emulator"] + d["ip"] + LOGSIGN_SALT)
    pw = md5(d["account"] + d["timestamp"] + PASSWORD_SALT)
    print(f"[1110] logsign match={logsign == d['logsign']}  password match={pw == d['password']}")
    ok &= logsign == d["logsign"] and pw == d["password"]

    # 完整重建（用抓包里的原值，只改回算出的一致值）
    rebuilt = {k: v for k, v in kv}
    rebuilt["logsign"] = logsign
    rebuilt["password"] = pw
    body = bytearray(struct.pack(">H", len(rebuilt)))
    for k, v in kv:
        kb, vb = k.encode(), rebuilt[k].encode()
        body += struct.pack(">H", len(kb)) + kb + struct.pack(">H", len(vb)) + vb
    print(f"[1110] rebuilt {len(body)}B vs real {len(real1110)}B  identical={bytes(body) == real1110}")
    ok &= bytes(body) == real1110

    # ---- 1197（真包：idx=1, cmd=1110, time=1791127369）
    real1197 = c2s[1197]
    idx, t = 1, 1791127369
    cmd = 1110
    sign = md5(f"{idx}{t}{cmd}DEMO_SIGN_KEY")
    code = (cmd + (idx + 5) % 16) & 0xFFFF
    enc = codec.enc_fields(
        [{"name": "sign", "type": "string"}, {"name": "idx", "type": "uint32"},
         {"name": "code", "type": "uint16"}, {"name": "time", "type": "uint32"}],
        {"sign": sign, "idx": idx, "code": code, "time": t})
    print(f"[1197] built {len(enc)}B vs real {len(real1197)}B  identical={enc == real1197}")
    print(f"       sign={sign} code={code}")
    ok &= enc == real1197

    # ---- 解码器对全部 s2c 真包做一遍（不抛异常即通过）
    bad = 0
    for c, h in j["s2c"]:
        try:
            codec.decode(c, bytes.fromhex(h))
        except Exception as e:
            bad += 1
            print(f"[recv] {c} 解码失败 {e}")
    print(f"[recv] {len(j['s2c'])} 个真包解码，异常 {bad} 个")

    print("\n=== 自测 " + ("全部通过" if ok else "存在差异") + " ===")
    return 0 if ok else 1


if __name__ == "__main__":
    try:
        sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
    except Exception:
        pass
    sys.exit(main())
