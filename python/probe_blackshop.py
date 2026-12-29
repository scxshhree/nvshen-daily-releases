#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""黑市（主城「黑市」= 雜貨店 / 神秘商店）协议探测 + 可配置自动购买。

## 结论速查（源码 + 实测）

主城建筑 `config/main_scene_data.lua:16 {bid=10, name='黑市'}` → `CenterSceneBuild.variety = 10`
→ `MallController:openVarietyStoreWindows(true)` → 商店类型 **4**。

`Config.ExchangeData.data_shop_list[4] = {name="黑市", cost_list={{3,20}}}`（刷新 20 鑽石）

| 命令 | 作用 | 字段 | 实测 |
|---|---|---|---|
| 13403 | 拉黑市商品列表 | `{type:4}` | `code=1`，`num=6` 个格子 |
| 13405 | 刷新商品列表 | `{type:4}` | `code=1`，返回同结构新列表 |
| 13407 | 购买 | `{order, type:4, buy_type:1, num}` | `code=1` |
| 13420 | 服务端推送刷新状态 | 无参（收） | `{type,count,free_count,refresh_time}` |

商品字段（13403/13405 回包 `item_list[i]`）：
    item_id     物品 bid
    item_num    一次给多少个
    order       格子序号（**每次刷新都会变**，购买时必须用当前列表里的 order）
    price       原价
    discount    折后价（>0 时才是真实扣费）
    discount_type 折扣档位（6=6折, 2=2折, 0=无折扣）
    pay_type    支付货币 = **物品 bid**（3=鑽石, 1=金幣）
    has_buy     已买次数
    limit_count 该格子限购次数（黑市恒为 1）

## 用法
    python probe_blackshop.py list                 # 只探测：拉列表 + 免费刷新，汇总商品清单
    python probe_blackshop.py list --refresh 0     # 只拉一次，不刷新
    python probe_blackshop.py buy 14001:1          # 干跑（不真买），打印将要买的
    python probe_blackshop.py buy 14001:1 --live   # 真买
"""
import glob
import json
import os
import re
import sys
import time

sys.stdout.reconfigure(encoding="utf-8")
from offline_login3 import OfflineLogin          # noqa: E402
from get_100 import R                            # noqa: E402

# ---------------------------------------------------------------- 常量
SHOP_BLACK = 4          # 黑市 / 雜貨店 / 神秘商店
CMD_LIST = 13403        # 拉商品列表
CMD_REFRESH = 13405     # 刷新
CMD_BUY = 13407         # 购买
CMD_REFRESH_PUSH = 13420  # 服务端推送刷新状态
REFRESH_COST = (3, 20)  # cost_list={{3,20}} → 20 鑽石

CFG_DIR = r"..\src_lua\config"

_item_names = None


def load_item_names():
    """解析 config/item_data*.lua，返回 {bid: 名字}。"""
    global _item_names
    if _item_names is not None:
        return _item_names
    tbl = {}
    for p in glob.glob(os.path.join(CFG_DIR, "item_data*.lua")):
        t = open(p, "rb").read().decode("utf-8", "replace")
        for m in re.finditer(r"\[(\d+)\] = \[\[\{(\d+), \"(.*?)\"", t):
            tbl[int(m.group(1))] = m.group(3)
    _item_names = tbl
    return tbl


def item_name(bid):
    return load_item_names().get(int(bid), f"bid={bid}")


# ---------------------------------------------------------------- 协议封装
def fetch_list(r, shop=SHOP_BLACK):
    """13403：拉当前黑市商品列表。"""
    return r.send(CMD_LIST, {"type": shop})


def refresh_list(r, shop=SHOP_BLACK):
    """13405：刷新黑市商品（优先扣免费次数，用完扣 20 鑽石）。"""
    return r.send(CMD_REFRESH, {"type": shop})


def buy(r, order, shop=SHOP_BLACK, num=1, buy_type=1):
    """13407：按当前列表里的 order 购买。"""
    return r.send(CMD_BUY, {"order": int(order), "type": shop,
                            "buy_type": buy_type, "num": int(num)})


# ---------------------------------------------------------------- 解析
def parse_stock(d):
    """把 13403/13405 回包解析成带名字/货币/实价/剩余限购的商品列表。"""
    out = []
    if not d:
        return out
    for it in (d.get("item_list") or []):
        price = int(it.get("price") or 0)
        disc = int(it.get("discount") or 0)
        cost = disc if disc > 0 else price
        lim = int(it.get("limit_count") or 0)
        has = int(it.get("has_buy") or 0)
        out.append({
            "order": int(it.get("order") or 0),
            "item_id": int(it.get("item_id") or 0),
            "name": item_name(it.get("item_id")),
            "item_num": int(it.get("item_num") or 0),
            "price": price,
            "discount": disc,
            "discount_type": int(it.get("discount_type") or 0),
            "cost": cost,
            "pay_type": int(it.get("pay_type") or 0),
            "currency": item_name(it.get("pay_type")),
            "has_buy": has,
            "limit_count": lim,          # 0 = 该格无限购（mall_controller 里 `limit_count ~= 0` 才当限购）
            "left": max(0, lim - has) if lim else 9999,
            "raw": it,
        })
    return out


def stock_meta(d):
    """列表头信息：刷新次数 / 免费次数 / 下次刷新时间。"""
    if not d:
        return {}
    return {"type": d.get("type"), "code": d.get("code"), "msg": d.get("msg"),
            "count": d.get("count"), "free_count": d.get("free_count"),
            "num": d.get("num"), "refresh_time": d.get("refresh_time")}


def print_stock(d, title=""):
    meta = stock_meta(d)
    items = parse_stock(d)
    print(f"\n--- {title} ---")
    print(f"  code={meta.get('code')} msg={meta.get('msg')!r} 格子={meta.get('num')} "
          f"已刷新={meta.get('count')} 免费刷新剩余={meta.get('free_count')}")
    if not items:
        return items
    print(f"  {'order':>5} {'item_id':>10} {'名字':<18} {'数量':>5} "
          f"{'原价':>10} {'实付':>10} {'货币':<6} {'限购':>6} {'已买':>4}")
    for x in items:
        print(f"  {x['order']:>5} {x['item_id']:>10} {x['name']:<18} {x['item_num']:>5} "
              f"{x['price']:>10} {x['cost']:>10} {x['currency']:<6} "
              f"{x['limit_count']:>6} {x['has_buy']:>4}")
    return items


# ---------------------------------------------------------------- 自动购买
def auto_buy(r, plan, shop=SHOP_BLACK, dry_run=True, allow_refresh=True,
             max_refresh=5, refresh_in_dry=False, log=print):
    """按「商品 id 列表 + 数量」自动购买。

    plan: [(item_id, qty), ...]   —— qty 是**想买的份数**（每份给 item_num 个）
    dry_run=True 只打印不真买；False 才发 13407。
    refresh_in_dry=True 允许干跑时也刷新（刷新本身是真实操作，会扣免费次数/鑽石）。

    返回 {"bought": [...], "skipped": [...], "refreshes": n}
    """
def auto_buy(r, plan, shop=SHOP_BLACK, dry_run=True, allow_refresh=True,
             max_refresh=5, refresh_in_dry=False, allow_paid=False,
             log=print):
    """★★★ 注意（用户指出）：

    用户原话：
    > 「如果是**黑市**刷新的话，刷完 **5 次免费** 就要花钻石了」

    实测确认（`13403` 回包头）：
        free_count = 5              ← 免费刷新**剩余**
        count      = 0              ← 已刷新次数
        cost_list  = {{3,20}}       ← 用完免费后每次 **20 鑽石**

    ⇒ `allow_paid=False`（默认）：**免费次数用完就停**，绝不花钻石。
       `allow_paid=True` 才允许付费刷新（用户显式要花）。
    """
    res = {"bought": [], "skipped": [], "refreshes": 0, "stopped_by": ""}
    if dry_run and not refresh_in_dry:
        allow_refresh = False
    need = {int(i): int(q) for i, q in plan if int(q) > 0}
    if not need:
        log("  [auto_buy] plan 为空")
        return res

    d = fetch_list(r, shop)
    meta = stock_meta(d)
    if meta.get("code") != 1:
        log(f"  [auto_buy] 拉列表失败: {meta}")
        return res
    items = parse_stock(d)
    log(f"  [auto_buy] 当前黑市 {len(items)} 格，目标 {need}")

    for iid, qty in need.items():
        # 当前列表里可能有多个格子卖同一个 item_id
        slots = [x for x in items if x["item_id"] == iid and x["left"] > 0]
        if not slots and allow_refresh:
            while res["refreshes"] < max_refresh:
                # ★★★ 修正（用户指出）：

                #
                #   实测确认（`13403` 回包头信息）：
                #       free_count = 5      ← 免费刷新**剩余**次数
                #       count      = 0      ← 已刷新次数
                #       配置 cost_list = {{3,20}}  ← 用完免费后每次 **20 鑽石**
                #
                #   原代码**完全不看 free_count** ⇒ 免费 5 次用完后
                #   会**默默花 20 钻/次**（最多 max_refresh 次）。
                #
                #   ⇒ 刷新前先查 `free_count`：
                #       免费还有     → 刷
                #       免费用完     → 停（除非用户显式允许花钻）
                meta_now = stock_meta(d) or {}
                free_left = meta_now.get("free_count")
                if free_left is not None and int(free_left) <= 0 \
                        and not allow_paid:
                    log(f"  [auto_buy] ⏹ 免费刷新已用完"
                        f"（free_count={free_left}），"
                        f"再刷要花 20 鑽石 ⇒ 停止刷新")
                    res["stopped_by"] = (
                        f"免费刷新已用完（{meta_now.get('count')} 次），"
                        f"再刷要花 20 鑽石")
                    break
                r2 = refresh_list(r, shop)
                if not r2 or r2.get("code") != 1:
                    log(f"  [auto_buy] 刷新失败: {stock_meta(r2)}")
                    break
                res["refreshes"] += 1
                d = r2                       # ★ 更新列表头（带新 free_count）
                items = parse_stock(r2)
                shelf = ", ".join(f"{x['item_id']}:{x['name']}" for x in items)
                m2 = stock_meta(r2)
                log(f"  [auto_buy] 刷新 #{res['refreshes']} "
                    f"(免费剩余 {m2.get('free_count')}) → {shelf}")
                slots = [x for x in items if x["item_id"] == iid and x["left"] > 0]
                if slots:
                    break
        if not slots:
            log(f"  [auto_buy] ✗ {iid} {item_name(iid)} 未在货架上（刷新 {res['refreshes']} 次）")
            res["skipped"].append({"item_id": iid, "qty": qty, "reason": "not_on_shelf"})
            continue

        remain = qty
        for s in slots:
            if remain <= 0:
                break
            take = min(remain, s["left"])
            if take <= 0:
                continue
            cost = s["cost"] * take
            log(f"  [auto_buy] {'(dry) ' if dry_run else ''}买 order={s['order']} "
                f"{s['name']} x{take} 付 {cost} {s['currency']}")
            if dry_run:
                res["bought"].append({"item_id": iid, "qty": take, "cost": cost,
                                      "currency": s["currency"], "dry": True})
                remain -= take
                continue
            rep = buy(r, s["order"], shop=shop, num=take)
            ok = bool(rep) and rep.get("code") == 1
            log(f"  [auto_buy]    → {json.dumps(rep, ensure_ascii=False) if rep else '无回包'}")
            if ok:
                res["bought"].append({"item_id": iid, "qty": take, "cost": cost,
                                      "currency": s["currency"], "reply": rep})
                remain -= take
            else:
                res["skipped"].append({"item_id": iid, "qty": take,
                                       "reason": (rep or {}).get("msg") or "no_reply"})
            time.sleep(0.4)
        if remain > 0:
            res["skipped"].append({"item_id": iid, "qty": remain, "reason": "shelf_exhausted"})
    return res


# ---------------------------------------------------------------- 资产对比
def asset_of(r, key):
    return (r.assets() or {}).get(key)


# ---------------------------------------------------------------- CLI
def main():
    args = sys.argv[1:]
    mode = args[0] if args and not args[0].startswith("-") else "list"
    live = "--live" in args
    nrefresh = 5
    if "--refresh" in args:
        nrefresh = int(args[args.index("--refresh") + 1])

    acc = os.environ.get("BS_ACC", "demo_user")
    pw = os.environ.get("BS_PW", "demo_user")

    ol = OfflineLogin(acc, pw, log=print)
    roles = ol.fetch_roles()
    if not roles:
        print("!! 没有角色")
        return
    role = max(roles, key=lambda x: x.get("lev") or 0)
    print(f"[账号] {acc} 角色={role.get('name')} lev={role.get('lev')}")
    bot = ol.connect(role)
    r = R(bot, log=print)

    try:
        if mode == "list":
            d = fetch_list(r)
            print_stock(d, "黑市 首次拉取 (13403 type=4)")
            seen = {}
            for x in parse_stock(d):
                seen.setdefault(x["item_id"], x)
            for i in range(nrefresh):
                time.sleep(0.6)
                d2 = refresh_list(r)
                items = print_stock(d2, f"黑市 刷新 #{i+1} (13405 type=4)")
                if not d2 or d2.get("code") != 1:
                    break
                for x in items:
                    seen.setdefault(x["item_id"], x)
            print(f"\n===== 黑市商品汇总（{len(seen)} 个不同 bid）=====")
            print(f"{'item_id':>10} {'名字':<20} {'一次给':>6} {'实付':>10} {'货币':<6} {'限购':>4}")
            for x in sorted(seen.values(), key=lambda y: (y["pay_type"], y["cost"])):
                print(f"{x['item_id']:>10} {x['name']:<20} {x['item_num']:>6} "
                      f"{x['cost']:>10} {x['currency']:<6} {x['limit_count']:>4}")

        elif mode == "buy":
            plan = []
            for a in args[1:]:
                if a.startswith("-"):
                    continue
                if ":" in a:
                    i, q = a.split(":", 1)
                    plan.append((int(i), int(q)))
            print(f"[计划] {plan}  live={live}")
            if live:
                a0 = r.assets() or {}
                print("[资产·买前]", json.dumps({k: a0.get(k) for k in
                      ("gold", "coin", "elite_coin", "secret_coin")}, ensure_ascii=False))
            out = auto_buy(r, plan, dry_run=not live, log=print)
            print("[结果]", json.dumps(out, ensure_ascii=False, indent=2))
            if live:
                time.sleep(1.0)
                a1 = r.assets() or {}
                print("[资产·买后]", json.dumps({k: a1.get(k) for k in
                      ("gold", "coin", "elite_coin", "secret_coin")}, ensure_ascii=False))
                print_stock(fetch_list(r), "买后货架")
        else:
            print(__doc__)
    finally:
        try:
            bot.close()
        except Exception:
            pass


if __name__ == "__main__":
    main()
