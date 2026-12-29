#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 抽卡前置检查：伙伴槽位满了先一键献祭。

## 用户要求（2026-10-22）
> 「记得开始抽卡之前检测一下伙伴和最大伙伴数量上限，
>   不然会卡最大数量上限导致没法抽卡，
>   用一键分解分掉低级角色就好了」

## ★ 关键数据（`11000` 实测）

```
11000 {} -> {
    "num":      370,      ← ★ 槽位容量计数（买了多少格）
    "buy_num":  15,       ← 已买槽位次数
    "partners": [358 个],  ← ★ 真实伙伴数（用这个判断满没满）
    "sort_type": 0,
}
```

**★ 判「满不满」要用 `len(partners)`，不是 `num`！**
（`num` 是已买容量计数，献祭后不会变；`len(partners)` 才是真实伙伴数）

## ★ 上限规则

```
伙伴上限 = num（实测 370）
实际伙伴 = len(partners)（实测 358）
剩余空位 = num - len(partners)（实测 12）

⇒ 抽卡前若剩余 < 需要的空位，必须先献祭腾位
```

## ★ 一键献祭（`11076`）

```
11075 {list:[{partner_id}]} -> 预览 {code,msg,list:[{id,num}]}
11076 {list:[{partner_id}]} -> 执行 {code,msg,list:[{partner_id}]}
```

**保护规则（`_is_protected`）：**
```
is_lock 数组中任一锁定 → 保护
is_use       = 1  → 保护（上阵）
open_love    > 0  → 保护（已开羁绊）
star 不在 1~3 → 不参与快速放入
每阵营保留至少10名低星可用伙伴，单批最多15名
```

## ★ 用法

```python
import draw_guard
draw_guard.ensure_slots(r, log=print, need=10)   # 抽 10 连前腾 10 位
```

返回 `{"ok":, "free":, "total":, "cap":, "freed":, "msg":}`
"""
import os
import sys
import time
from copy import deepcopy

from query_runtime import QueryReader

sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

try:
    from paths import APP_DIR as HERE
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

CMD_PARTNERS = 11000
CMD_RESOLVE_PREVIEW = 11075
CMD_RESOLVE_DO = 11076

# Native quick-insertion maximum star.
MAX_STAR = 3
# Native quick-insertion batch size.
BATCH = 15


def _send(r, cmd, body=None, secs=12.0):
    try:
        return r.send(cmd, body or {}, secs=secs) or {}
    except Exception:
        return {}


def slot_state(r, log=None, stop=None):
    """★ 读伙伴槽位状态。

    Returns:
        `{"cap": 上限, "total": 实际数, "free": 剩余空位, "buy": 已买次数}`
    """
    log = log or (lambda s: None)
    if stop and stop():
        raise RuntimeError("已取消，未继续查询或献祭")
    d = r.send(CMD_PARTNERS, {}, secs=14)
    if stop and stop():
        raise RuntimeError("已取消，未继续献祭")
    if (not isinstance(d, dict) or d.get("_dec_err") or d.get("_trailing")
            or not isinstance(d.get("partners"), list) or type(d.get("num")) is not int
            or d["num"] <= 0 or type(d.get("buy_num")) is not int):
        raise ValueError("伙伴容量或名单未确认，未招募或献祭")
    ps = d["partners"]
    ids = [p.get("partner_id") for p in ps if isinstance(p, dict)]
    if (len(ids) != len(ps) or any(type(pid) is not int or pid <= 0 for pid in ids)
            or len(set(ids)) != len(ids)):
        raise ValueError("伙伴身份缺失或重复，未献祭")
    cap = d["num"]
    total = len(ps)
    free = max(0, cap - total) if cap else 0
    out = {"cap": cap, "total": total, "free": free,
           "buy": int(d.get("buy_num") or 0), "partners": ps}
    if log:
        log(f"  槽位 {total}/{cap}（剩 {free}）已买 {out['buy']} 次")
    return out


def _is_protected(p):
    """★ 判断是否保护（不献祭）。"""
    locks = p.get("is_lock")
    if not isinstance(locks, list):
        return True, "锁定状态未知"
    if any(not isinstance(row, dict) or type(row.get("lock_type")) is not int
           or type(row.get("is_lock")) is not int or row["is_lock"] != 0 for row in locks):
        return True, "锁定"
    if p.get("is_use") or p.get("is_in_form"):
        return True, "上阵"
    if p.get("open_love"):
        return True, "羁绊"
    if p.get("resonate_lev") or p.get("sp_bind") or p.get("eqms") or p.get("artifacts"):
        return True, "共鸣或装备"
    star = p.get("star")
    if type(star) is not int or not 1 <= star <= MAX_STAR:
        return True, "非快速放入星级"
    return False, ""


def pick_low_star(partners, limit=BATCH):
    """★ 挑可献祭的低星伙伴（星级升序，同级按 partner_id 升序）。"""
    from dispatch_runtime import load_rules
    camps = load_rules()["partners"]
    cands, skipped, counts = [], [], {}
    for p in (partners or []):
        pid = p.get("partner_id") or p.get("id")
        if not pid:
            continue
        bad, why = _is_protected(p)
        if bad:
            skipped.append((pid, int(p.get("star") or 0), why))
            continue
        camp = camps.get(str(p.get("bid")))
        if camp not in (1, 2, 3, 4, 5):
            skipped.append((pid, p["star"], "阵营未知"))
            continue
        cands.append((p["star"], pid, camp))
        counts[camp] = counts.get(camp, 0) + 1
    cands.sort(key=lambda x: (x[0], x[1]))
    picked = []
    for _, pid, camp in cands:
        if len(picked) >= max(0, min(BATCH, limit)):
            break
        if counts[camp] <= 10:
            continue
        picked.append({"partner_id": pid})
        counts[camp] -= 1
    return picked, skipped


def _resolve_reply(value, preview=False):
    if (not isinstance(value, dict) or set(value) != {"code", "msg", "list"}
            or type(value["code"]) is not int or not 0 <= value["code"] <= 255
            or not isinstance(value["msg"], str) or len(value["msg"].encode("utf-8")) > 65535
            or not isinstance(value["list"], list) or len(value["list"]) > 65535):
        raise ValueError("獻祭回包结构不完整")
    keys = {"id", "num"} if preview else {"partner_id"}
    if any(not isinstance(row, dict) or set(row) != keys
           or any(type(row[key]) is not int or not 1 <= row[key] <= 0xffffffff for key in keys)
           for row in value["list"]):
        raise ValueError("獻祭回包条目无效")
    return value


def sacrifice(r, log=None, rounds=2, dry=False, stop=None, *, picker=None, before_write=None):
    """★★★ 一键献祭（分 `rounds` 批）。

    ## 协议
    ```
    11075 {list:[{partner_id}]} -> 预览
    11076 {list:[{partner_id}]} -> 执行并独立复查名单
    ```
    """
    log = log or (lambda s: None)
    out = {"ok": False, "freed": 0, "records": [], "unknownWrite": False}
    if type(rounds) is not int or not 0 <= rounds <= 99 or type(dry) is not bool:
        return dict(out, msg="獻祭批次或预览开关无效，未查询或操作")
    if rounds == 0:
        return dict(out, ok=True, msg="獻祭批次为零，未查询或操作")
    source = QueryReader(r, stop)
    original_role = deepcopy(getattr(source.bot, "role", None))
    clock = getattr(source.client, "now", None)
    original_day = None

    def check():
        nonlocal original_day
        source.check()
        if (getattr(source.client, "_transport_err", None)
                or original_role != getattr(source.bot, "role", None)):
            raise RuntimeError("獻祭连接异常或角色变化，未继续")
        if callable(clock):
            now = clock()
            if type(now) is not int or now < 0:
                raise ValueError("獻祭服务器时间未确认")
            day = (now + 28800) // 86400
            if original_day is not None and day != original_day:
                raise RuntimeError("獻祭已跨日，未继续")
            original_day = day

    try:
        for i in range(rounds):
            check()
            st = slot_state(source, log=None)
            check()
            picked, _ = (picker or pick_low_star)(st["partners"], limit=BATCH)
            if not picked:
                out["msg"] = "没有可快速放入的伙伴"
                break
            if dry:
                log(f"    仅预览：将獻祭 {len(picked)} 个，未查询材料或删除")
                break
            preview_record = {"cmd": CMD_RESOLVE_PREVIEW, "selected": deepcopy(picked), "reply": None}
            out["records"].append(preview_record)
            preview_record["reply"] = source.send(CMD_RESOLVE_PREVIEW, {"list": picked}, secs=10)
            check()
            preview = _resolve_reply(preview_record["reply"], preview=True)
            if preview["code"] != 1 or not preview["list"]:
                raise ValueError("獻祭预览未确认，未执行")
            fresh = slot_state(source, log=None)
            check()
            before_map = {p["partner_id"]: p for p in st["partners"]}
            fresh_map = {p["partner_id"]: p for p in fresh["partners"]}
            out["records"].append({
                "phase": "preflight", "beforeCount": st["total"], "freshCount": fresh["total"],
                "orderChanged": [p["partner_id"] for p in st["partners"]] !=
                                [p["partner_id"] for p in fresh["partners"]],
                "changedPartners": [pid for pid in before_map.keys() | fresh_map.keys()
                                    if before_map.get(pid) != fresh_map.get(pid)],
                "selectedPartners": [before_map[p["partner_id"]] for p in picked]})
            if (fresh_map != before_map
                    or any(fresh[key] != st[key] for key in ("cap", "total", "free", "buy"))):
                raise ValueError("獻祭前伙伴已变化，未执行")
            check()
            record = {"cmd": CMD_RESOLVE_DO, "selected": deepcopy(picked), "reply": None,
                      "confirmed": False, "requestAttempted": True}
            out["records"].append(record)
            out["unknownWrite"] = True
            if before_write:
                before_write(out)
            record["reply"] = source.send(CMD_RESOLVE_DO, {"list": picked}, secs=14)
            check()
            ack = _resolve_reply(record["reply"])
            if ack["code"] == 0:
                out["unknownWrite"] = False
                raise ValueError("獻祭被拒绝，未重发")
            if (ack["code"] != 1 or sorted(ack["list"], key=lambda p: p["partner_id"]) !=
                    sorted(picked, key=lambda p: p["partner_id"])):
                raise ValueError("獻祭结果未确认，未重发")
            after = slot_state(source, log=None)
            check()
            selected = {p["partner_id"] for p in picked}
            expected = {pid: p for pid, p in before_map.items() if pid not in selected}
            if (after["cap"] != st["cap"] or after["buy"] != st["buy"]
                    or {p["partner_id"]: p for p in after["partners"]} != expected
                    or after["total"] != st["total"] - len(picked)):
                raise ValueError("獻祭后名单未独立确认，未重发")
            record["confirmed"] = True
            out["records"].append({
                "phase": "independentConfirmation", "removedIds": sorted(selected),
                "beforeCount": st["total"], "afterCount": after["total"],
                "unchosenPartnersUnchanged": True})
            out["unknownWrite"] = False
            out["freed"] += len(picked)
            log(f"    第{i+1}批：獻祭 {len(picked)} 个，名单已独立确认")
        out["ok"] = out["freed"] > 0 or dry
    except Exception as error:
        detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        out["msg"] = "獻祭未完成：" + detail
    return out


def ensure_slots(r, log=None, need=10, max_rounds=6, dry=False, stop=None):
    """★★★★ 抽卡前保证有 `need` 个空位（不够就献祭腾位）。

    ## 用户要求
    > 「记得开始抽卡之前检测一下伙伴和最大伙伴数量上限，
    >   不然会卡最大数量上限导致没法抽卡，
    >   用一键分解分掉低级角色就好了」

    Args:
        need: 需要腾出多少个空位（10 连抽传 10）
        max_rounds: 最多献祭几轮（每轮最多15个）
    """
    log = log or (lambda s: None)
    if (type(need) is not int or need < 0 or type(max_rounds) is not int
            or not 0 <= max_rounds <= 99 or type(dry) is not bool):
        raise ValueError("伙伴空位预算无效，未献祭")
    st = slot_state(r, log=log, stop=stop)
    cap, total, free = st["cap"], st["total"], st["free"]
    out = {"ok": True, "cap": cap, "total": total, "free": free,
           "freed": 0, "msg": ""}
    if cap <= 0:
        out["msg"] = "无槽位数据"
        return out
    if free >= need:
        out["msg"] = f"槽位够（{total}/{cap}，剩 {free} ≥ 需 {need}）"
        log("  " + out["msg"])
        return out
    log(f"  ⚠️ 槽位不足（{total}/{cap}，剩 {free} < 需 {need}）⇒ 先献祭")
    if dry:
        out["msg"] = "(dry) 需献祭"
        return out
    for i in range(max_rounds):
        sv = sacrifice(r, log=log, rounds=1, dry=dry, stop=stop)
        out["freed"] += sv.get("freed", 0)
        out["unknownWrite"] = sv.get("unknownWrite", False)
        out.setdefault("records", []).extend(sv.get("records", []))
        if not sv.get("ok"):
            out["ok"], out["msg"] = False, sv.get("msg") or "没有可快速放入的伙伴"
            return out
        st2 = slot_state(r, log=None, stop=stop)
        out["total"], out["free"] = st2["total"], st2["free"]
        log(f"    第{i+1}轮后：{st2['total']}/{st2['cap']}（剩 {st2['free']}）")
        if st2["free"] >= need:
            break
        if not sv.get("freed"):
            log("    无可献祭 ⇒ 停")
            break
    out["ok"] = out["free"] >= need
    out["msg"] = (f"献祭 {out['freed']} 个，槽位 {out['total']}/{out['cap']}"
                  f"（剩 {out['free']}）")
    log("  ⇒ " + out["msg"])
    return out


if __name__ == "__main__":
    import argparse
    ap = argparse.ArgumentParser(description="抽卡前伙伴槽位检查")
    ap.add_argument("-a", "--account", default="")
    ap.add_argument("-p", "--password", default="")
    ap.add_argument("--srv", default="")
    ap.add_argument("--channel", default="gjx")
    ap.add_argument("--need", type=int, default=10)
    ap.add_argument("--dry", action="store_true")
    a = ap.parse_args()
    if not a.account:
        print(__doc__)
        sys.exit(0)
    from offline_login3 import OfflineLogin
    import task_feature as TF
    ol = OfflineLogin(a.account, a.password, log=print, channel=a.channel)
    roles = ol.fetch_roles(a.srv or None)
    pick = None
    for x in roles:
        if not a.srv or str(x.get("srv_id")) == a.srv:
            pick = x
            break
    if pick is None and roles:
        pick = roles[0]
    bot = ol.connect(pick)
    r = TF.make_r(bot, print)
    ensure_slots(r, log=print, need=a.need, dry=a.dry)
    try:
        bot.close()
    except Exception:
        pass
