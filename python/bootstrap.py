#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""首次运行引导与自检 —— 发行版的「开箱即用」保障。

## 为什么

发行版在别人机器上第一次跑时，可能缺：
  · `task_params.json`（任务参数）
  · `accounts_saved.json`（账号库）
  · `server_list.json`（区服表，可从 role.php 动态拿，但缓存更好）
  · `logs/` 目录

本模块负责：**自动创建缺失项 + 环境自检 + 给出可读的修复建议**。

用法：
    python bootstrap.py            # 自检并修复
    python bootstrap.py --check    # 只检查不改
"""
import json
import os
import sys

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

try:
    # ★★ 控制台编码要**跟随系统**，不能硬写 utf-8。
    #   本机代码页是 936(GBK)：硬写 utf-8 会让中文输出变乱码
    #   （「女神转生」→「濂崇杞敓」）。踩过。
    #   优先用控制台自己的编码；拿不到再退回 utf-8。
    import ctypes as _ct
    _cp = _ct.windll.kernel32.GetConsoleOutputCP()
    sys.stdout.reconfigure(encoding=("gbk" if _cp == 936 else "utf-8"),
                           errors="replace")
except Exception:
    try:
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    except Exception:
        pass


def _mk(path, content):
    if os.path.exists(path):
        return False
    try:
        with open(path, "w", encoding="utf-8") as f:
            if isinstance(content, str):
                f.write(content)
            else:
                json.dump(content, f, ensure_ascii=False, indent=1)
        return True
    except Exception:
        return False


def check(verbose=True, fix=True):
    """返回 (ok, problems, created)。"""
    problems = []
    created = []

    def say(s):
        if verbose:
            print(s)

    # ---- 1. Python 版本 ----
    if sys.version_info < (3, 8):
        problems.append(f"Python 版本过低（{sys.version.split()[0]}），需 3.8+")
    else:
        say(f"  ✅ Python {sys.version.split()[0]}")

    # ---- 2. 必需依赖 ----
    try:
        from PyQt5 import QtWidgets  # noqa
        say("  ✅ PyQt5")
    except ImportError:
        problems.append("缺 PyQt5  →  pip install PyQt5")
    try:
        from Crypto.Cipher import AES  # noqa
        say("  ✅ pycryptodome (Crypto)")
    except ImportError:
        problems.append("缺 pycryptodome  →  pip install pycryptodome")

    # ---- 3. 必需数据文件 ----
    for f, desc in (("config.json", "设备/渠道配置"),
                    ("protos.json", "协议字段表")):
        p = os.path.join(HERE, f)
        if os.path.exists(p):
            say(f"  ✅ {f}（{desc}）")
        else:
            problems.append(f"缺 {f}（{desc}）—— 这是必需文件，请从完整包中恢复")

    # ---- 3.5 ★ 设备指纹：发行版首跑时生成（避免所有用户共用同一指纹）----
    cp = os.path.join(HERE, "config.json")
    if os.path.exists(cp):
        try:
            import sanitize as _S
            changed, dev = _S.ensure_device(cp)
            if changed and dev:
                created.append("设备指纹")
                say(f"  ➕ 已生成设备指纹 device_id={dev[0]}")
            elif dev:
                say(f"  ✅ 设备指纹 device_id={dev[0]}")
        except Exception as e:
            say(f"  ⚠️ 设备指纹检查失败: {e}")

    # ---- 4. 自动生成的运行时文件 ----
    import task_config as TC

    if not os.path.exists(TC.PARAMS_FILE):
        if fix and _mk(TC.PARAMS_FILE, TC.all_defaults()):
            created.append("task_params.json")
            say("  ➕ 已创建 task_params.json（默认参数）")
    else:
        say("  ✅ task_params.json")

    acc = os.path.join(HERE, "accounts_saved.json")
    if not os.path.exists(acc):
        # 首次从 account_list.json 导入
        seed = []
        al = os.path.join(HERE, "account_list.json")
        if os.path.exists(al):
            try:
                raw = json.load(open(al, encoding="utf-8"))
                for u, pw in raw.items():
                    if isinstance(pw, str):
                        seed.append({"account": u, "password": pw,
                                     "note": "首次导入", "enabled": True})
            except Exception:
                pass
        if fix:
            try:
                from credential_store import save
                save(acc, seed)
                created.append("accounts_saved.json")
                say(f"  ➕ 已创建 accounts_saved.json（导入 {len(seed)} 个账号，密码已保护）")
            except Exception as error:
                problems.append("账号库创建失败：" + type(error).__name__)
    else:
        say("  ✅ accounts_saved.json")

    st = os.path.join(HERE, "gui_state.json")
    if not os.path.exists(st):
        if fix and _mk(st, {"checked": [], "formation_no": 0}):
            created.append("gui_state.json")
            say("  ➕ 已创建 gui_state.json")
    else:
        say("  ✅ gui_state.json")

    # 区服表（可选，能动态拿）
    sv = os.path.join(HERE, "server_list.json")
    if not os.path.exists(sv):
        if fix and _mk(sv, []):
            created.append("server_list.json")
            say("  ➕ 已创建空的 server_list.json（首次登录时自动填充）")
    else:
        try:
            n = len(json.load(open(sv, encoding="utf-8")))
            say(f"  ✅ server_list.json（{n} 个区服）")
        except Exception:
            pass

    # logs 目录
    ld = os.path.join(HERE, "logs")
    if not os.path.isdir(ld):
        if fix:
            try:
                os.makedirs(ld, exist_ok=True)
                created.append("logs/")
                say("  ➕ 已创建 logs/")
            except Exception:
                pass
    else:
        say("  ✅ logs/")

    return (not problems), problems, created


def main():
    only_check = "--check" in sys.argv
    import app_info as AI

    print("=" * 74)
    print(AI.version_string())
    print("=" * 74)
    print(f"\n目录：{HERE}\n")
    print("环境自检：")
    ok, problems, created = check(fix=not only_check)

    if created:
        print(f"\n本次创建 {len(created)} 项：{created}")
    if problems:
        print(f"\n⚠️ 发现 {len(problems)} 个问题：")
        for p in problems:
            print(f"   · {p}")
        if only_check:
            print("\n（--check 模式，未做修改；去掉 --check 可自动修复）")
    else:
        print("\n✅ 全部就绪，可以直接运行：python nvshen_gui.py")


if __name__ == "__main__":
    main()
