#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""endless_trail2"""
import os
import re
import struct
import sys
import time

if not getattr(sys, "frozen", False):
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

# ★ 协议
# ★★★ 2026-10-19 最终破解（用户要求“不要浪费时间”）
#
#   ## 真正正确的流程（实测验证）
#   ```
#   1. 11211 {type:37}  <- 拿阵容（Fun_Form.EndLessLightDark=37）
#        返回 {formation_type:1, pos_info:[{pos,id}x5], hallows_id:0}
#        ★ 必须用这个阵容，不能自己筛选伙伴！
#   2. 23900 {}  -> select_type（1..4）
#   3. 23901 {type:select_type, formation_type:来自11211,
#             pos_info:来自11211（owner_id 填自己 rid）, hallows_id:0}
#        -> {'code': 1}   被接受
#   4. 23910 {}  -> {is_select:1, list:[{group_id,buff_id}x3]}
#        ★ is_select=1 是「有待选 Buff」，不是「已选过」
#   5. 23911 {buff_id} -> {'code':1,'msg':'選擇成功'}
#   6. 3 秒后 30704... 不，是 90018 -> (1,1,1) 完成  ★★★
#   ```
#
#   ## 关键常量（`game/partner/partner_const.lua`）
#   ```lua
#   EndLess          = 7,     -- 神將試煉（通用）
#   EndLessWater     = 34,    -- 吳國  -> endless_type.water=1
#   EndLessFire      = 35,    -- 魏國  -> fire=2
#   EndLessWind      = 36,    -- 蜀國  -> wind=3
#   EndLessLightDark = 37,    -- 光魔族 -> light_dark=4
#   ```
#   ⇒ `11211` 的 `type` 用这些值（34~37），
#     但 `23901` 的 `formation_type` 用 **11211 返回的那个**（实测=1）。
#
#   ★★ 旧实现为什么不行：自己筛选伙伴 -> 23901 返回
#     `相關陣法不存在或未激活`。
#     必须用游戏自己保存的阵容。

CMD_FORMATION = 11211   # ★ 请求阵容（11200 已废弃，客户端注释掉了）
CMD_ENDLESS_INFO = 23900     # 无尽状态（select_type / round）
CMD_ENDLESS_FIGHT = 23901    # 发起挑战
CMD_ENDLESS_OWN = 23905      # 已派出伙伴
CMD_ENDLESS_HIRE_LIST = 23907  # 可僱傭列表
CMD_ENDLESS_SEND = 23908     # 派出自己的伙伴
CMD_ENDLESS_HIRE = 23909     # 僱傭好友的伙伴
CMD_ENDLESS_BUFF_LIST = 23910  # buff 列表
CMD_ENDLESS_BUFF_PICK = 23911  # 选 buff
MAX_BATTLE_WAIT = 7200        # Multi-wave encounters can exceed ten minutes.

# ★ 真阵法（formation_data.lua）
REAL_FORMATIONS = {
    1: ("尖峰", 1), 2: ("分兵", 20), 3: ("推進", 30),
    5: ("掠陣", 40), 6: ("守護", 50), 4: ("壓陣", 60),
}

# ★★ select_type -> 阵营 camp_type（**实测确认**）
#

#     select_type=3 -> camp_type=3 通过（「不能上陣重複夥伴」⇒ 阵营对）
#     select_type=4 -> camp_type=4/5 报「當前不可挑戰此類型」
#                     （camp=1/2/3 报「不符合條件」）
#   ⇒ **select_type == camp_type**（一一对应）
#
#   对应名称（`endless_trail_event.lua:69-74`）：
#     1=冰海軍  2=熔岩團  3=暴風隊  4=登神者或異化魔
CAMP_OF_TYPE = {1: 1, 2: 2, 3: 3, 4: 4, 5: 5}

# ★ 服务端可能回「當前不可挑戰此類型」（该期该类型关闭）—— 视为正常结束
NOT_OPEN_MSG = ("不可挑戰", "不可挑战", "活動已結束", "活动已结束",
                "正在進行中", "正在进行中")

_CAMPS = None


def load_camps():
    """从 `partner_data.lua` 读 `bid -> camp_type`。"""
    global _CAMPS
    if _CAMPS is not None:
        return _CAMPS
    out = {}
    try:
        from paths import lua_config_path
        p = lua_config_path("partner_data.lua")
        with open(p, encoding="utf-8", errors="replace") as stream:
            t = stream.read()
        # ★★★ 2026-10-18 修：原正则嵌套深时匹配失败（只出 113/261）
        #   改成「定位 [bid] = {bid= 后向后取 2000 字符找 camp_type」
        for m in re.finditer(
                r"\[(\d{4,6})\]\s*=\s*\{\s*bid=\1", t):
            seg = t[m.start():m.start() + 2000]
            cm = re.search(r"camp_type\s*=\s*(\d+)", seg)
            if cm:
                out[int(m.group(1))] = int(cm.group(1))
    except Exception:
        pass
    _CAMPS = out
    return out


def _cli(r):
    return getattr(r, "cli", None)


def _valid_reply(data):
    return (isinstance(data, dict) and not data.get("_dec_err")
            and not data.get("_trailing"))


def ask(r, cmd, body=b"", secs=7.0):
    if callable(getattr(r, "send", None)) and (not body or isinstance(body, dict)):
        return r.send(cmd, body or {}, secs=secs)
    cli = _cli(r)
    if cli is None:
        return None
    try:
        cli._send_raw(cmd, body)
    except Exception:
        return None
    g = None
    t0 = time.time()
    while time.time() - t0 < secs:
        try:
            for c, d in cli.pump(seconds=1.0):
                if c == cmd:
                    g = d
        except Exception:
            break
        if g is not None:
            break
    return g


def build_fight(st, ft, pos, hallows=0):
    """按 `protos.json` 结构拼 23901 body。"""
    b = struct.pack(">BH", st, ft) + struct.pack(">H", len(pos))
    for p in pos:
        sb = (p.get("owner_srv_id") or "").encode()
        b += struct.pack(">BI", p.get("pos") or 1, p.get("owner_id") or 0)
        b += struct.pack(">H", len(sb)) + sb
        b += struct.pack(">I", p.get("id") or 0)
    return b + struct.pack(">I", hallows)


def endless_fight(r, log=None, formation=1, want=5, dry=False,
                  use_hire=False, select_buff=True, stop=None):
    """★★★ 无尽试炼挑战（三要素自动凑齐）。

    Args:
        formation: 阵法 1~6（默认 1「尖峰」）
        want:      上阵伙伴数量（最多 5）
        use_hire:  是否僱傭好友伙伴（默认否，用自己阵营匹配的）

    Returns:
        `{"ok":, "code":, "msg":, "select_type":, "camp":, "team": [...]}`
    """
    log = log or (lambda s: None)
    stopped = stop or (lambda: False)
    out = {"ok": False, "code": None, "msg": "", "select_type": None,
           "camp": None, "team": [], "raw": None}

    def cancelled():
        if stopped():
            out.update(ok=False, unconfirmed=True,
                       msg="無盡試煉已停止；未重复挑战、改选增益或退出")
            return True
        return False

    if cancelled():
        return out
    if (type(formation) is not int or formation not in REAL_FORMATIONS
            or type(want) is not int or not 1 <= want <= 5):
        out["msg"] = f"阵法 {formation} 不存在（只能是 1~6）"
        log(f"  ⛔ {out['msg']}")
        return out

    d0 = ask(r, CMD_ENDLESS_INFO) or {}
    if cancelled():
        return out
    if not _valid_reply(d0):
        out.update(msg="無盡試煉开放状态未确认，未挑战", unconfirmed=True)
        return out
    # ★★★ 关键修正（真服实测）：
    #   `23901` 的 **`type` 要传 `23900.type`**（不是 `select_type`）！
    #

    #     type=0/1/2/3 + ft=1~3 -> 「上陣了不符合條件的夥伴」
    #     **type=5 + ft=1 -> code=1 被接受**   ★★★
    #   ⇒ 之前一直用 `select_type`（4）当 type ⇒ 永远是「不符合條件」
    # ★★★ 权威修法（客户端原文 `endless_camp_panel.lua:202-213`）：
    #   **`23901.type` = `23900.select_type`**（水1/火2/风3/神魔4）
    #   `select_type` 由服务器**每天/每期轮换** ⇒ 必须自动读取！
    #
    #   ```lua
    #   local fun_form = Fun_Form.EndLessWater
    #   if base_data.select_type == endless_type.water      then fun_form = EndLessWater
    #   elseif base_data.select_type == endless_type.fire   then fun_form = EndLessFire
    #   elseif base_data.select_type == endless_type.wind   then fun_form = EndLessWind
    #   elseif base_data.select_type == endless_type.light_dark then fun_form = EndLessLightDark
    #   end
    #   -- 然后 form_go_fight_panel: type = water/fire/wind/light_dark（= 1/2/3/4）
    #   ```
    #
    #   ★ 实测教训：
    #     `type=5`(old) 报 code=1 但 status=0（不入战斗，不推进 90018）
    #     `type=1~4` 若本期没开则报「當前不可挑戰此類型」
    #   ⇒ 用 select_type；报「不可挑戰」就本期放弃（等轮换）
    sel = d0.get("select_type")
    st = sel if type(sel) is int and sel in (1, 2, 3, 4) else None
    out["select_type"] = st
    out["raw_select_type"] = sel
    out["raw_type"] = d0.get("type")
    out["ack_status"] = d0.get("ack_status")
    out["next_type"] = d0.get("next_type")
    out["next_time"] = d0.get("next_time")
    out["day_pass_round"] = d0.get("day_pass_round")
    out["current_round"] = d0.get("current_round")
    for key in ("new_current_round", "new_max_round", "new_day_pass_round"):
        out[key] = d0.get(key)
    if st is None:
        out["msg"] = (f"本期 select_type={sel}（非 1~4），無盡試煉未開放"
                      f"（next_type={d0.get('next_type')}）")
        log(f"  ⛔ {out['msg']}")
        return out
    # ★★★ 2026-10-19 最终破解：**必须用 `11211` 返回的阵容**
    #
    #   ## 旧实现为什么一直失败
    #   自己筛选伙伴 -> 23901 返回
    #   `相關陣法不存在或未激活`
    #
    #   ## 正确做法（实测验证）
    #   `11211 {type: 34~37}` 返回游戏**自己保存的阵容**：
    #   ```
    #   11211 type=37 -> {formation_type: 1, hallows_id: 0,
    #                     pos_info: [{pos:1,id:4323}, ... x5]}
    #   ```
    #   ⇒ 用这个 formation_type + pos_info 发 23901，**一次就成功**。
    #
    #   ★ `11211.type` 的取值（`partner_const.lua`）：
    #     34=EndLessWater(吳) / 35=EndLessFire(魏)
    #     36=EndLessWind(蜀)  / 37=EndLessLightDark(光魔)
    #   ⇒ 由 `23900.select_type` 映射：1->34, 2->35, 3->36, 4->37
    _FORM_TYPE_OF_SEL = {1: 34, 2: 35, 3: 36, 4: 37}
    _ftype = _FORM_TYPE_OF_SEL.get(st, 37)
    _form = {}
    # ★ 必须用 `r.send`（它会编码 body）。
    #   `ask()` 内部是 `cli._send_raw(cmd, body)`，**不编码**，
    #   传 dict 过去服务端解析失败 ⇒ 无回包。
    #   实测：`ET.ask(r, 11211, {"type":37})` -> None
    #         `r.send(11211, {"type":37})`     -> 正常回包 ★
    try:
        _form = (r.send(CMD_FORMATION, {"type": _ftype}, secs=9) or {})
    except Exception:
        _form = {}
    if cancelled():
        return out
    import formation_data as FD
    _saved_config = (FD.by_type(_form["formation_type"])
                     if _valid_reply(_form) and type(_form.get("formation_type")) is int else None)
    if (not _valid_reply(_form) or type(_form.get("type")) is not int
            or _form["type"] != _ftype
            or type(_form.get("formation_type")) is not int
            or not _saved_config
            or type(_form.get("hallows_id")) is not int or _form["hallows_id"] < 0
            or not isinstance(_form.get("pos_info"), list)):
        out.update(msg="無盡試煉保存阵容未确认，未更换伙伴或挑战", unconfirmed=True)
        return out
    _server_ft = _form.get("formation_type")
    _server_pos = _form.get("pos_info") or []
    if _server_ft and _server_pos:
        log(f"    11211 type={_ftype} -> 阵法={_server_ft} "
            f"伙伴={len(_server_pos)} 个（★ 用服务器阵容）")
    else:
        if _saved_config.get("slots") == 6:
            out.update(msg="無盡試煉尚未保存可用伙伴，未自动更换阵容或挑战", unconfirmed=True)
            return out
        log(f"    11211 type={_ftype} 未保存伙伴，沿用五人阵容自动选人")

    # ★ 阵营 = 类型（实测 select_type=4 -> camp4；select_type=3 -> camp3）
    camp = CAMP_OF_TYPE.get(st)
    out["camp"] = camp
    log(f"  23900 select_type={st}（type={d0.get('type')}）"
        f" -> 需要 camp_type={camp} 的伙伴"
        f" [day_pass={d0.get('day_pass_round')}"
        f" round={d0.get('current_round')}]")

    rid = 0
    srv = ""
    cli = _cli(r)
    bot = getattr(r, "_bot", None)
    if bot is not None:
        rid = bot.role.get("rid") or 0
        srv = bot.role.get("srv_id") or ""
    if type(rid) is not int or rid <= 0 or not isinstance(srv, str) or not srv:
        out.update(msg="無盡試煉角色身份未确认，未挑战", unconfirmed=True)
        return out

    def saved_team(form):
        if (not _valid_reply(form)
                or type(form.get("formation_type")) is not int):
            return []
        config = FD.by_type(form["formation_type"])
        capacity = config.get("slots") if config else None
        if type(capacity) is not int or capacity not in (5, 6):
            return []
        rows = form.get("pos_info")
        if not isinstance(rows, list) or not 1 <= len(rows) <= capacity:
            return []
        # Saved squads are authoritative; never trim a six-person formation to five.
        ids, slots, result = set(), set(), []
        for row in rows:
            if (not isinstance(row, dict) or type(row.get("id")) is not int
                    or row["id"] <= 0 or row["id"] in ids
                    or type(row.get("pos")) is not int or not 1 <= row["pos"] <= capacity
                    or row["pos"] in slots):
                return []
            ids.add(row["id"])
            slots.add(row["pos"])
            result.append({"pos": row["pos"], "id": row["id"],
                           "owner_id": rid, "owner_srv_id": srv})
        return result

    saved_pos = saved_team(_form)
    if _server_pos and not saved_pos:
        out.update(msg="無盡試煉保存阵容内容无效，未更换伙伴或挑战", unconfirmed=True)
        return out
    # ★ 取自己伙伴，按阵营筛 + bid 去重 + 战力降序
    # ★★★ 2026-10-18 修：`11000` 返回 783 条，混杂非伙伴条目
    #   （`28381` 这种在 partner_data 里查不到 camp_type ⇒ 被过滤掉）
    #   ⇒ 优先用 `probe_dispatch.Dispatch.partners()`（403 个纯伙伴，
    #     且每条都带 `camp` 字段，不用再查 partner_data）
    ps = []
    if not saved_pos:
        try:
            import probe_dispatch as _PD
            _dp = _PD.Dispatch(r, lambda s: None)
            _pp = _dp.partners() or {}
            ps = [v for v in _pp.values() if isinstance(v, dict)]
        except Exception:
            ps = []
        if cancelled():
            return out
    if not ps and not saved_pos:
        d11 = ask(r, 11000)
        if cancelled():
            return out
        ps = (d11 or {}).get("partners") or []
    camps = (load_camps() if any(not (row.get("camp") or row.get("camp_type"))
                               for row in ps) else {})
    seen = set()
    pool = []
    eligible_camps = {4, 5} if st == 4 else {camp}
    def partner_camp(row):
        return row.get("camp") or row.get("camp_type") or camps.get(row.get("bid"))

    for x in sorted(ps, key=lambda y: -(y.get("power") or 0)):
        if partner_camp(x) not in eligible_camps:
            continue
        if x.get("bid") in seen:
            continue
        seen.add(x.get("bid"))
        pool.append(x)
    if not saved_pos:
        log(f"  阵营 {camp} 去重后 {len(pool)} 个伙伴")
    # ★ 全阵营池（按阵营分组），供「自动降级」时换对应阵营的伙伴
    _by_camp = {}
    _seen_all = set()
    for x in (ps or []):
        if x.get("bid") in _seen_all:
            continue
        _seen_all.add(x.get("bid"))
        _by_camp.setdefault(partner_camp(x), []).append(x)
    for _c in _by_camp:
        _by_camp[_c].sort(key=lambda y: -(y.get("power") or 0))

    def _pick_camp(_pool_unused, _tp):
        """★ 按 type 取对应阵营（type 1~4 == camp 1~4）。"""
        if _tp == 4:
            return sorted((_by_camp.get(4) or []) + (_by_camp.get(5) or []),
                          key=lambda row: -(row.get("power") or 0))
        return _by_camp.get(_tp) or []

    pool_all = _by_camp

    # ★★★ 关键：**按战力降序取前 N**（不是按 11000 的原始顺序）
    #
    #   用户质疑：Why 90018 不推进？
    #   实测：`23901` 返回 `code=1`（被接受），但 `90018` 不涨、
    #         `23902.status` 一直是 0、`round` 停在 890
    #   ⇒ 战斗在服务器跑，**打不过就不算通关**
    #   ⇒ 原来按 11000 原顺序取前 5 个 = 可能上了**最弱的**，
    #     现在改**战力降序**，上最强的 5 个。
    pool.sort(key=lambda x: -(x.get("power") or 0))
    pos = [{"pos": i + 1, "owner_id": rid, "owner_srv_id": srv,
            "id": x.get("partner_id") or 0}
           for i, x in enumerate(pool[:max(1, int(want))])]
    if saved_pos:
        pos = saved_pos
        formation = _form["formation_type"]
        log(f"  使用已保存阵法 {formation}、伙伴 {len(pos)} 个、"
            f"圣器 {_form.get('hallows_id', 0)}")
    else:
        log("  上阵: " + ", ".join(
            f"{p['id']}({pool[i].get('star')}星/{pool[i].get('power')})"
            for i, p in enumerate(pos)))
    if not pos:
        out["msg"] = "没有阵营匹配的伙伴"
        log(f"  ⛔ {out['msg']}")
        return out
    out["team"] = pos
    out["formation_type"] = formation
    out["hallows_id"] = _form.get("hallows_id", 0) if saved_pos else 0
    if dry:
        out.update(ok=True, dry=True, msg="预览：未发起無盡試煉挑战或选择增益")
        log(f"  (dry) 将用阵法 {formation} 上阵 {len(pos)} 个")
        return out

    cli = _cli(r)
    # The original client uses the server's active type, not alternate challenges.
    rr = None
    tried = []
    for _tp in (st,):
        # ★ 降级时要**换对应的阵营伙伴**（实测：camp 不匹配 -> 「不符合條件的夥伴」）
        _pool = _pick_camp(pool_all, _tp) or pool
        _pos = [{"pos": i + 1, "owner_id": rid, "owner_srv_id": srv,
                 "id": x.get("partner_id") or 0}
                for i, x in enumerate(_pool[:max(1, int(want))])]
        _candidate_form = _form if _tp == st else r.send(
            CMD_FORMATION, {"type": _FORM_TYPE_OF_SEL[_tp]}, secs=9)
        _saved = saved_team(_candidate_form)
        _formation = formation
        _hallows = 0
        if _saved:
            _pos = _saved
            _formation = _candidate_form["formation_type"]
            _hallows = _candidate_form.get("hallows_id", 0)
        if not _pos:
            out["msg"] = "没有已保存或可用的对应阵容，未发起挑战"
            return out
        if cancelled():
            return out
        try:
            cli.send(CMD_ENDLESS_FIGHT, {
                "type": _tp, "formation_type": _formation,
                "pos_info": _pos, "hallows_id": _hallows})
        except Exception as e:
            out.update(msg=f"挑战通信异常 {type(e).__name__}，未重发", unconfirmed=True)
            return out
        _r = None
        t0 = time.time()
        while time.time() - t0 < 8:
            if cancelled():
                return out
            try:
                for c, d in cli.pump(seconds=1.0):
                    if c == CMD_ENDLESS_FIGHT:
                        _r = d
            except Exception:
                break
            if _r is not None:
                break
        rr = _r
        if cancelled():
            return out
        _msg = (_r or {}).get("msg") if isinstance(_r, dict) else ""
        tried.append(f"{_tp}:{((_r or {}).get('code') if isinstance(_r, dict) else '?')}")
        if not _valid_reply(_r) or type(_r.get("code")) is not int:
            out["msg"] = "挑战结果未知，未改类型或重复发送"
            out["unconfirmed"] = True
            break
        if _r.get("code") == 1:
            st = _tp
            out["used_type"] = _tp
            out["team"] = _pos
            out["formation_type"] = _formation
            out["hallows_id"] = _hallows
            log(f"  ★ type={_tp} 挑战被接受（camp={_tp}）")
            if not select_buff:
                break
            # ★★★★★★★★ 2026-10-18 终极发现：**必须先选 Buff 才会结算！**
            #
            #   客户端流程（endless_trail_controller.lua）：
            #     handle23910(data) -> if checkIsInEndlessUIFight() then
            #                             openEndlessBuffView(true, data)   -- 弹 Buff 窗
            #     send23911(buff_id) -> 选一个 Buff
            #
            #   协议客户端没有「战斗界面」，`23910` 推送来了也没人接
            #   ⇒ 主动拉 23910 + 发 23911 选 Buff ⇒ 战斗才结算
            #

            #     23901 -> code=1
            #     23910 -> {'is_select': 1, 'list': [{group_id:3, buff_id:301}, ...]}
            #     23911 {buff_id: 301} -> {'code': 1, 'msg': '選擇成功'}
            #     90018 (0,0,1) -> **(1,1,1)**  ★ 任务完成！
            if cancelled():
                return out
            _bd = r.send(CMD_ENDLESS_BUFF_LIST, {}, secs=8)
            if cancelled():
                return out
            if (not _valid_reply(_bd) or type(_bd.get("is_select")) is not int
                    or _bd["is_select"] not in (0, 1)):
                out.update(msg="增益状态未确认，未选择或重复请求", unconfirmed=True)
                return out
            if _bd["is_select"] == 1:
                options = _bd.get("list")
                if (not isinstance(options, list) or not options
                        or any(not isinstance(row, dict)
                               or type(row.get("buff_id")) is not int
                               or not 0 < row["buff_id"] <= 65535 for row in options)):
                    out.update(msg="增益选项无效，未选择", unconfirmed=True)
                    return out
                _bid = options[0]["buff_id"]
                if cancelled():
                    return out
                _br = r.send(CMD_ENDLESS_BUFF_PICK, {"buff_id": _bid}, secs=9)
                if cancelled():
                    return out
                if (not _valid_reply(_br) or type(_br.get("code")) is not int
                        or _br["code"] != 1):
                    out.update(msg="增益选择未确认，未改选或重复发送", unconfirmed=True)
                    return out
                out["buff"] = _bid
            break
        log(f"    type={_tp} -> {_msg or _r}")
        break
    # ★★★ 2026-10-18 实测：`相關類型戰鬥正在進行中` ⇒ 服务端战斗锁卡住
    #   **重连 socket 能清锁**（实测卡死 3 分钟，重连后立刻 code=1）
    # ★ 2026-10-19 删掉「重连清锁」（负优化）
    #   23901 没有跳过字段（和 20203/25606/27252 的 is_auto 不同），
    #   只能等服务端跑完战斗（3~10 秒）。
    #   重连 socket 并不会让战斗变快，反耍 +2~3 秒重连 + 3 秒白等。
    #   Only the server-selected type is attempted; never reconnect to clear a lock.

    out["tried"] = tried
    out["raw"] = rr
    if _valid_reply(rr) and type(rr.get("code")) is int:
        out["code"] = rr.get("code")
        # ★ 本期未开放 / 战斗进行中 —— 都不是错误，是服务器状态
        _m = rr.get("msg") or ""
        if any(k in _m for k in NOT_OPEN_MSG):
            out["not_open"] = True
            out["ok"] = False
        out["msg"] = rr.get("msg") or ""
        out["ok"] = rr.get("code") == 1
    log(f"  23901 阵法{formation} 上阵{len(pos)} -> {rr}")
    return out


def unlocked_battle_speed(role, requested=3):
    """Use the original client's level-or-VIP speed unlock conditions."""
    try:
        import battle_info
        rows = battle_info.combat_speed()
        requested = max(1, min(3, int(requested)))
        level, vip = int(role.get("lev") or 0), int(role.get("vip_lev") or 0)
        speeds = [1]
        for row in rows.values():
            speed = int(row["speed"])
            if (1 <= speed <= requested
                    and (level >= int(row["limit_lev"])
                         or vip >= int(row["limit_vip_lev"]))):
                speeds.append(speed)
        return max(speeds)
    except (ImportError, OSError, KeyError, TypeError, ValueError):
        return 1


def wait_endless_battle(cli, after, log=None, stop=None, timeout=180,
                        battle_speed=None):
    """Handle every pushed buff choice without nesting socket readers."""
    from daily_runtime import wait_battle

    log = log or (lambda s: None)
    selected = set()
    pending = None
    progress = set()
    speed_sent = False

    def on_frame(cmd, body):
        nonlocal pending, speed_sent
        if cmd not in (10957, CMD_ENDLESS_BUFF_LIST, CMD_ENDLESS_BUFF_PICK,
                       23902, 20001, 20002, 20013, 20020, 20022, 20027, 20028):
            return
        data = body if isinstance(body, dict) else cli.codec.decode(cmd, body)
        if not isinstance(data, dict) or data.get("_dec_err") or data.get("_trailing"):
            log("  战斗或增益数据无效，未重复选择或确认战斗完成")
            return False
        if cmd == 10957:
            cli.send(10958, {"combat_msg": "[fight_type:11]"})
            return
        if cmd in (20001, 20028):
            if type(data.get("code")) is not int or data["code"] != 1:
                log(f"  战斗准备应答 {cmd} 未确认（code={data.get('code')}），"
                    "未补发准备、退出或挑战请求")
                return False
            return
        if cmd == 20002:
            if (data.get("combat_type") == 11 and battle_speed is not None
                    and not speed_sent):
                speed_sent = True
                cli.send(20022, {"speed": battle_speed}, sign=False)
                log(f"  请求已解锁的 {battle_speed} 倍战斗速度，等待服务端确认")
            return
        if cmd == 20022:
            if speed_sent:
                log("  战斗倍速请求" + ("已确认" if data.get("code") == 1
                                      else "未获确认，继续原速且不重复发送"))
            return
        if cmd in (23902, 20013, 20020, 20027):
            if cmd == 23902:
                marker = ("round", data.get("round"))
                text = f"  無盡試煉当前第 {data.get('round')} 关"
            else:
                if data.get("combat_type") != 11:
                    return
                marker = ("wave", data.get("current_wave"))
                text = (f"  無盡試煉波次 {data.get('current_wave')}"
                        f"/{data.get('total_wave')}")
            if marker not in progress:
                progress.add(marker)
                log(text)
                return True
            return
        if cmd == CMD_ENDLESS_BUFF_PICK:
            if pending is None:
                return
            if type(data.get("code")) is not int or data["code"] != 1:
                log("  增益选择未被确认，未改选或重复发送")
                return False
            selected.add(pending)
            log(f"  第 {pending} 关增益选择已确认")
            pending = None
            return True
        if type(data.get("is_select")) is not int or data["is_select"] not in (0, 1):
            log("  增益待选状态无效，未发送选择")
            return False
        if data["is_select"] != 1:
            return
        round_id = data.get("round")
        rows = data.get("list")
        options = [row.get("buff_id") for row in rows
                   if isinstance(row, dict) and type(row.get("buff_id")) is int
                   and 0 < row["buff_id"] <= 65535] if isinstance(rows, list) else []
        if (type(round_id) is not int or round_id < 0 or not options
                or len(options) != len(rows)):
            log("  待选增益缺少关卡或有效选项，未盲选")
            return False
        if round_id in selected or round_id == pending:
            return
        if pending is not None:
            log("  上次增益结果未知，未发送下一次选择")
            return False
        pending = round_id
        cli.send(CMD_ENDLESS_BUFF_PICK, {"buff_id": options[0]})
        log(f"  第 {round_id} 关选择推送增益 {options[0]}，等待确认")
        return True

    return wait_battle(cli, after, timeout=timeout, log=log, combat_type=11,
                       stop=stop, on_frame=on_frame, idle_timeout=20)


def run_endless(r, log=None, formation=1, want=5, dry=False, rounds=1,
                resume_only=False, stop=None, wait_seconds=180, battle_speed=None):
    """★ 无尽试炼一条龙（含等战斗下发）。"""
    log = log or (lambda s: None)
    out = {"fights": 0, "results": []}
    if resume_only and dry:
        out["results"].append({"ok": True, "dry": True,
                               "msg": "只读：未恢复、挑战或退出战斗"})
        return out
    for i in range(max(0, int(rounds))):
        if stop and stop():
            out["unconfirmed"] = True
            break
        cli = _cli(r)
        after = len(cli.frames) if cli is not None else 0
        if resume_only or not dry:
            status = r.send(20060, {"combat_type": 11}, secs=8)
            if stop and stop():
                out["unconfirmed"] = True
                break
            valid = (_valid_reply(status) and type(status.get("combat_type")) is int
                      and status.get("combat_type") == 11
                      and type(status.get("type")) is int and status["type"] in (0, 1))
            if not valid or (not resume_only and status["type"] != 0):
                out["results"].append({
                    "ok": False, "msg": "無盡試煉状态未确认为空闲；未挑战或退出"})
                out["unconfirmed"] = True
                break
        if resume_only:
            active = status["type"] == 1
            res = {"ok": active, "resumed": True,
                   "msg": "接收已有战斗，未发起新的挑战" if active
                          else "未确认已有無盡試煉战斗，未发起新挑战"}
            log("  " + res["msg"])
        else:
            res = endless_fight(r, log=log, formation=formation, want=want,
                                dry=dry, select_buff=False, stop=stop)
        out["results"].append(res)
        if dry:
            break
        if res.get("ok"):
            if cli is not None:
                settlement = wait_endless_battle(
                    cli, after, log=log, stop=stop,
                    timeout=max(1, min(MAX_BATTLE_WAIT, int(wait_seconds))),
                    battle_speed=battle_speed)
                res["settlement"] = settlement
                if settlement is not None:
                    out["fights"] += 1
                    log(f"  战斗结算已确认：result={settlement.get('result')}")
                else:
                    out["unconfirmed"] = True
                    break
            else:
                out["unconfirmed"] = True
                break
        else:
            log(f"  第 {i+1} 轮失败（{res.get('msg')}）⇒ 停")
            break
        if i + 1 < max(0, int(rounds)):
            time.sleep(1.5)
    return out


def daily_participation(r, log=None, formation=1, want=5, stop=None):
    """Verify the daily objective, leaving battle playback to the server."""
    from task_registry import TaskResult

    log = log or (lambda _: None)
    stop = stop or (lambda: False)
    client = _cli(r)
    evidence = {"dailyParticipation": True, "accepted": False, "confirmed": False,
                "settlementTracked": False}

    def check():
        if stop():
            raise RuntimeError("無盡試煉已停止，未继续操作")
        if _cli(r) is not client:
            raise RuntimeError("無盡試煉连接已变化，未继续操作")

    def query(command, values=None):
        check()
        value = r.send(command, values or {}, secs=6)
        check()
        if not _valid_reply(value):
            raise ValueError("無盡試煉日常状态未确认，未重复挑战")
        return value

    def daily():
        value = query(10400)
        rows = value.get("quest_list")
        targets = [row for row in rows if isinstance(row, dict) and row.get("id") == 90018] \
            if isinstance(rows, list) else []
        if (len(targets) != 1 or type(targets[0].get("finish")) is not int
                or targets[0]["finish"] not in (0, 1, 2)):
            raise ValueError("無盡試煉日常状态无效，未挑战")
        return targets[0]["finish"]

    try:
        evidence["beforeFinish"] = daily()
        if evidence["beforeFinish"] in (1, 2):
            evidence["confirmed"] = True
            return TaskResult(True, 0, "对应日常已达标，未重复发起挑战", [evidence], idle=True)
        status = query(20060, {"combat_type": 11})
        if (type(status.get("combat_type")) is not int or status["combat_type"] != 11
                or type(status.get("type")) is not int or status["type"] not in (0, 1)):
            raise ValueError("無盡試煉战斗状态未确认，未挑战")
        if status["type"] == 1:
            raise ValueError("已有無盡試煉由服务端进行；未重复挑战，日常尚未确认")
        accepted = endless_fight(r, log=log, formation=formation, want=want,
                                 select_buff=True,
                                 stop=lambda: stop() or _cli(r) is not client)
        check()
        if not accepted.get("ok"):
            raise ValueError(accepted.get("msg") or "無盡試煉参与未获确认，未重发")
        evidence["accepted"] = True
        evidence["buff"] = accepted.get("buff")
        evidence["afterFinish"] = daily()
        evidence["confirmed"] = evidence["afterFinish"] in (1, 2)
        if not evidence["confirmed"]:
            raise ValueError("已提交無盡試煉参与，日常暂未确认；未重复挑战或追踪战斗")
        detail = "無盡試煉日常参与已计入；后续战斗由服务端进行"
        log("  " + detail)
        return TaskResult(True, 1, detail, [evidence])
    except Exception as error:
        detail = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
        return TaskResult(False, 0, detail, [evidence])


def _mk_endless2():
    """Default to verified daily participation; full playback is opt-in."""
    try:
        import task_registry as REG
        Task, TaskResult = REG.Task, REG.TaskResult
    except Exception:
        from task_registry import Task, TaskResult

    def run(bot, ctx):
        log = ctx.get("log", print)
        stopped = ctx.get("stop") or (lambda: False)
        if stopped():
            return TaskResult(False, 0, "無盡試煉已停止；未查询或挑战")
        ps = (ctx.get("params") or {}).get("endless2") or {}
        if any(key in ps and type(ps[key]) is not bool
               for key in ("daily_only", "dry_run", "resume_only")):
            return TaskResult(False, 0, "無盡試煉开关无效，未查询或挑战")
        dry = ps.get("dry_run", False)
        resume_only = ps.get("resume_only", False)
        ft = int(ps.get("formation", 1))
        want = int(ps.get("want", 5))

        # ★★★ 2026-10-19 修：`_R` 只有 `cli`/`_bot`，**没有 `send`**
        #
        #   实测证据：单独调 `ET.endless_fight(r, ...)`（r 有 send）
        #     -> 90018 (0,0,1) → **(1,1,1)** ★ 成功
        #   但走任务（`_R` 没 send）
        #     -> `11211` / `23911` 都拿不到回包 ⇒ 90018 不涨
        #
        #   ⇒ 改用 `task_feature.make_r`（它有完整的 send/assets）。
        try:
            import task_feature as _TF
            _R = _TF.make_r(bot, log)
        except Exception:
            class _R:
                pass
            _R.cli = getattr(bot, "cli", None)
            _R._bot = bot
            _R.send = lambda *a, **k: None
        # ★ endless_fight 里靠 `r._bot` 拿 rid/srv，必须挂上
        try:
            _R._bot = bot
        except Exception:
            pass
        # Daily participation is independent of winning or playing every wave.
        if ps.get("daily_only", True) and not dry and not resume_only:
            return daily_participation(_R, log=log, formation=ft, want=want, stop=stopped)
        res = run_endless(_R, log=log, formation=ft, want=want, dry=dry,
                          resume_only=resume_only, stop=ctx.get("stop"),
                          wait_seconds=ps.get("wait_seconds", 180),
                          battle_speed=unlocked_battle_speed(
                              getattr(bot, "role", {}) or {},
                              ps.get("battle_speed", 3)))
        n = res.get("fights", 0)
        confirmed = not res.get("unconfirmed") and (
            n > 0 or (dry and bool(res["results"])
                      and all(row.get("ok") and row.get("dry") for row in res["results"])))
        return TaskResult(confirmed, n,
                          f"無盡試煉 阵法{ft} 确认结算 {n} 次"
                          + ("；仍有未确认战斗" if res.get("unconfirmed") else "")
                          + (f"；{res['results'][-1].get('msg', '')}"
                             if not confirmed and res["results"]
                             and res["results"][-1].get("msg") else ""),
                          replies=res["results"], skipped=dry and confirmed)

    return Task("endless2", "無盡試煉", "战斗", run,
                probe=CMD_ENDLESS_INFO,
                desc="默认仅确认日常参与，已达标不重复挑战；"
                     "使用保存阵容，选择首次增益后复查日常，"
                     "不追踪后续波次，不发送退出或跳过。",
                need_team=False, default=False)


def main():
    if len(sys.argv) < 3:
        print("用法: python endless_trail2.py <账号> <密码> [channel] [阵法]")
        print()
        print("  真阵法（formation_data.lua）：")
        for k, (nm, lv) in sorted(REAL_FORMATIONS.items()):
            print(f"    {k} = {nm}（需等级 {lv}）")
        print()
        print(f"  协议: {CMD_ENDLESS_FIGHT}=发起挑战 / {CMD_ENDLESS_INFO}=状态"
              f" / {CMD_ENDLESS_SEND}=派出 / {CMD_ENDLESS_HIRE}=僱傭")
        print()
        print("  ★ 三要素：阵法1~6 + owner_id统一 + 阵营匹配&bid去重")
        return
    from offline_login3 import OfflineLogin
    acc, pwd = sys.argv[1], sys.argv[2]
    ch = sys.argv[3] if len(sys.argv) > 3 else "gjx"
    ft = int(sys.argv[4]) if len(sys.argv) > 4 else 1
    ol = OfflineLogin(acc, pwd, log=lambda s: print("   " + str(s)),
                      channel=ch)
    roles = ol.fetch_roles()
    if not roles:
        print("  登录失败")
        return
    bot = ol.connect(max(roles, key=lambda x: x.get("lev") or 0))
    print(f"  进服 {bot.role.get('name')}")

    class _R:
        pass

    _R.cli = bot.cli
    _R._bot = bot
    res = run_endless(_R, log=print, formation=ft)
    print(f"  ⇒ 成功 {res['fights']} 次")
    try:
        bot.close()
    except Exception:
        pass


if __name__ == "__main__":
    main()
