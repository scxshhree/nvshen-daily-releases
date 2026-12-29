#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""装备合成（战争工厂 / forgehouse）只读面板。

## 这个面板是给哪个玩法做的

「战争工厂」= 客户端 `src_lua/game/forgehouse/`，主界面
`forgehouse_window.lua`。它里面有**三个并列的 Tab**（`:58-62`）：

```lua
local tab_name_list = {
    [1] = TI18N("裝備鍛造"),   -- 第一页（义肢-手臂）
    [2] = TI18N("芯片合成"),   -- 第二页（义肢-躯干）
    [3] = TI18N("寶石合成"),   -- 第三页（义肢-端脑）
}
```

★ 别和 `src_lua/game/equipmake/` 搞混 —— 那是**橙裝製作**（伙伴专属橙装
  合成/进阶，走 `11080 {partner_id, eqm_type}`），本面板不做它。
  两者**共用 11080 命令号**，靠字段区分（这个坑 `mk_equipmake` 踩过）。

## 协议依据（逐行对过客户端 Lua）

```text
11079 {base_id:uint32, num:uint32}
      -> {type:uint8, coin:uint32, list:[{bid:uint16, num:uint16}]}
      出处 src_lua/game/forgehouse/forgehouse_controller.lua:44-59
           sender11079 / handle11079
      ★ handle11079 的原文逻辑（`:51-59`）：
            if next(data.list) == nil then
                message("暫時無法合成任何裝備或銅錢不足"); return end
            if data.type == 0 then
                self:openEquipmentAllSynthesisWindow(true, data) end
        ⇒ **`type == 0` 才代表「材料+铜钱都够、可以合成」**；
          `type == 2/3` 是「不够」，`list` 通常为空。
      ★ `list[].bid` = 产物 bid，`list[].num` = **能做几个**（不是需要几个）。

11080 {base_id, num}   合成指定 base_id（num 个）→ {result, msg}
      出处 同文件 :60-72 send11080 / handle11080（`message(data.msg)`）

11081 {base_id, num}   ★ 一键合成（整条链一路做到底）→ {result, msg}
      出处 同文件 :73-86 send11081 / handle11081
      ★ 客户端的真实发法（`forgehouse_window.lua:364-376`）：
            local base_id = eqm_comp_list[cur_index][#eqm_comp_list[cur_index]].id
            controller:getModel():setCompSendID(base_id)
            controller:send11079(base_id)          -- num 缺省 = 0
        点「確定」（`equipment_all_synthesis_window.lua:49-54`）：
            controller:send11081(send_id)          -- num 也是缺省 = 0
        ⇒ **一键合成用的是本组「最高阶 id」+ `num=0`**（服务端自己算满）。

11082 {}               合成记录 → {logs:[…]}（只读，本面板不发）
      出处 同文件 :100-106
```

## 配置依据（`src_lua/config/partner_eqm_data.lua`）

```lua
Config.PartnerEqmData.data_eqm_compose_id = {      -- 第 472-546 行
  [1] = { [1]={id=40102, type=1, expend={{40101,3},{1,1056}}, next_id=40103}, …
          [16]={id=40117, type=1, expend={{40116,3},{1,4494242}}, next_id=0} },
  [2] = { … type=3 … 40202..40217 },     -- 芯片合成
  [3] = { … type=4 … 40302..40317 },     -- 寶石合成
  [4] = { … type=2 … 40402..40417 },     -- 腳部（第四个 Tab，客户端没给名字）
}
config 里的 type 与服务端 11079 回包的 type 同义（1/3/4/2 是**组标识**，
0 才是「可合成」—— 两者是不同维度，别混）。

expend = {{材料bid, 材料数}, {铜钱bid=1, 铜钱数}}
```

物品名走 `panel_bag.load_item_names()`（扫 `config/item_data*.lua`，4067 条）。

## 材料从哪个背包读（容易错，写清楚）

* **材料（40101/40201/40301/40401…）在装备背包 = `10501`**
  依据：`forgehouse_window.lua:303` 与 `:237` 都是
  `backpackModel:getPackItemNumByBid(BackPackConst.Bag_Code.EQUIPS, bid)`，
  而 `backpack_const.lua:7` `EQUIPS = 3`，
  `backpack_controller.lua:81-84` `handle10501` 把 `bag_code` 设成 `EQUIPS`
  ⇒ **10501 才是装备背包**（10502 是家园 HOME，见 `:119-122`）。
* **铜钱（bid=1）不在任何背包里**，它是「角色资源」：
  `backpack_model.lua:getItemNumByBid` 第一步查
  `Config.ItemData.data_assets_id2label[bid]`（`item_data.lua` 里 `[1]='coin'`），
  命中就 `return role_vo['coin']` ⇒ 必须读 `10302.coin`。
  ⇒ 本面板 = `10501`（材料）+ `10302`（铜钱）。

## 两个 Tab

```text
Tab1 可合成装备：产物ID | 产物名 | 组 | 材料 | 需材料 | 持有 | 铜钱/个 |
                 能做几个(配置算) | 服务端 says | 状态
Tab2 装备背包：  装备ID | 名称 | 数量（10501 全量，方便核对材料）
```

「服务端 says」来自 `11079` 的 `type/list`（点了「查服务端预览」才有）；
「能做几个」是**本地按 10501 库存 + 10302 铜钱算的**，两者对照看，
不一致就说明有别的材料来源（或铜钱不够）。

## 用法

```bash
python -X utf8 panel_equip.py                 # 开窗（演示数据）
python -X utf8 panel_equip.py --headless      # 文本表格（自检）
python -X utf8 panel_equip.py --selftest      # 只验合成链表解析
python -X utf8 panel_equip.py -a 账号 -p 密码 --srv ns_471
```

```python
from panel_equip import EquipPanel
w = EquipPanel(bot_getter=lambda: my_bot, log=print)
w.refresh()               # 10501 + 10302（只读）
w.refresh_server()        # 额外发 11079 预览（仍只读）
```
"""
import argparse
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")      # ★ EXE 兼容
except Exception:
    pass

# ---------------- 协议号 ----------------
CMD_PREVIEW = 11079        # 一键合成预览（只读，本面板可发）
CMD_MAKE = 11080           # 合成（**本面板不发**）
CMD_MAKE_ALL = 11081       # 一键合成（**本面板不发**）
CMD_LOG = 11082            # 合成记录（只读；本面板不发，留作说明）
CMD_BAG_EQUIP = 10501      # ★ 装备背包（材料在这里）
CMD_BAG_PROP = 10500       # 道具背包（本面板不用）
CMD_ASSETS = 10302         # 资源面板（★ 铜钱 coin 只在这里）

# ---------------- 常量 ----------------
COIN_BID = 1               # item_data.lua data_assets_id2label[1] = 'coin'
#: config 里的 type → 人话（`partner_eqm_data.lua:475/493/511/529`）
TYPE_NAME = {1: "裝備鍛造", 3: "芯片合成", 4: "寶石合成", 2: "腳部義肢"}
#: 11079 回包的 type → 人话（`forgehouse_controller.lua:56` 只认 0）
SERVER_TYPE = {0: "可合成", 2: "材料/铜钱不足", 3: "材料/铜钱不足"}

_CACHE = {}


def cfg_dir():
    """返回客户端配置目录（含 partner_eqm_data.lua），找不到返回空串。"""
    cands = [os.environ.get("NVSEN_CONFIG_DIR", ""),
             os.path.join(HERE, "src_lua", "config"),
             os.path.normpath(os.path.join(HERE, "..", "src_lua", "config")),
             r"..\src_lua\config"]
    for p in cands:
        if not p:
            continue
        try:
            if os.path.isfile(os.path.join(p, "partner_eqm_data.lua")):
                return os.path.normpath(p)
        except OSError:
            continue
    return ""


def load_compose_cfg(use_cache=True):
    """解析合成链配置（复用 `task_feature.eqm_compose_table()`，避免两处实现）。

    Returns:
        dict：`{"groups":[{no,type,ids,rows}], "by_id":{id:row}, "path":…}`。
        `task_feature` 导入失败时自己扫一遍配置（降级但同语义）。

    出处：`src_lua/config/partner_eqm_data.lua` 第 **472-546** 行
         `Config.PartnerEqmData.data_eqm_compose_id`
    """
    if use_cache and "compose" in _CACHE:
        return _CACHE["compose"]
    try:
        import task_feature as TF
        out = TF.eqm_compose_table()
    except Exception:                                     # noqa: BLE001
        out = _parse_compose_fallback()
    _CACHE["compose"] = out
    return out


def _parse_compose_fallback():
    """`task_feature` 不可用时的兜底解析（正则与那边保持一致）。"""
    import re
    out = {"groups": [], "by_id": {}, "path": ""}
    d = cfg_dir()
    if not d:
        return out
    p = os.path.join(d, "partner_eqm_data.lua")
    out["path"] = p
    try:
        text = open(p, encoding="utf-8", errors="replace").read()
    except OSError:
        return out
    i = text.find("data_eqm_compose_id = {")
    j = text.find("data_eqm_compose_id_fun")
    seg = text[i:j] if i >= 0 else text
    pat = re.compile(r"\{id=(\d+), type=(\d+), expend=\{\{(\d+),(\d+)\},"
                     r"\{(\d+),(\d+)\}\}, next_id=(\d+)\}")
    rows = [{"id": int(m.group(1)), "type": int(m.group(2)),
             "mat_bid": int(m.group(3)), "mat_num": int(m.group(4)),
             "coin_bid": int(m.group(5)), "coin": int(m.group(6)),
             "next_id": int(m.group(7))} for m in pat.finditer(seg)]
    groups, cur = [], []
    for r in rows:
        if cur and r["type"] != cur[-1]["type"]:
            groups.append(cur)
            cur = []
        cur.append(r)
    if cur:
        groups.append(cur)
    for gi, g in enumerate(groups, 1):
        out["groups"].append({"no": gi, "type": g[0]["type"],
                              "ids": [r["id"] for r in g], "rows": g})
        for r in g:
            out["by_id"][r["id"]] = r
    return out


def item_names():
    """道具名表（复用 `panel_bag.load_item_names()`）。"""
    try:
        import panel_bag
        return panel_bag.load_item_names()
    except Exception:                                     # noqa: BLE001
        return {}


def iname(bid, names=None):
    """道具 id → 中文名；查不到返回 `#bid`。"""
    tb = names if names is not None else item_names()
    if bid is None:
        return "—"
    try:
        nm = tb.get(int(bid))
    except (TypeError, ValueError):
        nm = None
    return nm or ("#%s" % bid)


def fmt_num(v):
    """千分位；非数字原样返回。"""
    try:
        return "{:,}".format(int(v))
    except (TypeError, ValueError):
        return "—" if v is None else str(v)


# ======================================================================
# 协议层（只读）
# ======================================================================
def _as_dict(x):
    """回包强制成 dict。"""
    return x if isinstance(x, dict) else {}


def fetch_bag_equip(r, secs=10.0):
    """发 `10501 {}` 拉**装备背包**，返回 `{base_id: 数量}`。

    Args:
        r: `task_feature.make_r(bot, log)` 造的 R 对象。
        secs: 等回包秒数。

    Returns:
        dict[int, int]。无回包返回 `{}`。

    ★ 为什么是 10501 不是 10500/10502：
      `forgehouse_window.lua:237/303` 查材料用的是
      `getPackItemNumByBid(BackPackConst.Bag_Code.EQUIPS, bid)`，
      `backpack_const.lua:7` `EQUIPS = 3`，而
      `backpack_controller.lua:81-84` 把 `handle10501` 的 bag_code 设成 EQUIPS。
      ⇒ 装备类材料（40101/40201/40301/40401…）在 10501。
    """
    try:
        d = _as_dict(r.send(CMD_BAG_EQUIP, {}, secs=secs))
    except Exception:                                     # noqa: BLE001
        return {}
    bag = {}
    for it in (d.get("item_list") or []):
        if not isinstance(it, dict):
            continue
        try:
            bid = int(it.get("base_id") or it.get("bid") or 0)
            qty = int(it.get("quantity") or it.get("num") or 0)
        except (TypeError, ValueError):
            continue
        if bid:
            bag[bid] = bag.get(bid, 0) + qty
    return bag


def _has_send_schema(cmd, use_cache=True):
    """该命令号在 `protos.json` 的 **send** 表里是否存在（能不能主动发）。

    Returns:
        bool。`protos.json` 读不到时返回 True（乐观，让调用方照常试）。

    ★ 为什么需要：`10302` 在 `protos.json` 里 **send = null** —— 它是
      服务端推送，发不出去。`r.send(10302)` 会让 `codec.body()` 抛 KeyError，
      被 `task_feature._ask` 记进 `_ENCODE_ERRORS`，看着像故障。
    """
    key = "send_schema"
    if use_cache and key in _CACHE:
        tb = _CACHE[key]
    else:
        tb = None
        try:
            import json
            with open(os.path.join(HERE, "protos.json"),
                      encoding="utf-8") as fp:
                tb = (json.load(fp) or {}).get("send") or {}
        except Exception:                                 # noqa: BLE001
            tb = None
        _CACHE[key] = tb
    if tb is None:
        return True
    return tb.get(str(cmd)) is not None


def fetch_assets(r, secs=6.0):
    """取 `10302` 资源面板（铜钱在这里，不在背包）。

    Args:
        r: R 对象；优先用 `.assets()`（会扫帧缓存），**确认 send 表存在**
           时才退回去发 10302。

    Returns:
        dict：`{lev, coin, gold, activity, …}`；失败返回 `{}`。

    ★ 依据：`backpack_model.lua:getItemNumByBid` 开头先查
      `Config.ItemData.data_assets_id2label[bid]`，命中就返回 `role_vo[str]`。
      `item_data.lua` 里 `[1]='coin'` ⇒ 铜钱走角色资源（10302），
      背包里永远查不到铜钱。

    ★ 为什么不能直接 `r.send(10302)`：
      `protos.json` 的 send 表里 **没有 10302**（它是服务端推送），
      编码会抛 `KeyError` 并被记账成「编码失败」。必须先问 `_has_send_schema`。
    """
    d = {}
    fn = getattr(r, "assets", None)
    if callable(fn):
        try:
            d = _as_dict(fn(secs=min(2.5, max(1.0, float(secs))),
                            refresh=True))
        except TypeError:
            try:
                d = _as_dict(fn())
            except Exception:                             # noqa: BLE001
                d = {}
        except Exception:                                 # noqa: BLE001
            d = {}
    if not d and _has_send_schema(CMD_ASSETS):
        try:
            d = _as_dict(r.send(CMD_ASSETS, {}, secs=secs))
        except Exception:                                 # noqa: BLE001
            return {}
    return d


def fetch_preview(r, base_id, num=0, secs=8.0):
    """发 `11079 {base_id, num}` 拿服务端「可合成预览」（只读）。

    Args:
        r: R 对象。
        base_id: 合成产物的 bid（必须是 `data_eqm_compose_id` 里的 id）。
        num: 传 0 = 让服务端自己算满（客户端一键合成就传 0）。
        secs: 等回包秒数。

    Returns:
        dict：`{"type":int, "coin":int, "list":[{bid,num}], "_ok":bool}`。
        无回包返回 `{}`。

    ★ `type == 0` 才是「可以合成」
      （`forgehouse_controller.lua:56` `if data.type == 0 then`）。
    """
    try:
        d = _as_dict(r.send(CMD_PREVIEW, {"base_id": int(base_id),
                                          "num": int(num)}, secs=secs))
    except Exception:                                     # noqa: BLE001
        return {}
    if d:
        d["_ok"] = d.get("type") == 0 and bool(d.get("list"))
    return d


def fetch_preview_all(r, groups=None, secs=8.0, log=None):
    """对**每组最低阶**跑一次 11079，返回 `{bid: 回包}`。

    只打每组最低阶（4 次），因为：
      * 高阶能不能做蕴含在「低阶能不能做」里（材料都是低阶递进的）；
      * 每组都打一遍 64 条要 64 次 RTT，面板会卡很久
        （`task_feature.RShim.MIN_GAP = 0.6` 限速，64 次 ≈ 40 秒起）。

    Args:
        r: R 对象。
        groups: `load_compose_cfg()["groups"]`；None = 自动。
        secs: 单次等回包秒数。
        log: 日志回调。

    Returns:
        dict：`{40102: {"type":0,"coin":5280,"list":[…],"_ok":True}, …}`
    """
    groups = groups if groups is not None else load_compose_cfg().get("groups")
    out = {}
    for g in (groups or []):
        bid = g["ids"][0]
        d = fetch_preview(r, bid, 0, secs=secs)
        out[bid] = d
        if callable(log):
            log("11079 base_id=%s -> type=%s coin=%s list=%s"
                % (bid, d.get("type"), d.get("coin"),
                   len(d.get("list") or [])))
    return out


# ======================================================================
# 组装行数据（GUI 与 headless 共用）
# ======================================================================
def build_compose_rows(cfg=None, bag=None, assets=None, preview=None,
                       names=None):
    """组装 Tab1「可合成装备」行。

    Args:
        cfg: `load_compose_cfg()`；None = 自动。
        bag: `{bid: qty}`（装备背包 10501）；None/空 = 材料全按 0 算。
        assets: 10302 资源 dict（取 `coin`）；None/空 = 铜钱按 0 算。
        preview: `{base_id: 11079 回包}`；None = 不显示「服务端 says」。
        names: 道具名表；None = 自动。

    Returns:
        list[dict]，每行字段：

            id, name, group, type, type_name,
            mat_bid, mat_name, mat_num, mat_have, mat_ok,
            coin, coin_have, coin_ok,
            can_by_cfg,          # 本地按库存算「能做几个」
            srv_type, srv_type_cn, srv_can, srv_note,
            ok, note             # ok=本地判定能不能做（材料+铜钱都够）
    """
    cfg = cfg if cfg is not None else load_compose_cfg()
    names = names if names is not None else item_names()
    bag = bag or {}
    assets = assets or {}
    preview = preview or {}
    try:
        coin_have = int(assets.get("coin") or 0)
    except (TypeError, ValueError):
        coin_have = 0
    if not coin_have:
        # ★ 退路：有些调用方会把铜钱直接塞进 bag（面板 set_data 会这么干）
        coin_have = int(bag.get(COIN_BID, 0) or 0)

    out = []
    for g in (cfg.get("groups") or []):
        for row in g.get("rows") or []:
            bid = row["id"]
            mat_bid = row["mat_bid"]
            mat_need = int(row["mat_num"] or 0)
            mat_have = int(bag.get(mat_bid, 0) or 0)
            coin = int(row["coin"] or 0)
            can_by_mat = (mat_have // mat_need) if mat_need else 0
            can_by_coin = (coin_have // coin) if coin else can_by_mat
            can_by_cfg = min(can_by_mat, can_by_coin) if coin else can_by_mat
            pv = preview.get(bid) or {}
            srv_type = pv.get("type")
            srv_can = 0
            for x in (pv.get("list") or []):
                if isinstance(x, dict) and x.get("bid") == bid:
                    srv_can = int(x.get("num") or 0)
                    break
            ok = can_by_mat > 0 and (not coin or can_by_coin > 0)
            note = ""
            if not mat_have:
                note = "缺材料"
            elif can_by_mat <= 0:
                note = "材料不足（差 %s）" % fmt_num(mat_need - mat_have)
            elif coin and can_by_coin <= 0:
                note = "铜钱不足（需 %s，有 %s）" % (fmt_num(coin),
                                                    fmt_num(coin_have))
            elif pv and srv_type not in (0, None):
                note = "服务端：%s" % SERVER_TYPE.get(srv_type,
                                                    "type=%s" % srv_type)
            else:
                note = ("可做 %d 个" % can_by_cfg) if can_by_cfg else "不足"
                # ★ 服务端数字与本地推导不一致时点出来（比对账更有价值）
                if pv and srv_can != can_by_cfg:
                    note += "（服务端说 %d，差 %d）" % (
                        srv_can, abs(srv_can - can_by_cfg))
            out.append({
                "id": bid,
                "name": iname(bid, names),
                "group": g["no"],
                "type": g["type"],
                "type_name": TYPE_NAME.get(g["type"], "组%s" % g["no"]),
                "mat_bid": mat_bid,
                "mat_name": iname(mat_bid, names),
                "mat_num": mat_need,
                "mat_have": mat_have,
                "mat_ok": mat_have >= mat_need,
                "coin": coin,
                "coin_have": coin_have,
                "coin_ok": (coin_have >= coin) if coin else True,
                "can_by_cfg": can_by_cfg,
                "srv_type": srv_type,
                "srv_type_cn": SERVER_TYPE.get(srv_type, "未查"),
                "srv_can": srv_can,
                "srv_note": ("服务端可做 %d 个" % srv_can) if pv else "",
                "ok": ok,
                "note": note or ("可做 %d 个" % can_by_cfg if can_by_cfg
                                else "不足"),
                "next_id": row.get("next_id") or 0,
                "raw": row,
            })
    out.sort(key=lambda x: (x["group"], x["id"]))
    return out


def build_equip_rows(bag=None, names=None):
    """组装 Tab2「装备背包」行（10501 全量）。

    Args:
        bag: `{bid: qty}`（`fetch_bag_equip()`）。
        names: 道具名表。

    Returns:
        list[dict]：`{bid, name, qty, is_mat, use_by}`，数量降序。
            `is_mat` = 这个 bid 是不是合成链里用到的材料；
            `use_by` = 用到它的产物 id 列表（方便对照「这批材料能做什么」）。
    """
    names = names if names is not None else item_names()
    cfg = load_compose_cfg()
    mat_use = {}
    for row in (cfg.get("by_id") or {}).values():
        mat_use.setdefault(row["mat_bid"], []).append(row["id"])
    out = []
    for bid, qty in (bag or {}).items():
        try:
            b = int(bid)
            q = int(qty)
        except (TypeError, ValueError):
            continue
        out.append({"bid": b, "name": iname(b, names), "qty": q,
                    "is_mat": b in mat_use,
                    "use_by": sorted(mat_use.get(b) or [])})
    out.sort(key=lambda x: (-x["qty"], x["bid"]))
    return out


def summarize(rows):
    """统计摘要：可做条数 / 各组情况 / 前端能做的最高阶产物。

    Returns:
        dict：`{"n_total","n_ok","groups":{no:{type,name,ok,total}},
               "best":可做的最高阶产物 id 或 0, "coin":铜钱}`。
    """
    rows = rows or []
    groups = {}
    best = 0
    for r in rows:
        g = groups.setdefault(r["group"], {"no": r["group"],
                                           "type_name": r["type_name"],
                                           "ok": 0, "total": 0,
                                           "ids": []})
        g["total"] += 1
        if r["ok"]:
            g["ok"] += 1
            g["ids"].append(r["id"])
            if r["id"] > best:
                best = r["id"]
    return {"n_total": len(rows),
            "n_ok": sum(1 for r in rows if r["ok"]),
            "groups": groups,
            "best": best,
            "coin": (rows[0]["coin_have"] if rows else 0)}


def fmt_summary(st):
    """把 `summarize()` 拼成一行中文摘要。"""
    st = st or {}
    parts = []
    for no in sorted(st.get("groups") or {}):
        g = st["groups"][no]
        parts.append("%s %d/%d" % (g["type_name"], g["ok"], g["total"]))
    if not parts:
        return "合成链未加载（配置 partner_eqm_data.lua 读不到）"
    return ("可做 %d / %d 条 · 「%s」（配置推导，最高可做 id=%s）"
            % (st.get("n_ok", 0), st.get("n_total", 0),
               " / ".join(parts), st.get("best") or "无"))


# ======================================================================
# Qt 面板
# ======================================================================
def _qt():
    """延迟导入 PyQt5。"""
    from PyQt5 import QtCore, QtGui, QtWidgets
    return QtCore, QtGui, QtWidgets


T1_COLS = ("产物ID", "产物名", "组", "材料", "需", "持有", "铜钱/个",
           "能做(配置)", "服务端", "状态")
(T1_ID, T1_NAME, T1_GROUP, T1_MAT, T1_NEED, T1_HAVE, T1_COIN,
 T1_CAN, T1_SRV, T1_STATE) = range(len(T1_COLS))

T2_COLS = ("装备ID", "名称", "数量", "是合成材料", "被哪些产物用到")
(T2_ID, T2_NAME, T2_QTY, T2_ISMAT, T2_USE) = range(len(T2_COLS))


try:
    _QtCore, _QtGui, _QtWidgets = _qt()

    class _NumItem(_QtWidgets.QTableWidgetItem):
        """数值单元格：排序按数值（`UserRole` 存 int），显示可带千分位。"""

        def __init__(self, text, number=None):
            super(_NumItem, self).__init__(str(text))
            self._num = number
            self.setData(_QtCore.Qt.UserRole, number)
            self.setTextAlignment(_QtCore.Qt.AlignRight
                                  | _QtCore.Qt.AlignVCenter)
            self.setFlags(_QtCore.Qt.ItemIsEnabled | _QtCore.Qt.ItemIsSelectable)

        def __lt__(self, other):
            """按 UserRole 数值排序，取不到退回字符串比较。"""
            try:
                return float(self._num) < float(other.data(_QtCore.Qt.UserRole))
            except (TypeError, ValueError):
                return super(_NumItem, self).__lt__(other)

    class _Worker(_QtCore.QThread):
        """后台拉 10501 + 10302（可选再加 4 次 11079 预览）。"""

        done = _QtCore.pyqtSignal(object, object, object)  # bag, assets, preview
        failed = _QtCore.pyqtSignal(str)
        logged = _QtCore.pyqtSignal(str)

        def __init__(self, r, want_preview=False, groups=None, parent=None):
            super(_Worker, self).__init__(parent)
            self.r = r
            self.want_preview = want_preview
            self.groups = groups

        def run(self):
            """线程体：10501 → 10302 →（可选）4×11079 → emit。"""
            try:
                self.logged.emit("拉 10501 装备背包（合成材料）…")
                bag = fetch_bag_equip(self.r)
                self.logged.emit("拉 10302 资源（铜钱）…")
                assets = fetch_assets(self.r)
                preview = {}
                if self.want_preview:
                    self.logged.emit("跑 11079 预览（每组最低阶，共 4 次）…")
                    preview = fetch_preview_all(
                        self.r, self.groups,
                        log=lambda s: self.logged.emit(s))
                self.done.emit(bag, assets, preview)
            except Exception as e:                        # noqa: BLE001
                self.failed.emit("%s: %s" % (type(e).__name__, e))

    class EquipPanel(_QtWidgets.QWidget):
        """装备合成（战争工厂）只读面板。

        Tab1 可合成装备：产物ID / 产物名 / 组 / 材料 / 需 / 持有 / 铜钱/个 /
                         能做(配置) / 服务端 / 状态
        Tab2 装备背包：装备ID / 名称 / 数量 / 是合成材料 / 被哪些产物用到

        Args:
            bot_getter: 无参函数，返回带 `.cli` 的 bot；None = 只能 set_data。
            parent: 父控件。
            log: 日志回调。

        ★ 只读：只发 `10501` / `10302` / `11079`；
          **绝不发** 11080（合成）与 11081（一键合成）。
        """

        def __init__(self, bot_getter=None, parent=None, log=None):
            super(EquipPanel, self).__init__(parent)
            self._bot_getter = bot_getter
            self._log_fn = log
            self._worker = None
            self._rows = []
            self._equips = []
            self._bag = {}
            self._assets = {}
            self._preview = {}
            self._cfg = load_compose_cfg()
            self._names = item_names()
            self._build_ui()

        # ------------------------------------------------ UI
        def _build_ui(self):
            """搭界面。"""
            v = _QtWidgets.QVBoxLayout(self)
            v.setContentsMargins(8, 8, 8, 8)
            v.setSpacing(6)

            bar = _QtWidgets.QHBoxLayout()
            self.btn_refresh = _QtWidgets.QPushButton("刷新（10501 + 10302）")
            self.btn_refresh.setToolTip(
                "只读：装备背包 + 资源面板；不发合成命令")
            self.btn_refresh.clicked.connect(self.refresh)
            bar.addWidget(self.btn_refresh)

            self.btn_srv = _QtWidgets.QPushButton("查服务端预览（11079×4）")
            self.btn_srv.setToolTip(
                "对每组最低阶发一次 11079，拿服务端算的「可做几个」对照")
            self.btn_srv.clicked.connect(self.refresh_server)
            bar.addWidget(self.btn_srv)

            self.chk_mat_only = _QtWidgets.QCheckBox("只显示能做 / 缺材料的")
            self.chk_mat_only.setToolTip("过滤掉「材料为 0 且铜钱也不够」的纯不可做行")
            self.chk_mat_only.stateChanged.connect(self._apply_filter)
            bar.addWidget(self.chk_mat_only)

            bar.addSpacing(10)
            self.lb_sum = _QtWidgets.QLabel("未加载")
            self.lb_sum.setWordWrap(True)
            bar.addWidget(self.lb_sum, 1)
            v.addLayout(bar)

            self.tabs = _QtWidgets.QTabWidget()
            self.tb_c = self._make_table(T1_COLS, stretch=T1_NAME)
            self.tb_b = self._make_table(T2_COLS, stretch=T2_USE)
            self.tabs.addTab(self.tb_c, "可合成装备")
            self.tabs.addTab(self.tb_b, "装备背包")
            self.tabs.currentChanged.connect(lambda _i: self._apply_filter())
            v.addWidget(self.tabs, 1)

            self.lb_status = _QtWidgets.QLabel(
                "就绪（只读：只发 10501 / 10302 / 11079；11080、11081 一律不发）")
            self.lb_status.setStyleSheet("color:#8b949e;")
            self.lb_status.setWordWrap(True)
            v.addWidget(self.lb_status)

        def _make_table(self, cols, stretch=-1):
            """统一风格只读表。"""
            tb = _QtWidgets.QTableWidget(0, len(cols))
            tb.setHorizontalHeaderLabels(list(cols))
            tb.setEditTriggers(_QtWidgets.QAbstractItemView.NoEditTriggers)
            tb.setSelectionBehavior(_QtWidgets.QAbstractItemView.SelectRows)
            tb.setSelectionMode(_QtWidgets.QAbstractItemView.SingleSelection)
            tb.setAlternatingRowColors(True)
            tb.setSortingEnabled(True)
            tb.verticalHeader().setVisible(False)
            hh = tb.horizontalHeader()
            for i in range(len(cols)):
                hh.setSectionResizeMode(i, _QtWidgets.QHeaderView.ResizeToContents)
            if 0 <= stretch < len(cols):
                hh.setSectionResizeMode(stretch, _QtWidgets.QHeaderView.Stretch)
            return tb

        # ------------------------------------------------ 基础
        def _say(self, msg):
            """状态栏 + 外部日志 + stdout。"""
            try:
                self.lb_status.setText(str(msg))
            except Exception:                             # noqa: BLE001
                pass
            if callable(self._log_fn):
                try:
                    self._log_fn(str(msg))
                except Exception:                         # noqa: BLE001
                    pass
            try:
                print(msg)
            except Exception:                             # noqa: BLE001
                pass

        def _make_r(self):
            """bot → R；没有 bot 返回 None。"""
            if not callable(self._bot_getter):
                return None
            try:
                bot = self._bot_getter()
            except Exception as e:                        # noqa: BLE001
                self._say("取 bot 失败：%s" % e)
                return None
            if bot is None:
                return None
            try:
                import task_feature as TF
                return TF.make_r(bot, self._say)
            except Exception as e:                        # noqa: BLE001
                self._say("make_r 失败 %s: %s" % (type(e).__name__, e))
                return None

        def stop(self):
            """停后台线程（防 QThread 析构 abort）。"""
            w = self._worker
            if w is None:
                return
            try:
                if w.isRunning():
                    w.requestInterruption()
                    w.quit()
                    w.wait(1500)
            except Exception:                             # noqa: BLE001
                pass
            self._worker = None

        def wait_workers(self, msec=3000):
            """宿主收尾钩子（等价 `stop()`）。"""
            self.stop()

        # ------------------------------------------------ 刷新
        def refresh(self, want_preview=False):
            """刷新：10501 + 10302（+ 可选 11079 预览），回来填两个 Tab。"""
            r = self._make_r()
            if r is None:
                self._say("没有可用 bot —— 只能用演示数据 / set_data 注入")
                return None
            self.stop()
            self.btn_refresh.setEnabled(False)
            self.btn_srv.setEnabled(False)
            self._say("刷新中 …")
            w = _Worker(r, want_preview=want_preview,
                        groups=self._cfg.get("groups"))
            w.logged.connect(self._say)
            w.done.connect(self._on_done)
            w.failed.connect(self._on_failed)
            w.finished.connect(self._enable_btns)
            w.finished.connect(self._clear_worker)
            self._worker = w
            w.start()
            return True

        def refresh_server(self):
            """只有 bot 时：拉背包 + 4 次 11079 预览。"""
            return self.refresh(want_preview=True)

        def _enable_btns(self):
            """线程结束后恢复按钮。"""
            self.btn_refresh.setEnabled(True)
            self.btn_srv.setEnabled(True)

        def _clear_worker(self):
            """松引用（不 deleteLater，避免和 finished 抢对象）。"""
            self._worker = None

        def _on_failed(self, msg):
            """后台失败。"""
            self._say("刷新失败：%s" % msg)

        def _on_done(self, bag, assets, preview):
            """后台成功 → 填表。"""
            self.set_data(bag=bag, assets=assets, preview=preview)

        def set_data(self, bag=None, assets=None, preview=None,
                     bag_full=None, note=""):
            """直接灌数据（演示 / 自检 / 注入，不发协议）。

            Args:
                bag: 装备背包 `{bid: qty}`（10501）。
                assets: 10302 资源（里面有 `coin`）。
                preview: `{base_id: 11079 回包}`。
                bag_full: 别名，等价 `bag`（headless 演示兼容）。
                note: 追加到状态栏的说明。
            """
            if bag_full is not None and bag is None:
                bag = bag_full
            if bag is not None:
                self._bag = dict(bag)
            if assets is not None:
                self._assets = dict(assets)
            if preview is not None:
                self._preview = dict(preview)
            # ★ 铜钱可能被塞在 bag 里（部分调用方这么用），统一折进 assets
            if self._bag.get(COIN_BID) and not self._assets.get("coin"):
                self._assets["coin"] = int(self._bag.get(COIN_BID) or 0)
            self._rows = build_compose_rows(self._cfg, self._bag,
                                            self._assets, self._preview,
                                            self._names)
            self._equips = build_equip_rows(self._bag, self._names)
            st = summarize(self._rows)
            self.lb_sum.setText(fmt_summary(st))
            self._fill_compose()
            self._fill_equip()
            self._apply_filter()
            if note:
                self._say(note)
            else:
                self._say("已加载 %d 条合成链 / 装备背包 %d 种（铜钱 %s）"
                          % (len(self._rows), len(self._equips),
                             fmt_num(self._assets.get("coin") or 0)))
            return self._rows

        # ------------------------------------------------ 渲染
        def _fill_compose(self):
            """填 Tab1。"""
            tb = self.tb_c
            tb.setSortingEnabled(False)
            tb.setRowCount(0)
            tb.setRowCount(len(self._rows))
            for i, r in enumerate(self._rows):
                cells = [
                    _NumItem(r["id"], r["id"]),
                    _QtWidgets.QTableWidgetItem(r["name"]),
                    _QtWidgets.QTableWidgetItem(r["type_name"]),
                    _QtWidgets.QTableWidgetItem(r["mat_name"]),
                    _NumItem(fmt_num(r["mat_num"]), r["mat_num"]),
                    _NumItem(fmt_num(r["mat_have"]), r["mat_have"]),
                    _NumItem(fmt_num(r["coin"]), r["coin"]),
                    _NumItem(int(r["can_by_cfg"]), r["can_by_cfg"]),
                    _QtWidgets.QTableWidgetItem(
                        (r["srv_note"] or r["srv_type_cn"])
                        if r.get("srv_type") is not None else "未查"),
                    _QtWidgets.QTableWidgetItem(r["note"]),
                ]
                if not r["mat_ok"]:
                    cells[T1_HAVE].setForeground(
                        _QtGui.QBrush(_QtGui.QColor("#b62324")))
                if not r["coin_ok"]:
                    cells[T1_COIN].setForeground(
                        _QtGui.QBrush(_QtGui.QColor("#b62324")))
                if r["ok"]:
                    cells[T1_STATE].setForeground(
                        _QtGui.QBrush(_QtGui.QColor("#1a7f37")))
                    cells[T1_CAN].setForeground(
                        _QtGui.QBrush(_QtGui.QColor("#1a7f37")))
                else:
                    cells[T1_STATE].setForeground(
                        _QtGui.QBrush(_QtGui.QColor("#8b949e")))
                for c, it in enumerate(cells):
                    tb.setItem(i, c, it)
            tb.setSortingEnabled(True)
            # ★ 默认按「能做几个」降序 —— 一眼先看到现在真能合什么
            #   （不设的话 Qt 会按最后写入顺序乱序，实测最前面是 40417 缺材料的）
            if self._rows:
                tb.sortItems(T1_CAN, _QtCore.Qt.DescendingOrder)

        def _fill_equip(self):
            """填 Tab2（装备背包）。"""
            tb = self.tb_b
            tb.setSortingEnabled(False)
            tb.setRowCount(0)
            tb.setRowCount(len(self._equips))
            for i, e in enumerate(self._equips):
                use = ", ".join(str(x) for x in (e["use_by"] or [])[:8])
                if len(e["use_by"] or []) > 8:
                    use += " …"
                cells = [
                    _NumItem(e["bid"], e["bid"]),
                    _QtWidgets.QTableWidgetItem(e["name"]),
                    _NumItem(fmt_num(e["qty"]), e["qty"]),
                    _QtWidgets.QTableWidgetItem("是" if e["is_mat"] else ""),
                    _QtWidgets.QTableWidgetItem(use),
                ]
                if e["is_mat"]:
                    cells[T2_ISMAT].setForeground(
                        _QtGui.QBrush(_QtGui.QColor("#1a7f37")))
                for c, it in enumerate(cells):
                    tb.setItem(i, c, it)
            tb.setSortingEnabled(True)

        # ------------------------------------------------ 过滤
        def _apply_filter(self):
            """Tab1 只显示「能做 / 缺材料」的行（勾上时）。"""
            try:
                on = self.chk_mat_only.isChecked()
            except Exception:                             # noqa: BLE001
                return
            tb = self.tb_c
            shown = 0
            for r in range(tb.rowCount()):
                it = tb.item(r, T1_CAN)
                try:
                    can = int(float(it.text().replace(",", ""))) if it else 0
                except (TypeError, ValueError):
                    can = 0
                # ★ 用 hideRow 会打乱排序显示，改用 setRowHidden（排序后仍生效）
                hide = on and can <= 0
                tb.setRowHidden(r, hide)
                shown += 0 if hide else 1
            if self._rows:
                self.lb_sum.setToolTip("显示 %d / %d 条" % (shown,
                                                           tb.rowCount()))

        # ------------------------------------------------ 便捷
        def export_rows(self):
            """导出 Tab1 行。"""
            return list(self._rows)

        def export_equip(self):
            """导出 Tab2 行。"""
            return list(self._equips)

        # 别名（宿主 refresh_all 只认 refresh/refresh_all）
        def refresh_all(self):
            """等价 `refresh()`（老宿主调这个名）。"""
            return self.refresh()

except Exception as _qt_err:                                  # noqa: BLE001
    class EquipPanel(object):                                 # type: ignore
        """PyQt5 不可用时的占位类。"""

        def __init__(self, *a, **kw):
            raise RuntimeError("PyQt5 不可用：%s" % _qt_err)


# ======================================================================
# 演示数据 / headless / 自检
# ======================================================================
def demo_bag():
    """演示用 10501 装备背包（数量参照 `bag_snaps/r8.json` 实测）。

    实测（r8 快照）：40101=10 / 40102=337 / 40201=137 / 40301=227 / 40401=231
    """
    return {40101: 10, 40102: 337, 40103: 120, 40201: 137, 40202: 37,
            40301: 227, 40302: 15, 40401: 231, 40402: 8}


def demo_assets():
    """演示用 10302 资源（铜钱见 `_p1` 实测量级）。"""
    return {"lev": 179, "coin": 5280, "gold": 3200, "activity": 60}


def demo_preview():
    """演示用 11079 回包（type=0 可合成 / type=2 不足）。

    ★ 数值直接取**真服实测原文的量级**（`_multi_run.log:52-54`）：
        40102 -> type=2 coin=0 list=[]          ← 那个号铜钱为 0
        40202 -> type=0 coin=39072 list=[{'bid': 40202, 'num': 37}]
        40102 -> type=0 coin=5280  list=[{'bid': 40102, 'num': 5}]

    ★ 这里的四条按 `demo_bag()` + `demo_assets(coin=5280)` **手算对齐**，
      免得演示数据自己打自己脸（面板会把「本地算 X / 服务端说 Y」的差异
      直接标出来 —— 那是给真机对账用的功能，不该被演示数据误触发）：

        40102: 材料 40101=10 → 3 个；铜钱 5280//1056=5 个 ⇒ **3**（coin=3168）
        40202: 材料 40201=137 → 45 个；铜钱 5 个          ⇒ **5**（coin=5280）
        40302: 材料 40301=227 → 75 个；铜钱 5 个          ⇒ **5**（coin=5280）
        40402: 材料 40401=231 → 77 个；铜钱 5 个          ⇒ **5**（coin=5280）
    """
    return {
        40102: {"type": 0, "coin": 3168,
                "list": [{"bid": 40102, "num": 3}], "_ok": True},
        40202: {"type": 0, "coin": 5280,
                "list": [{"bid": 40202, "num": 5}], "_ok": True},
        40302: {"type": 0, "coin": 5280,
                "list": [{"bid": 40302, "num": 5}], "_ok": True},
        40402: {"type": 0, "coin": 5280,
                "list": [{"bid": 40402, "num": 5}], "_ok": True},
    }


def demo_bag_full():
    """兼容别名（`_tmp_test_panels` 之类的调用方会用到）。"""
    return demo_bag()


def print_headless(rows=None, equips=None, note=""):
    """文本表格（不依赖 Qt）。"""
    cfg = load_compose_cfg()
    names = item_names()
    rows = rows if rows is not None else build_compose_rows(
        cfg, demo_bag(), demo_assets(), demo_preview(), names)
    equips = equips if equips is not None else build_equip_rows(
        demo_bag(), names)
    print("")
    print("[配置] %s" % (cfg.get("path") or "<未找到>"))
    print("[配置] 合成链 %d 条 / %d 组"
          % (len(cfg.get("by_id") or {}), len(cfg.get("groups") or [])))
    for g in (cfg.get("groups") or []):
        print("    组%d %-6s id %s..%s（%d 条）"
              % (g["no"], TYPE_NAME.get(g["type"], "?"),
                 g["ids"][0], g["ids"][-1], len(g["ids"])))
    print("[统计] %s" % fmt_summary(summarize(rows)))
    if note:
        print("[说明] %s" % note)
    print("")
    print("== Tab1 可合成装备 ==")
    print("%8s %-12s %-6s %-12s %6s %8s %10s %8s %-16s %s"
          % ("产物ID", "产物名", "组", "材料", "需", "持有", "铜钱/个",
             "能做", "服务端", "状态"))
    print("-" * 140)
    for r in rows:
        print("%8s %-12s %-6s %-12s %6s %8s %10s %8s %-16s %s"
              % (r["id"], r["name"], r["type_name"], r["mat_name"],
                 fmt_num(r["mat_num"]), fmt_num(r["mat_have"]),
                 fmt_num(r["coin"]), r["can_by_cfg"],
                 r["srv_note"] or r["srv_type_cn"], r["note"]))
    print("")
    print("== Tab2 装备背包（10501）==")
    print("%8s %-14s %8s %-8s %s"
          % ("装备ID", "名称", "数量", "是材料", "被哪些产物用到"))
    print("-" * 96)
    for e in equips:
        print("%8s %-14s %8s %-8s %s"
              % (e["bid"], e["name"], fmt_num(e["qty"]),
                 "是" if e["is_mat"] else "",
                 ", ".join(str(x) for x in (e["use_by"] or [])[:8])
                 or "-"))
    print("")
    return rows, equips


def _selftest():
    """只验合成链解析 + 库存换算，不联网。返回退出码。"""
    cfg = load_compose_cfg()
    names = item_names()
    print("[selftest] 配置目录：%s" % (cfg_dir() or "<未找到>"))
    print("[selftest] 合成链：%d 条 / %d 组"
          % (len(cfg.get("by_id") or {}), len(cfg.get("groups") or [])))
    for g in (cfg.get("groups") or []):
        r0 = g["rows"][0]
        print("    组%d type=%s %-6s id %s..%s  n=%d  最低阶消耗=%s x%s + 铜钱 %s"
              % (g["no"], g["type"], TYPE_NAME.get(g["type"], "?"),
                 g["ids"][0], g["ids"][-1], len(g["ids"]),
                 iname(r0["mat_bid"], names), r0["mat_num"],
                 fmt_num(r0["coin"])))
    print("[selftest] 名表 %d 条" % len(names))
    rows = build_compose_rows(cfg, demo_bag(), demo_assets(),
                              demo_preview(), names)
    equips = build_equip_rows(demo_bag(), names)
    print("[selftest] 演示行：合成 %d / 背包 %d" % (len(rows), len(equips)))
    print("[selftest] 摘要：%s" % fmt_summary(summarize(rows)))
    ok_rows = [r for r in rows if r["ok"]]
    print("[selftest] 可做行：%s"
          % ", ".join("%s(%s个)" % (r["id"], r["can_by_cfg"])
                      for r in ok_rows) or "无")
    ok = (len(cfg.get("by_id") or {}) == 64 and len(rows) == 64
          and bool(equips))
    print("[selftest] %s" % ("通过" if ok else "失败：合成链或组装有问题"))
    return 0 if ok else 2


def _login(account, password, srv, channel=None, log=print):
    """真实登录 → bot（失败返回 None）。"""
    try:
        from offline_login3 import OfflineLogin
    except Exception as e:                                # noqa: BLE001
        log("导入 offline_login3 失败：%s" % e)
        return None
    try:
        ol = OfflineLogin(account, password, log=log, channel=channel)
        roles = ol.fetch_roles(srv)
    except Exception as e:                                # noqa: BLE001
        log("登录异常 %s: %s" % (type(e).__name__, e))
        return None
    if not roles:
        log("没拿到角色：%s" % (getattr(ol, "last_error", "") or "未知"))
        return None
    log("角色 %d 个，用第一个：%s"
        % (len(roles), roles[0].get("name") or roles[0].get("rid")))
    try:
        return ol.connect(roles[0])
    except Exception as e:                                # noqa: BLE001
        log("进服失败 %s: %s" % (type(e).__name__, e))
        return None


def main(argv=None):
    """命令行入口。"""
    ap = argparse.ArgumentParser(description="装备合成（战争工厂）只读面板")
    ap.add_argument("--headless", action="store_true", help="不开窗只打文本表")
    ap.add_argument("--selftest", action="store_true", help="只验配置解析")
    ap.add_argument("-a", "--account", default="", help="账号")
    ap.add_argument("-p", "--password", default="", help="密码")
    ap.add_argument("--srv", default="ns_471", help="区服 id")
    ap.add_argument("--channel", default=None, help="渠道")
    ap.add_argument("--with-srv", action="store_true",
                    help="连带发 4 次 11079 预览（真机才需要）")
    a = ap.parse_args(argv)

    if a.selftest:
        return _selftest()
    if a.headless:
        print_headless(note="演示数据（未联网）")
        return 0

    try:
        app = _QtWidgets.QApplication.instance() or \
            _QtWidgets.QApplication(sys.argv[:1])
    except NameError:
        print("未安装 PyQt5，改用 headless 输出")
        print_headless(note="演示数据（PyQt5 不可用）")
        return 0

    bot_box = {"bot": None}
    if a.account and a.password:
        print("[login] %s @ %s …" % (a.account, a.srv))
        bot_box["bot"] = _login(a.account, a.password, a.srv, a.channel)

    win = _QtWidgets.QWidget()
    win.setWindowTitle("装备合成（战争工厂）面板%s"
                       % ("" if bot_box["bot"] else "（演示数据）"))
    win.resize(1240, 720)
    lay = _QtWidgets.QVBoxLayout(win)
    lay.setContentsMargins(0, 0, 0, 0)
    panel = EquipPanel(bot_getter=lambda: bot_box["bot"], parent=win)
    lay.addWidget(panel)

    if bot_box["bot"] is not None:
        panel.refresh(want_preview=a.with_srv)
    else:
        panel.set_data(bag=demo_bag(), assets=demo_assets(),
                       preview=demo_preview(),
                       note="演示数据（不登录）；真数据用 -a 账号 -p 密码")

    win.show()
    code = app.exec_()
    panel.stop()
    return code


if __name__ == "__main__":
    sys.exit(main())
