#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""probe_dispatch"""
import argparse
import json
import os
import re
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if not getattr(sys, "frozen", False):
    sys.path.insert(0, HERE)
sys.stdout.reconfigure(encoding="utf-8")

SRC_LUA = r"..\src_lua"

from offline_login3 import OfflineLogin          # noqa: E402
from get_100 import R                            # noqa: E402


# ==================================================================
# 一、本地配置表（直接从 src_lua 解析，权威）
# ==================================================================
class _LuaTable:
    """极简 Lua table 字面量解析器（只支持配置表用到的子集）。

    支持: {1,2,3} / {a=1,b=2} / {["k"]=v} / [123]=v / "str" / [[long str]]
          / 数字 / true / false / nil / -- 与 --[[ ]] 注释
    """

    def __init__(self, text):
        self.t = text
        self.i = 0

    def ws(self):
        while self.i < len(self.t):
            c = self.t[self.i]
            if c in " \t\r\n":
                self.i += 1
            elif self.t.startswith("--[[", self.i):
                j = self.t.find("]]", self.i)
                self.i = len(self.t) if j < 0 else j + 2
            elif self.t.startswith("--", self.i):
                j = self.t.find("\n", self.i)
                self.i = len(self.t) if j < 0 else j + 1
            else:
                break

    def string(self):
        if self.t.startswith("[[", self.i):
            j = self.t.find("]]", self.i + 2)
            s = self.t[self.i + 2:j]
            self.i = j + 2
            return s
        q = self.t[self.i]
        self.i += 1
        out = []
        while self.i < len(self.t) and self.t[self.i] != q:
            if self.t[self.i] == "\\":
                self.i += 1
                e = self.t[self.i]
                out.append({"n": "\n", "t": "\t", "r": "\r", "\\": "\\"}.get(e, e))
                self.i += 1
            else:
                out.append(self.t[self.i])
                self.i += 1
        self.i += 1
        return "".join(out)

    def value(self):
        self.ws()
        c = self.t[self.i]
        if c == "{":
            return self.table()
        if c in "\"'":
            return self.string()
        m = re.match(r"-?\d+\.?\d*", self.t[self.i:])
        if m:
            self.i += m.end()
            return float(m.group()) if "." in m.group() else int(m.group())
        m = re.match(r"[A-Za-z_]\w*", self.t[self.i:])
        if m:
            self.i += m.end()
            return {"true": True, "false": False, "nil": None}.get(m.group(), m.group())
        raise ValueError(f"bad value @{self.i}: {self.t[self.i:self.i + 40]!r}")

    def table(self):
        self.i += 1
        items, isdict = [], False
        while True:
            self.ws()
            if self.i >= len(self.t):
                break
            if self.t[self.i] == "}":
                self.i += 1
                break
            if self.t[self.i] == "[":
                self.i += 1
                k = self.value()
                self.ws()
                if self.t[self.i] == "]":
                    self.i += 1
                self.ws()
                if self.t[self.i] == "=":
                    self.i += 1
                items.append((k, self.value()))
                isdict = True
            else:
                m = re.match(r"([A-Za-z_]\w*)\s*=(?!=)", self.t[self.i:])
                if m:
                    self.i += m.end()
                    items.append((m.group(1), self.value()))
                    isdict = True
                else:
                    items.append((None, self.value()))
            self.ws()
            if self.i < len(self.t) and self.t[self.i] in ",;":
                self.i += 1
        return dict(items) if isdict else [v for _, v in items]


def _lua_grab(txt, header):
    """截取 `header = {` 起的平衡括号片段。"""
    m = re.search(re.escape(header) + r"\s*=\s*\{", txt)
    if not m:
        return ""
    i = m.end() - 1
    depth = 0
    for j in range(i, len(txt)):
        if txt[j] == "{":
            depth += 1
        elif txt[j] == "}":
            depth -= 1
            if depth == 0:
                return txt[i:j + 1]
    return ""


def _load_shipping_data(path=None):
    """解析 config/shipping_data.lua -> data_const / data_order / data_condition
    / data_quick_cost / data_refresh。"""
    path = path or os.path.join(SRC_LUA, "config", "shipping_data.lua")
    txt = open(path, encoding="utf-8").read()

    def parse(name):
        raw = _lua_grab(txt, "Config.ShippingData." + name)
        if not raw:
            return {}
        try:
            return _LuaTable(raw).table()
        except Exception as e:
            print(f"  [!] 解析 {name} 失败: {e}")
            return {}

    return {
        "const": parse("data_const"),
        "order": parse("data_order"),
        "condition": parse("data_condition"),
        "quick_cost": parse("data_quick_cost"),
        "refresh": parse("data_refresh"),
    }


def _load_partner_camp(path=None):
    """config/partner_data.lua -> {bid: {'camp':n,'star':n,'name':str}}"""
    path = path or os.path.join(SRC_LUA, "config", "partner_data.lua")
    out = {}
    pat = re.compile(
        r"\[(\d+)\]\s*=\s*\{bid=(\d+),\s*name=\"([^\"]*)\".*?camp_type=(\d+).*?init_star=(\d+)")
    for line in open(path, encoding="utf-8"):
        m = pat.search(line)
        if m:
            out[int(m.group(1))] = {"name": m.group(3),
                                    "camp": int(m.group(4)),
                                    "star": int(m.group(5))}
    return out


SHIP = _load_shipping_data()
PCAMP = _load_partner_camp()

ORDER = SHIP["order"]
COND = SHIP["condition"]
QUICK_COST = SHIP["quick_cost"]
REFRESH = SHIP["refresh"]
CONST = SHIP["const"]

CAMP_NAME = {1: "冰海军", 2: "熔岩团", 3: "暴风队", 4: "光", 5: "暗"}
STATUS_NAME = {1: "未接取", 2: "进行中", 3: "已完成"}
QUALITY_NAME = {0: "普通", 1: "精良", 2: "稀有", 3: "史诗", 4: "传说", 5: "不朽"}


# ==================================================================
# 二、辅助
# ==================================================================
def fmt_time(sec):
    sec = int(sec or 0)
    if sec <= 0:
        return "0"
    h, r = divmod(sec, 3600)
    m, s = divmod(r, 60)
    return (f"{h}h" if h else "") + (f"{m}m" if m else "") + (f"{s}s" if s or (not h and not m) else "")


def order_desc(order_bid):
    c = ORDER.get(order_bid)
    if not c:
        return f"bid={order_bid} (无本地配置)"
    conds = " + ".join(COND.get(x, {}).get("desc", f"cond{x}") for x in c.get("condition", []))
    return (f"bid={order_bid} 「{c.get('name')}」 "
            f"品质={c.get('quality')}({QUALITY_NAME.get(c.get('quality'))}) "
            f"需伙伴={c.get('limit_num')} 时长={fmt_time(c.get('need_time'))} "
            f"情报消耗={c.get('expend')} 奖励={c.get('award')} 条件=[{conds}]")


def quick_gold(left_time):
    for k, v in (QUICK_COST or {}).items():
        if v["min"] <= left_time <= v["max"]:
            return v["gold"]
    return 0


# ==================================================================
# 三、网络层封装
# ==================================================================
class Dispatch:
    def __init__(self, r, log=print):
        self.r = r
        self.log = log

    # ---- 查
    def info(self):
        """23800 拉派遣列表。返回 {order_list, free_times, coin_times}"""
        return self.r.send(23800, {}, secs=8)

    def activity(self):
        """23805 活动状态（折扣）。"""
        return self.r.send(23805, {}, secs=6)

    def partners(self):
        """11025 伙伴基本信息 -> {partner_id: {...}}"""
        d = self.r.send(11025, {}, secs=8)
        if not d:
            return {}
        out = {}
        for p in d.get("partners") or []:
            bid = p.get("bid")
            cfg = PCAMP.get(bid, {})
            p = dict(p)
            p["camp"] = cfg.get("camp", 0)
            p["camp_name"] = CAMP_NAME.get(p["camp"], "?")
            p["name"] = cfg.get("name", f"bid{bid}")
            out[p["partner_id"]] = p
        return out

    # ---- 写
    def refresh(self):
        """23804 刷新任务列表（先免费，后道具/元宝）。"""
        return self.r.send(23804, {}, secs=8)

    def dispatch(self, order_id, partner_ids):
        """23802 接取/派出。partner_ids 是 partner_id 列表。"""
        vals = {"order_id": order_id,
                "assign_ids": [{"partner_id": int(x)} for x in partner_ids]}
        return self.r.send(23802, vals, secs=8)

    def finish(self, order_id, type_=0):
        """23803 type=1 元宝加速（跳过等待）; type=0 领取奖励。"""
        return self.r.send(23803, {"order_id": order_id, "type": type_}, secs=8)

    def quick_claim(self):
        """23806 一键领取所有已完成订单。"""
        return self.r.send(23806, {}, secs=8)


# ==================================================================
# 四、伙伴自动选配（复刻客户端 VoyageDispatchWindow:_onClickQuickChoseBtn）
# ==================================================================
def pick_partners(order_bid, partners, used=None, prefer="power_desc"):
    """按订单条件自动挑伙伴。

    prefer: power_desc(战力高→低, 保稳) / power_asc(战力低→高, 省强卡)
            star_asc / star_desc
    used: 已在其它订单中的 partner_id 集合（客户端 in_task，服务端会拒）
    返回 (partner_ids, 说明字符串) 或 (None, 原因)
    """
    cfg = ORDER.get(order_bid)
    if not cfg:
        return None, f"订单 {order_bid} 无本地配置"
    used = set(used or ())
    limit = cfg.get("limit_num", 0)
    conds = [COND.get(x, {}) for x in cfg.get("condition", [])]

    need_star = 0
    need_camps = {}          # camp -> num
    for cd in conds:
        for c in cd.get("conition", []) or []:
            if c[0] == "partner_star":
                need_star = max(need_star, int(c[1]))
            elif c[0] == "partner_camp_type":
                need_camps[int(c[1])] = int(c[2])

    pool = [p for p in partners.values() if p["partner_id"] not in used]

    def key(p):
        if prefer == "power_asc":
            return p.get("power") or 0
        if prefer == "star_asc":
            return (p.get("star") or 0, p.get("power") or 0)
        if prefer == "star_desc":
            return (-(p.get("star") or 0), -(p.get("power") or 0))
        return -(p.get("power") or 0)

    star_ok = sorted([p for p in pool if (p.get("star") or 0) >= need_star], key=key)
    camp_pool = {}
    for p in pool:
        camp_pool.setdefault(p["camp"], []).append(p)
    for c in camp_pool:
        camp_pool[c].sort(key=key)

    chosen = []
    if need_star > 0:
        if not star_ok:
            return None, f"没有 {need_star} 星及以上的伙伴"
        chosen.append(star_ok[0])
    for camp, num in need_camps.items():
        got = sum(1 for p in chosen if p["camp"] == camp)
        for p in camp_pool.get(camp, []):
            if got >= num:
                break
            if p in chosen:
                continue
            chosen.append(p)
            got += 1
        if got < num:
            return None, f"缺少 {CAMP_NAME.get(camp, camp)} 阵营伙伴（需 {num}，只有 {got}）"

    # 补满槽位（用低价值伙伴，避免占用主力）
    if len(chosen) < limit:
        rest = sorted([p for p in pool if p not in chosen],
                      key=lambda p: (p.get("star") or 0, p.get("power") or 0))
        for p in rest:
            if len(chosen) >= limit:
                break
            chosen.append(p)
    if len(chosen) < limit:
        return None, f"可用伙伴不足（需 {limit}，只有 {len(chosen)}）"

    ids = [p["partner_id"] for p in chosen]
    # ★ 修（真 bug）：`11000` 返回的伙伴**没有 `name` / `camp_name` 字段**
    #   ⇒ 原来这里硬取 `p['name']` / `p['camp_name']` 会抛 `KeyError`
    #   ⇒ 调用方（`dispatch_by_config` / `refresh_and_dispatch_loop`）
    #     整个 pick 失败、**一单都派不出去**（活跃度 90020 卡在 1/3）。

    def _pname(p):
        return (p.get("name") or p.get("partner_name")
                or f"pid{p.get('partner_id')}")
    def _cname(p):
        return (p.get("camp_name")
                or CAMP_NAME.get(p.get("camp"), str(p.get("camp"))))
    txt = ", ".join(f"{_pname(p)}(id={p['partner_id']},"
                    f"{p.get('star')}星,{_cname(p)})" for p in chosen)
    return ids, txt


# ==================================================================
# 五、可复用的「按配置派遣」函数（主 agent 集成用）
# ==================================================================
DEFAULT_PLAN = {
    # 只接这些 order_bid（白名单）；为空 = 不看 bid，按 quality_min 过滤
    "task_ids": [],
    # 只接品质 >= 该值的订单（0普通 1精良 2稀有 3史诗 4传说 5不朽）
    "quality_min": 3,
    # 单轮最多接几个（服务端同时进行上限 running_limit=3，每日接取上限 receive_limit=6）
    "max_orders": 3,
    # 手动指定伙伴：{order_bid: [partner_id, ...]}；给了就优先用（校验数量）
    "partners": {},
    # 自动挑伙伴的偏好：power_desc / power_asc / star_asc / star_desc
    "prefer": "power_asc",
    # 接之前先刷新几次（-1 = 刷到有符合条件的为止，上限 refresh_max）
    "refresh_first": False,
    "refresh_max": 2,
    # ★★ 自动刷新（用户要求）：
    #    「自动刷新至派遣的体力值清空（或需要花费钻石）就不刷新了」
    #    ⇒ 刷到出现符合条件的订单为止，但两个条件一命中就停：
    #       ① 情报(energy) < 2000（不够再派一单）
    #       ② 下次刷新要花钻石（免费次数用完 + 道具用完）
    "auto_refresh": False,
    "stop_on_coin": True,
    # ★★ 用户黑名单：这些 order_bid 不接
    "block_ids": [],
    # 接完立刻 23803 type=1 元宝加速（消耗元宝，注意）
    "auto_speedup": False,
    # 加速/接取前先跑 23806 一键领取
    "claim_first": True,
    # 结束再跑一次 23806 一键领取
    "claim_last": True,
    # 只读模式：不刷新/不接取/不加速/不领取
    "dry": False,
}


def dispatch_by_config(r, plan=None, log=print):
    """按配置派遣。返回 dict 结果汇总。

    plan 见 DEFAULT_PLAN；传进来的键会覆盖默认值。
    流程： 23806 领取 -> 23800 查 -> (23804 刷新) -> 23802 接取 -> (23803 加速) -> 23806 领取
    """
    cfg = dict(DEFAULT_PLAN)
    cfg.update(plan or {})
    dp = Dispatch(r, log)
    result = {"steps": [], "dispatched": [], "errors": [], "dry": cfg["dry"]}

    def step(cmd, vals, label):
        if cfg["dry"] and cmd in (23802, 23803, 23804, 23806):
            log(f"    [dry] 跳过 {cmd} {label}")
            result["steps"].append({"cmd": cmd, "label": label, "dry": True})
            return None
        d = r.send(cmd, vals or {}, secs=8)
        log(f"    [{cmd}] {label} -> {json.dumps(d, ensure_ascii=False) if d else '无回包'}")
        result["steps"].append({"cmd": cmd, "label": label, "resp": d})
        return d

    # 0) 先领取
    if cfg["claim_first"]:
        step(23806, {}, "一键领取（前置）")
        time.sleep(1.0)

    # 1) 查列表
    info = step(23800, {}, "查派遣列表")
    if not info:
        result["errors"].append("23800 无回包（帮会等级 < 12 或功能未开启）")
        return result
    orders = info.get("order_list") or []
    result["free_times"] = info.get("free_times")
    result["coin_times"] = info.get("coin_times")

    def candidates(olist):
        out = []
        for o in olist:
            bid = o.get("order_bid")
            if o.get("status") != 1:                       # 只挑未接取
                continue
            # ★★ 用户黑名单（勾了「不接」的）
            if bid in (cfg.get("block_ids") or []):
                continue
            if cfg["task_ids"] and bid not in cfg["task_ids"]:
                continue
            q = (ORDER.get(bid) or {}).get("quality", -1)
            if q < cfg["quality_min"]:
                continue
            out.append(o)
        out.sort(key=lambda o: -(ORDER.get(o.get("order_bid")) or {}).get("quality", 0))
        return out

    # 2) 需要时刷新
    #
    # ★★ 升级（用户要求）：
    #    「自动刷新至派遣的体力值清空（或需要花费钻石）就不刷新了」
    #    ⇒ 语义是「**一边刷一边派，直到体力用光**」，
    #      而不是「刷到一个好订单就停」。
    want_refresh = cfg["refresh_first"] or cfg.get("auto_refresh")
    if want_refresh and cfg.get("auto_refresh") and not cfg["dry"]:
        # ---- ★★ 边刷边派循环（真实语义）----
        try:
            import dispatch_pick as DP
        except Exception:
            DP = None
        if DP is not None:
            def _disp(rr, order):
                bid = order.get("order_bid")
                if bid in (cfg["partners"] or {}):
                    pids = list(cfg["partners"][bid])
                else:
                    pids, why = pick_partners(bid, dp.partners(),
                                              _used_ref[0], cfg["prefer"])
                    if not pids:
                        log(f"    ✗ 选伙伴失败: {why}")
                        return False
                d = rr.send(23802, {"order_id": order.get("order_id"),
                                    "assign_ids": [{"partner_id": p}
                                                   for p in pids]},
                            secs=8)
                ok = bool(d) and d.get("flag") in (1, 256)
                if ok:
                    _used_ref[0].update(pids)
                return ok

            _used_ref = [set()]
            loop = DP.refresh_and_dispatch_loop(
                r, log, cfg.get("task_ids") or [], cfg.get("block_ids") or [],
                quality_min=cfg.get("quality_min", 0),
                max_orders=cfg.get("max_orders", 3),
                max_rounds=max(1, int(cfg.get("refresh_max") or 8)),
                stop_on_coin=cfg.get("stop_on_coin", True),
                dry=cfg["dry"], dispatch_fn=_disp)
            for x in loop.get("dispatched") or []:
                result["dispatched"].append(x)
            result["stopped_by"] = loop.get("stopped_by") or ""
            result["refreshes"] = loop.get("refreshes", 0)
            log(f"  ★ 边刷边派结束：派出 {len(loop.get('dispatched') or [])} 单 / "
                f"刷新 {loop.get('refreshes', 0)} 次")
            log(f"    停止原因: {result['stopped_by']}")
            if cfg["claim_last"]:
                step(23806, {}, "一键领取（收尾）")
            info = step(23800, {}, "最终列表")
            result["final"] = info
            return result

    # ---- 旧的「刷到有合适订单就停」逻辑（保持兼容）----
    if want_refresh and not candidates(orders):
        rmax = cfg["refresh_max"]
        try:
            import dispatch_pick as DP2
        except Exception:
            DP2 = None
        for i in range(max(0, int(rmax or 0))):
            if DP2 is not None and cfg.get("refresh_first"):
                es = DP2.energy_state(r.assets() or {})
                if not es["enough"]:
                    log(f"    ⏹ 停止刷新：{es['why']}")
                    result["stopped_by"] = es["why"]
                    break
                rs = DP2.refresh_state(info)
                if cfg.get("stop_on_coin", True) and rs["stop"]:
                    log(f"    ⏹ 停止刷新：{rs['why']}")
                    result["stopped_by"] = rs["why"]
                    break
            step(23804, {}, f"刷新 #{i+1}")
            time.sleep(1.2)
            info = step(23800, {}, "刷新后重查")
            orders = (info or {}).get("order_list") or []
            result["free_times"] = (info or {}).get("free_times")
            result["coin_times"] = (info or {}).get("coin_times")
            if candidates(orders):
                log(f"    ✔ 刷到符合条件的订单（刷了 {i+1} 次）")
                break

    # 3) 接取
    partners = dp.partners()
    log(f"    伙伴池 {len(partners)} 个")
    used = set()
    # 已在其它订单中的伙伴不能重复用
    for o in orders:
        for a in o.get("assign_ids") or []:
            used.add(a.get("partner_id"))

    todo = candidates(orders)[:max(0, cfg["max_orders"])]
    if not todo:
        log("    没有符合条件的订单（可调 quality_min / task_ids / refresh_first）")
    for o in todo:
        oid, bid = o["order_id"], o["order_bid"]
        log(f"  → 订单 order_id={oid} {order_desc(bid)}")
        if bid in (cfg["partners"] or {}):
            pids = list(cfg["partners"][bid])
            log(f"    手动指定伙伴 {pids}")
        else:
            pids, why = pick_partners(bid, partners, used, cfg["prefer"])
            if not pids:
                log(f"    ✗ 自动选伙伴失败: {why}")
                result["errors"].append(f"order_bid={bid}: {why}")
                continue
            log(f"    自动选伙伴: {why}")
        d = step(23802, {"order_id": oid,
                         "assign_ids": [{"partner_id": p} for p in pids]},
                 f"派出 order_id={oid}")
        ok = bool(d) and d.get("flag") in (1, 256)
        log(f"    {'✔' if ok else '✗'} 派遣 {'成功' if ok else '失败'}"
            + (f" msg={d.get('msg')}" if d and d.get('msg') else ""))
        if ok:
            used.update(pids)
            result["dispatched"].append({"order_id": oid, "order_bid": bid,
                                         "partners": pids})
        time.sleep(1.2)

    # 4) 加速
    if cfg["auto_speedup"]:
        info = step(23800, {}, "加速前重查")
        for o in (info or {}).get("order_list") or []:
            if o.get("status") != 2:
                continue
            step(23803, {"order_id": o["order_id"], "type": 1},
                 f"加速 order_id={o['order_id']}")
            time.sleep(1.0)

    # 5) 收尾领取
    if cfg["claim_last"]:
        step(23806, {}, "一键领取（收尾）")

    info = step(23800, {}, "最终列表")
    result["final"] = info
    return result


# ==================================================================
# 六、探测各阶段
# ==================================================================
def print_orders(info, partners=None):
    if not info:
        print("  ✗ 23800 无回包")
        return
    print(f"  free_times(今日免费刷新已用)={info.get('free_times')}  "
          f"coin_times(元宝刷新已用)={info.get('coin_times')}")
    ol = info.get("order_list") or []
    print(f"  订单数 = {len(ol)}")
    for o in ol:
        bid = o.get("order_bid")
        c = ORDER.get(bid) or {}
        print(f"\n  ── order_id={o.get('order_id')}  bid={bid}  "
              f"status={o.get('status')}({STATUS_NAME.get(o.get('status'))})")
        print(f"     名称={c.get('name')}  品质={c.get('quality')}({QUALITY_NAME.get(c.get('quality'))})"
              f"  槽位={c.get('limit_num')}  时长={fmt_time(c.get('need_time'))}")
        print(f"     情报消耗={c.get('expend')}  奖励={c.get('award')}")
        conds = [COND.get(x, {}).get("desc", f"cond{x}") for x in c.get("condition", [])]
        print(f"     条件: {' + '.join(conds) if conds else '无'}")
        et = o.get("end_time") or 0
        if et:
            print(f"     end_time={et}  剩余={fmt_time(max(0, et - int(time.time())))}"
                  f"  加速元宝={quick_gold(max(0, et - int(time.time())))}")
        aids = o.get("assign_ids") or []
        if aids and partners:
            names = []
            for a in aids:
                p = partners.get(a.get("partner_id"), {})
                names.append(f"{p.get('name','?')}(id={a.get('partner_id')},"
                             f"{p.get('star','?')}星,{p.get('camp_name','?')})")
            print(f"     已派伙伴: {', '.join(names)}")
        elif aids:
            print(f"     已派伙伴: {aids}")


def phase_list(dp):
    print("\n=== [1] 23805 活动状态 ===")
    d = dp.activity()
    print(f"  -> {json.dumps(d, ensure_ascii=False) if d else '无回包'}")

    print("\n=== [2] 11025 伙伴池 ===")
    ps = dp.partners()
    print(f"  伙伴数 = {len(ps)}")
    by_camp = {}
    for p in ps.values():
        by_camp.setdefault(p["camp"], []).append(p)
    for c in sorted(by_camp):
        mx = max(p["star"] for p in by_camp[c])
        print(f"    {CAMP_NAME.get(c, c)}: {len(by_camp[c])} 个, 最高 {mx} 星")
    tops = sorted(ps.values(), key=lambda p: -(p.get("star") or 0))[:10]
    print("  星级最高 10 个:")
    for p in tops:
        print(f"    id={p['partner_id']:<8} {p['name']:<10} {p['star']}星 "
              f"lev={p['lev']} power={p.get('power')} camp={p['camp_name']}")

    print("\n=== [3] 23800 派遣列表 ===")
    info = dp.info()
    print_orders(info, ps)
    return info, ps


def phase_refresh(dp, times=1):
    print(f"\n=== 23804 刷新 x{times} ===")
    for i in range(times):
        d = dp.refresh()
        print(f"  第{i+1}次 -> {json.dumps(d, ensure_ascii=False) if d else '无回包'}")
        time.sleep(1.2)
    print("\n--- 刷新后列表 ---")
    print_orders(dp.info(), dp.partners())


def phase_claim(dp):
    print("\n=== 23806 一键领取 ===")
    d = dp.quick_claim()
    print(f"  -> {json.dumps(d, ensure_ascii=False) if d else '无回包'}")


def phase_cycle(dp, plan):
    print("\n=== 按配置派遣 ===")
    res = dispatch_by_config(dp.r, plan)
    print("\n--- 结果 ---")
    print(json.dumps(res, ensure_ascii=False, indent=1, default=str))
    return res


def phase_finish(dp, type_):
    """把进行中的订单逐个 23803。type_=1 加速, type_=0 领取。"""
    info = dp.info()
    if not info:
        print("  23800 无回包")
        return
    for o in info.get("order_list") or []:
        if type_ == 1 and o.get("status") != 2:
            continue
        if type_ == 0 and o.get("status") != 3:
            continue
        d = dp.finish(o["order_id"], type_)
        print(f"  23803 order_id={o['order_id']} type={type_} -> "
              f"{json.dumps(d, ensure_ascii=False) if d else '无回包'}")
        time.sleep(1.2)


# ==================================================================
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--user", default="demo_user")
    ap.add_argument("--pw", default="demo_user")
    ap.add_argument("--channel", default="gjx")
    ap.add_argument("--phase", default="all",
                    choices=["all", "list", "refresh", "dispatch", "claim",
                             "speedup", "collect"])
    ap.add_argument("--refresh-times", type=int, default=1)
    ap.add_argument("--quality-min", type=int, default=3)
    ap.add_argument("--max-orders", type=int, default=3)
    ap.add_argument("--task-ids", default="", help="逗号分隔 order_bid 白名单")
    ap.add_argument("--prefer", default="power_asc")
    ap.add_argument("--refresh-first", action="store_true")
    ap.add_argument("--auto-speedup", action="store_true")
    ap.add_argument("--dry", action="store_true")
    a = ap.parse_args()

    print(f"[配置] 订单 {len(ORDER)} 条 / 条件 {len(COND)} 条 / 伙伴 {len(PCAMP)} 个")
    print(f"[配置] 帮会等级门槛 guild_lev={CONST.get('guild_lev', {}).get('val')} "
          f"({CONST.get('guild_lev', {}).get('desc')})")
    print(f"[配置] 最大任务数={CONST.get('max_quest', {}).get('val')} "
          f"免费刷新={CONST.get('refresh_free_count', {}).get('val')}")

    ol = OfflineLogin(a.user, a.pw, log=print, channel=a.channel)
    roles = ol.fetch_roles()
    if not roles:
        print(f"[!] 取角色失败: {getattr(ol, 'last_error', '')}")
        return
    top = max(roles, key=lambda x: x.get("lev") or 0)
    print(f"[账号] {a.user}@{a.channel} -> 角色 {top.get('name')} lev={top.get('lev')} "
          f"rid={top.get('rid')}")
    bot = ol.connect(top)
    if not bot:
        print("[!] 进服失败")
        return
    r = R(bot, log=print)
    dp = Dispatch(r, log=print)

    plan = {"task_ids": [int(x) for x in a.task_ids.split(",") if x.strip()],
            "quality_min": a.quality_min,
            "max_orders": a.max_orders,
            "prefer": a.prefer,
            "refresh_first": a.refresh_first,
            "auto_speedup": a.auto_speedup,
            "dry": a.dry}
    print(f"[plan] {json.dumps(plan, ensure_ascii=False)}")

    try:
        if a.phase in ("all", "list"):
            phase_list(dp)
        if a.phase == "refresh":
            phase_refresh(dp, a.refresh_times)
        if a.phase in ("all", "dispatch"):
            phase_cycle(dp, plan)
        if a.phase == "claim":
            phase_claim(dp)
        if a.phase == "speedup":
            phase_finish(dp, 1)
        if a.phase == "collect":
            phase_finish(dp, 0)
    except Exception as e:
        import traceback
        traceback.print_exc()
    finally:
        try:
            bot.close()
        except Exception:
            pass


if __name__ == "__main__":
    main()
