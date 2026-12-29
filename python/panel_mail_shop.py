#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""panel_mail_shop"""
import os
import re
import sys
import time

# ★ 与仓内其它模块一致的路径处理（EXE 冻结环境也能用）
try:
    from paths import APP_DIR as HERE          # noqa: F401
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
_SRC_DIR = os.path.dirname(os.path.abspath(__file__))
for _p in (HERE, _SRC_DIR):
    if _p and _p not in sys.path:
        if not getattr(sys, "frozen", False):
            sys.path.insert(0, _p)

try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE windowed 下 stdout 可能是 None
except Exception:
    pass

from PyQt5 import QtCore, QtGui, QtWidgets  # noqa: E402

try:                                    # 主题（有就用，没有也能跑）
    import theme as TH
except Exception:
    TH = None

try:                                    # 道具名表（4067 条）
    import game_data as GD
except Exception:
    GD = None


# ======================================================================
# 一、常量：命令号 / 只读白名单 / 店名表
# ======================================================================
CMD_MAIL_LIST = 10800       # 邮件列表
CMD_MAIL_DETAIL = 10806     # 单封邮件详情（纯查询，不改已读）
CMD_MAIL_NOTICE = 10950     # 公告列表（本面板暂不用，留着备用）
CMD_SHOP_FIXED = 13401      # 固定商店（道具/积分/跨服冠军…）
CMD_SHOP_MYSTERY = 13403    # 神秘商店 / 杂货店 / 家园随机（货架查询）
CMD_SHOP_EVENT = 16660      # 活动商城（兑换制）
CMD_SHOP_PACKAGE = 27800    # 自选礼包（0 元购）
CMD_SHOP_GUILD = 26900      # 公会宝库（挂售制）

#: 只读白名单 —— 只允许发这些命令
READONLY_CMDS = frozenset([
    10302,              # 资产总览（部分调用方会先读一次）
    10800,              # 邮件列表
    10806,              # 邮件详情
    10950,              # 公告列表
    13401,              # 固定商店货架
    13403,              # 神秘/杂货商店货架
    13420,              # 商店刷新状态（部分区服不回）
    16660,              # 活动商城
    26900,              # 公会宝库
    27800,              # 自选礼包
])

#: 禁止命令 —— 一旦被调用立刻抛异常（领取 / 购买 / 刷新 / 删除）
FORBIDDEN_CMDS = {
    10801: "領取單封郵件附件",
    10802: "一鍵領取全部附件",
    10804: "刪除郵件",
    10805: "標記郵件已讀",
    13402: "商店購買",
    13405: "刷新商店（消耗免費次數/鑽石）",
    13407: "神秘商店購買",
    13416: "商店購買",
    16661: "活動商城兌換",
    26902: "公會寶庫購買",
    27801: "自選禮包購買",
    23501: "黑市購買",
    23502: "黑市購買",
}

#: 邮件 type 语义（mail_vo.lua）
MAIL_TYPE_NAMES = {0: "私人", 1: "系統", 2: "公告"}
#: 邮件 status 语义（mail_vo.lua）
MAIL_STATUS_NAMES = {0: "未讀", 1: "已讀", 2: "已領取"}

#: 商店 type → 店名（以 `exchange_data.data_shop_list` 为准，
#: 该表没有的取 `mall_const.MallType` 的注释）
SHOP_TYPE_NAMES = {
    1: "道具", 2: "夥伴", 3: "積分", 4: "黑市", 5: "公會", 6: "競技",
    8: "征戰", 9: "模組", 16: "探寶", 17: "段位", 18: "皮膚", 20: "僚機",
    28: "戰體", 30: "格鬥場", 31: "精英商店", 34: "跨服競技",
    35: "雜貨鋪", 36: "跨服冠軍", 37: "巔峰對決", 41: "傢俱商店",
    42: "家園寵物", 43: "家園隨機", 50: "聖羽商店", 53: "英魂商店",
    82: "秘境商店",
}

#: 实测有货的 13403 商店（type, 店名）——面板默认就查这些
SHOP_TYPES_VERIFIED = [
    (2, "夥伴"), (4, "黑市"), (9, "模組"), (16, "探寶"),
    (34, "跨服競技"), (43, "家園隨機"),
]

#: 实测回「該商城類型錯誤」的 type（仅用于报告，面板不主动发）
SHOP_TYPES_EMPTY = [1, 3, 5, 6, 8, 30, 31, 35, 41, 42, 50, 53, 82]

#: 货币别名 —— 覆盖掉客户端里叫「棄用 / 聲望」之类看不懂的名字
CURRENCY_ALIAS = {
    1: "金幣", 3: "鑽石", 4: "紅鑽", 8: "競技幣", 9: "活躍度", 10: "公會貢獻",
    11: "素體材質", 14: "友情點", 18: "抽獎積分", 20: "冠軍積分",
    21: "天梯積分", 24: "精英碎片", 25: "征戰勳章", 27: "榮譽徽章",
    29: "皮膚碎片", 30: "跨服幣", 31: "家園幣", 41: "鳳姬活躍", 42: "秘境幣",
}

#: 道具名兜底表（`game_data` 不可用时用；名字全部按客户端 item_data 核对过）
ITEM_NAME_FALLBACK = {
    1: "金幣", 2: "棄用", 3: "鑽石", 4: "紅鑽（棄用）", 5: "指揮官經驗",
    6: "英雄經驗（棄用）", 7: "派遣情報", 8: "聲望", 9: "活躍度",
    10: "公會貢獻", 11: "素體材質", 12: "成就點", 14: "友情點",
    16: "公會經驗", 18: "抽獎積分", 19: "競猜幣", 20: "冠軍積分",
    21: "天梯積分", 22: "夥伴經驗", 23: "招募積分", 24: "精英碎片",
    25: "征戰勳章", 26: "祝福值", 27: "榮譽徽章", 28: "戰鬥元件",
    29: "皮膚碎片", 30: "勇者印記", 31: "家園幣", 41: "鳳姬活躍",
    42: "秘境幣", 10001: "進階石", 10103: "競技場入場券",
    10403: "高級芯核", 10450: "芯片數據",
}

_RE_TAG = re.compile(r"<[^>]+>")


# ======================================================================
# 二、通用小工具
# ======================================================================
def _c(key, default):
    """取主题色，取不到就用默认色。"""
    try:
        return TH.C.get(key, default) if TH else default
    except Exception:
        return default


def item_name(bid, default=None):
    """道具 bid → 中文名：优先 `game_data` 名表，其次本模块兜底表。

    Args:
        bid: 道具 bid（int）。
        default: 都查不到时的返回值；None 时返回 `"道具#%d"`。

    Returns:
        str。
    """
    try:
        b = int(bid)
    except Exception:
        return default if default is not None else str(bid)
    if GD is not None:
        try:
            nm = GD.item_name(b)
            if nm:
                return nm
        except Exception:
            pass
    if b in ITEM_NAME_FALLBACK:
        return ITEM_NAME_FALLBACK[b]
    return default if default is not None else "道具#%d" % b


def currency_name(pay_type):
    """货币 id（= pay_type = 道具 bid）→ 中文名。

    Args:
        pay_type: 13403 商品里的 `pay_type` / `pay_type2`。

    Returns:
        str；0 或负数返回 `"—"`。
    """
    try:
        p = int(pay_type)
    except Exception:
        return "—"
    if p <= 0:
        return "—"
    if p in CURRENCY_ALIAS:
        return CURRENCY_ALIAS[p]
    return item_name(p, "資產#%d" % p)


def fmt_time(ts):
    """unix 时间戳 → 本地 `YYYY-MM-DD HH:MM`；0 / 非法返回 `"—"`。"""
    try:
        v = int(ts)
    except Exception:
        return "—"
    if v <= 0:
        return "—"
    try:
        return time.strftime("%Y-%m-%d %H:%M", time.localtime(v))
    except Exception:
        return "—"


def fmt_left(ts, now=None):
    """剩余时间：`3天5小時` / `已過期` / `—`。

    Args:
        ts: 到期的 unix 时间戳。
        now: 当前时间戳，None = time.time()。

    Returns:
        str。
    """
    try:
        v = int(ts)
    except Exception:
        return "—"
    if v <= 0:
        return "—"
    n = now if now is not None else time.time()
    d = v - n
    if d <= 0:
        return "已過期"
    d = int(d)
    if d >= 86400:
        return "%d天%02d小時" % (d // 86400, (d % 86400) // 3600)
    if d >= 3600:
        return "%d小時%02d分" % (d // 3600, (d % 3600) // 60)
    return "%d分%d秒" % (d // 60, d % 60)


def _int(v, default=0):
    """安全转 int（None / '' / 非数字都回默认值）。"""
    try:
        if v is None or v == "":
            return default
        return int(v)
    except Exception:
        return default


def strip_tags(text):
    """把邮件内容里的 `<div fontcolor=...>` 之类标签去掉，留纯文本。"""
    if not text:
        return ""
    return _RE_TAG.sub("", str(text)).replace("&nbsp;", " ").strip()


# ======================================================================
# 三、只读发包守卫
# ======================================================================
def send_ro(r, cmd, vals=None, secs=8.0):
    """只读发包（带白名单守卫）。

    Args:
        r: `task_feature.make_r(bot, log)` 造的对象。
        cmd: 命令号。
        vals: 请求字段 dict，None 视作 `{}`。
        secs: 收包超时秒数。

    Returns:
        服务端回包 dict；无回包返回 None。

    Raises:
        RuntimeError: `cmd` 在 `FORBIDDEN_CMDS` 里（领取/购买/刷新/删除），
            或不在 `READONLY_CMDS` 白名单里。
    """
    try:
        c = int(cmd)
    except Exception:
        raise RuntimeError("非法命令号：%r" % (cmd,))
    if c in FORBIDDEN_CMDS:
        raise RuntimeError(
            "只读面板拒绝发送 %d（%s）—— 本面板不领邮件、不购买、不刷新"
            % (c, FORBIDDEN_CMDS[c]))
    if c not in READONLY_CMDS:
        raise RuntimeError(
            "命令 %d 未在只读白名单内，拒绝发送（防止误发写操作）" % c)
    return r.send(c, vals or {}, secs=secs)


# ======================================================================
# 四、邮件：拉取 + 规整
# ======================================================================
def _split_attachments(detail):
    """从 10806 详情里拆出附件（资产 + 道具），并拼成人读字符串。

    Args:
        detail: 10806 回包 dict（或 None）。

    Returns:
        (assets, items, text)：assets / items 是规整后的 list，
        text 形如 `"鑽石×2550、高級芯核×25"`，无附件返回 `""`。
    """
    assets, items, parts = [], [], []
    if not isinstance(detail, dict):
        return assets, items, ""
    for a in (detail.get("assets") or []):
        if not isinstance(a, dict):
            continue
        lb = _int(a.get("label"))
        val = _int(a.get("val"))
        # ★ 邮件资产的 `label` 就是资产 id（= 道具 bid 编号体系），
        #   先查货币别名（更贴近客户端显示），查不到自动退回名表。
        nm = currency_name(lb) if lb > 0 else "資產"
        assets.append({"label": lb, "name": nm, "val": val})
        parts.append("%s×%s" % (nm, "{:,}".format(val)))
    for it in (detail.get("items") or []):
        if not isinstance(it, dict):
            continue
        bid = _int(it.get("base_id"))
        num = _int(it.get("quantity"), 1)
        nm = item_name(bid)
        items.append({"bid": bid, "name": nm, "num": num})
        parts.append("%s×%s" % (nm, "{:,}".format(num)))
    return assets, items, "、".join(parts)


def normalize_mail(raw, detail=None):
    """把一条 10800 原始邮件（可带 10806 详情）规整成面板用结构。

    Args:
        raw: 10800 `mail[]` 里的一条 dict。
        detail: 可选，10806 回包 dict。

    Returns:
        dict：`id / srv_id / type / type_name / subject / sender /
        send_time / time_str / time_out / time_out_str / read_time /
        status / status_name / has_items / has_item / content /
        assets / items / items_str / detail_ok / raw / detail`。
    """
    raw = raw if isinstance(raw, dict) else {}
    d = detail if isinstance(detail, dict) else {}
    src = dict(raw)
    for k, v in d.items():          # 详情覆盖列表里的字段（详情更全）
        if v not in (None, "", []):
            src[k] = v

    mid = _int(src.get("id"))
    mtype = _int(src.get("type"))
    status = _int(src.get("status"))
    has_items = _int(src.get("has_items"))
    send_time = _int(src.get("send_time"))
    time_out = _int(src.get("time_out"))
    assets, items, txt = _split_attachments(d)
    has_item = bool(has_items) or bool(assets) or bool(items)

    if txt:
        items_str = txt
    elif has_item and not detail:
        items_str = "有附件"
    elif has_item:
        items_str = "有附件（明細為空）"
    else:
        items_str = "—"

    return {
        "id": mid,
        "srv_id": src.get("srv_id") or "",
        "type": mtype,
        "type_name": MAIL_TYPE_NAMES.get(mtype, "類型%d" % mtype),
        "subject": (src.get("subject") or "").strip() or "（無標題）",
        "sender": (src.get("from_name") or "").strip() or "系統",
        "send_time": send_time,
        "time_str": fmt_time(send_time),
        "time_out": time_out,
        "time_out_str": fmt_time(time_out),
        "left_str": fmt_left(time_out) if time_out else "—",
        "read_time": _int(src.get("read_time")),
        "status": status,
        "status_name": MAIL_STATUS_NAMES.get(status, "狀態%d" % status),
        "has_items": has_items,
        "has_item": has_item,
        "content": strip_tags(d.get("content") or src.get("content") or ""),
        "assets": assets,
        "items": items,
        "items_str": items_str,
        "detail_ok": bool(d),
        "raw": raw,
        "detail": d,
    }


def fetch_mails(r, detail=False, detail_limit=25, only_with_items=False,
                log=None):
    """拉邮件列表（10800），可选再逐封拉详情（10806）补附件明细。

    Args:
        r: `task_feature.make_r(bot, log)` 造的对象。
        detail: True = 对每封邮件再发 10806 拿附件/正文（**只读**，
            实测不会把邮件标记成已读）。
        detail_limit: 最多补几封明細（防止几十封邮件把刷新拖到几十秒）。
        only_with_items: True = 只对 `has_items==1` 的邮件补明細。
        log: 可选日志回调 `log(str)`。

    Returns:
        list[dict]：按 `send_time` 倒序的邮件列表，字段见 `normalize_mail`。
        10800 无回包时返回 `[]`。
    """
    say = log if callable(log) else (lambda s: None)
    d = send_ro(r, CMD_MAIL_LIST, {}, secs=10)
    mails = (d or {}).get("mail") or []
    out = [normalize_mail(m) for m in mails if isinstance(m, dict)]
    out.sort(key=lambda x: x.get("send_time") or 0, reverse=True)
    say("10800 郵件 %d 封" % len(out))

    if not detail or not out:
        return out

    todo = [m for m in out if (m["has_item"] or not only_with_items)]
    todo = todo[:max(0, int(detail_limit))]
    if todo:
        say("10806 補明細 %d 封（只讀，不標已讀）…" % len(todo))
    for i, m in enumerate(todo):
        try:
            det = send_ro(r, CMD_MAIL_DETAIL,
                          {"id": m["id"], "srv_id": m["srv_id"]}, secs=8)
        except Exception as e:      # 单封失败不影响整体
            say("  郵件 %s 明細失敗：%s" % (m["id"], e))
            continue
        if isinstance(det, dict) and det:
            m.update(normalize_mail(m["raw"], det))
            m["detail"] = det
            m["detail_ok"] = True
    ok = sum(1 for m in out if m["detail_ok"])
    say("明細完成 %d/%d 封" % (ok, len(out)))
    return out


def mail_summary(mails):
    """统计邮件：总数 / 未读 / 有附件 / 已领取。

    Args:
        mails: `fetch_mails` 返回的 list。

    Returns:
        dict：`{total, unread, with_item, claimed}`。
    """
    mails = mails or []
    return {
        "total": len(mails),
        "unread": sum(1 for m in mails if m.get("status") == 0),
        "with_item": sum(1 for m in mails if m.get("has_item")),
        "claimed": sum(1 for m in mails if m.get("status") == 2),
    }


# ======================================================================
# 五、商店：货架拉取 + 规整
# ======================================================================
def _limit_text(goods):
    """把 13403 商品的四种限购字段拼成人读文案。

    Returns:
        str：如 `"限1"` / `"日3"` / `"週3"` / `"月1"`，都不限返回 `"—"`。
    """
    c = _int(goods.get("limit_count"))
    dd = _int(goods.get("limit_day"))
    dw = _int(goods.get("limit_week"))
    dm = _int(goods.get("limit_month"))
    if c:
        return "限%d" % c
    if dd:
        return "日%d" % dd
    if dw:
        return "週%d" % dw
    if dm:
        return "月%d" % dm
    return "—"


def normalize_shop_item(goods, shop_id=0, shop_name="", cmd=0):
    """把 13403 的一条商品规整成统一结构。

    Args:
        goods: 13403 `item_list[]` 里的一条 dict。
        shop_id: 所属商店 type。
        shop_name: 所属商店名。
        cmd: 来源命令号（13403 / 13401 / 16660 / 27800 / 26900）。

    Returns:
        dict：`bid / name / num / price / price_pay / currency /
        currency_id / limit / bought / desc / order / gtype / score /
        shop_id / shop_name / cmd`。
    """
    g = goods if isinstance(goods, dict) else {}
    bid = _int(g.get("item_id"))
    num = _int(g.get("item_num"), 1)
    price = _int(g.get("price"))
    disc = _int(g.get("discount"))
    # ★ 实测：discount 是实付价（blackshop 的「扣 discount 价」印证），
    #   0 或 >= 原价 时视为没有折扣。
    pay = disc if 0 < disc < price else price
    pid = _int(g.get("pay_type"))
    note = []
    if 0 < disc < price and price > 0:
        note.append("%d折" % max(1, int(round(pay * 10.0 / price))))
    if g.get("item_desc"):
        note.append(str(g["item_desc"]))
    return {
        "bid": bid,
        "name": item_name(bid),
        "num": num,
        "price": price,
        "price_pay": pay,
        "currency": currency_name(pid),
        "currency_id": pid,
        "limit": _limit_text(g),
        "bought": _int(g.get("has_buy")),
        "desc": " · ".join([x for x in note if x]),
        "order": _int(g.get("order")),
        "gtype": _int(g.get("type")),
        "score": _int(g.get("score")),
        "shop_id": shop_id,
        "shop_name": shop_name,
        "cmd": cmd,
    }


def _norm_goods_list(raw_items, shop_id, shop_name, cmd):
    """批量规整一条 `item_list`。"""
    return [normalize_shop_item(x, shop_id, shop_name, cmd)
            for x in (raw_items or []) if isinstance(x, dict)]


def _shop_entry(shop_id, name, cmd, param, resp, items, note=""):
    """组装一个商店 dict（统一字段，空的也返回，方便面板显示「無貨」）。"""
    r = resp if isinstance(resp, dict) else {}
    return {
        "shop_id": shop_id,
        "name": name,
        "cmd": cmd,
        "param": param,
        "ok": bool(r) and (r.get("code", 1) in (0, 1)) and bool(items),
        "code": _int(r.get("code"), -1) if r else -1,
        "msg": r.get("msg") or "",
        "free_count": _int(r.get("free_count")),
        "count": _int(r.get("count")),
        "num": _int(r.get("num")),
        "refresh_time": _int(r.get("refresh_time")),
        "items": items,
        "note": note,
    }


def fetch_shops(r, types=None, include_events=True, log=None):
    """探查并拉取所有能查到的商店货架（**纯查询，不发任何购买命令**）。

    做法：
      ① 对 `types`（默认 `SHOP_TYPES_VERIFIED` 6 家）逐家发 13403，
         有 `item_list` 就收；
      ② `include_events=True` 时再补三条只读查询：
         16660 活动商城 / 27800 自选礼包 / 26900 公会宝库。

    Args:
        r: `task_feature.make_r(bot, log)` 造的对象。
        types: 可选 `[(type, 店名)]`；None = 用实测有货的 6 家。
        include_events: 是否补 16660 / 27800 / 26900。
        log: 可选日志回调。

    Returns:
        list[dict]：`[{shop_id, name, cmd, ok, items:[…], free_count,
        num, refresh_time, note}]` —— 只有真的拿到商品的商店才在列表里；
        商家回了「類型錯誤」的直接跳过（记在 log 里）。
    """
    say = log if callable(log) else (lambda s: None)
    shops = []
    pairs = list(types) if types is not None else list(SHOP_TYPES_VERIFIED)
    err = 0
    for tid, tname in pairs:
        try:
            resp = send_ro(r, CMD_SHOP_MYSTERY, {"type": int(tid)}, secs=8)
        except Exception as e:
            say("  13403 type=%s 失敗：%s" % (tid, e))
            continue
        goods = (resp or {}).get("item_list") or []
        if goods:
            items = _norm_goods_list(goods, int(tid), tname, CMD_SHOP_MYSTERY)
            shops.append(_shop_entry(int(tid), tname, CMD_SHOP_MYSTERY,
                                     {"type": int(tid)}, resp, items))
            say("  13403 type=%s %s → %d 件商品" % (tid, tname, len(items)))
        else:
            err += 1
    if err:
        say("  另有 %d 個商店 type 無貨/類型錯誤（已跳過）" % err)

    if not include_events:
        return shops

    # ---- 16660 活动商城（兑换制：付出 expend_id，换 item_list） ----
    try:
        resp = send_ro(r, CMD_SHOP_EVENT, {}, secs=8)
        items = []
        for ex in ((resp or {}).get("holiday_exchanges") or []):
            if not isinstance(ex, dict):
                continue
            ename = ex.get("exchange_name") or "活動兌換"
            for g in (ex.get("exchange_list") or []):
                if not isinstance(g, dict):
                    continue
                reward = (g.get("item_list") or [{}])
                reward = reward[0] if isinstance(reward[0], dict) else {}
                bid = _int(reward.get("bid"))
                items.append({
                    "bid": bid,
                    "name": ex.get("aim_str") or item_name(bid),
                    "num": _int(reward.get("num"), 1),
                    "price": _int(g.get("expend_num")),
                    "price_pay": _int(g.get("expend_num")),
                    "currency": item_name(_int(g.get("expend_id")),
                                          "兌換券"),
                    "currency_id": _int(g.get("expend_id")),
                    "limit": ("限%d" % _int(g.get("limit_buy"))
                              if _int(g.get("limit_buy")) else "—"),
                    "bought": _int(g.get("buy_count")),
                    "desc": ename,
                    "order": _int(g.get("aim")),
                    "gtype": 0,
                    "score": 0,
                    "shop_id": 16660,
                    "shop_name": "活動商城",
                    "cmd": CMD_SHOP_EVENT,
                })
        if items:
            shops.append(_shop_entry(16660, "活動商城", CMD_SHOP_EVENT, {},
                                     resp, items, note="兌換制（付兌換券）"))
            say("  16660 活動商城 → %d 件" % len(items))
    except Exception as e:
        say("  16660 失敗：%s" % e)

    # ---- 27800 自选礼包（0 元购，人民币/礼包价） ----
    try:
        resp = send_ro(r, CMD_SHOP_PACKAGE, {}, secs=8)
        items = []
        for g in ((resp or {}).get("list") or []):
            if not isinstance(g, dict):
                continue
            awards = []
            for a in (g.get("award_list") or []):
                if isinstance(a, dict):
                    awards.append("%s×%s" % (item_name(_int(a.get("item_id"))),
                                             "{:,}".format(_int(a.get("item_num")))))
            items.append({
                "bid": _int(g.get("id")),
                "name": g.get("res_name") or "禮包#%s" % g.get("id"),
                "num": 1,
                "price": _int(g.get("original_price")),
                "price_pay": _int(g.get("price")),
                "currency": "充值(¥)",
                "currency_id": 0,
                "limit": ("限%d" % _int(g.get("limit_num"))
                          if _int(g.get("limit_num")) else "—"),
                "bought": _int(g.get("buy_num")),
                "desc": "、".join(awards[:6]),
                "order": _int(g.get("rank")),
                "gtype": 0,
                "score": 0,
                "shop_id": 27800,
                "shop_name": "自選禮包",
                "cmd": CMD_SHOP_PACKAGE,
            })
        if items:
            shops.append(_shop_entry(27800, "自選禮包", CMD_SHOP_PACKAGE, {},
                                     resp, items, note="充值禮包（不可購買）"))
            say("  27800 自選禮包 → %d 件" % len(items))
    except Exception as e:
        say("  27800 失敗：%s" % e)

    # ---- 26900 公会宝库（挂售制：score = 宝库积分） ----
    try:
        resp = send_ro(r, CMD_SHOP_GUILD, {}, secs=8)
        items = []
        for g in ((resp or {}).get("item_list") or []):
            if not isinstance(g, dict):
                continue
            items.append({
                "bid": _int(g.get("base_id")),
                "name": item_name(_int(g.get("base_id"))),
                "num": _int(g.get("num"), 1),
                "price": _int(g.get("score")),
                "price_pay": _int(g.get("score")),
                "currency": "寶庫積分",
                "currency_id": 0,
                "limit": "—",
                "bought": 0,
                "desc": "",
                "order": _int(g.get("id")),
                "gtype": 0,
                "score": _int(g.get("score")),
                "shop_id": 26900,
                "shop_name": "公會寶庫",
                "cmd": CMD_SHOP_GUILD,
            })
        if items:
            shops.append(_shop_entry(26900, "公會寶庫", CMD_SHOP_GUILD, {},
                                     resp, items, note="公會成員挂售"))
            say("  26900 公會寶庫 → %d 件" % len(items))
    except Exception as e:
        say("  26900 失敗：%s" % e)

    return shops


def shop_summary(shops):
    """统计商店：店数 / 商品件数 / 其中打折件数。

    Args:
        shops: `fetch_shops` 返回的 list。

    Returns:
        dict：`{shops, items, discounted}`。
    """
    shops = shops or []
    total = sum(len(s.get("items") or []) for s in shops)
    disc = sum(1 for s in shops for it in (s.get("items") or [])
               if it.get("price_pay") != it.get("price"))
    return {"shops": len(shops), "items": total, "discounted": disc}


# ======================================================================
# 六、后台拉数线程
# ======================================================================
class _FetchWorker(QtCore.QThread):
    """后台拉数据线程（10800/10806 + 13403 一串 RTT，不能塞在 UI 线程里）。"""

    fetched = QtCore.pyqtSignal(object, object)   # (mails, shops)
    failed = QtCore.pyqtSignal(str)
    logged = QtCore.pyqtSignal(str)

    def __init__(self, bot, log=None, mail_detail=True, include_events=True,
                 parent=None):
        """记住 bot 与选项；真正的发包都在 `run()` 里。"""
        super(_FetchWorker, self).__init__(parent)
        self._bot = bot
        self._log = log
        self._mail_detail = bool(mail_detail)
        self._include_events = bool(include_events)

    def _say(self, msg):
        """往面板状态栏丢一行（线程安全）。"""
        self.logged.emit(str(msg))
        if callable(self._log):
            try:
                self._log(str(msg))
            except Exception:
                pass

    def run(self):
        """线程体：make_r → 10800(+10806) → 13403 族 → emit 结果。"""
        try:
            import task_feature as TF
        except Exception as e:
            self.failed.emit("導入 task_feature 失敗：%s" % e)
            return
        if self._bot is None:
            self.failed.emit("沒有可用的 bot（未登錄 / 未連接）")
            return
        try:
            r = TF.make_r(self._bot, self._say)
            mails = fetch_mails(r, detail=self._mail_detail, log=self._say)
            self._say("開始探查商店（13403 族，只讀）…")
            shops = fetch_shops(r, include_events=self._include_events,
                                log=self._say)
            self.fetched.emit(mails, shops)
        except Exception as e:
            self.failed.emit("%s: %s" % (type(e).__name__, e))


# ======================================================================
# 七、表格辅助：可数值排序的单元格
# ======================================================================
class _NumItem(QtWidgets.QTableWidgetItem):
    """带数值排序键的表格单元（避免「10」排在「9」前面）。"""

    def __init__(self, text, key=0):
        """text 显示文本；key 排序用的数值。"""
        super(_NumItem, self).__init__(str(text))
        self._key = key
        self.setTextAlignment(QtCore.Qt.AlignRight | QtCore.Qt.AlignVCenter)

    def __lt__(self, other):
        """比较排序键；对方没有键就退回字符串比较。"""
        try:
            return self._key < other._key
        except Exception:
            return super(_NumItem, self).__lt__(other)


def _mk_table(headers, parent=None):
    """造一个统一样式的只读 `QTableWidget`。"""
    t = QtWidgets.QTableWidget(0, len(headers), parent)
    t.setHorizontalHeaderLabels(headers)
    t.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
    t.setSelectionMode(QtWidgets.QAbstractItemView.SingleSelection)
    t.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
    t.setAlternatingRowColors(True)
    t.setSortingEnabled(True)
    t.verticalHeader().setVisible(False)
    t.setWordWrap(False)
    hh = t.horizontalHeader()
    hh.setStretchLastSection(False)
    hh.setHighlightSections(False)
    return t


# ======================================================================
# 八、邮件详情弹窗
# ======================================================================
class MailDetailDialog(QtWidgets.QDialog):
    """单封邮件详情：正文 + 附件清单 + 原始 JSON（全部只读）。"""

    def __init__(self, mail, parent=None):
        """mail 是 `normalize_mail` 出来的 dict。"""
        super(MailDetailDialog, self).__init__(parent)
        self._mail = mail or {}
        m = self._mail
        self.setWindowTitle("郵件詳情 — %s" % (m.get("subject") or ""))
        self.resize(720, 560)
        lay = QtWidgets.QVBoxLayout(self)
        lay.setContentsMargins(12, 12, 12, 10)
        lay.setSpacing(8)

        head = QtWidgets.QLabel(
            "<b>%s</b><br>郵件 #%s ｜ 發件人：%s ｜ %s ｜ %s ｜ 狀態：%s"
            "<br>到期：%s（%s）"
            % (m.get("subject") or "（無標題）",
               m.get("id"), m.get("sender") or "—",
               m.get("type_name") or "—", m.get("time_str") or "—",
               m.get("status_name") or "—",
               m.get("time_out_str") or "—", m.get("left_str") or "—"))
        head.setTextFormat(QtCore.Qt.RichText)
        head.setWordWrap(True)
        lay.addWidget(head)

        lay.addWidget(QtWidgets.QLabel("正文："))
        body = QtWidgets.QPlainTextEdit(self)
        body.setReadOnly(True)
        body.setPlainText(m.get("content") or "（無正文 / 未拉明細）")
        lay.addWidget(body, 3)

        lay.addWidget(QtWidgets.QLabel("附件（%d 項）："
                                       % (len(m.get("assets") or [])
                                          + len(m.get("items") or []))))
        att = QtWidgets.QTableWidget(0, 3, self)
        att.setHorizontalHeaderLabels(["類型", "名稱", "數量"])
        att.verticalHeader().setVisible(False)
        att.setEditTriggers(QtWidgets.QAbstractItemView.NoEditTriggers)
        att.setSelectionBehavior(QtWidgets.QAbstractItemView.SelectRows)
        att.horizontalHeader().setStretchLastSection(True)
        rows = [("資產", a.get("name"), a.get("val"))
                for a in (m.get("assets") or [])]
        rows += [("道具", i.get("name"), i.get("num"))
                 for i in (m.get("items") or [])]
        att.setRowCount(len(rows))
        for i, (kind, nm, num) in enumerate(rows):
            att.setItem(i, 0, QtWidgets.QTableWidgetItem(str(kind)))
            att.setItem(i, 1, QtWidgets.QTableWidgetItem(str(nm or "—")))
            att.setItem(i, 2, _NumItem("{:,}".format(_int(num)), _int(num)))
        att.resizeColumnsToContents()
        lay.addWidget(att, 2)

        box = QtWidgets.QGroupBox("原始回包（10800 + 10806）")
        bl = QtWidgets.QVBoxLayout(box)
        raw = QtWidgets.QPlainTextEdit(box)
        raw.setReadOnly(True)
        import json as _json
        try:
            txt = _json.dumps({"list": m.get("raw"), "detail": m.get("detail")},
                              ensure_ascii=False, indent=1)
        except Exception:
            txt = str(m.get("raw"))
        raw.setPlainText(txt)
        bl.addWidget(raw)
        lay.addWidget(box, 2)

        btns = QtWidgets.QDialogButtonBox(QtWidgets.QDialogButtonBox.Close, self)
        btns.rejected.connect(self.reject)
        btns.clicked.connect(self.accept)
        lay.addWidget(btns)


# ======================================================================
# 九、主面板
# ======================================================================
class MailShopPanel(QtWidgets.QWidget):
    """邮件 + 商店查询面板（只读）。

    Tab1 邮件：标题 | 发件人 | 时间 | 附件（双击看详情）
    Tab2 商店：店名下拉 + 商品表（名称/数量/原价/实付/货币/限购/已购/备注）
    """

    COL_MAIL = ["標題", "發件人", "時間", "附件"]
    COL_SHOP = ["商品", "數量", "原價", "實付", "貨幣", "限購", "已購", "備註"]

    def __init__(self, bot_getter=None, parent=None, log=None):
        """建面板。

        Args:
            bot_getter: 可调用对象，返回 bot（或直接给 bot 对象）；可为 None。
            parent: 父控件。
            log: 可选日志回调 `log(str)`。
        """
        super(MailShopPanel, self).__init__(parent)
        self._bot_getter = bot_getter
        self._bot = None
        self._log = log
        self._worker = None
        self._mails = []
        self._shops = []
        self._shop_items = []          # 当前下拉选中的商品行
        self._build_ui()
        self._apply_theme()

    # ---------------- UI ----------------
    def _build_ui(self):
        """搭界面（顶栏 + 两个 Tab + 底部状态条）。"""
        root = QtWidgets.QVBoxLayout(self)
        root.setContentsMargins(8, 8, 8, 6)
        root.setSpacing(6)

        # 顶栏
        top = QtWidgets.QHBoxLayout()
        self.lb_title = QtWidgets.QLabel("📬 郵件 + 商店查詢（只讀）")
        f = self.lb_title.font()
        f.setPointSize(12)
        f.setBold(True)
        self.lb_title.setFont(f)
        top.addWidget(self.lb_title)
        top.addStretch(1)
        self.lb_who = QtWidgets.QLabel("未登錄")
        top.addWidget(self.lb_who)
        self.btn_refresh = QtWidgets.QPushButton("刷新 (F5)")
        self.btn_refresh.clicked.connect(self.refresh)
        top.addWidget(self.btn_refresh)
        root.addLayout(top)

        # 统计条
        self.lb_stat = QtWidgets.QLabel("—")
        self.lb_stat.setStyleSheet("color:%s;font-size:11px;"
                                   % _c("text_dim", "#8b949e"))
        root.addWidget(self.lb_stat)

        # Tab
        self.tabs = QtWidgets.QTabWidget(self)
        self.tabs.addTab(self._build_mail_tab(), "郵件")
        self.tabs.addTab(self._build_shop_tab(), "商店查詢")
        root.addWidget(self.tabs, 1)

        # 底部
        self.lb_status = QtWidgets.QLabel("就緒（只讀：不領取、不購買、不刷新商店）")
        self.lb_status.setStyleSheet("color:%s;font-size:11px;"
                                     % _c("text_dim", "#8b949e"))
        root.addWidget(self.lb_status)

        sc = QtWidgets.QShortcut(QtGui.QKeySequence("F5"), self)
        sc.activated.connect(self.refresh)

    def _build_mail_tab(self):
        """邮件页：搜索框 + 四列表格。"""
        w = QtWidgets.QWidget(self)
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(0, 6, 0, 0)
        v.setSpacing(6)

        bar = QtWidgets.QHBoxLayout()
        bar.addWidget(QtWidgets.QLabel("搜索："))
        self.ed_mail = QtWidgets.QLineEdit()
        self.ed_mail.setPlaceholderText("標題 / 發件人 / 附件名 / 郵件 id……")
        self.ed_mail.setClearButtonEnabled(True)
        self.ed_mail.textChanged.connect(lambda _s: self._fill_mail_table())
        bar.addWidget(self.ed_mail, 1)
        v.addLayout(bar)

        self.tb_mail = _mk_table(self.COL_MAIL, w)
        self.tb_mail.setSortingEnabled(False)
        self.tb_mail.doubleClicked.connect(self._on_mail_dblclick)
        self.tb_mail.itemSelectionChanged.connect(self._on_mail_select)
        v.addWidget(self.tb_mail, 1)
        return w

    def _build_shop_tab(self):
        """商店页：店名下拉 + 搜索 + 货架表格。"""
        w = QtWidgets.QWidget(self)
        v = QtWidgets.QVBoxLayout(w)
        v.setContentsMargins(0, 6, 0, 0)
        v.setSpacing(6)

        bar = QtWidgets.QHBoxLayout()
        bar.addWidget(QtWidgets.QLabel("商店："))
        self.cb_shop = QtWidgets.QComboBox()
        self.cb_shop.setMinimumWidth(220)
        self.cb_shop.currentIndexChanged.connect(
            lambda _i: self._fill_shop_table())
        bar.addWidget(self.cb_shop)
        bar.addSpacing(8)
        bar.addWidget(QtWidgets.QLabel("搜索："))
        self.ed_shop = QtWidgets.QLineEdit()
        self.ed_shop.setPlaceholderText("商品名 / 商品 id……")
        self.ed_shop.setClearButtonEnabled(True)
        self.ed_shop.textChanged.connect(lambda _s: self._fill_shop_table())
        bar.addWidget(self.ed_shop, 1)
        v.addLayout(bar)

        self.lb_shop_note = QtWidgets.QLabel("—")
        self.lb_shop_note.setStyleSheet("color:%s;font-size:11px;"
                                        % _c("text_dim", "#8b949e"))
        v.addWidget(self.lb_shop_note)

        self.tb_shop = _mk_table(self.COL_SHOP, w)
        self.tb_shop.setSortingEnabled(False)
        v.addWidget(self.tb_shop, 1)
        return w

    def _apply_theme(self):
        """套主题色（theme 模块缺失就保持默认）。"""
        if TH is None:
            return
        try:
            TH.apply(QtWidgets.QApplication.instance())
        except Exception:
            pass

    # ---------------- 数据入口 ----------------
    def set_bot(self, bot):
        """直接塞一个 bot（等价于 bot_getter 返回它）。"""
        self._bot = bot
        self._update_who()

    def set_data(self, mails, shops):
        """直接灌数据（离线 / 回放 / 演示用，不发包）。

        Args:
            mails: `fetch_mails` 结构或 `normalize_mail` 结构均可。
            shops: `fetch_shops` 结构。
        """
        self._mails = [normalize_mail(m.get("raw") or m, m.get("detail"))
                       if isinstance(m, dict) else normalize_mail({})
                       for m in (mails or [])]
        self._mails.sort(key=lambda x: x.get("send_time") or 0, reverse=True)
        self._shops = list(shops or [])
        self._fill_mail_table()
        self._fill_shop_combo()
        self._update_stat()

    def refresh(self):
        """刷新邮件 + 商店（后台线程，不卡界面）。"""
        bot = self._resolve_bot()
        if bot is None:
            self._status("沒有可用的 bot：請先登錄，或用 set_data() 灌演示數據")
            return
        if self._worker is not None and self._worker.isRunning():
            self._status("已在刷新中，請稍候…")
            return
        self.btn_refresh.setEnabled(False)
        self._status("正在拉取郵件 + 探查商店（只讀）…")
        w = _FetchWorker(bot, log=self._log, mail_detail=True,
                         include_events=True, parent=self)
        w.fetched.connect(self._on_fetched)
        w.failed.connect(self._on_failed)
        w.logged.connect(self._status)
        w.finished.connect(self._on_worker_done)
        self._worker = w
        w.start()

    def stop(self, msec=3000):
        """退出前收掉后台线程（避免 QThread 析构 abort）。"""
        w = self._worker
        if w is not None and w.isRunning():
            try:
                w.requestInterruption()
                w.wait(msec)
            except Exception:
                pass
        self._worker = None

    # ---------------- 内部 ----------------
    def _resolve_bot(self):
        """取 bot：优先 set_bot 塞进来的，其次 bot_getter()。"""
        if self._bot is not None:
            return self._bot
        g = self._bot_getter
        if callable(g):
            try:
                self._bot = g()
            except Exception:
                self._bot = None
        elif g is not None:
            self._bot = g
        return self._bot

    def _update_who(self):
        """顶栏显示 角色名 @ 区服（取不到就说「已連接」）。"""
        bot = self._bot
        if bot is None:
            self.lb_who.setText("未登錄")
            return
        role = getattr(bot, "role", None) or {}
        name = role.get("name") if isinstance(role, dict) else None
        srv = role.get("srv_id") if isinstance(role, dict) else None
        if name:
            self.lb_who.setText("%s @%s" % (name, srv or "?"))
        else:
            self.lb_who.setText("已連接")

    def _status(self, msg):
        """底部状态栏写一行。"""
        self.lb_status.setText(str(msg))

    def _on_fetched(self, mails, shops):
        """线程回调：数据到了就灌表。"""
        self._mails = list(mails or [])
        self._shops = list(shops or [])
        self._fill_mail_table()
        self._fill_shop_combo()
        self._update_stat()
        ms = mail_summary(self._mails)
        ss = shop_summary(self._shops)
        self._status("完成：郵件 %d 封（未讀 %d / 有附件 %d）· 商店 %d 家 / 商品 %d 件"
                     % (ms["total"], ms["unread"], ms["with_item"],
                        ss["shops"], ss["items"]))

    def _on_failed(self, msg):
        """线程回调：失败就把原因贴到状态栏。"""
        self._status("刷新失敗：%s" % msg)

    def _on_worker_done(self):
        """线程结束：恢复按钮。"""
        self.btn_refresh.setEnabled(True)
        self._worker = None

    def _update_stat(self):
        """更新顶部统计条。"""
        ms = mail_summary(self._mails)
        ss = shop_summary(self._shops)
        self.lb_stat.setText(
            "郵件 %d 封（未讀 %d · 有附件 %d · 已領 %d）　|　"
            "商店 %d 家 / 商品 %d 件（打折 %d）"
            % (ms["total"], ms["unread"], ms["with_item"], ms["claimed"],
               ss["shops"], ss["items"], ss["discounted"]))

    def _fill_mail_table(self):
        """按搜索词重填邮件表（4 列，全部只读）。"""
        kw = (self.ed_mail.text() or "").strip().lower()
        rows = []
        for m in self._mails:
            blob = " ".join([str(m.get("subject") or ""),
                             str(m.get("sender") or ""),
                             str(m.get("items_str") or ""),
                             str(m.get("id") or "")]).lower()
            if kw and kw not in blob:
                continue
            rows.append(m)
        t = self.tb_mail
        t.setSortingEnabled(False)
        t.setRowCount(len(rows))
        for i, m in enumerate(rows):
            it0 = QtWidgets.QTableWidgetItem(str(m.get("subject") or ""))
            it0.setToolTip("%s\n%s" % (m.get("subject") or "",
                                       m.get("content") or ""))
            it0.setData(QtCore.Qt.UserRole, m)
            t.setItem(i, 0, it0)
            t.setItem(i, 1, QtWidgets.QTableWidgetItem(str(m.get("sender"))))
            t.setItem(i, 2, _NumItem(m.get("time_str") or "—",
                                     _int(m.get("send_time"))))
            it3 = QtWidgets.QTableWidgetItem(str(m.get("items_str") or "—"))
            it3.setToolTip("狀態：%s　到期：%s（%s）"
                           % (m.get("status_name"), m.get("time_out_str"),
                              m.get("left_str")))
            t.setItem(i, 3, it3)
        t.resizeColumnsToContents()
        hh = t.horizontalHeader()
        try:
            hh.setSectionResizeMode(0, QtWidgets.QHeaderView.Stretch)
            hh.setSectionResizeMode(1, QtWidgets.QHeaderView.ResizeToContents)
            hh.setSectionResizeMode(2, QtWidgets.QHeaderView.ResizeToContents)
            hh.setSectionResizeMode(3, QtWidgets.QHeaderView.Interactive)
        except Exception:
            pass
        t.setSortingEnabled(True)

    def _fill_shop_combo(self):
        """重填商店下拉（保留当前选择）。"""
        cur = self.cb_shop.currentData()
        self.cb_shop.blockSignals(True)
        self.cb_shop.clear()
        for s in self._shops:
            nm = "%s（%d 件）" % (s.get("name") or "商店", len(s.get("items") or []))
            self.cb_shop.addItem(nm, s)
        self.cb_shop.blockSignals(False)
        if cur is not None:
            for i in range(self.cb_shop.count()):
                d = self.cb_shop.itemData(i)
                if isinstance(d, dict) and d.get("shop_id") == cur.get("shop_id"):
                    self.cb_shop.setCurrentIndex(i)
                    break
        self._fill_shop_table()

    def _fill_shop_table(self):
        """按当前商店 + 搜索词重填商品表（8 列，只读）。"""
        shop = self.cb_shop.currentData() if self.cb_shop.count() else None
        items = (shop or {}).get("items") or []
        kw = (self.ed_shop.text() or "").strip().lower()
        if kw:
            items = [it for it in items
                     if kw in str(it.get("name") or "").lower()
                     or kw in str(it.get("bid") or "")]
        self._shop_items = items
        t = self.tb_shop
        t.setSortingEnabled(False)
        t.setRowCount(len(items))
        for i, it in enumerate(items):
            t.setItem(i, 0, QtWidgets.QTableWidgetItem(str(it.get("name") or "")))
            t.setItem(i, 1, _NumItem("{:,}".format(_int(it.get("num"))),
                                     _int(it.get("num"))))
            t.setItem(i, 2, _NumItem("{:,}".format(_int(it.get("price"))),
                                     _int(it.get("price"))))
            t.setItem(i, 3, _NumItem("{:,}".format(_int(it.get("price_pay"))),
                                     _int(it.get("price_pay"))))
            t.setItem(i, 4, QtWidgets.QTableWidgetItem(str(it.get("currency") or "—")))
            t.setItem(i, 5, QtWidgets.QTableWidgetItem(str(it.get("limit") or "—")))
            t.setItem(i, 6, _NumItem(str(_int(it.get("bought"))),
                                     _int(it.get("bought"))))
            t.setItem(i, 7, QtWidgets.QTableWidgetItem(str(it.get("desc") or "")))
        t.resizeColumnsToContents()
        try:
            t.horizontalHeader().setSectionResizeMode(
                0, QtWidgets.QHeaderView.Stretch)
        except Exception:
            pass
        t.setSortingEnabled(True)
        self._update_shop_note(shop, len(items))

    def _update_shop_note(self, shop, shown):
        """商店页那行小字：刷新次数 / 剩余件数 / 备注。"""
        if not shop:
            self.lb_shop_note.setText(
                "未探明商店數據（13403 未回包 / 本號所有商店無貨）")
            return
        bits = []
        if shop.get("free_count"):
            bits.append("免費刷新剩 %d" % shop["free_count"])
        if shop.get("num"):
            bits.append("本輪 %d 件" % shop["num"])
        if shop.get("refresh_time"):
            bits.append("下次刷新 %s" % fmt_time(shop["refresh_time"]))
        bits.append("顯示 %d 件" % shown)
        if shop.get("note"):
            bits.append(shop["note"])
        self.lb_shop_note.setText(" · ".join(bits))

    def _on_mail_select(self):
        """选中邮件时在状态栏提示状态（不点也看得到已读/附件）。"""
        r = self.tb_mail.currentRow()
        if r < 0:
            return
        it = self.tb_mail.item(r, 0)
        m = it.data(QtCore.Qt.UserRole) if it else None
        if isinstance(m, dict):
            self._status("郵件 #%s ｜ %s ｜ %s ｜ 到期 %s（%s）"
                         % (m.get("id"), m.get("status_name"),
                            m.get("type_name"), m.get("time_out_str"),
                            m.get("left_str")))

    def _on_mail_dblclick(self, index):
        """双击邮件 → 打开详情弹窗。"""
        if index is None:
            return
        it = self.tb_mail.item(index.row(), 0)
        m = it.data(QtCore.Qt.UserRole) if it else None
        if not isinstance(m, dict):
            return
        try:
            MailDetailDialog(m, self).exec_()
        except Exception as e:
            self._status("打開詳情失敗：%s" % e)


# ======================================================================
# 十、演示数据 / 登录 / 自检 / 入口
# ======================================================================
def demo_data():
    """造一份演示数据（不联网），用于 `python panel_mail_shop.py` 直看 UI。

    Returns:
        (mails, shops)：结构与 `fetch_mails` / `fetch_shops` 一致。
    """
    now = int(time.time())
    raw = [
        {"id": 342117, "srv_id": "ns_472", "type": 1, "from_name": "",
         "subject": "公會副本Boss傷害排行獎勵", "send_time": now - 3600,
         "read_time": 0, "time_out": now + 86400 * 3, "status": 0,
         "has_items": 1},
        {"id": 341853, "srv_id": "ns_472", "type": 1, "from_name": "",
         "subject": "綜合試煉排行榜每日結算獎勵", "send_time": now - 7200,
         "read_time": 0, "time_out": now + 86400 * 5, "status": 0,
         "has_items": 1},
        {"id": 341700, "srv_id": "ns_472", "type": 2, "from_name": "運營",
         "subject": "版本更新補償", "send_time": now - 86400,
         "read_time": now - 80000, "time_out": now + 86400 * 7, "status": 1,
         "has_items": 0},
    ]
    det = {
        342117: {"content": "尊敬的指揮官！恭喜您所在的公會戰勝了副本第85章Boss，"
                            "您的傷害排名第13，獲得了如下的獎勵！",
                 "assets": [{"label": 10, "val": 2550}], "items": []},
        341853: {"content": "綜合試煉每日結算，感謝參與。",
                 "assets": [],
                 "items": [{"base_id": 10403, "quantity": 25},
                           {"base_id": 3, "quantity": 300}]},
    }
    mails = [normalize_mail(m, det.get(m["id"])) for m in raw]

    def _goods(bid, num, price, pid, disc=0, lim=1, bought=0, desc=""):
        """造一条 13403 商品原始 dict。"""
        return {"item_id": bid, "item_num": num, "order": 1, "price": price,
                "type": 3, "pay_type": pid, "has_buy": bought,
                "limit_count": lim, "limit_day": 0, "limit_week": 0,
                "limit_month": 0, "discount_type": 5 if disc else 0,
                "discount": disc, "main_attr": [], "pay_type2": 0,
                "price2": 0, "score": 0, "item_desc": desc}

    shops = [
        {"shop_id": 4, "name": "黑市", "cmd": 13403, "param": {"type": 4},
         "ok": True, "free_count": 4, "count": 0, "num": 6,
         "refresh_time": now + 600, "note": "",
         "items": _norm_goods_list([
             _goods(10001, 1000, 1000, 3, 500),
             _goods(10452, 5, 2500, 3, 1250),
             _goods(27901, 50, 5000, 11),
         ], 4, "黑市", 13403)},
        {"shop_id": 34, "name": "跨服競技", "cmd": 13403, "param": {"type": 34},
         "ok": True, "free_count": 1, "count": 0, "num": 10,
         "refresh_time": 0, "note": "",
         "items": _norm_goods_list([
             _goods(37005, 1, 4000, 30, lim=0),
             _goods(28903, 3, 1200, 30, lim=0),
         ], 34, "跨服競技", 13403)},
        {"shop_id": 16660, "name": "活動商城", "cmd": 16660, "param": {},
         "ok": True, "free_count": 0, "count": 0, "num": 9,
         "refresh_time": 0, "note": "兌換制（付兌換券）",
         "items": [{"bid": 113013, "name": "緋櫻S型", "num": 1, "price": 180,
                    "price_pay": 180, "currency": "僚機兌換碎片",
                    "currency_id": 713805, "limit": "限5", "bought": 0,
                    "desc": "僚機兌換", "order": 2, "gtype": 0, "score": 0,
                    "shop_id": 16660, "shop_name": "活動商城", "cmd": 16660}]},
    ]
    return mails, shops


def login_bot(account, password, srv="ns_472", channel=None, log=print):
    """登录并进服，返回 bot（失败返回 None）。

    Args:
        account: 账号。
        password: 密码。
        srv: 区服 id（默认 ns_472）。
        channel: 渠道（gjx / h365 / …），None = 用 config.json 的默认。
        log: 日志回调。

    Returns:
        bot 对象或 None。
    """
    try:
        from offline_login3 import OfflineLogin
    except Exception as e:
        log("導入 offline_login3 失敗：%s" % e)
        return None
    try:
        ol = OfflineLogin(account, password, log=log, channel=channel)
        roles = ol.fetch_roles(srv)
    except Exception as e:
        log("登錄失敗：%s" % e)
        return None
    if not roles:
        log("沒有角色（賬號/區服不對？）")
        return None
    log("角色 %d 個，用第一個：%s"
        % (len(roles), roles[0].get("name") or roles[0].get("rid")))
    try:
        return ol.connect(roles[0])
    except Exception as e:
        log("進服失敗：%s" % e)
        return None


def _selftest():
    """离线自检：只读守卫 + 规整函数 + 演示数据，全程不发包不开窗。

    Returns:
        int 退出码（0 = 全部通过）。
    """
    fails = []

    def chk(name, cond, extra=""):
        """一条断言，失败就记进 fails。"""
        print("  [%s] %s%s" % ("OK " if cond else "FAIL", name,
                               ("  " + str(extra)) if extra != "" else ""))
        if not cond:
            fails.append(name)

    print("=" * 66)
    print("★ panel_mail_shop 自检（离线，不发包）")
    print("=" * 66)

    print("\n① 只读守卫")
    class _FakeR(object):
        """假 r：只记下发过什么。"""
        def __init__(self):
            self.sent = []
        def send(self, cmd, vals=None, secs=8.0, **kw):
            self.sent.append((cmd, vals))
            return {"ok": True}

    fr = _FakeR()
    for bad in (10801, 10802, 10804, 10805, 13402, 13405, 13407, 16661,
                26902, 27801):
        try:
            send_ro(fr, bad, {})
            chk("禁止命令 %d 被拦住" % bad, False)
        except RuntimeError:
            chk("禁止命令 %d 被拦住" % bad, True)
    try:
        send_ro(fr, 99999, {})
        chk("白名单外命令被拦住", False)
    except RuntimeError:
        chk("白名单外命令被拦住", True)
    send_ro(fr, 10800, {})
    send_ro(fr, 13403, {"type": 4})
    chk("只读命令可发", len(fr.sent) == 2, "sent=%s" % (fr.sent,))

    print("\n② 名表 / 货币名")
    chk("item_name(3) == 鑽石", item_name(3) == "鑽石", item_name(3))
    chk("item_name(10450) == 芯片數據",
        item_name(10450) in ("芯片數據", "芯片數據"), item_name(10450))
    chk("currency_name(3) == 鑽石", currency_name(3) == "鑽石")
    chk("currency_name(10450) 非空", currency_name(10450) != "—",
        currency_name(10450))

    print("\n③ 邮件规整")
    m = normalize_mail({"id": 1, "srv_id": "s1", "type": 1,
                        "subject": "測試", "send_time": 1792346652,
                        "read_time": 0, "time_out": 1792951452,
                        "status": 0, "has_items": 1},
                       {"content": "<div fontcolor=#ef3a3a>85</div>章",
                        "assets": [{"label": 10, "val": 2550}], "items": []})
    chk("id/subject", m["id"] == 1 and m["subject"] == "測試")
    chk("sender 空 → 系統", m["sender"] == "系統")
    chk("has_item", m["has_item"] is True)
    chk("附件文案含 2550", "2,550" in m["items_str"], m["items_str"])
    chk("去标签", "<" not in m["content"], m["content"])

    print("\n④ 商店商品规整（discount = 实付价）")
    it = normalize_shop_item({"item_id": 26800, "item_num": 30, "price": 3000000,
                              "type": 3, "pay_type": 1, "has_buy": 0,
                              "limit_count": 1, "limit_day": 0,
                              "limit_week": 0, "limit_month": 0,
                              "discount_type": 6, "discount": 1800000,
                              "item_desc": ""}, 4, "黑市", 13403)
    chk("实付 = discount", it["price_pay"] == 1800000, it["price_pay"])
    chk("货币 = 金幣", it["currency"] == "金幣", it["currency"])
    chk("限购 = 限1", it["limit"] == "限1", it["limit"])
    it2 = normalize_shop_item({"item_id": 1, "item_num": 1, "price": 500,
                               "pay_type": 3, "discount": 0}, 4, "黑市", 13403)
    chk("无折扣实付 = 原价", it2["price_pay"] == 500, it2["price_pay"])

    print("\n⑤ 演示数据 + 汇总")
    mails, shops = demo_data()
    ms = mail_summary(mails)
    ss = shop_summary(shops)
    chk("演示邮件 3 封", ms["total"] == 3, str(ms))
    chk("演示商店 >= 3 家", ss["shops"] >= 3, str(ss))
    chk("演示商品 > 0", ss["items"] > 0, str(ss))
    chk("演示含打折件", ss["discounted"] >= 1, str(ss["discounted"]))

    print("\n" + "=" * 66)
    if fails:
        print("✗ 失敗 %d 項：%s" % (len(fails), fails))
        return 1
    print("✓ 全部通過")
    return 0


def _print_once(account, password, srv, channel):
    """`--once`：登录 → 拉邮件 + 商店 → 打表，不开窗口。

    Returns:
        int 退出码。
    """
    def log(s):
        print(s, flush=True)

    bot = login_bot(account, password, srv, channel, log=log)
    if bot is None:
        return 2
    import task_feature as TF
    r = TF.make_r(bot, log)
    mails = fetch_mails(r, detail=True, log=log)
    shops = fetch_shops(r, log=log)
    ms, ss = mail_summary(mails), shop_summary(shops)

    print("\n" + "=" * 78)
    print("郵件 %d 封（未讀 %d · 有附件 %d）" %
          (ms["total"], ms["unread"], ms["with_item"]))
    print("%-8s %-30s %-16s %-6s" % ("id", "標題", "時間", "附件"))
    for m in mails:
        print("%-8s %-30s %-16s %-6s" % (m["id"], (m["subject"] or "")[:28],
                                         m["time_str"], m["items_str"][:30]))
    print("\n商店 %d 家 / 商品 %d 件" % (ss["shops"], ss["items"]))
    for s in shops:
        print("\n--- [%s] %s  cmd=%s  %s"
              % (s["shop_id"], s["name"], s["cmd"], s.get("note") or ""))
        print("    %-24s %8s %10s %10s %-10s %-6s" %
              ("商品", "數量", "原價", "實付", "貨幣", "限購"))
        for it in s["items"]:
            print("    %-24s %8d %10d %10d %-10s %-6s"
                  % ((it["name"] or "")[:22], it["num"], it["price"],
                     it["price_pay"], it["currency"], it["limit"]))
    try:
        bot.close()
    except Exception:
        pass
    return 0


def main(argv=None):
    """命令行入口：演示 / 自检 / 真实登录 / 只打印数据。返回退出码。"""
    import argparse
    ap = argparse.ArgumentParser(description="邮件 + 商店查询面板（只读）")
    ap.add_argument("--selftest", action="store_true", help="离线自检，不发包")
    ap.add_argument("--once", action="store_true", help="拉一次数据后打印，不开窗口")
    ap.add_argument("-a", "--account", default="", help="账号")
    ap.add_argument("-p", "--password", default="", help="密码")
    ap.add_argument("--srv", default="ns_472", help="区服 id（默认 ns_472）")
    ap.add_argument("--channel", default=None, help="渠道（gjx / h365 / …）")
    args = ap.parse_args(argv)

    if args.selftest:
        return _selftest()

    app = QtWidgets.QApplication.instance() or QtWidgets.QApplication(sys.argv)
    if TH is not None:
        try:
            TH.apply(app)
        except Exception:
            pass

    bot_box = {"bot": None}
    if args.account and args.password:
        print("[login] %s @ %s …" % (args.account, args.srv))
        if args.once:
            return _print_once(args.account, args.password, args.srv,
                               args.channel)
        bot_box["bot"] = login_bot(args.account, args.password, args.srv,
                                   args.channel)

    win = QtWidgets.QWidget()
    win.setWindowTitle("郵件 + 商店查詢面板%s"
                       % ("" if bot_box["bot"] else "（演示數據）"))
    win.resize(1020, 700)
    lay = QtWidgets.QVBoxLayout(win)
    lay.setContentsMargins(0, 0, 0, 0)
    panel = MailShopPanel(bot_getter=lambda: bot_box["bot"], parent=win)
    lay.addWidget(panel)
    if bot_box["bot"] is not None:
        panel.refresh()
    else:
        mails, shops = demo_data()
        panel.set_data(mails, shops)
        if not (args.account and args.password):
            panel._status("演示數據（不登錄）；拉真數據：-a 賬號 -p 密碼 --srv ns_472")

    win.show()
    code = app.exec_()
    try:
        panel.stop()
    except Exception:
        pass
    return code


if __name__ == "__main__":
    sys.exit(main())
