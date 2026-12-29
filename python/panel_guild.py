#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""panel_guild"""
import json
import os
import sys
import time

# ★ 与仓内其它模块一致的路径处理（EXE 冻结环境也能用）
try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
_SRC_DIR = os.path.dirname(os.path.abspath(__file__))
for _p in (HERE, _SRC_DIR):
    if _p and _p not in sys.path:
        if not getattr(sys, "frozen", False):
            sys.path.insert(0, _p)

try:                                    # ★ EXE windowed 下 stdout 可能是 None
    sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)
except Exception:
    pass

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402


# ======================================================================
# ① 命令号
# ======================================================================
CMD_GUILD_BASE = 13518      # ★ 本公会基础信息（send=[]）
CMD_GUILD_MEMBERS = 13519   # ★ 本公会成员列表（send=[]）
CMD_GUILD_DONATE = 13523    # ★ 我的捐献信息（send=[]）
CMD_BOSS_INFO = 21300       # ★ 公会副本 Boss 基础信息（send=[]）
CMD_BOSS_CHEST = 21303      # ★ 公会宝箱情况（send=[]，真服无回包）
CMD_GUILD_RANK = 21318      # ★ 公会排行榜（send=[]）
CMD_PERSON_RANK = 21319     # ★ 个人排行榜（{boss_id, start_num, end_num}）
CMD_BOSS_DOUBLE = 21322     # 联盟副本双倍时间（预留，本面板未用）

#: `fetch_all()` 支持的分段名（「只刷某一页」用）
SEGMENTS = ("base", "boss", "members", "rank", "chest")

#: 段名 -> 中文（状态栏「⏳ 查询…」用）
SEGMENT_CN = {"base": "公会信息", "boss": "公会Boss", "members": "成员列表",
              "rank": "排行榜", "chest": "宝箱状态"}

#: `21319` 一次取多少名（实测 1..20 有效，服务端只回有数据的几条）
PERSON_RANK_START = 1
PERSON_RANK_END = 20

#: 命令号 -> 中文短名（状态栏 / 日志用）
CMD_CN = {
    CMD_GUILD_BASE: "13518 公会基础",
    CMD_GUILD_MEMBERS: "13519 成员列表",
    CMD_GUILD_DONATE: "13523 捐献信息",
    CMD_BOSS_INFO: "21300 Boss 信息",
    CMD_BOSS_CHEST: "21303 宝箱情况",
    CMD_GUILD_RANK: "21318 公会排行",
    CMD_PERSON_RANK: "21319 个人排行",
}


# ======================================================================
# ② 表格列名（任务书要求 + 协议实际字段）
# ======================================================================
#: Tab1 公会信息 —— 键值对（字段名, 中文标题）
COL_BASE_FORM = (
    ("gid", "公会 id"),
    ("gsrv_id", "公会区服"),
    ("name", "公会名字"),
    ("lev", "公会等级"),
    ("members_num", "成员数"),
    ("members_max", "成员上限"),
    ("leader_name", "会长"),
    ("leader_uid", "会长 rid"),
    ("rank_idx", "全服排名"),
    ("sign", "公会宣言"),
    ("exp", "公会经验"),
    ("day_exp", "今日获得经验"),
    ("vitality", "公会活力"),
    ("recruit_num", "招募人数"),
    ("apply_type", "申请方式"),
    ("apply_lev", "申请等级限制"),
    ("apply_power", "申请战力限制"),
    ("my_donate", "我的贡献（10302.guild）"),
    ("donate_exp", "我的捐献经验"),
    ("day_send_num", "今日送出宝箱"),
    ("day_recv_num", "今日收到宝箱"),
)

#: Tab2 Boss 血量表
COL_BOSS = ["Boss", "Boss id", "血量", "我的伤害", "剩余次数"]

#: Tab2 公会排行榜
COL_GUILD_RANK = ["名次", "公会", "会长", "最高层", "今日伤害"]

#: Tab2 个人排行榜
COL_PERSON_RANK = ["名次", "玩家", "等级", "战力", "总伤害", "供奉", "区服"]

#: Tab3 成员列表（★「职位」= 13519.post，协议无 career 字段）
COL_MEMBERS = ["名字", "等级", "职位", "贡献", "今日贡献", "战力",
               "在线", "最后登录", "活跃等级", "区服", "rid"]

#: Tab4 宝箱表
COL_CHEST = ["来源", "宝箱 id", "名称", "数量"]

#: 公会职位 `post` -> 中文（实测取值 1/2/3，`post=1` 与 `13518.leader_name` 同一人）
POST_CN = {0: "—", 1: "會長", 2: "副會長", 3: "成員", 4: "精英",
           5: "見習", 6: "榮譽成員"}

#: 性别
SEX_CN = {0: "未知", 1: "男", 2: "女"}

#: 申请方式 `apply_type`
APPLY_CN = {0: "自由加入", 1: "需要审核", 2: "禁止加入"}

#: 不可用提示（任务书要求话术）
MSG_NA = "该数据不可用"


# ======================================================================
# ③ 小工具
# ======================================================================
def _g(d, *keys, **kw):
    """从字典里取**第一个存在且不为 None** 的键（多字段名兜底）。

    Args:
        d: 目标字典（非 dict 直接返回 `default`）。
        *keys: 候选字段名，按顺序取第一个有值的。
        **kw: `default` —— 全都没有时返回什么（默认 None）。

    Returns:
        取到的值，或 `default`。
    """
    default = kw.get("default")
    if not isinstance(d, dict):
        return default
    for k in keys:
        if k in d and d[k] is not None:
            return d[k]
    return default


def _i(v, default=0):
    """把任意值转成 int（失败给 `default`，**绝不抛异常**）。

    ★ `21319.rank_list[].all_dps` 协议类型是 **string**（实测 "140094820"），
      所以这里必须能吃字符串。
    """
    try:
        if v is None or v == "":
            return default
        if isinstance(v, bool):
            return int(v)
        return int(float(v)) if isinstance(v, str) and "." in v else int(v)
    except (TypeError, ValueError):
        return default


def _s(v, default=""):
    """把任意值转成 str（None → `default`）。"""
    if v is None:
        return default
    try:
        return str(v)
    except Exception:                       # noqa: BLE001
        return default


def _has(d):
    """判断回包是否「有内容」（None / 空 dict / 空 list 都算没内容）。"""
    return isinstance(d, (dict, list)) and len(d) > 0


def _fmt_num(v):
    """数字显示：`1234567` → `1,234,567`；空值 → `—`。"""
    n = _i(v, None)
    if n is None:
        return "—"
    return "{:,}".format(n)


def _fmt_big(v):
    """大数字显示：`849267206` → `8.49 亿`；万以下走千分位。

    ★ Boss 血量动辄几位数，卡片上直接摆 849,267,206 太挤 ⇒ 折成中文单位。
    """
    n = _i(v, None)
    if n is None:
        return "—"
    a = abs(n)
    if a >= 100000000:
        return "{:.2f} 亿".format(n / 100000000.0)
    if a >= 10000:
        return "{:.2f} 万".format(n / 10000.0)
    return "{:,}".format(n)


def _cell_num(v):
    """表格单元里的数字：0 / 缺值显示成 `—`（别让人误读成「0 级 0 号」）。"""
    n = _i(v, None)
    if not n:
        return "—"
    return "{:,}".format(n)


def _fmt_time(ts, fmt="%Y-%m-%d %H:%M"):
    """unix 时间戳 → 可读时间；0 / None / 非法值 → `—`。"""
    n = _i(ts, None)
    if not n:
        return "—"
    try:
        return time.strftime(fmt, time.localtime(n))
    except (ValueError, OSError, OverflowError):
        return "—"


def _rel_time(ts):
    """unix 时间戳 → 「3 分钟前 / 2 天前」这种相对说法（悬停提示用）。"""
    n = _i(ts, None)
    if not n:
        return ""
    dt = time.time() - n
    if dt < 0:
        return "未来时间"
    if dt < 60:
        return "刚刚"
    if dt < 3600:
        return "%d 分钟前" % int(dt // 60)
    if dt < 86400:
        return "%d 小时前" % int(dt // 3600)
    return "%d 天前" % int(dt // 86400)


def _item_name(bid, default=""):
    """道具 / 宝箱 id → 中文名（走 `game_data.GD.item_name`）。

    ★ `GD.item_name()` 查不到时会返回 `道具<bid>` 这种占位串，
      这里识别出占位串后改用自己的 `default`（避免把占位当真名显示）。

    Args:
        bid: 道具 id（任何能转 int 的值）。
        default: 查不到时返回什么（默认 `道具<id>`）。

    Returns:
        中文名或占位串。
    """
    b = _i(bid, None)
    if b is None:
        return default
    nm = ""
    try:
        import game_data as GD
        nm = _s(GD.item_name(b), "")
    except Exception:                       # noqa: BLE001
        nm = ""
    if not nm or nm == "道具%d" % b:
        return default or ("道具%d" % b)
    return nm


def _boss_name(boss_id):
    """Boss id → 显示名。

    ★ 客户端配置里没有 Boss 名表（`src_lua/config` 只有 16 个文件，
      全量配置在热更新包里）⇒ `6901` 查道具表是空的，
      这时用 `Boss 6901`，**不编造名字**。
    """
    b = _i(boss_id, None)
    if b is None:
        return "—"
    nm = ""
    try:
        import game_data as GD
        nm = _s(GD.item_name(b), "")
    except Exception:                       # noqa: BLE001
        nm = ""
    if nm and nm != "道具%d" % b:
        return nm
    return "Boss %d" % b


def _send(r, cmd, vals=None, secs=10, log=None):
    """发一条**只读**命令并收目标回包；任何异常都吞成 `None`。

    Args:
        r: `task_feature.make_r(bot, log)` 造的收发对象（可为 None）。
        cmd: 命令号。
        vals: 请求体（查询命令基本都是 `{}`）。
        secs: 等回包秒数。
        log: 可选日志函数（失败原因会回显）。

    Returns:
        dict 回包，或 None（超时 / 断线 / 编码失败 / 非 dict）。
    """
    if r is None:
        return None
    try:
        d = r.send(cmd, vals or {}, secs=secs)
    except Exception as e:                  # noqa: BLE001
        if log:
            log("[公会] %s 失败 %s: %s" % (cmd, type(e).__name__, e))
        return None
    if d is None and log:
        log("[公会] %s 无回包" % cmd)
    return d if isinstance(d, dict) else None


# ======================================================================
# ④ 协议层（五个对外函数）
# ======================================================================
def fetch_guild_base(r, with_donate=True, log=None):
    """13518 公会基础信息（+ 13523 捐献 + 10302 个人贡献）→ dict。

    Args:
        r: `task_feature.make_r(bot, log)` 造的收发对象。
        with_donate: 是否顺带查 13523（默认 True）。
        log: 可选日志函数。

    Returns:
        dict:
            `ok`            13518 是否拿到回包
            `gid/gsrv_id`   公会 id / 公会区服
            `name/lev`      公会名字 / 等级
            `members_num/members_max`  当前成员数 / 上限
            `leader_name/leader_rid/leader_srv`  会长名字 / rid / 区服
            `sign`          公会宣言
            `exp/day_exp`   公会经验 / 今日经验
            `vitality`      公会活力
            `rank_idx`      全服排名（可能为 None）
            `apply_type/apply_lev/apply_power`  招募条件
            `donate_exp/day_send_num/day_recv_num`  13523 的捐献数据
            `donate_list`   13523 的 `[{type, num, name}]`
            `my_donate`     10302 的 `guild` 字段（个人公会贡献），取不到为 None
            `raw` / `donate_raw`  原始回包（排查用）
            `error`         失败原因（`ok=False` 时）

    ★ 13518 没回包（不在公会 / 未进服）时 `ok=False`，
      面板显示「该数据不可用」，**不抛异常**。
    """
    out = {
        "ok": False, "error": "",
        "gid": None, "gsrv_id": "", "name": "", "lev": 0,
        "members_num": 0, "members_max": 0,
        "leader_name": "", "leader_rid": None, "leader_srv": "",
        "sign": "", "exp": 0, "day_exp": 0, "vitality": 0,
        "rank_idx": None, "recruit_num": 0,
        "apply_type": 0, "apply_lev": 0, "apply_power": 0,
        "donate_exp": 0, "day_send_num": 0, "day_recv_num": 0,
        "donate_list": [], "my_donate": None,
        "raw": {}, "donate_raw": {},
    }
    d = _send(r, CMD_GUILD_BASE, {}, secs=10, log=log)
    if not _has(d):
        out["error"] = "13518 无回包（不在公会 / 未进服 / 断线）"
        return out

    out["ok"] = True
    out["raw"] = d
    out["gid"] = _i(_g(d, "gid"), None)
    out["gsrv_id"] = _s(_g(d, "gsrv_id", "srv_id"))
    out["name"] = _s(_g(d, "name", "gname"))
    out["lev"] = _i(_g(d, "lev", "guild_lev"))
    out["members_num"] = _i(_g(d, "members_num"))
    out["members_max"] = _i(_g(d, "members_max"))
    out["leader_name"] = _s(_g(d, "leader_name"))
    out["leader_rid"] = _i(_g(d, "rid"), None)
    out["leader_srv"] = _s(_g(d, "srv_id"))
    out["sign"] = _s(_g(d, "sign", "signature"))
    out["exp"] = _i(_g(d, "exp"))
    out["day_exp"] = _i(_g(d, "day_exp"))
    out["vitality"] = _i(_g(d, "vitality"))
    out["rank_idx"] = _i(_g(d, "rank_idx"), None)
    out["recruit_num"] = _i(_g(d, "recruit_num"))
    out["apply_type"] = _i(_g(d, "apply_type"))
    out["apply_lev"] = _i(_g(d, "apply_lev"))
    out["apply_power"] = _i(_g(d, "apply_power"))

    # ---- 13523 我的捐献信息（可选，没回包不影响 ok）----
    if with_donate:
        p = _send(r, CMD_GUILD_DONATE, {}, secs=8, log=log)
        if _has(p):
            out["donate_raw"] = p
            out["donate_exp"] = _i(p.get("donate_exp"))
            out["day_send_num"] = _i(p.get("day_send_num"))
            out["day_recv_num"] = _i(p.get("day_recv_num"))
            lst = []
            for x in (p.get("donate_list") or []):
                if not isinstance(x, dict):
                    continue
                t = _i(x.get("type"))
                lst.append({"type": t, "num": _i(x.get("num")),
                            "name": _item_name(t)})
            out["donate_list"] = lst

    # ---- 10302 个人公会贡献（frame 缓存，基本不额外耗时）----
    try:
        import game_data as GD
        a = GD.assets(r) or {}
        out["my_donate"] = _i(_g(a, "guild"), None)
    except Exception:                       # noqa: BLE001
        out["my_donate"] = None

    return out


def fetch_guild_boss(r, log=None):
    """21300 公会 Boss 基础信息 → dict（Boss 血量 / 挑战次数 / 我的伤害）。

    Args:
        r: 收发对象。
        log: 可选日志函数。

    Returns:
        dict:
            `ok`           21300 是否拿到回包
            `fid/max_id`   当前层 id / 已通关最高层
            `count`        今天还能打几次（实测 2）
            `buy_count`    已买次数
            `bosses`       `[{boss_id, name, hp, dps}]`
                           （`info` 的血量 + `combat_info` 的我的伤害按 boss_id 合并）
            `total_hp`     所有 Boss 血量合计
            `buff_lev/buff_end_time`  buff 等级 / 到期时间戳
            `ref_time`     刷新剩余秒数（实测 601479）
            `worship`      供奉值
            `coldtime`     冷却剩余秒数
            `raw`          原始回包
            `error`        失败原因

    ★ `info` 与 `combat_info` 都按 `boss_id` 索引；`combat_info` 里
      没有的 Boss，`dps` 记 0（实测 `{"boss_id":6901,"dps":0}` 就是没打）。
    """
    out = {
        "ok": False, "error": "",
        "fid": None, "max_id": 0, "count": 0, "buy_count": 0,
        "bosses": [], "total_hp": 0,
        "buff_lev": 0, "buff_end_time": 0, "ref_time": 0,
        "worship": 0, "coldtime": 0, "raw": {},
    }
    d = _send(r, CMD_BOSS_INFO, {}, secs=12, log=log)
    if not _has(d):
        out["error"] = "21300 无回包（公会副本未开放 / 断线）"
        return out

    out["ok"] = True
    out["raw"] = d
    out["fid"] = _i(_g(d, "fid"), None)
    out["max_id"] = _i(_g(d, "max_id"))
    out["count"] = _i(_g(d, "count"))
    out["buy_count"] = _i(_g(d, "buy_count"))
    out["buff_lev"] = _i(_g(d, "buff_lev"))
    out["buff_end_time"] = _i(_g(d, "buff_end_time"))
    out["ref_time"] = _i(_g(d, "ref_time"))
    out["worship"] = _i(_g(d, "worship"))
    out["coldtime"] = _i(_g(d, "coldtime"))

    dps_map = {}
    for x in (d.get("combat_info") or []):
        if isinstance(x, dict):
            dps_map[_i(x.get("boss_id"))] = _i(x.get("dps"))

    bosses = []
    for x in (d.get("info") or []):
        if not isinstance(x, dict):
            continue
        bid = _i(x.get("boss_id"))
        hp = _i(x.get("hp"))
        bosses.append({
            "boss_id": bid,
            "name": _boss_name(bid),
            "hp": hp,
            "dps": dps_map.get(bid, 0),
        })
    bosses.sort(key=lambda z: z["boss_id"])
    out["bosses"] = bosses
    out["total_hp"] = sum(z["hp"] for z in bosses)
    return out


def fetch_guild_members(r, log=None):
    """13519 公会成员列表 → `[{...}]`（已规整 + 已排序）。

    Args:
        r: 收发对象。
        log: 可选日志函数。

    Returns:
        list: 每个成员一个 dict：
            `rid/srv_id/name/lev`      基础
            `post/post_name`           职位 id / 中文（★ 协议无 career 职业字段）
            `online/online_name`       在线 0/1 + 中文
            `power`                    战力
            `donate/day_donate`        累计贡献 / 今日贡献
            `join_time/login_time`     入会时间 / 最后登录（unix 秒）
            `login_time_text`          最后登录的可读时间
            `vip_lev/active_lev`       VIP / 活跃等级
            `sex/sex_name`             性别
            `face/avatar_bid`          头像 / 头像框
        没回包返回 `[]`（面板显示「该数据不可用」）。

    ★ 排序：先按职位（會長在前），同职位按累计贡献从高到低。
    """
    d = _send(r, CMD_GUILD_MEMBERS, {}, secs=12, log=log)
    if not _has(d):
        return []
    raw = d.get("members")
    if not isinstance(raw, list):
        raw = []

    out = []
    for x in raw:
        if not isinstance(x, dict):
            continue
        post = _i(x.get("post"))
        online = _i(x.get("online"))
        login_ts = _i(x.get("login_time"))
        sex = _i(x.get("sex"))
        out.append({
            "rid": _i(x.get("rid")),
            "srv_id": _s(x.get("srv_id")),
            "name": _s(x.get("name")),
            "lev": _i(x.get("lev")),
            "post": post,
            "post_name": POST_CN.get(post, "职位%d" % post),
            "online": online,
            "online_name": "在线" if online else "离线",
            "power": _i(x.get("power")),
            "donate": _i(x.get("donate")),
            "day_donate": _i(x.get("day_donate")),
            "join_time": _i(x.get("join_time")),
            "login_time": login_ts,
            "login_time_text": _fmt_time(login_ts, "%Y-%m-%d %H:%M"),
            "vip_lev": _i(x.get("vip_lev")),
            "active_lev": _i(x.get("active_lev")),
            "sex": sex,
            "sex_name": SEX_CN.get(sex, _s(x.get("sex"))),
            "face": _i(x.get("face")),
            "avatar_bid": _i(x.get("avatar_bid")),
            "day_dun_time": _i(x.get("day_dun_time")),
            "day_war_time": _i(x.get("day_war_time")),
            "raw": x,
        })
    out.sort(key=lambda z: (z["post"] or 99, -z["donate"]))
    return out


def fetch_guild_rank(r, boss_id=None, boss=None, log=None):
    """21318 公会排行榜 + 21319 个人排行榜 → dict。

    Args:
        r: 收发对象。
        boss_id: 个人榜需要的 Boss id；不给就自己解（见 `boss`）。
        boss: 已经查过的 `fetch_guild_boss()` 结果（省一次 21300）。
        log: 可选日志函数。

    Returns:
        dict:
            `ok_guild/ok_person`   两个榜各自有没有回包
            `my_rank/my_max_id/my_dps`  公会榜里我的名次 / 最高层 / 今日伤害
            `guilds`               `[{rank, name, leader, max_id, day_dps}]`
            `boss_id`              个人榜用的 Boss id
            `person_rank/person_dps/person_worship/person_day_worship`
            `persons`              `[{rank, name, lev, power, dps, worship,
                                      family_name, rid, srv_id}]`
            `raw` / `raw_person`   原始回包
            `error`                失败原因

    ★ `21319` 的 `all_dps` 是**字符串**（实测 "140094820"）⇒ 统一转 int，
      排序/求和才不会串成字符串比较。
    """
    out = {
        "ok_guild": False, "ok_person": False, "error": "",
        "my_rank": None, "my_max_id": 0, "my_dps": 0,
        "my_name": "", "top_guild": "", "top_name": "", "top_max_id": 0,
        "guilds": [],
        "boss_id": None,
        "person_rank": None, "person_dps": 0,
        "person_worship": 0, "person_day_worship": 0, "persons": [],
        "raw": {}, "raw_person": {},
    }

    # ---------------- ① 21318 公会排行榜 ----------------
    d = _send(r, CMD_GUILD_RANK, {}, secs=12, log=log)
    if _has(d):
        out["ok_guild"] = True
        out["raw"] = d
        out["my_rank"] = _i(_g(d, "my_rank"), None)
        out["my_max_id"] = _i(_g(d, "my_max_id"))
        out["my_dps"] = _i(_g(d, "my_dps"))
        out["my_name"] = _s(_g(d, "my_name"))
        out["top_guild"] = _s(_g(d, "r_name"))
        out["top_name"] = _s(_g(d, "my_name"))
        out["top_max_id"] = _i(_g(d, "max_id"))
        gs = []
        for x in (d.get("rank_guild") or []):
            if not isinstance(x, dict):
                continue
            gs.append({
                "rank": _i(_g(x, "rank"), None),
                "name": _s(_g(x, "name")),
                "leader": _s(_g(x, "r_name")),
                "max_id": _i(_g(x, "max_id")),
                "day_dps": _i(_g(x, "day_dps")),
            })
        gs.sort(key=lambda z: (_i(z["rank"], 9999)))
        out["guilds"] = gs
    else:
        out["error"] = "21318 无回包"

    # ---------------- ② 定 boss_id ----------------
    bid = _i(boss_id, None)
    if bid is None:
        b = boss if isinstance(boss, dict) else None
        if b is None:
            b = fetch_guild_boss(r, log=log)     # 自己解一次
        bl = b.get("bosses") or []
        if bl:
            bid = _i(bl[0].get("boss_id"), None) or _i(bl[-1].get("boss_id"),
                                                       None)
        if bid is None:
            fid = _i(b.get("fid"), None)
            if fid:
                bid = fid * 100 + 1              # 实测 fid=69 -> 6901
    out["boss_id"] = bid

    # ---------------- ③ 21319 个人排行榜 ----------------
    if not bid:
        if not out["error"]:
            out["error"] = "21319 缺 boss_id（21300 没回包，解不出来）"
        return out
    p = _send(r, CMD_PERSON_RANK,
              {"boss_id": bid,
               "start_num": PERSON_RANK_START,
               "end_num": PERSON_RANK_END}, secs=12, log=log)
    if not _has(p):
        if not out["error"]:
            out["error"] = "21319 无回包（boss_id=%d）" % bid
        return out

    out["ok_person"] = True
    out["raw_person"] = p
    out["person_rank"] = _i(_g(p, "rank"), None)
    out["person_dps"] = _i(_g(p, "mydps", "my_dps"))
    out["person_worship"] = _i(_g(p, "worship"))
    out["person_day_worship"] = _i(_g(p, "day_worship"))
    ps = []
    for x in (p.get("rank_list") or []):
        if not isinstance(x, dict):
            continue
        ps.append({
            "rank": _i(_g(x, "rank"), None),
            "name": _s(_g(x, "name")),
            "lev": _i(_g(x, "lev")),
            "power": _i(_g(x, "power")),
            # ★ all_dps 是字符串（实测 "140094820"）⇒ 必须 _i 转
            "dps": _i(_g(x, "all_dps", "dps")),
            "worship": _i(_g(x, "worship")),
            "family_name": _s(_g(x, "family_name")),
            "rid": _i(_g(x, "r_rid", "rid")),
            "srv_id": _s(_g(x, "r_srvid", "srv_id")),
        })
    ps.sort(key=lambda z: (_i(z["rank"], 9999)))
    out["persons"] = ps
    return out


def fetch_guild_chest(r, donate=None, log=None):
    """21303 公会宝箱情况（+ 13523 的宝箱/捐献）→ dict。

    Args:
        r: 收发对象。
        donate: 已经查过的 13523 原始回包（省一次发包）；不给就自己查。
        log: 可选日志函数。

    Returns:
        dict:
            `ok_chest`     21303 是否拿到回包（真服**长期无回包**）
            `boxes`        `[{fid, name, num}]`  来自 21303 的 `box_list`
            `box_ids`      `[box_id]`            来自 13523 的 `boxes`
            `donate_list`  `[{type, num, name}]` 来自 13523
            `donate_exp/day_send_num/day_recv_num`
            `raw` / `raw_donate`  原始回包
            `error`        失败原因

    ★ `21303` 在客户端是**注释掉的调用**（`systems_table.md`：
      「★客户端调用已注释×1」），真服发出去**没有回包**。
      所以这里把「没回包」当正常情况处理：`ok_chest=False`，
      面板显示「该数据不可用」，并且仍然展示 13523 那部分数据。
    """
    out = {
        "ok_chest": False, "error": "",
        "boxes": [], "box_ids": [], "donate_list": [],
        "donate_exp": 0, "day_send_num": 0, "day_recv_num": 0,
        "raw": {}, "raw_donate": {},
    }

    d = _send(r, CMD_BOSS_CHEST, {}, secs=5, log=log)
    if _has(d):
        out["ok_chest"] = True
        out["raw"] = d
        bl = []
        for x in (d.get("box_list") or []):
            if not isinstance(x, dict):
                continue
            fid = _i(x.get("fid"))
            bl.append({"fid": fid, "num": _i(x.get("num")),
                       "name": _item_name(fid)})
        bl.sort(key=lambda z: z["fid"])
        out["boxes"] = bl
    else:
        out["error"] = "21303 无回包（客户端调用已注释，服务端不响应）"

    p = donate if isinstance(donate, dict) else \
        _send(r, CMD_GUILD_DONATE, {}, secs=8, log=log)
    if _has(p):
        out["raw_donate"] = p
        out["donate_exp"] = _i(p.get("donate_exp"))
        out["day_send_num"] = _i(p.get("day_send_num"))
        out["day_recv_num"] = _i(p.get("day_recv_num"))
        ids = []
        for x in (p.get("boxes") or []):
            if isinstance(x, dict):
                ids.append(_i(_g(x, "box_id", "fid")))
            elif isinstance(x, int):
                ids.append(x)
        out["box_ids"] = ids
        lst = []
        for x in (p.get("donate_list") or []):
            if not isinstance(x, dict):
                continue
            t = _i(x.get("type"))
            lst.append({"type": t, "num": _i(x.get("num")),
                        "name": _item_name(t)})
        out["donate_list"] = lst
    return out


def fetch_all(r, log=None, only=None):
    """★ 一次把四页数据全拉齐（面板刷新走这条）。

    Args:
        r: 收发对象。
        log: 可选日志函数。
        only: `None` = 全刷；否则是段名列表（`base` / `boss` / `members` /
              `rank` / `chest`），只拉这几段，其余段返回空
              （面板侧会拿旧数据合并，不会清空界面）。

    Returns:
        dict: `{base, boss, members, rank, chest, stats, only, secs}`

           · `stats` 是每个命令的「有没有拿到数据」台账，
             状态栏直接拿它拼「✅ 有回包 / ⚠️ 无回包」。
           · 每一步都单独 try/except ⇒ 没进公会 / 断线也只会让对应页空着。

    ★ 发包顺序刻意安排：先拿 21300（Boss），21319 才能直接复用它的
      `boss_id`，不用再发一次 21300。
    """
    t0 = time.time()
    data = {"base": {}, "boss": {}, "members": [], "rank": {}, "chest": {},
            "stats": {}, "secs": 0.0}
    if r is None:
        data["error"] = "没有收发对象（未进服）"
        return data

    want = set(only) if only else set(SEGMENTS)

    try:
        if "base" in want:
            data["base"] = fetch_guild_base(r, log=log)
        else:
            data["base"] = {}
    except Exception as e:                  # noqa: BLE001
        data["base"] = {"ok": False, "error": "%s: %s"
                        % (type(e).__name__, e)}
    try:
        if "boss" in want:
            data["boss"] = fetch_guild_boss(r, log=log)
        else:
            data["boss"] = {}
    except Exception as e:                  # noqa: BLE001
        data["boss"] = {"ok": False, "error": "%s: %s"
                        % (type(e).__name__, e)}
    try:
        if "members" in want:
            data["members"] = fetch_guild_members(r, log=log)
        else:
            data["members"] = []
    except Exception as e:                  # noqa: BLE001
        data["members"] = []
        if log:
            log("[公会] 13519 解析失败 %s: %s" % (type(e).__name__, e))
    try:
        if "rank" in want:
            data["rank"] = fetch_guild_rank(r, boss=data["boss"], log=log)
        else:
            data["rank"] = {}
    except Exception as e:                  # noqa: BLE001
        data["rank"] = {"ok_guild": False, "ok_person": False,
                        "error": "%s: %s" % (type(e).__name__, e)}
    try:
        if "chest" in want:
            data["chest"] = fetch_guild_chest(
                r, donate=(data["base"] or {}).get("donate_raw"), log=log)
        else:
            data["chest"] = {}
    except Exception as e:                  # noqa: BLE001
        data["chest"] = {"ok_chest": False, "error": "%s: %s"
                         % (type(e).__name__, e)}

    b = data["base"] or {}
    bo = data["boss"] or {}
    rk = data["rank"] or {}
    ch = data["chest"] or {}
    # ★ 只统计「这次真发了」的命令（只刷某段时别把没发的算成「无回包」）
    stats = {}
    if "base" in want:
        stats[CMD_GUILD_BASE] = {"ok": bool(b.get("ok")),
                                 "n": 1 if b.get("ok") else 0}
        stats[CMD_GUILD_DONATE] = {"ok": _has(b.get("donate_raw")),
                                   "n": 1 if _has(b.get("donate_raw")) else 0}
    if "boss" in want:
        stats[CMD_BOSS_INFO] = {"ok": bool(bo.get("ok")),
                                "n": len(bo.get("bosses") or [])}
    if "members" in want:
        stats[CMD_GUILD_MEMBERS] = {"ok": bool(data["members"]),
                                    "n": len(data["members"] or [])}
    if "rank" in want:
        stats[CMD_GUILD_RANK] = {"ok": bool(rk.get("ok_guild")),
                                 "n": len(rk.get("guilds") or [])}
        stats[CMD_PERSON_RANK] = {"ok": bool(rk.get("ok_person")),
                                  "n": len(rk.get("persons") or [])}
    if "chest" in want:
        stats[CMD_BOSS_CHEST] = {"ok": bool(ch.get("ok_chest")),
                                 "n": len(ch.get("boxes") or [])}
    data["stats"] = stats
    data["only"] = sorted(want)
    data["secs"] = time.time() - t0
    return data


def stats_line(stats):
    """把 `fetch_all()` 的 stats 台账拼成一行状态文字。

    Args:
        stats: `{cmd: {"ok": bool, "n": int}}`。

    Returns:
        str: 例如 `✅ 13518 公会基础 · ✅ 13519 成员列表(16) · ⚠️ 21303 宝箱情况`
    """
    if not isinstance(stats, dict) or not stats:
        return "尚未刷新"
    bits = []
    for cmd in sorted(stats):
        st = stats[cmd] or {}
        nm = CMD_CN.get(cmd, str(cmd))
        if st.get("ok"):
            n = _i(st.get("n"))
            bits.append("✅ %s%s" % (nm, "(%d)" % n if n > 1 else ""))
        else:
            bits.append("⚠️ %s 无回包" % nm)
    return " · ".join(bits)


# ======================================================================
# ⑤ 表格单元 / 卡片 / 建表
# ======================================================================
class _NumCell(QtWidgets.QTableWidgetItem):
    """表格单元：按 `UserRole` 里的**数值**排序。

    ★ `QTableWidgetItem.__lt__` 默认比 `DisplayRole` 文本，
      `"1,000" < "999"` 会排反 ⇒ 战力/贡献/伤害列必须比数值。
      文本列（名字/宣言）没有 UserRole ⇒ 自动退回默认文本比较。
    """

    def __lt__(self, other):
        """Qt 排序入口：两边都有 UserRole 数值就比数值，否则退回文本。"""
        a = self.data(QtCore.Qt.UserRole)
        b = other.data(QtCore.Qt.UserRole) \
            if isinstance(other, QtWidgets.QTableWidgetItem) else None
        if a is not None and b is not None:
            try:
                return float(a) < float(b)
            except (TypeError, ValueError):
                pass
        return super(_NumCell, self).__lt__(other)


class _Card(QtWidgets.QFrame):
    """顶部信息小卡：上面小标题，下面大数字。"""

    def __init__(self, caption, color="#58a6ff", parent=None):
        """建卡：`caption` 小字，`value` 大字（初始 `—`）。"""
        super(_Card, self).__init__(parent)
        self.setObjectName("guildCard")
        self.setStyleSheet(
            "QFrame#guildCard{background:#161b22;border:1px solid #30363d;"
            "border-radius:8px;}")
        v = QtWidgets.QVBoxLayout(self)
        v.setContentsMargins(10, 5, 10, 6)
        v.setSpacing(0)
        self.lb_cap = QtWidgets.QLabel(caption)
        self.lb_cap.setStyleSheet(
            "color:#8b949e;background:transparent;border:none;font-size:11px;")
        self.lb_val = QtWidgets.QLabel("—")
        f = self.lb_val.font()
        f.setPointSize(14)
        f.setBold(True)
        self.lb_val.setFont(f)
        self.lb_val.setStyleSheet(
            "color:%s;background:transparent;border:none;" % color)
        self.lb_val.setTextInteractionFlags(QtCore.Qt.TextSelectableByMouse)
        v.addWidget(self.lb_cap)
        v.addWidget(self.lb_val)

    def set_value(self, text, tip=None):
        """设置大数字文本；给了 `tip` 就挂成悬停提示。"""
        self.lb_val.setText(_s(text, "—"))
        if tip:
            self.setToolTip(_s(tip))


def _make_table(cols, stretch_col=-1, parent=None):
    """造一张标准只读表：整行选中、表头可点排序、交替行色。

    Args:
        cols: 列名列表。
        stretch_col: 哪一列拉伸填满剩余宽度（-1 = 不拉伸）。
        parent: 父控件。

    Returns:
        QtWidgets.QTableWidget
    """
    tb = QtWidgets.QTableWidget(0, len(cols), parent)
    tb.setHorizontalHeaderLabels(list(cols))
    tb.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
    tb.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
    tb.setSelectionMode(QtWidgets.QAbstractItemView.SingleSelection)
    tb.setAlternatingRowColors(True)
    tb.setWordWrap(False)
    tb.verticalHeader().setVisible(False)
    tb.verticalHeader().setDefaultSectionSize(20)
    hh = tb.horizontalHeader()
    hh.setSectionResizeMode(QtWidgets.QHeaderView.ResizeToContents)
    if 0 <= stretch_col < len(cols):
        hh.setSectionResizeMode(stretch_col,
                                QtWidgets.QHeaderView.Stretch)
    hh.setStretchLastSection(False)
    tb.setSortingEnabled(True)
    # ★ 必须显式指定排序方向：`setSortingEnabled(True)` 之后 Qt 的
    #   `sortIndicatorOrder()` 默认是 **Descending** ⇒ 名次表会把
    #   第 54 名排到第 1 名上面（实测踩到）。这里统一按第一列升序。
    try:
        hh.setSortIndicator(0, QtCore.Qt.AscendingOrder)
    except Exception:                       # noqa: BLE001
        pass
    return tb


def _fill_table(tb, rows):
    """把 `[[(文本, 排序数值orNone), …], …]` 灌进表格（保留当前排序）。

    Args:
        tb: 目标表格。
        rows: 每行是「列数个 (文本, 排序键) 元组」。
    """
    hh = tb.horizontalHeader()
    try:
        col = hh.sortIndicatorSection()
        order = hh.sortIndicatorOrder()
    except Exception:                       # noqa: BLE001
        col, order = 0, QtCore.Qt.AscendingOrder
    tb.setSortingEnabled(False)
    tb.setRowCount(0)
    tb.setRowCount(len(rows))
    for r, cells in enumerate(rows):
        for c, cell in enumerate(cells):
            try:
                txt, num = cell
            except (TypeError, ValueError):
                txt, num = cell, None
            it = _NumCell(_s(txt, "—"))
            if num is not None:
                it.setData(QtCore.Qt.UserRole, num)
                it.setTextAlignment(QtCore.Qt.AlignRight
                                    | QtCore.Qt.AlignVCenter)
            tb.setItem(r, c, it)
    tb.setSortingEnabled(True)
    try:
        tb.sortItems(col, order)
    except Exception:                       # noqa: BLE001
        pass


# ======================================================================
# ⑥ 后台拉数据线程
# ======================================================================
class _FetchWorker(QtCore.QThread):
    """后台线程：把 `fetch_all()` 跑完，再一次把结果 emit 回 UI 线程。

    ★ 为什么不 `processEvents`：七条命令 + 一条死命令（21303）超时
      一共要好几秒，同步跑会把界面冻住；这里放线程里，UI 照常响应。
    """

    done = QtCore.pyqtSignal(object)
    failed = QtCore.pyqtSignal(str)

    def __init__(self, r=None, bot=None, log=None, only=None, parent=None):
        """记下收发对象（或 bot，线程里再造 r）+ 只刷哪几段。"""
        super(_FetchWorker, self).__init__(parent)
        self._r = r
        self._bot = bot
        self._log = log
        self._only = only

    def run(self):
        """线程体：拉数据 → emit；任何异常都转成 `failed` 信号。"""
        try:
            r = self._r
            if r is None and self._bot is not None:
                import task_feature as TF
                r = TF.make_r(self._bot, self._log)
            data = fetch_all(r, log=self._log, only=self._only)
            self.done.emit(data)
        except Exception as e:              # noqa: BLE001
            self.failed.emit("%s: %s" % (type(e).__name__, e))


# ======================================================================
# ⑦ 面板
# ======================================================================
class GuildPanel(QtWidgets.QWidget):
    """公会面板（只读）。

    Tab1: 公会信息（名字/等级/成员数/贡献）
    Tab2: 公会Boss（Boss血量/我的次数/排行）
    Tab3: 成员列表（名字/等级/职位/贡献/最后登录）
    Tab4: 宝箱状态

    用法::

        w = GuildPanel(bot_getter=lambda: runner.bot)   # bot_getter 返回 bot 或 None
        w.refresh()                                     # 后台线程拉一遍

    也可以离线灌数据：`w.set_data(base=..., boss=..., members=[...])`。
    """

    #: 状态栏信号（宿主可接）
    status = QtCore.pyqtSignal(str)

    TAB_BASE = 0
    TAB_BOSS = 1
    TAB_MEMBERS = 2
    TAB_CHEST = 3

    def __init__(self, bot_getter=None, parent=None, log=None):
        """搭界面并挂好数据槽；**不自动联网**（等 `refresh()`）。

        Args:
            bot_getter: 无参可调用对象，返回当前 bot（或 None）；
                        也可以直接传一个带 `get_bot()` / `bot` 属性的宿主。
            parent: 父控件。
            log: 可选日志函数（每条命令的成败都会回显）。
        """
        super(GuildPanel, self).__init__(parent)
        self._bot_getter = bot_getter
        self._log_fn = log
        self._worker = None
        self._busy = False
        self._closing = False
        self._pending_only = None       # 本次刷新只刷哪几段（None = 全刷）
        self._r = None                  # 复用的收发对象
        self._r_bot = None              # 造 `_r` 时用的 bot（换了就重建）

        self.data = {"base": {}, "boss": {}, "members": [], "rank": {},
                     "chest": {}, "stats": {}}

        self.setObjectName("GuildPanel")
        self.setWindowTitle("公会面板")
        self._build()
        self.resize(1080, 700)

    # ---------------------------------------------------------------- UI
    def _build(self):
        """搭骨架：顶部公会条 + 工具条 + 四个 Tab + 底部状态。"""
        v = QtWidgets.QVBoxLayout(self)
        v.setContentsMargins(8, 6, 8, 6)
        v.setSpacing(6)

        # ---- 顶部：公会名 / 等级 / 成员 / 会长 ----
        h_top = QtWidgets.QHBoxLayout()
        self.lb_title = QtWidgets.QLabel("公会：—")
        f = self.lb_title.font()
        f.setPointSize(f.pointSize() + 2)
        f.setBold(True)
        self.lb_title.setFont(f)
        self.lb_title.setTextInteractionFlags(QtCore.Qt.TextSelectableByMouse)
        h_top.addWidget(self.lb_title)
        h_top.addStretch(1)
        self.lb_extra = QtWidgets.QLabel("")
        self.lb_extra.setStyleSheet("color:#8b949e;")
        h_top.addWidget(self.lb_extra)
        v.addLayout(h_top)

        # ---- 工具条 ----
        h_bar = QtWidgets.QHBoxLayout()
        self.b_all = QtWidgets.QPushButton("刷新全部 (F5)")
        self.b_all.setStyleSheet("font-weight:bold;")
        self.b_all.setToolTip("13518 + 13523 + 21300 + 13519 + 21318 + 21319 "
                              "+ 21303（全部只读）")
        self.b_all.clicked.connect(self.refresh)
        h_bar.addWidget(self.b_all)

        self.b_base = QtWidgets.QPushButton("只刷公会")
        self.b_base.setToolTip("13518 公会基础 + 13523 捐献")
        self.b_base.clicked.connect(lambda: self._start(["base"]))
        h_bar.addWidget(self.b_base)

        self.b_boss = QtWidgets.QPushButton("只刷Boss")
        self.b_boss.setToolTip("21300 公会 Boss + 21318/21319 排行")
        self.b_boss.clicked.connect(lambda: self._start(["boss", "rank"]))
        h_bar.addWidget(self.b_boss)

        self.b_members = QtWidgets.QPushButton("只刷成员")
        self.b_members.setToolTip("13519 成员列表")
        self.b_members.clicked.connect(lambda: self._start(["members"]))
        h_bar.addWidget(self.b_members)

        self.b_chest = QtWidgets.QPushButton("只刷宝箱")
        self.b_chest.setToolTip("21303 宝箱情况 + 13523 捐献箱")
        self.b_chest.clicked.connect(lambda: self._start(["chest"]))
        h_bar.addWidget(self.b_chest)

        h_bar.addSpacing(10)
        h_bar.addWidget(QtWidgets.QLabel("搜索"))
        self.ed_search = QtWidgets.QLineEdit()
        self.ed_search.setPlaceholderText("名字 / 职位 / 区服 / rid 片段")
        self.ed_search.setClearButtonEnabled(True)
        self.ed_search.setMaximumWidth(220)
        self.ed_search.textChanged.connect(self._apply_filter)
        h_bar.addWidget(self.ed_search)
        h_bar.addStretch(1)
        v.addLayout(h_bar)

        # ---- 四个 Tab ----
        self.tabs = QtWidgets.QTabWidget()
        self.tabs.addTab(self._build_tab_base(), "公会信息")
        self.tabs.addTab(self._build_tab_boss(), "公会Boss")
        self.tabs.addTab(self._build_tab_members(), "成员列表")
        self.tabs.addTab(self._build_tab_chest(), "宝箱状态")
        # ★★★★★ 2026-10-22 用戶要求：「竞態也你加一個手動UI」
        #   竞態已從日常 preset 移除，改成手動觸發（公會面板第 5 個 Tab）
        self.tabs.addTab(self._build_tab_race(), "公會副本競態")
        self.tabs.currentChanged.connect(
            lambda _i: self._apply_filter(self.ed_search.text()))
        v.addWidget(self.tabs, 1)

        # ---- 底部状态 ----
        self.lb_status = QtWidgets.QLabel("未刷新：点「刷新全部」或先登录进服")
        self.lb_status.setStyleSheet("color:#8b949e;")
        self.lb_status.setWordWrap(True)
        v.addWidget(self.lb_status)

    def _build_tab_base(self):
        """Tab1 公会信息：键值表（可滚动）+ 空态提示。"""
        w = QtWidgets.QWidget()
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(6, 6, 6, 6)
        v.setSpacing(6)

        self.lb_base_note = QtWidgets.QLabel("")
        self.lb_base_note.setStyleSheet("color:#8b949e;")
        self.lb_base_note.setWordWrap(True)
        v.addWidget(self.lb_base_note)

        self.form_base = QtWidgets.QFormLayout()
        self.form_base.setLabelAlignment(QtCore.Qt.AlignRight)
        self.form_base.setHorizontalSpacing(12)
        self.form_base.setVerticalSpacing(4)
        self.lb_base_vals = {}
        for key, cap in COL_BASE_FORM:
            lb = QtWidgets.QLabel("—")
            lb.setTextInteractionFlags(QtCore.Qt.TextSelectableByMouse)
            lb.setWordWrap(True)
            self.lb_base_vals[key] = lb
            self.form_base.addRow("%s：" % cap, lb)

        box = QtWidgets.QWidget()
        box.setLayout(self.form_base)
        sa = QtWidgets.QScrollArea()
        sa.setWidgetResizable(True)
        sa.setWidget(box)
        sa.setFrameShape(QtWidgets.QFrame.NoFrame)
        v.addWidget(sa, 1)
        return w

    def _build_tab_boss(self):
        """Tab2 公会Boss：顶部四张卡 + 左右两张榜（Boss 血量 / 公会榜 / 个人榜）。"""
        w = QtWidgets.QWidget()
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(6, 6, 6, 6)
        v.setSpacing(6)

        # 卡片行
        h_cards = QtWidgets.QHBoxLayout()
        h_cards.setSpacing(8)
        self.card_hp = _Card("Boss 总血量", "#f85149")
        self.card_count = _Card("剩余挑战次数", "#3fb950")
        self.card_buy = _Card("已买次数", "#8b949e")
        self.card_myrank = _Card("我的公会排名", "#58a6ff")
        for c in (self.card_hp, self.card_count, self.card_buy,
                  self.card_myrank):
            h_cards.addWidget(c, 1)
        v.addLayout(h_cards)

        self.lb_boss_note = QtWidgets.QLabel("")
        self.lb_boss_note.setStyleSheet("color:#8b949e;")
        self.lb_boss_note.setWordWrap(True)
        v.addWidget(self.lb_boss_note)

        # Boss 血量表
        lb = QtWidgets.QLabel("Boss 血量（21300 info + combat_info）")
        lb.setStyleSheet("color:#8b949e;")
        v.addWidget(lb)
        self.tb_boss = _make_table(COL_BOSS, stretch_col=0)
        self.tb_boss.setMaximumHeight(130)
        v.addWidget(self.tb_boss)

        # 两张榜
        split = QtWidgets.QSplitter(QtCore.Qt.Horizontal)
        left = QtWidgets.QWidget()
        lv = QtWidgets.QVBoxLayout(left)
        lv.setContentsMargins(0, 0, 0, 0)
        lv.setSpacing(3)
        l1 = QtWidgets.QLabel("公会排行榜（21318 rank_guild）")
        l1.setStyleSheet("color:#8b949e;")
        lv.addWidget(l1)
        self.tb_grank = _make_table(COL_GUILD_RANK, stretch_col=1)
        lv.addWidget(self.tb_grank, 1)
        split.addWidget(left)

        right = QtWidgets.QWidget()
        rv = QtWidgets.QVBoxLayout(right)
        rv.setContentsMargins(0, 0, 0, 0)
        rv.setSpacing(3)
        l2 = QtWidgets.QLabel("个人排行榜（21319 rank_list）")
        l2.setStyleSheet("color:#8b949e;")
        rv.addWidget(l2)
        self.tb_prank = _make_table(COL_PERSON_RANK, stretch_col=1)
        rv.addWidget(self.tb_prank, 1)
        split.addWidget(right)

        split.setStretchFactor(0, 1)
        split.setStretchFactor(1, 1)
        v.addWidget(split, 1)
        return w

    def _build_tab_members(self):
        """Tab3 成员列表：一张表 + 统计行 + 空态提示。"""
        w = QtWidgets.QWidget()
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(6, 6, 6, 6)
        v.setSpacing(6)

        self.lb_mem_note = QtWidgets.QLabel("")
        self.lb_mem_note.setStyleSheet("color:#8b949e;")
        self.lb_mem_note.setWordWrap(True)
        v.addWidget(self.lb_mem_note)

        self.tb_members = _make_table(COL_MEMBERS, stretch_col=0)
        self.tb_members.setToolTip(
            "13519 没有 career 字段 ⇒「职位」列用的是 post（會長/副會長/成員）")
        v.addWidget(self.tb_members, 1)

        self.lb_mem_sum = QtWidgets.QLabel("共 0 名成员")
        self.lb_mem_sum.setStyleSheet("color:#8b949e;")
        v.addWidget(self.lb_mem_sum)
        return w

    def _build_tab_race(self):
        """Tab5 公會副本競態（手動觸發）。"""
        w = QtWidgets.QWidget()
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(10, 10, 10, 10)
        v.setSpacing(8)

        tip = QtWidgets.QLabel(
            "公會副本打完後，在結算窗口內連續發掃蕩包搶結算。\n"
            "★ 已從日常 preset 移除，需手動點「開始競態」。\n"
            "★ 每發一個掃蕩包 = 一次競態機會。")
        tip.setWordWrap(True)
        tip.setStyleSheet("color:#8b949e;background:#21262d;padding:8px;"
                          "border-radius:4px;")
        v.addWidget(tip)

        gb = QtWidgets.QGroupBox("參數")
        gl = QtWidgets.QGridLayout(gb)
        gl.setSpacing(6)
        gl.addWidget(QtWidgets.QLabel("每輪幀數"), 0, 0)
        self.sp_race_frames = QtWidgets.QSpinBox()
        self.sp_race_frames.setRange(1, 30)
        self.sp_race_frames.setValue(6)
        gl.addWidget(self.sp_race_frames, 0, 1)
        gl.addWidget(QtWidgets.QLabel("輪數"), 0, 2)
        self.sp_race_rounds = QtWidgets.QSpinBox()
        self.sp_race_rounds.setRange(1, 10)
        self.sp_race_rounds.setValue(1)
        gl.addWidget(self.sp_race_rounds, 0, 3)
        gl.addWidget(QtWidgets.QLabel("等待(秒)"), 1, 0)
        self.sp_race_wait = QtWidgets.QSpinBox()
        self.sp_race_wait.setRange(5, 120)
        self.sp_race_wait.setValue(25)
        gl.addWidget(self.sp_race_wait, 1, 1)
        self.ck_race_buy = QtWidgets.QCheckBox("次數用完買 1 次（20钻）")
        self.ck_race_buy.setChecked(False)
        gl.addWidget(self.ck_race_buy, 1, 2, 1, 2)
        v.addWidget(gb)

        st = QtWidgets.QGroupBox("當前狀態")
        sl = QtWidgets.QGridLayout(st)
        sl.setSpacing(6)
        self.lb_race_count = QtWidgets.QLabel("—")
        self.lb_race_buy = QtWidgets.QLabel("—")
        self.lb_race_boss = QtWidgets.QLabel("—")
        for _i, (_t, _lb) in enumerate((("剩餘次數", self.lb_race_count),
                                        ("已買次數", self.lb_race_buy),
                                        ("當前 Boss", self.lb_race_boss))):
            sl.addWidget(QtWidgets.QLabel(_t), _i, 0)
            _lb.setStyleSheet("font-weight:bold;")
            sl.addWidget(_lb, _i, 1)
        v.addWidget(st)

        hb = QtWidgets.QHBoxLayout()
        self.b_race_refresh = QtWidgets.QPushButton("刷新狀態")
        self.b_race_refresh.clicked.connect(self._race_refresh)
        hb.addWidget(self.b_race_refresh)
        self.b_race_start = QtWidgets.QPushButton("★ 開始競態")
        self.b_race_start.setStyleSheet(
            "QPushButton{background:#e91e63;color:white;font-weight:bold;"
            "border:none;border-radius:4px;padding:6px 16px;}")
        self.b_race_start.clicked.connect(self._race_start)
        hb.addWidget(self.b_race_start)
        self.b_race_stop = QtWidgets.QPushButton("停止")
        self.b_race_stop.setEnabled(False)
        self.b_race_stop.clicked.connect(self._race_stop)
        hb.addWidget(self.b_race_stop)
        hb.addStretch(1)
        v.addLayout(hb)

        self.txt_race = QtWidgets.QPlainTextEdit()
        self.txt_race.setReadOnly(True)
        self.txt_race.setStyleSheet("font-family:Consolas;font-size:11px;")
        self.txt_race.setPlaceholderText("競態日誌會出現在這裡…")
        v.addWidget(self.txt_race, 1)

        self._race_worker = None
        self._race_stop_flag = False
        return w

    def _race_log(self, s):
        try:
            self.txt_race.appendPlainText(str(s))
        except Exception:
            pass

    def _get_bot_obj(self):
        b = getattr(self, "_bot", None)
        if callable(b):
            try:
                return b()
            except Exception:
                return None
        return b

    def _race_refresh(self):
        bot = self._get_bot_obj()
        if bot is None:
            self._race_log("未登錄")
            return
        try:
            import task_feature as TF
            r = TF.make_r(bot, lambda s: None)
            d = r.send(21300, {}, secs=9) or {}
            self.lb_race_count.setText(str(d.get("count") or 0))
            self.lb_race_buy.setText(str(d.get("buy_count") or 0))
            info = (d.get("info") or [{}])[0]
            self.lb_race_boss.setText(
                "boss=%s hp=%s" % (info.get("boss_id"), info.get("hp")))
            self._race_log("21300 count=%s buy=%s" % (
                d.get("count"), d.get("buy_count")))
        except Exception as e:
            self._race_log("刷新失敗 %s: %s" % (type(e).__name__, e))

    def _race_start(self):
        bot = self._get_bot_obj()
        if bot is None:
            self._race_log("未登錄")
            return
        self._race_stop_flag = False
        self.b_race_start.setEnabled(False)
        self.b_race_stop.setEnabled(True)
        frames = self.sp_race_frames.value()
        rounds = self.sp_race_rounds.value()
        wait_ms = self.sp_race_wait.value() * 1000
        buy1 = self.ck_race_buy.isChecked()
        self._race_log("── 開始競態：每輪%d幀 × %d輪 等%d秒 買次數=%s ──" % (
            frames, rounds, wait_ms // 1000, buy1))

        class _W(QtCore.QThread):
            line = QtCore.pyqtSignal(str)
            done = QtCore.pyqtSignal(str)

        self._race_worker = _W(self)

        def _run():
            try:
                import guild_race as GR
                ctx = {
                    "log": lambda s: self._race_worker.line.emit(str(s)),
                    "params": {"guildrace": {
                        "frames": frames, "rounds": rounds,
                        "wait_ms": wait_ms, "buy_1": buy1}},
                }
                res = GR.run_guild_race_daily(bot, ctx)
                n = int(res.get("hits") or 0)
                det = ("競態 %s 輪，命中 %s 份（買次數=%s，花 %s 钻，"
                       "count %s→%s）" % (
                           res.get("races"), n,
                           "是" if res.get("bought") else "否",
                           res.get("cost"),
                           res.get("count_before"), res.get("count_after")))
                if res.get("stopped"):
                    det += "；" + str(res["stopped"])
                self._race_worker.done.emit(det)
            except Exception as e:
                self._race_worker.done.emit("異常 %s: %s" % (type(e).__name__, e))

        self._race_worker.line.connect(self._race_log)
        self._race_worker.done.connect(self._race_done)
        self._race_worker.run = _run
        self._race_worker.start()

    def _race_done(self, msg):
        self._race_log("⇒ " + str(msg))
        self.b_race_start.setEnabled(True)
        self.b_race_stop.setEnabled(False)
        self._race_refresh()

    def _race_stop(self):
        self._race_stop_flag = True
        self._race_log("請求停止…")

    def _build_tab_chest(self):
        """Tab4 宝箱状态：宝箱表 + 捐献信息键值 + 空态提示。"""
        w = QtWidgets.QWidget()
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(6, 6, 6, 6)
        v.setSpacing(6)

        self.lb_chest_note = QtWidgets.QLabel("")
        self.lb_chest_note.setStyleSheet("color:#8b949e;")
        self.lb_chest_note.setWordWrap(True)
        v.addWidget(self.lb_chest_note)

        self.tb_chest = _make_table(COL_CHEST, stretch_col=2)
        v.addWidget(self.tb_chest, 1)

        self.form_chest = QtWidgets.QFormLayout()
        self.form_chest.setLabelAlignment(QtCore.Qt.AlignRight)
        self.lb_chest_vals = {}
        for key, cap in (("donate_exp", "捐献经验"),
                         ("day_send_num", "今日送出"),
                         ("day_recv_num", "今日收到"),
                         ("donate_list", "捐献明细")):
            lb = QtWidgets.QLabel("—")
            lb.setTextInteractionFlags(QtCore.Qt.TextSelectableByMouse)
            lb.setWordWrap(True)
            self.lb_chest_vals[key] = lb
            self.form_chest.addRow("%s：" % cap, lb)
        v.addLayout(self.form_chest)
        return w

    # ------------------------------------------------------------- bot/r
    def set_bot(self, bot):
        """外部注入 bot（换号 / 独立跑时用）；会丢掉旧的收发对象。"""
        self._bot_getter = (lambda b=bot: b)
        self._r = None
        self._r_bot = None
        self._set_status("bot 已更新，点「刷新全部」" if bot else "bot 已清空")

    def _bot(self):
        """取当前 bot：`bot_getter` 优先，其次宿主对象的 `get_bot()` / `bot`。"""
        g = self._bot_getter
        if g is None:
            return None
        if callable(g):
            try:
                return g()
            except Exception:               # noqa: BLE001
                return None
        getter = getattr(g, "get_bot", None)
        if callable(getter):
            try:
                b = getter()
            except Exception:               # noqa: BLE001
                b = None
            if b is not None:
                return b
        return getattr(g, "bot", None)

    def _rshim(self):
        """造/复用 `task_feature.make_r(bot, log)` 的收发对象（bot 换了就重建）。"""
        bot = self._bot()
        if bot is None:
            return None
        if self._r is not None and self._r_bot is bot:
            return self._r
        try:
            import task_feature as TF
            self._r = TF.make_r(bot, self._log)
            self._r_bot = bot
        except Exception as e:              # noqa: BLE001
            self._set_status("❌ make_r 失败 %s: %s" % (type(e).__name__, e))
            self._r = None
            self._r_bot = None
        return self._r

    # ------------------------------------------------------------ 刷新
    def refresh(self):
        """刷新全部四页（任务书约定的入口名）。"""
        self._start()

    def refresh_base(self):
        """只刷 Tab1（13518 公会基础 + 13523 捐献）。"""
        self._start(["base"])

    def refresh_boss(self):
        """只刷 Tab2（21300 Boss + 21318 公会榜 + 21319 个人榜）。"""
        self._start(["boss", "rank"])

    def refresh_members(self):
        """只刷 Tab3（13519 成员列表）。"""
        self._start(["members"])

    def refresh_chest(self):
        """只刷 Tab4（21303 宝箱情况 + 13523 捐献箱）。"""
        self._start(["chest"])

    def _start(self, only=None):
        """起后台线程拉一遍（已有线程在跑就直接忽略，不叠加）。

        Args:
            only: `None` = 全刷；否则是 `fetch_all()` 的段名列表，
                  例如 `["base"]` / `["boss", "rank"]` / `["members"]`。
                  只刷某段时，**其余段保留上次的数据**（不清空）。
        """
        if self._busy:
            self._set_status("⏳ 上一次查询还没回来，等一下")
            return
        if self._closing:
            return
        r = self._rshim()
        if r is None:
            self._set_status("⚠️ 未进服：没有 bot（先登录进服，或 set_bot(bot)）")
            return
        self._busy = True
        self._enable_buttons(False)
        self._pending_only = list(only) if only else None
        self._set_status("⏳ 查询 %s …" % (
            " 全部（13518 / 13523 / 21300 / 13519 / 21318 / 21319 / 21303）"
            if not only else " / ".join(SEGMENT_CN.get(x, x) for x in only)))
        w = _FetchWorker(r=r, log=self._log, only=self._pending_only,
                         parent=None)
        w.done.connect(self._on_done)
        w.failed.connect(self._on_failed)
        w.finished.connect(self._on_finished)
        self._worker = w
        w.start()

    def _on_done(self, data):
        """线程回调：把数据灌进四个 Tab（面板已关闭就丢弃）。

        ★ 只刷某段时：把新数据**合并**到旧数据上，没刷的段保持原样。
        """
        if self._closing:
            return
        data = data or {}
        if self._pending_only:
            merged = {
                "base": dict((self.data or {}).get("base") or {}),
                "boss": dict((self.data or {}).get("boss") or {}),
                "members": list((self.data or {}).get("members") or []),
                "rank": dict((self.data or {}).get("rank") or {}),
                "chest": dict((self.data or {}).get("chest") or {}),
                "stats": dict((self.data or {}).get("stats") or {}),
                "secs": data.get("secs") or 0.0,
            }
            for k in self._pending_only:
                if k in data:
                    merged[k] = data[k]
            for k, v in (data.get("stats") or {}).items():
                merged["stats"][k] = v
            data = merged
        self.apply_data(data)

    def _on_failed(self, msg):
        """线程异常回调：只更新状态栏，不动表格。"""
        if self._closing:
            return
        self._set_status("❌ 查询失败：%s" % _s(msg))

    def _on_finished(self):
        """线程结束：复位忙碌标记 + 恢复按钮。"""
        self._busy = False
        self._enable_buttons(True)
        try:
            self._worker = None
        except Exception:                   # noqa: BLE001
            pass

    def shutdown(self, ms=5000):
        """停掉后台线程（宿主退出 / 面板关闭前调，避免线程活过控件）。"""
        self._closing = True
        w = self._worker
        if w is not None:
            try:
                if w.isRunning():
                    w.wait(ms)
            except Exception:               # noqa: BLE001
                pass

    def _enable_buttons(self, on):
        """统一开关五个刷新按钮。"""
        for b in (self.b_all, self.b_base, self.b_boss,
                  self.b_members, self.b_chest):
            try:
                b.setEnabled(bool(on))
            except Exception:               # noqa: BLE001
                pass

    # ----------------------------------------------------------- 灌数据
    def set_data(self, base=None, boss=None, members=None, rank=None,
                 chest=None, stats=None):
        """离线灌数据（不联网；自检 / 回放 / 宿主缓存都走这条）。

        Args:
            base: `fetch_guild_base()` 的结果。
            boss: `fetch_guild_boss()` 的结果。
            members: `fetch_guild_members()` 的结果（list）。
            rank: `fetch_guild_rank()` 的结果。
            chest: `fetch_guild_chest()` 的结果。
            stats: `fetch_all()` 里的 stats 台账（不给就按数据反推）。
        """
        self.data = {
            "base": base if isinstance(base, dict) else {},
            "boss": boss if isinstance(boss, dict) else {},
            "members": members if isinstance(members, list) else [],
            "rank": rank if isinstance(rank, dict) else {},
            "chest": chest if isinstance(chest, dict) else {},
            "stats": stats if isinstance(stats, dict) else {},
        }
        if not self.data["stats"]:
            self.data["stats"] = self._guess_stats(self.data)
        self.apply_data(self.data)

    @staticmethod
    def _guess_stats(data):
        """没有 stats 台账时，按数据反推一份（离线灌数据用）。"""
        b = data.get("base") or {}
        bo = data.get("boss") or {}
        rk = data.get("rank") or {}
        ch = data.get("chest") or {}
        mem = data.get("members") or []
        return {
            CMD_GUILD_BASE: {"ok": bool(b.get("ok")), "n": 1 if b.get("ok") else 0},
            CMD_GUILD_DONATE: {"ok": _has(b.get("donate_raw")),
                               "n": 1 if _has(b.get("donate_raw")) else 0},
            CMD_BOSS_INFO: {"ok": bool(bo.get("ok")),
                            "n": len(bo.get("bosses") or [])},
            CMD_GUILD_MEMBERS: {"ok": bool(mem), "n": len(mem)},
            CMD_GUILD_RANK: {"ok": bool(rk.get("ok_guild")),
                             "n": len(rk.get("guilds") or [])},
            CMD_PERSON_RANK: {"ok": bool(rk.get("ok_person")),
                              "n": len(rk.get("persons") or [])},
            CMD_BOSS_CHEST: {"ok": bool(ch.get("ok_chest")),
                             "n": len(ch.get("boxes") or [])},
        }

    def apply_data(self, data):
        """把一份完整数据灌进界面（`fetch_all()` / `set_data()` 共用）。"""
        d = {
            "base": (data or {}).get("base") or {},
            "boss": (data or {}).get("boss") or {},
            "members": (data or {}).get("members") or [],
            "rank": (data or {}).get("rank") or {},
            "chest": (data or {}).get("chest") or {},
            "stats": (data or {}).get("stats") or {},
        }
        self.data = d
        self._fill_base(d["base"])
        self._fill_boss(d["boss"], d["rank"])
        self._fill_members(d["members"])
        self._fill_chest(d["chest"])
        self._refresh_head(d["base"], d["rank"])
        self._apply_filter(self.ed_search.text())
        self._set_status(self._compose_status(d))

    def _compose_status(self, d):
        """拼底部状态栏：命令台账 + 耗时 + 时间。"""
        line = stats_line(d.get("stats") or {})
        bits = [line]
        secs = (self.data or {}).get("secs")
        if secs:
            bits.append("%.1fs" % secs)
        bits.append(time.strftime("%H:%M:%S"))
        return "　·　".join(bits)

    # ------------------------------------------------------------- 填页
    def _fill_base(self, b):
        """Tab1：把 `fetch_guild_base()` 的字段铺进键值表。"""
        ok = bool((b or {}).get("ok"))
        if not ok:
            msg = (b or {}).get("error") or "13518 没有回包"
            self.lb_base_note.setText("⚠️ %s：%s" % (MSG_NA, msg))
            for lb in self.lb_base_vals.values():
                lb.setText("—")
            return
        self.lb_base_note.setText(
            "13518 公会基础 + 13523 捐献 + 10302 个人贡献（全部只读）")

        show = {
            "gid": _s(b.get("gid"), "—"),
            "gsrv_id": _s(b.get("gsrv_id"), "—"),
            "name": _s(b.get("name"), "—"),
            "lev": _fmt_num(b.get("lev")),
            "members_num": _fmt_num(b.get("members_num")),
            "members_max": _fmt_num(b.get("members_max")),
            "leader_name": _s(b.get("leader_name"), "—"),
            "leader_uid": "%s @ %s" % (_s(b.get("leader_rid"), "—"),
                                       _s(b.get("leader_srv"), "—")),
            "rank_idx": _fmt_num(b.get("rank_idx"))
            if b.get("rank_idx") is not None else "未上榜",
            "sign": _s(b.get("sign"), "（无宣言）"),
            "exp": _fmt_num(b.get("exp")),
            "day_exp": _fmt_num(b.get("day_exp")),
            "vitality": _fmt_num(b.get("vitality")),
            "recruit_num": _fmt_num(b.get("recruit_num")),
            "apply_type": APPLY_CN.get(_i(b.get("apply_type")),
                                       _s(b.get("apply_type"), "—")),
            "apply_lev": _fmt_num(b.get("apply_lev")),
            "apply_power": _fmt_num(b.get("apply_power")),
            "my_donate": _fmt_num(b.get("my_donate"))
            if b.get("my_donate") is not None else "—（10302 未取到）",
            "donate_exp": _fmt_num(b.get("donate_exp")),
            "day_send_num": _fmt_num(b.get("day_send_num")),
            "day_recv_num": _fmt_num(b.get("day_recv_num")),
        }
        for k, lb in self.lb_base_vals.items():
            lb.setText(_s(show.get(k), "—"))

    def _fill_boss(self, bo, rk):
        """Tab2：卡片 + Boss 血量表 + 公会榜 + 个人榜。"""
        bo = bo or {}
        rk = rk or {}

        # ---- 卡片 ----
        if bo.get("ok"):
            bosses = bo.get("bosses") or []
            self.card_hp.set_value(
                _fmt_big(bo.get("total_hp")),
                "合计 %s 点血量（%d 个 Boss）"
                % (_fmt_num(bo.get("total_hp")), len(bosses)))
            self.card_count.set_value(
                _fmt_num(bo.get("count")),
                "21300.count（今天还能挑战的次数）")
            self.card_buy.set_value(_fmt_num(bo.get("buy_count")),
                                    "21300.buy_count（已购买次数）")
        else:
            for c in (self.card_hp, self.card_count, self.card_buy):
                c.set_value("—", bo.get("error") or MSG_NA)

        if rk.get("ok_guild"):
            self.card_myrank.set_value(
                _fmt_num(rk.get("my_rank")),
                "21318：我的名次 / 最高层 %s / 今日伤害 %s"
                % (_fmt_num(rk.get("my_max_id")), _fmt_num(rk.get("my_dps"))))
        else:
            self.card_myrank.set_value(
                "—", rk.get("error") or MSG_NA)

        # ---- 说明行 ----
        bits = []
        if bo.get("ok"):
            bits.append("层 id %s / 已通关最高 %s"
                        % (_fmt_num(bo.get("fid")), _fmt_num(bo.get("max_id"))))
            if bo.get("ref_time"):
                bits.append("刷新剩余 %s" % _fmt_secs(bo.get("ref_time")))
            if bo.get("buff_lev"):
                bits.append("Buff Lv.%d（到期 %s）"
                            % (_i(bo.get("buff_lev")),
                               _fmt_time(bo.get("buff_end_time"))))
            if bo.get("worship"):
                bits.append("供奉 %s" % _fmt_num(bo.get("worship")))
        else:
            bits.append("⚠️ %s：%s" % (MSG_NA, bo.get("error") or "21300 无回包"))
        if rk.get("ok_person"):
            bits.append("个人榜 boss_id=%s / 我的名次 %s / 伤害 %s"
                        % (_fmt_num(rk.get("boss_id")),
                           _fmt_num(rk.get("person_rank")),
                           _fmt_num(rk.get("person_dps"))))
        elif rk.get("ok_guild"):
            bits.append("⚠️ 个人榜%s（%s）"
                        % (MSG_NA, rk.get("error") or "21319 无回包"))
        self.lb_boss_note.setText("　·　".join(bits))

        # ---- Boss 血量表 ----
        rows = []
        for x in (bo.get("bosses") or []):
            rows.append([
                (_s(x.get("name")), None),
                (_s(x.get("boss_id")), _i(x.get("boss_id"))),
                (_fmt_num(x.get("hp")), _i(x.get("hp"))),
                (_fmt_num(x.get("dps")), _i(x.get("dps"))),
                (_fmt_num(bo.get("count")), _i(bo.get("count"))),
            ])
        _fill_table(self.tb_boss, rows)

        # ---- 公会榜 ----
        rows = []
        for g in (rk.get("guilds") or []):
            rows.append([
                (_cell_num(g.get("rank")), _i(g.get("rank"))),
                (_s(g.get("name")) or "—", None),
                (_s(g.get("leader")) or "—", None),
                (_cell_num(g.get("max_id")), _i(g.get("max_id"))),
                (_fmt_num(g.get("day_dps")), _i(g.get("day_dps"))),
            ])
        _fill_table(self.tb_grank, rows)

        # ---- 个人榜 ----
        rows = []
        for p in (rk.get("persons") or []):
            rows.append([
                (_cell_num(p.get("rank")), _i(p.get("rank"))),
                (_s(p.get("name")) or "—", None),
                (_cell_num(p.get("lev")), _i(p.get("lev"))),
                (_cell_num(p.get("power")), _i(p.get("power"))),
                (_fmt_num(p.get("dps")), _i(p.get("dps"))),
                (_cell_num(p.get("worship")), _i(p.get("worship"))),
                (_s(p.get("srv_id")) or "—", None),
            ])
        _fill_table(self.tb_prank, rows)

    def _fill_members(self, members):
        """Tab3：成员表 + 统计行。"""
        members = members or []
        if not members:
            self.lb_mem_note.setText(
                "⚠️ %s：13519 没有回包（不在公会 / 断线 / 该命令未开放）"
                % MSG_NA)
            _fill_table(self.tb_members, [])
            self.lb_mem_sum.setText("共 0 名成员")
            return
        self.lb_mem_note.setText(
            "13519 成员列表　·　点表头排序（等级/贡献/战力按数值排）"
            "　·　「职位」列 = post（协议没有 career 职业字段）")

        rows = []
        for m in members:
            login_txt = _s(m.get("login_time_text"), "—")
            rows.append([
                (_s(m.get("name")) or "—", None),
                (_cell_num(m.get("lev")), _i(m.get("lev"))),
                (_s(m.get("post_name")) or "—", _i(m.get("post"))),
                (_fmt_num(m.get("donate")), _i(m.get("donate"))),
                (_fmt_num(m.get("day_donate")), _i(m.get("day_donate"))),
                (_cell_num(m.get("power")), _i(m.get("power"))),
                (_s(m.get("online_name")) or "—", _i(m.get("online"))),
                (login_txt, _i(m.get("login_time"))),
                (_cell_num(m.get("active_lev")), _i(m.get("active_lev"))),
                (_s(m.get("srv_id")) or "—", None),
                (_s(m.get("rid")) or "—", _i(m.get("rid"))),
            ])
        _fill_table(self.tb_members, rows)

        on = sum(1 for m in members if _i(m.get("online")))
        don = sum(_i(m.get("donate")) for m in members)
        pw = sum(_i(m.get("power")) for m in members)
        self.lb_mem_sum.setText(
            "共 %d 名成员　·　在线 %d　·　贡献合计 %s　·　战力合计 %s"
            % (len(members), on, _fmt_num(don), _fmt_num(pw)))

    def _fill_chest(self, ch):
        """Tab4：宝箱表 + 捐献信息。"""
        ch = ch or {}
        boxes = ch.get("boxes") or []
        ids = ch.get("box_ids") or []
        rows = []
        for x in boxes:
            rows.append([
                ("21303 公会宝箱", None),
                (_s(x.get("fid")), _i(x.get("fid"))),
                (_s(x.get("name")) or "—", None),
                (_fmt_num(x.get("num")), _i(x.get("num"))),
            ])
        for bid in ids:
            rows.append([
                ("13523 我的宝箱", None),
                (_s(bid), _i(bid)),
                (_item_name(bid), None),
                ("1", 1),
            ])
        _fill_table(self.tb_chest, rows)

        self.lb_chest_vals["donate_exp"].setText(_fmt_num(ch.get("donate_exp")))
        self.lb_chest_vals["day_send_num"].setText(
            _fmt_num(ch.get("day_send_num")))
        self.lb_chest_vals["day_recv_num"].setText(
            _fmt_num(ch.get("day_recv_num")))
        dl = ch.get("donate_list") or []
        if dl:
            self.lb_chest_vals["donate_list"].setText("　".join(
                "%s×%s" % (_s(x.get("name"), "?"), _fmt_num(x.get("num")))
                for x in dl))
        else:
            self.lb_chest_vals["donate_list"].setText("无捐献记录")

        if not ch.get("ok_chest"):
            self.lb_chest_note.setText(
                "⚠️ %s：21303 公会宝箱情况（%s）"
                "　·　13523 的宝箱/捐献数据照常展示"
                % (MSG_NA, ch.get("error") or "服务端无响应"))
        elif not rows:
            self.lb_chest_note.setText("21303 有回包，但 box_list 是空的（今天没宝箱）")
        else:
            self.lb_chest_note.setText(
                "21303 公会宝箱 %d 条　·　13523 我的宝箱 %d 个"
                % (len(boxes), len(ids)))

    def _refresh_head(self, b, rk):
        """顶部一行：公会名 / 等级 / 成员数 / 会长 / 全服排名。"""
        b = b or {}
        rk = rk or {}
        if b.get("ok"):
            self.lb_title.setText("公会：%s　Lv.%s"
                                  % (_s(b.get("name"), "—"),
                                     _fmt_num(b.get("lev"))))
            bits = ["成员 %s/%s" % (_fmt_num(b.get("members_num")),
                                    _fmt_num(b.get("members_max")))]
            if b.get("leader_name"):
                bits.append("会长 %s" % b.get("leader_name"))
            if b.get("rank_idx") is not None:
                bits.append("全服第 %s 名" % _fmt_num(b.get("rank_idx")))
            if rk.get("ok_guild") and rk.get("my_rank") is not None:
                bits.append("Boss 榜第 %s" % _fmt_num(rk.get("my_rank")))
            self.lb_extra.setText("　·　".join(bits))
        else:
            self.lb_title.setText("公会：—")
            self.lb_extra.setText(b.get("error") or "13518 无回包")

    # ------------------------------------------------------------ 过滤
    def _apply_filter(self, text):
        """按搜索框过滤成员表 / 两张榜 / 宝箱表（子串匹配）。"""
        key = _s(text).strip().lower()
        for tb in (self.tb_members, self.tb_grank, self.tb_prank,
                   self.tb_chest):
            for r in range(tb.rowCount()):
                if not key:
                    tb.setRowHidden(r, False)
                    continue
                buf = []
                for c in range(tb.columnCount()):
                    it = tb.item(r, c)
                    if it is not None:
                        buf.append(it.text().lower())
                tb.setRowHidden(r, key not in " ".join(buf))

    # ------------------------------------------------------------ 杂项
    def _set_status(self, s):
        """写底部状态栏（同时发 `status` 信号给宿主）。"""
        s = _s(s)
        try:
            self.lb_status.setText(s)
        except Exception:                   # noqa: BLE001
            pass
        try:
            self.status.emit(s)
        except Exception:                   # noqa: BLE001
            pass

    def _log(self, msg):
        """日志出口：宿主给了 log 就走宿主，否则打到 stdout。"""
        fn = self._log_fn
        if callable(fn):
            try:
                fn(msg)
                return
            except Exception:               # noqa: BLE001
                pass
        try:
            print(_s(msg), flush=True)
        except Exception:                   # noqa: BLE001
            pass

    def keyPressEvent(self, ev):
        """F5 刷新全部。"""
        if ev.key() == QtCore.Qt.Key_F5:
            self.refresh()
        else:
            super(GuildPanel, self).keyPressEvent(ev)

    def closeEvent(self, ev):
        """关窗前把后台线程收干净（不然线程活过控件会崩）。"""
        self.shutdown()
        super(GuildPanel, self).closeEvent(ev)


def _fmt_secs(v):
    """秒数 → `1天2时3分` 这种人话（`ref_time` / `coldtime` 用）。"""
    n = _i(v)
    if n <= 0:
        return "—"
    d, rem = divmod(n, 86400)
    h, rem = divmod(rem, 3600)
    m, s = divmod(rem, 60)
    if d:
        return "%d 天 %d 时" % (d, h)
    if h:
        return "%d 时 %d 分" % (h, m)
    if m:
        return "%d 分 %d 秒" % (m, s)
    return "%d 秒" % s


# ======================================================================
# ⑧ 离线回放 / 演示数据
# ======================================================================
class _FakeR(object):
    """离线回放用的假 `r`：按命令号发预先录下的真服回包。

    ★ 用途：把 `systems_probe.json` 里录的真实 resp 喂给协议函数，
      验证解析代码（不进服、不发包、不打扰线上会话）。
    """

    def __init__(self, resp=None, log=None):
        """`resp` 是 `{cmd: 回包dict}`；没录到的命令返回 None（模拟无回包）。"""
        self.resp = dict(resp or {})
        self.log = log
        self.sent = []                  # [(cmd, vals)] 台账

    def send(self, cmd, vals=None, secs=8.0, **kw):
        """假发送：记台账 + 回放录好的回包（没录到 → None）。"""
        self.sent.append((_i(cmd), dict(vals or {})))
        return self.resp.get(_i(cmd))

    def assets(self, *a, **kw):
        """10302 资产（回放里没录就返回空，`GD.assets` 会兜住）。"""
        return self.resp.get(10302) or {}


def load_probe_resp(path):
    """从 `systems_probe.json` 里取出 `{cmd: resp}` 映射。

    Args:
        path: `systems_probe.json`（或其 `tryable`/`partial` 变体）路径。

    Returns:
        dict: `{cmd:int -> resp:dict}`；文件不存在 / 格式不对返回 `{}`。
    """
    try:
        with open(path, encoding="utf-8") as f:
            d = json.load(f)
    except Exception:                       # noqa: BLE001
        return {}
    rows = d.get("rows") if isinstance(d, dict) else None
    if not isinstance(rows, list):
        return {}
    out = {}
    for r in rows:
        if not isinstance(r, dict):
            continue
        cmd = _i(r.get("cmd"), None)
        resp = r.get("resp")
        if cmd is None or not isinstance(resp, dict):
            continue
        out[cmd] = resp
    return out


def _demo_rows():
    """造一份「真服结构」的演示数据（`--selftest` / `--check` 用，不联网）。

    ★ 数值刻意照抄 `systems_probe.json` 里的真服回包，这样界面自检
      和真服看到的是同一个形状（尤其 `21319.all_dps` 是字符串这点）。
    """
    base = {
        "ok": True, "error": "",
        "gid": 129, "gsrv_id": "ns_471", "name": "那那这这", "lev": 5,
        "members_num": 16, "members_max": 17,
        "leader_name": "平头哥", "leader_rid": 349134, "leader_srv": "ns_479",
        "sign": "更高！更快！更強！更團結！", "exp": 4510, "day_exp": 0,
        "vitality": 1755, "rank_idx": 54, "recruit_num": 0,
        "apply_type": 0, "apply_lev": 1, "apply_power": 0,
        "donate_exp": 0, "day_send_num": 0, "day_recv_num": 0,
        "donate_list": [], "my_donate": 372964,
    }
    boss = {
        "ok": True, "error": "",
        "fid": 69, "max_id": 68, "count": 2, "buy_count": 0,
        "bosses": [{"boss_id": 6901, "name": "Boss 6901",
                    "hp": 849267206, "dps": 0}],
        "total_hp": 849267206,
        "buff_lev": 0, "buff_end_time": 0, "ref_time": 601479,
        "worship": 0, "coldtime": 0,
    }
    members = []
    for i, (nm, lev, post, pw, dn, on, lt) in enumerate((
            ("平头哥", 206, 1, 10375614, 64996, 0, 1791711484),
            ("demo_user一二", 226, 2, 10818553, 48428, 0, 1791686276),
            ("抢宝石是狗杂", 201, 3, 9906732, 52204, 1, 1791723856),
            ("demo_user", 169, 3, 9717547, 30996, 0, 1791737236),
            ("淫姬狐", 187, 3, 10761107, 90682, 0, 1791723238),
            ("demo_user二一", 173, 3, 6155315, 73252, 0, 1791686478))):
        members.append({
            "rid": 349134 + i * 137, "srv_id": "ns_47%d" % (1 + i % 6),
            "name": nm, "lev": lev, "post": post,
            "post_name": POST_CN.get(post, "职位%d" % post),
            "online": on, "online_name": "在线" if on else "离线",
            "power": pw, "donate": dn, "day_donate": 0,
            "join_time": 1790989379 + i, "login_time": lt,
            "login_time_text": _fmt_time(lt), "vip_lev": 0,
            "active_lev": 17 + i % 3, "sex": i % 2,
            "sex_name": SEX_CN.get(i % 2, ""), "face": 10401,
            "avatar_bid": 7100, "day_dun_time": 4, "day_war_time": 0,
        })
    rank = {
        "ok_guild": True, "ok_person": True, "error": "",
        "my_rank": 9, "my_max_id": 68, "my_dps": 3158066143,
        "my_name": "那那这这", "top_guild": "丈剑行", "top_name": "那那这这",
        "top_max_id": 115, "boss_id": 6901,
        "guilds": [
            {"rank": 1, "name": "萌新联盟", "leader": "梦淮",
             "max_id": 115, "day_dps": 3767668341},
            {"rank": 2, "name": "習慣", "leader": "禾潇萧",
             "max_id": 115, "day_dps": 0},
            {"rank": 5, "name": "海纳百川", "leader": "狂戰融納蘭",
             "max_id": 114, "day_dps": 3349317064},
        ],
        "person_rank": 6, "person_dps": 3672703,
        "person_worship": 50, "person_day_worship": 0,
        "persons": [
            {"rank": 1, "name": "demo_user", "lev": 239, "power": 15411960,
             "dps": 140094820, "worship": 11, "family_name": "那那这这",
             "rid": 316233, "srv_id": "ns_471"},
            {"rank": 2, "name": "平头哥", "lev": 206, "power": 10290463,
             "dps": 86893512, "worship": 21, "family_name": "那那这这",
             "rid": 349134, "srv_id": "ns_479"},
            {"rank": 3, "name": "抢宝石是狗杂", "lev": 201, "power": 9906732,
             "dps": 61018220, "worship": 7, "family_name": "那那这这",
             "rid": 323495, "srv_id": "ns_473"},
        ],
    }
    chest = {
        "ok_chest": False,
        "error": "21303 无回包（客户端调用已注释，服务端不响应）",
        "boxes": [], "box_ids": [], "donate_list": [],
        "donate_exp": 0, "day_send_num": 0, "day_recv_num": 0,
    }
    # ★ 13523 原始回包要挂在 base 上：`_guess_stats` 靠它判断「捐献信息有没有数据」
    base["donate_raw"] = {"donate_list": [], "boxes": [], "donate_exp": 0,
                          "day_send_num": 0, "day_recv_num": 0}
    return {"base": base, "boss": boss, "members": members,
            "rank": rank, "chest": chest, "stats": {},
            "secs": 0.0}


# ======================================================================
# ⑨ 独立运行
# ======================================================================
def _pick_account():
    """从 `all_roles.json` + `account_list.json` 挑一个等级最高的号。

    Returns:
        (account, password, srv_id, channel) 或 None。
    """
    p_acc = os.path.join(HERE, "account_list.json")
    p_roles = os.path.join(HERE, "all_roles.json")
    if not (os.path.exists(p_acc) and os.path.exists(p_roles)):
        return None
    try:
        pwd = json.load(open(p_acc, encoding="utf-8"))
        allr = json.load(open(p_roles, encoding="utf-8"))
    except Exception:                       # noqa: BLE001
        return None
    best = None
    for acc, ent in (allr or {}).items():
        if acc not in pwd:
            continue
        ch = _s((ent or {}).get("channel"), "gjx")
        for r in ((ent or {}).get("roles") or []):
            lev = _i(r.get("lev"))
            if best is None or lev > best[0]:
                best = (lev, acc, pwd[acc], _s(r.get("srv")), ch)
    if not best:
        return None
    return best[1], best[2], best[3], best[4]


def _login(acc, pwd, srv, ch, log):
    """panel_guild"""
    try:
        from offline_login3 import OfflineLogin
    except Exception as e:                  # noqa: BLE001
        log("[登录] 导入 offline_login3 失败：%s: %s"
            % (type(e).__name__, e))
        return None
    try:
        ol = OfflineLogin(acc, pwd, log=log, channel=ch)
        roles = ol.fetch_roles(srv or "ns_471") or []
        if not roles:
            log("[登录] 没拿到角色：%s" % (ol.last_error or "未知"))
            return None
        role = None
        if srv:
            role = next((x for x in roles
                         if _s(x.get("srv_id")) == srv), None)
        if role is None:
            role = max(roles, key=lambda x: _i(x.get("lev")))
        log("[登录] 用角色 %s Lv.%s @%s"
            % (role.get("name"), role.get("lev"), role.get("srv_id")))
        bot = ol.connect(role)
        if bot is None:
            log("[登录] 进服失败（可能已在别处登录）")
            return None
        log("[登录] ✅ 已进服（只读面板，只发查询命令）")
        return bot
    except Exception as e:                  # noqa: BLE001
        log("[登录] 异常 %s: %s" % (type(e).__name__, e))
        return None


def _print_data(data, log):
    """把一份完整数据打到 stdout（`--once` 用）。"""
    b = data.get("base") or {}
    bo = data.get("boss") or {}
    mem = data.get("members") or []
    rk = data.get("rank") or {}
    ch = data.get("chest") or {}

    log("=" * 72)
    log("① 13518 公会基础 / 13523 捐献")
    if b.get("ok"):
        log("   公会 %s Lv.%s  %s/%s 人  会长 %s  全服第 %s"
            % (b.get("name"), b.get("lev"), b.get("members_num"),
               b.get("members_max"), b.get("leader_name"),
               b.get("rank_idx")))
        log("   宣言：%s" % (b.get("sign") or "（无）"))
        log("   经验 %s（今日 %s） 活力 %s  我的贡献 %s"
            % (b.get("exp"), b.get("day_exp"), b.get("vitality"),
               b.get("my_donate")))
        log("   捐献经验 %s  今日送出 %s / 收到 %s"
            % (b.get("donate_exp"), b.get("day_send_num"),
               b.get("day_recv_num")))
    else:
        log("   ⚠️ 该数据不可用：%s" % (b.get("error") or "13518 无回包"))

    log("=" * 72)
    log("② 21300 公会 Boss")
    if bo.get("ok"):
        log("   层 id %s / 最高 %s / 剩余次数 %s / 已买 %s "
            "/ 刷新剩余 %ss / Buff Lv.%s"
            % (bo.get("fid"), bo.get("max_id"), bo.get("count"),
               bo.get("buy_count"), bo.get("ref_time"), bo.get("buff_lev")))
        for x in (bo.get("bosses") or []):
            log("   Boss %-10s id=%-6s 血量 %-14s 我的伤害 %s"
                % (x.get("name"), x.get("boss_id"), _fmt_num(x.get("hp")),
                   _fmt_num(x.get("dps"))))
    else:
        log("   ⚠️ 该数据不可用：%s" % (bo.get("error") or "21300 无回包"))

    log("=" * 72)
    log("③ 13519 成员列表（%d 人）" % len(mem))
    if mem:
        for m in mem[:10]:
            log("   %-14s Lv.%-4s %-5s 贡献 %-8s 战力 %-10s %-4s 最后登录 %s"
                % (m.get("name"), m.get("lev"), m.get("post_name"),
                   _fmt_num(m.get("donate")), _fmt_num(m.get("power")),
                   m.get("online_name"), m.get("login_time_text")))
    else:
        log("   ⚠️ 该数据不可用：13519 无回包")

    log("=" * 72)
    log("④ 21318 公会排行 / 21319 个人排行")
    if rk.get("ok_guild"):
        log("   公会榜 %d 条 · 我的名次 %s · 最高层 %s · 今日伤害 %s"
            % (len(rk.get("guilds") or []), rk.get("my_rank"),
               rk.get("my_max_id"), _fmt_num(rk.get("my_dps"))))
        for g in (rk.get("guilds") or [])[:5]:
            log("   #%-3s %-12s 会长 %-10s 最高 %-4s 今日 %s"
                % (g.get("rank"), g.get("name"), g.get("leader"),
                   g.get("max_id"), _fmt_num(g.get("day_dps"))))
    else:
        log("   ⚠️ 21318 该数据不可用：%s" % (rk.get("error") or "无回包"))
    if rk.get("ok_person"):
        log("   个人榜 boss_id=%s · 我的名次 %s · 伤害 %s · 供奉 %s"
            % (rk.get("boss_id"), rk.get("person_rank"),
               _fmt_num(rk.get("person_dps")), rk.get("person_worship")))
        for p in (rk.get("persons") or [])[:5]:
            log("   #%-3s %-12s Lv.%-4s 战力 %-10s 总伤害 %-12s 供奉 %s"
                % (p.get("rank"), p.get("name"), p.get("lev"),
                   _fmt_num(p.get("power")), _fmt_num(p.get("dps")),
                   p.get("worship")))
    else:
        log("   ⚠️ 21319 该数据不可用：%s" % (rk.get("error") or "无回包"))

    log("=" * 72)
    log("⑤ 21303 公会宝箱")
    if ch.get("ok_chest"):
        for x in (ch.get("boxes") or []):
            log("   %s（fid=%s） × %s"
                % (x.get("name"), x.get("fid"), x.get("num")))
    else:
        log("   ⚠️ 该数据不可用：%s" % (ch.get("error") or "21303 无回包"))
    log("   13523 捐献：经验 %s 送出 %s 收到 %s 宝箱 %s 个"
        % (ch.get("donate_exp"), ch.get("day_send_num"),
           ch.get("day_recv_num"), len(ch.get("box_ids") or [])))
    log("=" * 72)
    log("命令台账：%s" % stats_line(data.get("stats") or {}))


def main(argv=None):
    """独立运行入口：登录（可选）→ 开面板 / --once 打印 / --check 自检。"""
    import argparse
    ap = argparse.ArgumentParser(
        description="公会面板（公会信息 / 公会Boss / 成员列表 / 宝箱状态，只读）")
    ap.add_argument("--acc", help="账号（默认从 all_roles.json 挑等级最高的）")
    ap.add_argument("--pwd", help="密码")
    ap.add_argument("--srv", help="区服，如 ns_471")
    ap.add_argument("--channel", default=None, help="渠道 gjx / h365 / plus18")
    ap.add_argument("--selftest", action="store_true",
                    help="不联网：假数据直接开面板看界面")
    ap.add_argument("--check", action="store_true",
                    help="无窗口自检：建面板 + 灌假数据 + 校验表格行数")
    ap.add_argument("--once", action="store_true",
                    help="不弹窗：打印五份数据（自检）")
    ap.add_argument("--replay", default="",
                    help="用录好的 systems_probe.json 回放（不进服）")
    ap.add_argument("--no-login", action="store_true",
                    help="不登录，只开空面板（验证 UI 用）")
    a = ap.parse_args(argv)

    def log(s):
        """独立运行的日志出口（直接刷 stdout，管道里也能实时看到）。"""
        print(_s(s), flush=True)

    # ---------------- --check：无窗口自检 ----------------
    if a.check:
        os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
        app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])
        w = GuildPanel(bot_getter=None, log=log)
        demo = _demo_rows()
        w.set_data(**{k: demo[k] for k in ("base", "boss", "members",
                                          "rank", "chest")})
        n_mem = w.tb_members.rowCount()
        n_g = w.tb_grank.rowCount()
        n_p = w.tb_prank.rowCount()
        n_b = w.tb_boss.rowCount()
        log("[check] 面板构造 OK")
        log("[check] 成员 %d 行 / 公会榜 %d 行 / 个人榜 %d 行 / Boss %d 行"
            % (n_mem, n_g, n_p, n_b))
        log("[check] 标题：%s" % w.lb_title.text())
        log("[check] 状态：%s" % w.lb_status.text())
        log("[check] 宝箱提示：%s" % w.lb_chest_note.text())
        problems = []
        if n_mem != len(demo["members"]):
            problems.append("成员行数不对")
        if n_g != len(demo["rank"]["guilds"]):
            problems.append("公会榜行数不对")
        if n_p != len(demo["rank"]["persons"]):
            problems.append("个人榜行数不对")
        if not w.lb_title.text().startswith("公会：那那这这"):
            problems.append("标题没填上")
        # 空态：把所有数据打成空，必须显示「该数据不可用」且不崩
        w.set_data(base={"ok": False, "error": "x"}, boss={"ok": False},
                   members=[], rank={}, chest={})
        if MSG_NA not in w.lb_base_note.text():
            problems.append("空态没提示「该数据不可用」")
        if MSG_NA not in w.lb_mem_note.text():
            problems.append("成员空态没提示")
        w.shutdown(1000)
        del app
        log("[check] %s" % ("❌ " + " / ".join(problems) if problems
                            else "✅ 全部通过"))
        return 0 if not problems else 1

    # ---------------- 拿 r（回放 / 登录 / 无）----------------
    bot = None
    r = None
    replay = a.replay
    if not replay and os.path.exists(os.path.join(HERE,
                                                  "systems_probe.json")):
        if a.once and (a.no_login or a.selftest):
            replay = os.path.join(HERE, "systems_probe.json")

    if replay:
        resp = load_probe_resp(replay)
        if not resp:
            log("[回放] %s 里没有可用的 rows/resp ⇒ 换成假数据" % replay)
        else:
            log("[回放] 载入 %d 条命令回包：%s" % (len(resp), replay))
            r = _FakeR(resp, log)
            need = [CMD_GUILD_BASE, CMD_GUILD_MEMBERS, CMD_BOSS_INFO,
                    CMD_GUILD_RANK, CMD_PERSON_RANK, CMD_GUILD_DONATE,
                    CMD_BOSS_CHEST]
            miss = [c for c in need if c not in resp]
            log("[回放] 缺：%s" % (", ".join(str(c) for c in miss) or "无"))

    if r is None and not (a.selftest or a.no_login):
        acc, pwd, srv, ch = a.acc, a.pwd, a.srv, a.channel
        if not acc:
            pick = _pick_account()
            if pick:
                acc, pwd0, srv0, ch0 = pick
                pwd = pwd or pwd0
                srv = srv or srv0
                ch = ch or ch0
                log("[登录] 自动选号 %s @%s（%s）" % (acc, srv, ch))
        if not acc or not pwd:
            log("[登录] 缺账号密码（--acc/--pwd，或先备好 account_list.json "
                "+ all_roles.json）⇒ 只能空跑")
        else:
            bot = _login(acc, pwd, srv, ch or "gjx", log)
            if bot is not None:
                import task_feature as TF
                try:
                    r = TF.make_r(bot, log)
                except Exception as e:      # noqa: BLE001
                    log("[登录] make_r 失败 %s: %s" % (type(e).__name__, e))

    # ---------------- --once：打印五份数据 ----------------
    if a.once:
        if r is not None:
            data = fetch_all(r, log=log)
            _print_data(data, log)
            return 0
        log("[once] 没有回放数据也没有 bot ⇒ 用假数据空跑（只验解析逻辑）")
        demo = _demo_rows()
        demo["stats"] = GuildPanel._guess_stats(demo)
        _print_data(demo, log)
        return 0

    # ---------------- GUI ----------------
    app = QtWidgets.QApplication.instance() or QtWidgets.QApplication(
        argv or [])
    w = GuildPanel(bot_getter=(lambda b=bot: b) if bot else None, log=log)
    w.setWindowTitle("公会面板（只读）")
    if a.selftest or r is None:
        demo = _demo_rows()
        w.set_data(**{k: demo[k] for k in ("base", "boss", "members",
                                          "rank", "chest")})
        if r is None:
            w._set_status("演示数据（未登录）。真连服请带 --acc/--pwd 运行")
    w.resize(1120, 720)
    w.show()
    w.refresh() if (r is not None and not a.selftest) else None
    return app.exec_() if app else 0


if __name__ == "__main__":
    sys.exit(main())
