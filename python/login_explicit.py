#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""login_explicit"""
import json
import os
import sys
import time

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if not getattr(sys, "frozen", False):
    sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass
import battle_modes as BM
from nvshen_bot import Codec, GameClient, resolve_gateway, HERE



class ExplicitBot(BM.Bot):
    """Bot 的子类：login() 直接用给定凭据，不碰 auto_login。"""

    def __init__(self, codec, cfg, account, token, srv_id,
                 host=None, port=None, log=print):
        super().__init__(codec, cfg, log=log)
        self.account = str(account)
        self.token = token
        self.srv_id = srv_id
        self._host = host
        self._port = port

    def login(self, tries=3):
        host, port = (self._host, self._port)
        if not host:
            host, port = resolve_gateway(self.cfg, self.srv_id)
        last = None
        for i in range(tries):
            self.cli = GameClient(self.codec, host, port, log=lambda m: None)
            try:
                self.cli.connect()
                self.cli.login(dict(self.cfg, account=self.account, token=self.token,
                                    enter_srv_id=self.srv_id))
                self.cli.pump(seconds=8.0, until=lambda c: c == 1110)
            except Exception as e:
                self.log(f"[!] 第{i+1}次连接异常 {e}")
                continue
            info = None
            for c, b in self.cli.frames:
                if c == 1110:
                    info = self.codec.decode(1110, b)
            roles = (info or {}).get("roles") or []
            if roles:
                role = next((r for r in roles if r["srv_id"] == self.srv_id), roles[0])
                self.role = role
                self.cred = {"account": self.account, "token": self.token}
                self.log(f"[进服] {role['rid']}@{role['srv_id']} {role['name']} "
                         f"lev={role['lev']}")
                self.cli.enter(role["rid"], role["srv_id"])
                self.cli.start_heartbeat()
                return self
            last = info
            self.log(f"[!] 第{i+1}次被拒: "
                     f"{json.dumps(info, ensure_ascii=False)[:120] if info else 'no 1110'}")
            try:
                self.cli.close()
            except Exception:
                pass
            time.sleep(1.0)
        raise SystemExit(f"登录失败: {last}")

    def ensure_conn(self, force=False):
        """重连：**必须用本对象的显式凭据 + 本对象的 srv_id**。

        ★ 基类 Bot.ensure_conn 会读 self.cfg["srv_id"] 并调用 auto_login，
          对 ExplicitBot 是错的：会把会话串到 config.json 里的默认服
          （实测表现为「登录 ns_353 却重连成 ns_472 的角色」）。
        """
        try:
            if not force and self.cli is not None and self.cli.sock is not None:
                return False
        except Exception:
            pass
        try:
            self.cli.close()
        except Exception:
            pass
        self.log(f"[重连] 显式凭据 account={self.account} srv={self.srv_id}")
        self.login()
        return True


def login_as(account, token, srv_id, host=None, port=None, log=print):
    codec = Codec(json.load(open(os.path.join(HERE, "protos.json"), encoding="utf-8")))
    cfg = json.load(open(os.path.join(HERE, "config.json"), encoding="utf-8"))
    bot = ExplicitBot(codec, cfg, account, token, srv_id,
                      host=host, port=port, log=log)
    return bot.login()


if __name__ == "__main__":
    b = login_as("13899665", "EKkzlFdamP0q8HGTazjFG", "ns_414",
                 host="119.8.32.94", port=9411)
    d = None
    for _, x in b.ask(21300, {}, want={21300}, secs=6.0):
        d = x
    print("21300:", json.dumps(d, ensure_ascii=False))
    b.close()
