#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 角色面板 + 图鉴查询（只读）。

用户原话：
> 「角色面板 + 图鉴查询」

## 做什么

| 区 | 内容 | 来源 |
|---|---|---|
| 上半 | 角色卡：名字 / 等级 / VIP / 战力 / 区服（QLabel 大字） | 10301 + 10302 + 10306 |
| 下半 | 资源表格：10302 的 **42 个字段**（中文名映射，未映射显示 key） | 10302 |
| 右侧 | 图鉴 Tab：**伙伴图鉴 119 条** | `partner_data.lua` |

## 协议（角色控制器与当前字段表）

```
10301                    角色基础推送，不可主动发送
10302                    资产推送（44 字段），缺失时由现有 R.assets 查询
10306                    战力变更推送，不可主动发送
10315 {rid, srv_id}      玩家详情（33 字段：power/elite_lev/partner_list/...）
10344                    等级变化推送，不可主动发送
```

## 依赖（只复用，不改）

```
offline_login3.OfflineLogin(...)  ->  .fetch_roles(srv_id)  ->  .connect(role) -> bot
task_feature.make_r(bot, log)     ->  r.send(cmd, body, secs=10)
```

## 用法（独立跑）

```
python -X utf8 panel_role.py                      # 只读图鉴，不联网
python -X utf8 panel_role.py 账号 密码             # 登录后拉角色 + 开面板
python -X utf8 panel_role.py 账号 密码 --no-gui    # 只打文本（命令行）
python -X utf8 panel_role.py 账号 密码 ns_471     # 指定区服
```
"""
import io
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass


# ======================================================================
# 路径
# ======================================================================
CONFIG_DIR = os.environ.get("NVSEN_CONFIG_DIR") or \
    os.path.abspath(os.path.join(HERE, "..", "src_lua", "config"))
PARTNER_LUA = os.path.join(CONFIG_DIR, "partner_data.lua")


# ======================================================================
# 中文名映射
# ======================================================================
ASSET_CN = {
    "lev": "等级", "exp": "经验", "gold": "鑽石", "coin": "金幣",
    "red_gold": "元寶", "energy": "派遣情報", "energy_max": "派遣情報上限",
    "activity": "活躍度", "arena_cent": "競技幣", "guild": "公會貢獻",
    "hero_soul": "夥伴精魄", "gold_acc": "累計鑽石",
    "fish_coin": "星幣", "sea_coin": "火種結晶",
}
"""★ 资源字段中文名映射（关键）。

10302 回包共 42 个字段，本表只覆盖用户点名的 12 个高频资源；
**未映射的直接显示 key**（`ASSET_CN.get(k, k)`），不猜、不吞。
"""

# 战力 / 基座字段的中文名（角色卡用，非 42 字段内的不硬塞进表格）
CARD_CN = {
    "name": "名字", "lev": "等級", "vip": "VIP", "power": "戰力",
    "max_power": "歷史最高戰力", "srv": "區服", "rid": "角色 ID",
    "gname": "公會", "elite_lev": "精英等級", "exp": "經驗",
}

CAMP_CN = {1: "冰海軍", 2: "熔岩團", 3: "暴風隊", 4: "光", 5: "暗"}
"""阵营 id -> 中文名（`camp_type`）。"""


# ======================================================================
# 一、读角色信息
# ======================================================================
def _send(r, cmd, body=None, secs=10.0):
    """★ 安全发包：把 r.send 的所有异常吞成本地 None。

    为什么要包一层：
      · `_ask` 已区分「没回包」/「断线」/「字段表错」，但**参数结构写错**
        会在本地编码阶段直接抛（KeyError / TypeError）；
      · 面板刷新时**不能因为一个命令挂了就整块空白** ——
        所以这里逐条兜底，让 10301/10302/10306 各自独立成败。

    Args:
        r: `task_feature.make_r(bot, log)` 造出来的 R 兼容对象。
        cmd: 命令号（如 10302）。
        body: 请求体 dict，默认 `{}`。
        secs: 等待回包秒数。

    Returns:
        dict —— 成功返回回包（`_dec` 解出来的 dict），失败返回 `{}`。
    """
    try:
        d = r.send(cmd, body or {}, secs=secs)
    except Exception:
        return {}
    return d if isinstance(d, dict) else {}


def _latest_push(r, command):
    """None means absent; an invalid newest frame must not reveal an older one."""
    client = getattr(r, "cli", None)
    for cmd, body in reversed(list(getattr(client, "frames", []))):
        if cmd != command:
            continue
        try:
            value = body if isinstance(body, dict) else client.codec.decode(command, body)
        except Exception:
            return {}
        if (not isinstance(value, dict) or not value
                or any(not isinstance(key, str) or key.startswith("_") for key in value)):
            return {}
        return dict(value)
    return None


def _role_base_valid(value):
    return (isinstance(value, dict)
            and type(value.get("rid")) is int and 0 < value["rid"] <= 0xffffffff
            and all(isinstance(value.get(key), str) and value[key]
                    for key in ("srv_id", "name"))
            and all(type(value.get(key)) is int and 0 <= value[key] <= maximum
                    for key, maximum in (("lev", 65535), ("vip_lev", 65535),
                                         ("power", 0xffffffff), ("max_power", 0xffffffff))))


def fetch_role_info(r, stop=None):
    """★ 把 10301 + 10302 + 10306 合并成一个「角色信息字典」。

    只读当前连接推送，不发送10301/10302/10306。资产缺失时复用R.assets；
    最新推送坏值不回退旧数据，停止/连接变化返回失败而非混用身份。

    Args:
        r: R 兼容对象（`task_feature.make_r(bot, log)`）。

    Returns:
        dict —— 扁平合并后的角色信息，键如下（面板直接吃这个）：

        ```
        {
          "ok": bool,                 # 身份、资产及已收到的战力推送均有效
          "rid", "srv_id", "name",    # 10301
          "lev",                      # 10302 覆盖 10301（资产包等级最新）
          "lev_base",                 # 10301 原始等级（留证，不丢）
          "is_vip", "vip_lev", "vip_exp",
          "gname", "gid", "gsrv_id", "face_id", "signature", "reg_time",
          "power", "max_power",       # 10306 优先，缺失时回落 10301
          "exp", "exp_max", "exp_next",
          "gold", "coin", "red_gold", "energy", "energy_max", ...
          "assets": {key: val},       # 10302 当前有效字段映射（现有协议44字段）
          "base": {...}, "asset": {...}, "pow": {...},   # 原始三个包（留证）
          "missing": [10301, ...],    # 没回包的命令号，面板据此提示
        }
        ```

    Note:
        缺失或无效字段保留missing/error，部分数据不能当作完整刷新成功。
    """
    stopped = stop or (lambda: False)
    client = getattr(r, "cli", None)
    socket = getattr(client, "sock", None)
    bot = getattr(r, "bot", None)

    def check():
        if stopped():
            raise RuntimeError("已停止角色查询，未继续操作")
        if (getattr(r, "cli", None) is not client
                or getattr(client, "sock", None) is not socket
                or (bot is not None and getattr(bot, "cli", None) is not client)):
            raise RuntimeError("角色查询连接已变化，未混用数据")
        if client is None or socket is None:
            raise RuntimeError("角色查询连接不可用")

    try:
        check()
        base = _latest_push(r, 10301)
        identity = getattr(bot, "role", {}) or {}
        if (not _role_base_valid(base) or any(
                key in identity and base[key] != identity[key]
                for key in ("rid", "srv_id", "name"))):
            base = {}
        asset = fetch_assets(r)
        check()
        powr = _latest_push(r, 10306)
        missing = ([10301] if not base else []) + ([10302] if not asset else [])
        if powr is not None and not (
                isinstance(powr, dict) and all(type(powr.get(key)) is int
                                              and 0 <= powr[key] <= 0xffffffff
                                              for key in ("power", "max_power"))):
            missing.append(10306)
            powr = {}
    except Exception as error:
        return {"ok": False, "assets": {}, "base": {}, "asset": {}, "pow": {},
                "missing": [10301, 10302], "cancelled": bool(stopped()),
                "error": str(error) if isinstance(error, RuntimeError) else type(error).__name__}

    info = {}
    # ---------- 10301 角色基础 ----------
    for k in ("rid", "srv_id", "name", "is_vip", "vip_lev", "vip_exp",
              "gid", "gsrv_id", "gname", "face_id", "sex", "career",
              "signature", "reg_time", "exp_max", "exp_total_nextlev",
              "power", "max_power"):
        if k in base:
            info[k] = base[k]

    # ---------- 10302 资产（等级以当前资产包为准） ----------
    info["assets"] = dict(asset)
    for k, v in asset.items():
        if k.startswith("_"):
            continue          # codec 的调试字段，不进面板
        info[k] = v
    if "lev" in asset:
        info["lev"] = asset["lev"]
        info["lev_base"] = base.get("lev", asset["lev"])

    # ---------- 10306 战力（权威值优先） ----------
    if powr and "power" in powr:
        info["power"] = powr["power"]
    if powr and "max_power" in powr:
        info["max_power"] = powr["max_power"]
    if 10306 in missing:
        info.pop("power", None)
        info.pop("max_power", None)

    # ---------- 便捷别名 ----------
    info["exp_next"] = base.get("exp_total_nextlev")
    info["ok"] = not missing
    info["missing"] = missing
    info["base"] = base
    info["asset"] = asset
    info["pow"] = powr or {}
    info["error"] = "" if not missing else "当前连接推送未完整确认：" + ", ".join(map(str, missing))
    info["source"] = "current-connection-push"
    return info


def fetch_assets(r, secs=2.5):
    """Read valid asset pushes; use the shared asset reader only when absent.

    Args:
        r: R 兼容对象。

    Returns:
        dict —— 10302 原始回包；失败返回 `{}`。
    """
    from nvshen_bot import valid_asset_snapshot
    client = getattr(r, "cli", None)
    socket = getattr(client, "sock", None)
    if client is None or socket is None:
        return {}
    value = _latest_push(r, 10302)
    if value is None:
        reader = getattr(r, "assets", None)
        if callable(reader):
            value = reader(secs=secs, refresh=True)
    bot = getattr(r, "bot", None)
    if (getattr(r, "cli", None) is not client or getattr(client, "sock", None) is not socket
            or (bot is not None and getattr(bot, "cli", None) is not client)):
        raise RuntimeError("资产查询连接已变化，未混用数据")
    return dict(value) if valid_asset_snapshot(value) else {}


def fetch_power(r):
    """★ 只拉 10306 战力。

    Args:
        r: R 兼容对象。

    Returns:
        dict —— `{"power": int, "max_power": int}`；失败返回 `{}`。
    """
    value = _latest_push(r, 10306)
    if value is None:
        value = _latest_push(r, 10301)
    return {key: value[key] for key in ("power", "max_power")} if (
        isinstance(value, dict) and all(type(value.get(key)) is int
                                       and 0 <= value[key] <= 0xffffffff
                                       for key in ("power", "max_power"))) else {}


def fetch_level_change(r):
    """★ 只拉 10344 等级变化（升级后校验用）。

    Args:
        r: R 兼容对象。

    Returns:
        dict —— `{"old_lev": int, "lev": int}`；失败返回 `{}`。
    """
    value = _latest_push(r, 10344)
    return value if isinstance(value, dict) and all(
        type(value.get(key)) is int and 0 <= value[key] <= 65535
        for key in ("old_lev", "lev")) else {}


def fetch_player_detail(r, rid=None, srv_id=None):
    """★ 拉 10315 玩家详情（33 字段，需 rid + srv_id）。

    用途：10301 缺失时从详情里补 `power` / `elite_lev` / `partner_list`。

    Args:
        r: R 兼容对象。
        rid: 目标角色 id；不传则先发 10301 自取。
        srv_id: 目标区服；不传同上。

    Returns:
        dict —— 10315 原始回包；缺 rid/srv_id 或失败返回 `{}`。
    """
    if not rid or not srv_id:
        base = _send(r, 10301, {}, secs=10)
        rid = rid or base.get("rid")
        srv_id = srv_id or base.get("srv_id")
    if not rid or not srv_id:
        return {}
    return _send(r, 10315, {"rid": rid, "srv_id": srv_id}, secs=10)


# ======================================================================
# 二、图鉴（伙伴配置表）
# ======================================================================
_PARTNER_CACHE = {"list": None, "path": None, "count": 0}


def _read_text(path):
    """★ 读 UTF-8 文本（容错替换，不因单个坏字节炸掉）。

    Args:
        path: 文件绝对路径。

    Returns:
        str —— 文件内容；读不到返回 `""`。
    """
    try:
        with io.open(path, "r", encoding="utf-8", errors="replace") as f:
            return f.read()
    except Exception:
        return ""


def _partner_segment(text):
    """★ 截出 `data_partner_base` 这一段（后面还有 attr / lev 等大段）。

    Args:
        text: `partner_data.lua` 全文。

    Returns:
        str —— 只含 base 段的子串；找不到返回 `""`。
    """
    m = re.search(r"data_partner_base\s*=\s*\{", text)
    if not m:
        return ""
    start = m.start()
    # 下一段 `Config.PartnerData.xxx =` 就是边界
    m2 = re.search(r"\nConfig\.PartnerData\.\w+\s*=", text[start + 10:])
    end = start + 10 + m2.start() if m2 else len(text)
    return text[start:end]


def load_partner_pokedex(force=False):
    """★ 从 `partner_data.lua` 读全部伙伴模板（图鉴）。

    数据源（实测）：
        `Config.PartnerData.data_partner_base_length = 119`
        `[10101] = {bid=10101, name="實習列兵", type=2, pos_type=1,
                    camp_type=1, ..., init_star=1, hero_pos="單體輸出", ...}`

    解析（用户给的、已实测的正则）：
        `\\[(\\d+)\\]\\s*=\\s*\\{bid=\\d+,\\s*name="([^"]+)"[^}]*?camp_type=(\\d)`
        ⇒ **119 个**

    Args:
        force: True 时忽略进程内缓存，重新读盘。

    Returns:
        list —— 按 bid 升序的 `[{bid, name, camp, init_star, hero_pos}]`：
            · `bid`       int，伙伴模板 id
            · `name`      str，中文名（繁体，与客户端一致）
            · `camp`      int，`camp_type` 阵营 id（1~5）
            · `init_star` int，初始星级；段内找不到时为 0
            · `hero_pos`  str，定位描述（如「單體輸出」）；缺失为 `""`
        读不到文件时返回 `[]`。
    """
    if _PARTNER_CACHE["list"] is not None and not force:
        return list(_PARTNER_CACHE["list"])

    text = _read_text(PARTNER_LUA)
    seg = _partner_segment(text)
    out = []
    if seg:
        # ① 主体：bid + name + camp_type（与用户给的表达式一致）
        pat = (r'\[(\d+)\]\s*=\s*\{bid=\d+,\s*name="([^"]+)"'
               r'[^}]*?camp_type=(\d)')
        seen = set()
        for m in re.finditer(pat, seg):
            bid = int(m.group(1))
            if bid in seen:
                continue
            seen.add(bid)
            out.append({
                "bid": bid, "name": m.group(2), "camp": int(m.group(3)),
                "init_star": 0, "hero_pos": "",
            })
        # ② 补 init_star / hero_pos
        #
        # ★ 踩坑记录：base 段**一条记录一行**（`[40501] = {....},\n\t[40502] = {`），
        #   记录以 `},` 结尾、**不是** `\n\t}` ⇒ 用「到行尾 `}`」式的正则
        #   会匹配 0 条，`init_star`/`hero_pos` 全变默认值。
        #   ⇒ 改成**按行**取记录体（一行一条，实测 119 行 / 119 条），
        #     每个字段各自可缺，取不到就保留默认值，不猜。
        by_bid = {x["bid"]: x for x in out}
        for line in seg.splitlines():
            m = re.match(r"\s*\[(\d+)\]\s*=\s*\{", line)
            if not m:
                continue
            row = by_bid.get(int(m.group(1)))
            if row is None or (row["init_star"] and row["hero_pos"]):
                continue
            sm = re.search(r"init_star=(\d+)", line)
            if sm:
                row["init_star"] = int(sm.group(1))
            pm = re.search(r'hero_pos="([^"]*)"', line)
            if pm:
                row["hero_pos"] = pm.group(1)
    out.sort(key=lambda x: x["bid"])
    _PARTNER_CACHE["list"] = out
    _PARTNER_CACHE["path"] = PARTNER_LUA
    _PARTNER_CACHE["count"] = len(out)
    return list(out)


def partner_by_bid(bid, default=None):
    """★ 按 bid 查一个伙伴模板（图鉴查询）。

    Args:
        bid: 伙伴模板 id（int 或数字字符串）。
        default: 查不到时的返回值，默认 `None`。

    Returns:
        dict —— `{bid, name, camp, init_star, hero_pos}`；查不到返回 `default`。
    """
    try:
        b = int(bid)
    except Exception:
        return default
    for row in load_partner_pokedex():
        if row["bid"] == b:
            return dict(row)
    return default


def search_partners(kw="", camp=None, min_star=None):
    """★ 关键词 / 阵营 / 星级过滤（图鉴搜索框用）。

    Args:
        kw: 关键词（匹配名字或 hero_pos 子串，空串表示不过滤）。
        camp: 阵营 id；None 表示不过滤。
        min_star: 最低初始星级；None 表示不过滤。

    Returns:
        list —— 命中的伙伴行（按 bid 升序）。
    """
    rows = load_partner_pokedex()
    kw = (kw or "").strip()
    out = []
    for row in rows:
        if camp is not None and row["camp"] != camp:
            continue
        if min_star is not None and row["init_star"] < min_star:
            continue
        if kw and kw not in row["name"] and kw not in (row["hero_pos"] or ""):
            continue
        out.append(dict(row))
    return out


# ======================================================================
# 三、文本渲染（无 PyQt 时也能看）
# ======================================================================
def asset_rows(assets):
    """★ 把 10302 的字典转成 `[(中文名, key, 值)]`（面板表格 / 文本共用）。

    Args:
        assets: 10302 回包 dict。

    Returns:
        list —— 顺序稳定的三元组列表；未映射字段中文名 == key。
    """
    import game_info as GI
    names = GI.asset_names()
    rows = []
    for k, v in (assets or {}).items():
        if k.startswith("_"):
            continue
        name = (ASSET_CN.get(k) or names.get(GI.asset_label_of(k))
                or GI.EXTRA_ASSET_CN.get(k) or k)
        rows.append((name, k, v))
    return rows


def role_summary(info):
    """★ 角色信息 -> 纯文本（命令行模式 / 日志用）。

    Args:
        info: `fetch_role_info()` 的返回值。

    Returns:
        str —— 多行文本。
    """
    info = info or {}
    if not info.get("ok"):
        miss = info.get("missing") or []
        return "角色信息：拿不到回包" + \
            (f"（{miss} 无响应）" if miss else "")
    vip = "（VIP%s）" % info.get("vip_lev") if info.get("is_vip") else ""
    lines = [
        "角色卡",
        f"  名字   {info.get('name', '?')}{vip}",
        f"  等级   {info.get('lev', '?')}",
        f"  战力   {info.get('power', '?')}"
        f"（最高 {info.get('max_power', '?')}）",
        f"  区服   {info.get('srv_id', '?')}",
        f"  公會   {info.get('gname', '') or '-'}",
        "",
        "資源（10302，%d 字段）" % len(info.get("assets") or {}),
    ]
    for cn, key, val in asset_rows(info.get("assets")):
        lines.append(f"  {cn:<8} {val}    ({key})")
    miss = info.get("missing") or []
    if miss:
        lines.append("")
        lines.append("⚠ 无回包命令：" + ", ".join(str(x) for x in miss))
    return "\n".join(lines)


# ======================================================================
# 四、Qt 面板
# ======================================================================
try:
    from PyQt5 import QtCore, QtWidgets          # noqa: F401
    _HAS_QT = True
except Exception:                                # pragma: no cover
    QtCore = QtWidgets = None                    # type: ignore
    _HAS_QT = False


def _c(key, default="#e6edf3"):
    """★ 取主题色（有 theme 模块就用它的，没有就回落默认值）。

    Args:
        key: 主题色键名（bg/panel/card/border/text/accent/...）。
        default: 主题缺失时的颜色。

    Returns:
        str —— CSS 颜色串。
    """
    try:
        import theme as TH
        return TH.C.get(key, default)
    except Exception:
        return default


if _HAS_QT:

    class _RoleFetchWorker(QtCore.QThread):
        def __init__(self, reader, parent=None):
            super().__init__(parent)
            self.reader = reader
            self.client = getattr(reader, "cli", None)
            self.socket = getattr(self.client, "sock", None)
            self.result = None
            self.dex = None

        def run(self):
            try:
                self.result = fetch_role_info(self.reader, stop=self.isInterruptionRequested)
                if not self.isInterruptionRequested():
                    self.dex = load_partner_pokedex(force=True)
            except Exception as error:
                self.result = {"ok": False, "error": type(error).__name__}


    class _PartnerModel(QtCore.QAbstractTableModel):
        """★ 图鉴表格模型（119 行 × 5 列）。

        Args:
            rows: `load_partner_pokedex()` 的返回列表。
            parent: Qt 父对象。
        """

        HEAD = ["BID", "名字", "陣營", "初始星", "定位"]

        def __init__(self, rows=None, parent=None):
            """★ 构造模型。

            Args:
                rows: 初始伙伴行列表（`load_partner_pokedex()` 的结果）。
                parent: Qt 父对象。
            """
            super(_PartnerModel, self).__init__(parent)
            self._rows = list(rows or [])

        def set_rows(self, rows):
            """★ 换一批数据（刷新用）。

            Args:
                rows: 新的伙伴行列表。
            """
            self.beginResetModel()
            self._rows = list(rows or [])
            self.endResetModel()

        def rows(self):
            """★ 当前行数据。

            Returns:
                list —— 伙伴行列表。
            """
            return self._rows

        def rowCount(self, parent=QtCore.QModelIndex()):
            """★ Qt 必需：行数。"""
            return 0 if parent.isValid() else len(self._rows)

        def columnCount(self, parent=QtCore.QModelIndex()):
            """★ Qt 必需：列数。"""
            return 0 if parent.isValid() else len(self.HEAD)

        def headerData(self, sec, orient, role=QtCore.Qt.DisplayRole):
            """★ Qt 必需：表头。"""
            if role != QtCore.Qt.DisplayRole:
                return None
            if orient == QtCore.Qt.Horizontal and 0 <= sec < len(self.HEAD):
                return self.HEAD[sec]
            return sec + 1

        def data(self, idx, role=QtCore.Qt.DisplayRole):
            """★ Qt 必需：单元格取值（只读）。"""
            if not idx.isValid() or idx.row() >= len(self._rows):
                return None
            row = self._rows[idx.row()]
            if role == QtCore.Qt.DisplayRole:
                col = idx.column()
                if col == 0:
                    return str(row.get("bid", ""))
                if col == 1:
                    return row.get("name", "")
                if col == 2:
                    return CAMP_CN.get(row.get("camp"), str(row.get("camp")))
                if col == 3:
                    return str(row.get("init_star", ""))
                if col == 4:
                    return row.get("hero_pos", "")
            elif role == QtCore.Qt.TextAlignmentRole:
                if idx.column() in (0, 2, 3):
                    return int(QtCore.Qt.AlignCenter)
                return int(QtCore.Qt.AlignLeft | QtCore.Qt.AlignVCenter)
            elif role == QtCore.Qt.ForegroundRole:
                import PyQt5.QtGui as _G
                if idx.column() == 1:
                    return _G.QBrush(_G.QColor(_c("text")))
                return _G.QBrush(_G.QColor(_c("text_dim")))
            return None

    class RolePanel(QtWidgets.QWidget):
        """★ 角色信息面板（只读）。

        布局：

        ```
        +----------------------------------------------+-------------+
        | 角色卡  名字 / VIP                            |  图鉴 Tab    |
        | 等级 · 战力 · 区服 · 公会（QLabel 大字）       |  ┌─────────┐ |
        +----------------------------------------------+  │ 伙伴图鉴 │ |
        | 資源表格（10302 的 42 字段，中文名映射）        |  │ 119 条   │ |
        |                                              |  └─────────┘ |
        +----------------------------------------------+-------------+
        ```

        用法：

        ```python
        p = RolePanel(r=r)          # 给了 r 就自动 refresh()
        p.show()
        p.refresh()                 # 手动重拉
        ```

        Args:
            r: R 兼容对象；为 None 时面板只显示图鉴（离线可看）。
            info: 预置的角色信息（跳过首刷）。
            parent: Qt 父窗口。
        """

        refresh_finished = QtCore.pyqtSignal(bool)

        def __init__(self, r=None, info=None, parent=None):
            """★ 构造面板。

            Args:
                r: R 兼容对象；为 None 时面板只显示图鉴（离线可看）。
                info: 预置的角色信息（跳过首刷）。
                parent: Qt 父窗口。
            """
            super(RolePanel, self).__init__(parent)
            self.r = r
            self.info = dict(info or {})
            self.log = print
            self._dex = []
            self._worker = None
            self._fetch_busy = False
            self._query_host = None
            self._closing = False
            self._refresh_button_enabled = True
            self.setWindowTitle("角色面板 · 圖鑑查詢")
            self.resize(1180, 720)
            self._build()
            self._dex = load_partner_pokedex()
            self._paint_card()
            self._paint_assets()
            self._paint_dex()
            if r is not None and not info:
                QtCore.QTimer.singleShot(0, self.refresh)

        # ---------------- 构建 ----------------
        def _build(self):
            """★ 搭界面（顶部角色卡 + 左资源表 + 右侧图鉴 Tab）。"""
            root = QtWidgets.QVBoxLayout(self)
            root.setContentsMargins(12, 12, 12, 12)
            root.setSpacing(10)

            # ===== 顶：角色卡 =====
            card = QtWidgets.QFrame()
            card.setObjectName("roleCard")
            card.setStyleSheet(
                "#roleCard{background:%s;border:1px solid %s;"
                "border-radius:8px;}" % (_c("card", "#1a2029"),
                                         _c("border", "#30363d")))
            cl = QtWidgets.QVBoxLayout(card)
            cl.setContentsMargins(16, 12, 16, 12)
            cl.setSpacing(6)

            self.lb_name = QtWidgets.QLabel("（未連接）")
            self.lb_name.setStyleSheet(
                "color:%s;font-size:24px;font-weight:700;" % _c("text"))
            # ★ 名字 + VIP 徽标分开放：QLabel 的富文本自动识别只在**开头是 `<`**
            #   时才生效，把 `<span>` 拼在名字后面会被当纯文本原样显示
            #   （实测踩坑：面板上真的写出了 `<span style=...>VIP 6</span>`）。
            name_row = QtWidgets.QHBoxLayout()
            name_row.setSpacing(10)
            name_row.addWidget(self.lb_name)
            self.lb_vip = QtWidgets.QLabel("")
            self.lb_vip.setStyleSheet(
                "color:%s;font-size:13px;font-weight:600;"
                "border:1px solid %s;border-radius:9px;padding:2px 9px;"
                % (_c("gold"), _c("gold")))
            self.lb_vip.hide()
            name_row.addWidget(self.lb_vip)
            name_row.addStretch(1)
            cl.addLayout(name_row)

            row = QtWidgets.QHBoxLayout()
            row.setSpacing(26)
            self.lb_box = {}
            for key, cap in (("lev", "等級"), ("power", "戰力"),
                             ("max_power", "最高戰力"), ("srv", "區服"),
                             ("gname", "公會"), ("rid", "角色 ID")):
                box = QtWidgets.QVBoxLayout()
                box.setSpacing(0)
                cap_lb = QtWidgets.QLabel(cap)
                cap_lb.setStyleSheet(
                    "color:%s;font-size:11px;" % _c("text_mute", "#6e7681"))
                val_lb = QtWidgets.QLabel("-")
                val_lb.setStyleSheet(
                    "color:%s;font-size:20px;font-weight:600;"
                    % (_c("gold") if key in ("power", "max_power")
                       else _c("accent")))
                val_lb.setTextInteractionFlags(
                    QtCore.Qt.TextSelectableByMouse)
                box.addWidget(cap_lb)
                box.addWidget(val_lb)
                row.addLayout(box)
                self.lb_box[key] = val_lb
            row.addStretch(1)
            cl.addLayout(row)
            root.addWidget(card)

            # ===== 下：左资源表 / 右图鉴 =====
            split = QtWidgets.QSplitter(QtCore.Qt.Horizontal)
            root.addWidget(split, 1)

            # 左：资源表
            left = QtWidgets.QWidget()
            ll = QtWidgets.QVBoxLayout(left)
            ll.setContentsMargins(0, 0, 0, 0)
            ll.setSpacing(6)
            head = QtWidgets.QHBoxLayout()
            self.lb_asset_title = QtWidgets.QLabel("資源（10302）")
            self.lb_asset_title.setStyleSheet(
                "color:%s;font-size:13px;font-weight:600;" % _c("text"))
            head.addWidget(self.lb_asset_title)
            head.addStretch(1)
            self.btn_refresh = QtWidgets.QPushButton()
            self.btn_refresh.setIcon(self.style().standardIcon(QtWidgets.QStyle.SP_BrowserReload))
            self.btn_refresh.setFixedSize(28, 28)
            self.btn_refresh.setToolTip("刷新角色")
            self.btn_refresh.clicked.connect(self.refresh)
            head.addWidget(self.btn_refresh)
            self.ed_filter = QtWidgets.QLineEdit()
            self.ed_filter.setPlaceholderText("篩選資源（中文名 / key）")
            self.ed_filter.setFixedWidth(220)
            self.ed_filter.textChanged.connect(self._filter_assets)
            head.addWidget(self.ed_filter)
            ll.addLayout(head)

            self.tbl_asset = QtWidgets.QTableWidget(0, 3)
            self.tbl_asset.setHorizontalHeaderLabels(["名稱", "值", "key"])
            self.tbl_asset.verticalHeader().setVisible(False)
            self.tbl_asset.setEditTriggers(
                QtWidgets.QAbstractItemView.NoEditTriggers)
            self.tbl_asset.setSelectionBehavior(
                QtWidgets.QAbstractItemView.SelectRows)
            self.tbl_asset.setAlternatingRowColors(True)
            self.tbl_asset.horizontalHeader().setStretchLastSection(True)
            self.tbl_asset.setColumnWidth(0, 150)
            self.tbl_asset.setColumnWidth(1, 200)
            ll.addWidget(self.tbl_asset, 1)
            self.lb_status = QtWidgets.QLabel("")
            self.lb_status.setStyleSheet(
                "color:%s;font-size:11px;" % _c("text_mute", "#6e7681"))
            ll.addWidget(self.lb_status)
            split.addWidget(left)

            # 右：图鉴 Tab
            self.tabs = QtWidgets.QTabWidget()
            split.addWidget(self.tabs)

            pk = QtWidgets.QWidget()
            pl = QtWidgets.QVBoxLayout(pk)
            pl.setContentsMargins(0, 6, 0, 0)
            pl.setSpacing(6)
            ph = QtWidgets.QHBoxLayout()
            self.ed_dex = QtWidgets.QLineEdit()
            self.ed_dex.setPlaceholderText("搜尋夥伴（名字 / 定位）")
            self.ed_dex.textChanged.connect(self._filter_dex)
            ph.addWidget(self.ed_dex, 1)
            self.cb_camp = QtWidgets.QComboBox()
            self.cb_camp.addItem("全部陣營", None)
            for cid, cname in sorted(CAMP_CN.items()):
                self.cb_camp.addItem(cname, cid)
            self.cb_camp.currentIndexChanged.connect(self._filter_dex)
            ph.addWidget(self.cb_camp)
            self.cb_star = QtWidgets.QComboBox()
            self.cb_star.addItem("全部星級", None)
            for s in (1, 2, 3, 4, 5):
                self.cb_star.addItem("%d 星以上" % s, s)
            self.cb_star.currentIndexChanged.connect(self._filter_dex)
            ph.addWidget(self.cb_star)
            pl.addLayout(ph)

            self.tbl_dex = QtWidgets.QTableView()
            self.model_dex = _PartnerModel([], self)
            self.tbl_dex.setModel(self.model_dex)
            self.tbl_dex.setSelectionBehavior(
                QtWidgets.QAbstractItemView.SelectRows)
            self.tbl_dex.setEditTriggers(
                QtWidgets.QAbstractItemView.NoEditTriggers)
            self.tbl_dex.verticalHeader().setVisible(False)
            self.tbl_dex.setAlternatingRowColors(True)
            self.tbl_dex.horizontalHeader().setStretchLastSection(True)
            self.tbl_dex.setColumnWidth(0, 80)
            self.tbl_dex.setColumnWidth(1, 140)
            self.tbl_dex.setColumnWidth(2, 90)
            self.tbl_dex.setColumnWidth(3, 70)
            pl.addWidget(self.tbl_dex, 1)
            self.lb_dex = QtWidgets.QLabel("")
            self.lb_dex.setStyleSheet(
                "color:%s;font-size:11px;" % _c("text_mute", "#6e7681"))
            pl.addWidget(self.lb_dex)
            self.tabs.addTab(pk, "夥伴圖鑑")

            # 左右比例
            split.setStretchFactor(0, 5)
            split.setStretchFactor(1, 4)

        # ---------------- 刷新 ----------------
        def refresh(self):
            """Refresh off the GUI thread, applying results only after true finish."""
            if self._closing or getattr(self, "_host_closing", False) or self.has_active_work():
                return False
            if self.r is None:
                self.lb_status.setText("未连接")
                return False
            host = self.window()
            serialized = (getattr(host, "_refreshing", False)
                          and getattr(host, "_refresh_panel", None) is self)
            if not self.isEnabled() and not serialized:
                return False
            acquire = getattr(host, "acquire_panel_operation", None)
            if callable(acquire) and not serialized:
                if not acquire(self):
                    return False
                self._query_host = host
            self._refresh_button_enabled = self.btn_refresh.isEnabledTo(self)
            self.btn_refresh.setEnabled(False)
            self._fetch_busy = True
            self.lb_status.setText("查询中…")
            try:
                self._worker = _RoleFetchWorker(self.r, parent=self)
                self._worker.finished.connect(self._on_refresh_finished)
                self._worker.start()
            except Exception as error:
                self._on_refresh_finished("角色查询启动失败：" + type(error).__name__)
                return False
            return True

        def has_active_work(self):
            return self._fetch_busy or (self._worker is not None and self._worker.isRunning())

        def stop(self):
            if self._worker is not None:
                self._worker.requestInterruption()
            return not self.has_active_work()

        def _on_refresh_finished(self, error=None):
            worker = self._worker
            ok = False
            try:
                cancelled = (self._closing or getattr(self, "_host_closing", False)
                             or (worker is not None and worker.isInterruptionRequested()))
                changed = worker is not None and (
                    self.r is not worker.reader or getattr(self.r, "cli", None) is not worker.client
                    or getattr(worker.client, "sock", None) is not worker.socket)
                if cancelled:
                    self.lb_status.setText("已停止角色查询")
                elif changed:
                    self.lb_status.setText("连接已变化，未应用查询结果")
                elif error:
                    self.lb_status.setText(str(error))
                elif worker is not None and isinstance(worker.result, dict):
                    result = worker.result
                    if result.get("cancelled"):
                        self.lb_status.setText(result.get("error") or "已停止角色查询")
                    else:
                        self.info = result
                        if worker.dex is not None:
                            self._dex = worker.dex
                        self._paint_card()
                        self._paint_assets()
                        self._paint_dex()
                        ok = result.get("ok") is True
                        if not ok:
                            self.lb_status.setText(result.get("error") or "角色数据未确认")
                else:
                    self.lb_status.setText("角色查询没有返回结果")
            finally:
                self._worker = None
                self._fetch_busy = False
                self.btn_refresh.setEnabled(self._refresh_button_enabled)
                if self._query_host is not None:
                    self._query_host.release_panel_operation(self)
                    self._query_host = None
                if worker is not None:
                    worker.deleteLater()
            self.refresh_finished.emit(ok)
            if self._closing:
                QtCore.QTimer.singleShot(0, self.close)

        def closeEvent(self, event):
            self._closing = True
            self.stop()
            if self.has_active_work():
                event.ignore()
            else:
                super().closeEvent(event)

        def _paint_card(self):
            """★ 把角色信息写进顶部大字标签。"""
            info = self.info or {}
            # ★ 名字走 QLabel 的自动识别；VIP 用独立徽标
            #   （拼在名字后面会被当纯文本，实测踩坑）
            name = str(info.get("name") or "（未連接）")
            raw = info.get("vip_lev")
            try:
                vip = int(raw or 0)
            except Exception:
                vip = 0
            if info.get("is_vip") or vip:
                self.lb_name.setText(name)
                self.lb_vip.setText("VIP %d" % vip if vip else "VIP")
                self.lb_vip.show()
            else:
                self.lb_name.setText(name)
                self.lb_vip.hide()
            self.lb_box["lev"].setText(str(info.get("lev", "-")))
            self.lb_box["power"].setText(
                self._num(info.get("power")))
            self.lb_box["max_power"].setText(
                self._num(info.get("max_power")))
            self.lb_box["srv"].setText(str(info.get("srv_id", "-")))
            self.lb_box["gname"].setText(str(info.get("gname") or "-"))
            self.lb_box["rid"].setText(str(info.get("rid", "-")))

        @staticmethod
        def _num(v):
            """★ 数字美化（万位分隔），非数字原样转字符串。

            Args:
                v: 任意值。

            Returns:
                str —— 美化后的字符串；None 变 "-"。
            """
            if v is None:
                return "-"
            try:
                return "{:,}".format(int(v))
            except Exception:
                return str(v)

        def _paint_assets(self):
            """★ 把 10302 的 42 个字段灌进资源表（中文名映射）。"""
            rows = asset_rows((self.info or {}).get("assets"))
            self.tbl_asset.setRowCount(len(rows))
            for i, (cn, key, val) in enumerate(rows):
                it0 = QtWidgets.QTableWidgetItem(cn)
                it1 = QtWidgets.QTableWidgetItem(self._num(val))
                it2 = QtWidgets.QTableWidgetItem(key)
                it1.setTextAlignment(
                    int(QtCore.Qt.AlignRight | QtCore.Qt.AlignVCenter))
                it0.setToolTip("%s  (%s)" % (cn, key))
                self.tbl_asset.setItem(i, 0, it0)
                self.tbl_asset.setItem(i, 1, it1)
                self.tbl_asset.setItem(i, 2, it2)
            miss = (self.info or {}).get("missing") or []
            self.lb_asset_title.setText(
                "資源（10302，%d 字段）" % len(rows))
            if miss:
                self.lb_status.setText(
                    "⚠ 無回包：%s" % ", ".join(str(x) for x in miss))
            elif not (self.info or {}).get("ok"):
                self.lb_status.setText("（未連接：只顯示圖鑑）")
            else:
                self.lb_status.setText("只讀 · %s" % (
                    QtCore.QDateTime.currentDateTime()
                    .toString("yyyy-MM-dd HH:mm:ss")))

        def _paint_dex(self):
            """★ 把图鉴灌进右侧表格。"""
            self._filter_dex()

        def _filter_dex(self):
            """★ 图鉴过滤（关键词 + 阵营 + 星级）后重灌模型。"""
            if not hasattr(self, "model_dex"):
                return                      # _build 还没跑完（信号早触发）
            kw = self.ed_dex.text().strip() if hasattr(self, "ed_dex") else ""
            camp = self.cb_camp.currentData() if hasattr(self, "cb_camp") \
                else None
            star = self.cb_star.currentData() if hasattr(self, "cb_star") \
                else None
            rows = search_partners(kw, camp, star)
            self.model_dex.set_rows(rows)
            total = len(self._dex)
            self.tabs.setTabText(
                0, "夥伴圖鑑（%d/%d）" % (len(rows), total))
            self.lb_dex.setText(
                "共 %d 條 · 顯示 %d 條 · 來源 %s"
                % (total, len(rows), PARTNER_LUA))

        def _filter_assets(self):
            """★ 资源表过滤（中文名或 key 子串匹配，只隐藏不删数据）。"""
            kw = self.ed_filter.text().strip().lower()
            for i in range(self.tbl_asset.rowCount()):
                if not kw:
                    self.tbl_asset.setRowHidden(i, False)
                    continue
                cell = (self.tbl_asset.item(i, 0).text() + " "
                        + self.tbl_asset.item(i, 2).text()).lower()
                self.tbl_asset.setRowHidden(i, kw not in cell)


# ======================================================================
# 五、独立运行
# ======================================================================
def _text_mode(r=None, account=None, srv_id="ns_471"):
    """★ 命令行模式：不带 GUI，把角色信息 + 图鉴统计打到 stdout。

    Args:
        r: R 兼容对象（可为 None，只打图鉴）。
        account: 账号（仅用于标题）。
        srv_id: 区服 id。

    Returns:
        int —— 0 成功，1 失败。
    """
    dex = load_partner_pokedex(force=True)
    print("=" * 62)
    print("图鉴：来源 %s" % PARTNER_LUA)
    print("图鉴：解析出 %d 个伙伴" % len(dex))
    if dex:
        print("图鉴：首尾 %s(%s) … %s(%s)" % (
            dex[0]["name"], dex[0]["bid"], dex[-1]["name"], dex[-1]["bid"]))
        camp_cnt = {}
        for row in dex:
            camp_cnt[row["camp"]] = camp_cnt.get(row["camp"], 0) + 1
        print("图鉴：阵营分布 " + " ".join(
            "%s=%d" % (CAMP_CN.get(c, c), n)
            for c, n in sorted(camp_cnt.items())))
    print("=" * 62)
    if r is None:
        print("（未连接：只显示图鉴。传 --no-gui 账号 密码 可拉真角色）")
        return 0 if dex else 1
    info = fetch_role_info(r)
    print(role_summary(info))
    return 0 if info.get("ok") else 1


def main(argv=None):
    """★ 入口：解析参数 → （可选）登录 → 开面板 / 打文本。

    参数：
        argv[1] 账号   argv[2] 密码   argv[3] 区服（默认 ns_471）
        `--no-gui`  只打文本，不开窗口
        `--dex`     只查图鉴（不登录）

    Returns:
        int —— 进程退出码。
    """
    argv = list(sys.argv[1:] if argv is None else argv)
    no_gui = "--no-gui" in argv
    dex_only = "--dex" in argv
    argv = [a for a in argv if not a.startswith("--")]
    acct = argv[0] if len(argv) > 0 else None
    pwd = argv[1] if len(argv) > 1 else None
    srv = argv[2] if len(argv) > 2 else "ns_471"

    if dex_only or not (acct and pwd):
        return _text_mode(None)

    # ---- 登录（复用 offline_login3，不改它） ----
    print("[登录] %s / 区服 %s" % (acct, srv))
    try:
        from offline_login3 import OfflineLogin
        import task_feature as TF
    except Exception as e:
        print("[!] 缺少依赖模块：%s" % e)
        return _text_mode(None)

    ol = OfflineLogin(acct, pwd)
    roles = ol.fetch_roles(srv) or []
    if not roles:
        print("[!] 拿不到角色：%s" % (ol.last_error or "未知"))
        return 1
    role = roles[0]
    print("[登录] 角色 %s rid=%s" % (role.get("name"), role.get("rid")))
    bot = ol.connect(role, srv)
    if not bot:
        print("[!] 进服失败")
        return 1
    r = TF.make_r(bot, print)

    if no_gui:
        try:
            return _text_mode(r, acct, srv)
        finally:
            try:
                bot.close()
            except Exception:
                pass

    if not _HAS_QT:
        print("[!] 没装 PyQt5，退回文本模式")
        return _text_mode(r, acct, srv)

    app = QtWidgets.QApplication.instance() or QtWidgets.QApplication(sys.argv)
    try:
        import theme as TH
        TH.apply(app)
    except Exception:
        pass
    panel = RolePanel(r=r)
    panel.show()
    code = app.exec_()
    try:
        bot.close()
    except Exception:
        pass
    return code


if __name__ == "__main__":
    sys.exit(main())
