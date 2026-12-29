#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 冻结（EXE）环境适配层 —— 统一解决打包后的路径与输出问题。

## 为什么需要这个

PyInstaller 打包后有两个会**直接导致崩溃或数据丢失**的坑：

### 坑 1：`HERE` 指向临时目录

```python
HERE = os.path.dirname(os.path.abspath(__file__))
```

- **onedir 模式**：`__file__` 指向 `sys._MEIPASS`（解包目录）
- **onefile 模式**：`sys._MEIPASS` 是**临时目录，退出即删**

⇒ 写进 `HERE` 的 `task_params.json` / `accounts_saved.json` / `logs/`
   **重启就没了**。

**解决**：区分两个目录
```
APP_DIR  = exe 所在目录        （可写，用户数据放这）
RES_DIR  = sys._MEIPASS        （只读，打包进去的资源）
```

### 坑 2：windowed 模式没有 stdout

```python
sys.stdout.reconfigure(encoding="utf-8")     # ❌ windowed 下 sys.stdout is None
```

`--windowed` 打包的 GUI 程序**没有控制台**，
`sys.stdout` / `sys.stderr` 都是 `None`，调 `.reconfigure()` 直接 `AttributeError`。

**解决**：`safe_stdout()` 统一守卫。

## 用法

```python
# 各模块开头，替换原来的 HERE 定义：
from paths import APP_DIR as HERE        # 可写目录

# 读打包进去的只读资源：
from paths import res_path
p = res_path("protos.json")

# 需要打印时：
from paths import safe_stdout
safe_stdout()
```
"""
import os
import sys

# ---------------------------------------------------------------- 环境判定
FROZEN = bool(getattr(sys, "frozen", False))

if FROZEN:
    # exe 所在目录（可写：用户数据、日志、配置）
    APP_DIR = os.path.dirname(os.path.abspath(sys.executable))
    # 打包资源目录（只读：protos.json / config.json 等）
    RES_DIR = getattr(sys, "_MEIPASS", APP_DIR)
else:
    APP_DIR = os.path.dirname(os.path.abspath(__file__))
    RES_DIR = APP_DIR

# ---------------------------------------------------------------- 路径
def app_path(name):
    """可写路径（用户数据）。"""
    return os.path.join(APP_DIR, name)


def res_path(name):
    """只读资源路径：优先打包资源，其次 exe 同目录（便于用户覆盖）。"""
    p = os.path.join(RES_DIR, name)
    if os.path.exists(p):
        return p
    return os.path.join(APP_DIR, name)


def lua_config_path(name):
    """Resolve explicit overrides, source configs, or bundled Lua tables."""
    if not isinstance(name, str) or not name or any(char in name for char in "/\\:"):
        raise ValueError("Lua config name must be a basename")
    candidates = []
    if os.environ.get("NVSHEN_CFG_DIR"):
        candidates.append(os.path.join(os.environ["NVSHEN_CFG_DIR"], name))
    if os.environ.get("NVSHEN_SRC_LUA"):
        candidates.append(os.path.join(os.environ["NVSHEN_SRC_LUA"], "config", name))
    if not FROZEN:
        candidates.append(os.path.join(os.path.dirname(APP_DIR), "src_lua", "config", name))
    bundled = res_path(os.path.join("src_lua", "config", name))
    candidates.append(bundled)
    return next((path for path in candidates if os.path.isfile(path)), bundled)


def resolve(name, writable=False):
    """通用解析。

    writable=True  → 永远返回 APP_DIR 下的路径（用于写入）
    writable=False → 优先 RES_DIR（打包资源），回退 APP_DIR
    """
    if writable:
        return app_path(name)
    return res_path(name)


# ---------------------------------------------------------------- 输出
class _NullWriter:
    """无控制台时的占位输出流（吞掉所有写入）。"""

    encoding = "utf-8"
    errors = "replace"

    def write(self, s):
        return len(s) if isinstance(s, str) else 0

    def writelines(self, lines):
        pass

    def reconfigure(self, **kwargs):
        pass

    def flush(self):
        pass

    def isatty(self):
        return False

    def fileno(self):
        raise OSError("no console")

    def close(self):
        pass


def safe_stdout():
    """安全地把 stdout/stderr 设为 UTF-8。

    windowed（无控制台）模式下 sys.stdout 是 None —— 这时装一个
    吞写入的占位流，保证 `print()` 不会炸。
    """
    for name in ("stdout", "stderr"):
        s = getattr(sys, name, None)
        if s is None:
            try:
                setattr(sys, name, _NullWriter())
            except Exception:
                pass
            continue
        try:
            s.reconfigure(encoding="utf-8")
        except Exception:
            pass
    return has_console()


def has_console():
    s = getattr(sys, "stdout", None)
    return s is not None and not isinstance(s, _NullWriter)


# ---------------------------------------------------------------- 首启解包
# 打包进去、但需要落到 exe 同目录的文件（首次运行自动复制）
EXTRACT_ON_FIRST_RUN = [
    "protos.json",
    "config.json",
    "account_list.json",
]


def ensure_app_files(verbose=False):
    """首次运行时把打包资源复制到 APP_DIR。

    返回 (复制列表, 失败列表)。
    """
    import shutil
    copied, failed = [], []
    if not FROZEN:
        return copied, failed
    for name in EXTRACT_ON_FIRST_RUN:
        dst = app_path(name)
        if os.path.exists(dst):
            continue
        src = os.path.join(RES_DIR, name)
        if not os.path.exists(src):
            continue
        try:
            shutil.copy2(src, dst)
            copied.append(name)
            if verbose:
                print(f"[paths] 释放 {name} -> {dst}")
        except Exception as e:
            failed.append((name, str(e)))
    return copied, failed


def info():
    """环境摘要（自检用）。"""
    return {
        "frozen": FROZEN,
        "app_dir": APP_DIR,
        "res_dir": RES_DIR,
        "console": has_console(),
        "python": sys.version.split()[0],
    }


if __name__ == "__main__":
    safe_stdout()
    import json
    print(json.dumps(info(), ensure_ascii=False, indent=1))
    c, f = ensure_app_files(verbose=True)
    print(f"释放: {c}  失败: {f}")
else:
    # pythonw has no console, but legacy runtime imports call reconfigure().
    safe_stdout()
    # ★ 冻结环境下，import 本模块时就把打包资源释放到 exe 同目录。
    #   这样任何 `os.path.join(HERE, "protos.json")` 都能直接读到，
    #   不必逐个改读取点。非冻结环境是 no-op。
    if FROZEN:
        try:
            ensure_app_files(verbose=False)
        except Exception:
            pass
