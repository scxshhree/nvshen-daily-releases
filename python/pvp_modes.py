#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""pvp_modes"""
import sys
import time

try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

import whitelist as WL


# ======================================================================
# 通用小工具
# ======================================================================
def _num(v, default=0):
    try:
        return int(v or 0)
    except (TypeError, ValueError):
        return default


def _code_ok(d):
    """统一判「成功」：code==1 或 code==256（两者都在真服见过）。"""
    return isinstance(d, dict) and d.get("code") in (1, 256)


def _q(r, cmd, vals=None, secs=9, tries=3, log=None, tag=""):
    """pvp_modes"""
    for i in range(max(1, tries)):
        d = r.send(cmd, vals or {}, secs=secs)
        if isinstance(d, dict) and d:
            return d
        if i + 1 < tries:
            if log:
                log(f"    {cmd}{tag} 无回包，重试 {i + 1}/{tries - 1}")
            time.sleep(1.5)
    return None


def _fmt_ts(ts):
    if not ts:
        return "—"
    try:
        return time.strftime("%m-%d %H:%M", time.localtime(int(ts)))
    except Exception:
        return str(ts)


def team_is_friend(members, log=None, tag=""):
    """★★ 队伍制玩法的白名单判定：**队里任何一个成员是自己人 ⇒ 整队跳过**。

    Args:
        members: 成员列表，每项至少带 `rid` / `sid|srv_id` / `name`
        log: 日志函数（命中时打一行）

    Returns:
        `(is_friend: bool, hits: list[{name, rid, srv, why}])`
    """
    hits = []
    for m in (members or []):
        if not isinstance(m, dict):
            continue
        rid = m.get("rid")
        srv = m.get("sid") or m.get("srv_id") or m.get("srv")
        nm = m.get("name")
        bad, why = WL.is_friend(rid=rid, srv=srv, name=nm)
        if bad:
            hits.append({"name": nm, "rid": rid, "srv": srv, "why": why})
            if log:
                log(f"      ⛔ {tag}队里有自己人 {nm}"
                    f"(rid={rid}/{srv})：{why}")
    return bool(hits), hits


def _pick_team(cands, log=None):
    """从候选队伍里挑第一个「没有自己人」的。

    返回 `(target, skipped)`；skipped 每项 = {name, tid, hits[]}。
    """
    skipped = []
    for x in (cands or []):
        if not isinstance(x, dict):
            continue
        bad, hits = team_is_friend(x.get("team_members"), log,
                                   tag=f"{(x.get('team_name') or '')} ")
        if bad:
            skipped.append({"name": x.get("team_name"),
                            "tid": x.get("tid"), "hits": hits})
            continue
        return x, skipped
    return None, skipped


# ======================================================================
# 一、组队竞技场（arenateam，27220~27256）
# ======================================================================
CMD_AT_INFO = 27220       # 主界面（队伍/积分/state/次数/宝箱）
CMD_AT_MYTEAM = 27221     # 我的队伍详情
CMD_AT_FORM = 27243       # 三个对阵的布阵
CMD_AT_RANK = 27223       # 排行榜
CMD_AT_BOX = 27224        # ★ 领宝箱
CMD_AT_REFRESH = 27250    # 刷新对手
CMD_AT_MATCH = 27251      # ★ 匹配对手（拿 rival_list）
CMD_AT_FIGHT = 27252      # ★ 挑战
CMD_AT_SETTLE = 27253     # 战斗结算（推送）
CMD_AT_SIGN = 27240       # 报名参赛
CMD_AT_LOG = 27255        # 战报日志

#: `arenateam` 的 `state` 语义（controller/model C 端原文）
AT_STATE = {
    0: "排行榜期",
    1: "組隊期",
    2: "挑戰期",
    3: "上賽季排行",
    4: "結算期",
}


def fetch_arenateam(r, log=print):
    from pvp_runtime import team_snapshot
    return team_snapshot(r, "arenateam", log)


def _legacy_fetch_arenateam(r, log=print):
    """只读拉一份组队竞技场状态（面板 / 任务共用）。

    Returns:
        `{info, myteam, rivals, rank, open, state, can, signed, msg}`
    """
    out = {"info": {}, "myteam": {}, "rivals": [], "rank": {},
           "open": False, "state": None, "can": 0, "signed": 0,
           "msg": ""}
    d = _q(r, CMD_AT_INFO, secs=9, log=log) or {}
    out["info"] = d
    out["state"] = d.get("state")
    out["signed"] = _num(d.get("is_sign"))
    out["can"] = _num(d.get("count"))
    # ★ 只有 state==2（挑戰期）才算真开放；另外 state==1 是组队期（可报名）
    out["open"] = (d.get("state") == 2)
    out["sign_open"] = (d.get("state") == 1)

    m = _q(r, CMD_AT_MYTEAM, secs=8, log=log) or {}
    out["myteam"] = m

    # ★ 有队伍才值得拉对手；没队伍时 27251 只会回空
    if _num(d.get("tid")):
        rk = _q(r, CMD_AT_RANK,
                {"start_rank": 1, "end_rank": 20},
                secs=9, log=log) or {}
        out["rank"] = rk
        rl = _q(r, CMD_AT_MATCH, secs=10, log=log) or {}
        out["rivals"] = rl.get("rival_list") or []
    return out


def _run_team_adapter(r, mode, log, want, dry, buy, stop):
    from pvp_runtime import run_team_mode
    result = run_team_mode(r, mode, {"times": want, "dry_run": dry, "buy": buy}, log, stop)
    summary = result.replies[0]
    return dict(summary, ok=result.ok, idle=result.idle, preview=result.skipped,
                msgs=[result.detail], evidence=result.replies,
                skipped=summary["skippedOpponents"])


def run_arenateam(r, bot, log=print, want=3, dry=True, buy=False, stop=None):
    return _run_team_adapter(r, "arenateam", log, want, dry, buy, stop)


def _legacy_run_arenateam(r, bot, log=print, want=3, dry=True, buy=False):
    """★★★ 组队竞技场自动打（含白名单）。

    Args:
        want: 想打几次（受服务端次数限制）
        dry: True 只查不打（★ 默认 True，写操作要显式开）
        buy: 次数用完要不要买（本玩法客户端**没有买次数协议**，
             留参数只为界面统一；置 True 也只会在日志里说明）

    Returns:
        `{open, fights, skipped, msgs, can, state, signed}`
    """
    out = {"open": False, "fights": 0, "fails": 0, "skipped": [],
           "msgs": [], "can": 0, "state": None, "signed": 0,
           "bought": 0, "boxes": []}

    d = _q(r, CMD_AT_INFO, secs=10, log=log) or {}
    st = d.get("state")
    out["state"] = st
    out["signed"] = _num(d.get("is_sign"))
    out["can"] = _num(d.get("count"))
    log(f"  27220 队伍={d.get('team_name')!r} tid={d.get('tid')} "
        f"积分={d.get('score')} 排名={d.get('rank')} "
        f"state={st}({AT_STATE.get(st, '?')}) "
        f"报名={d.get('is_sign')} 次数={d.get('count')} "
        f"已打={d.get('do_count')} 结束={_fmt_ts(d.get('end_time'))}")
    boxes = d.get("award_list") or []
    out["boxes"] = boxes

    # ★★★ 开放时间判定（用户要求：时间有限要友好返回）
    if st == 1:
        out["msgs"].append("组队期（周5 12:00起）：只能组队/报名，挑战要等周六0点")
        log(f"  ⏳ {out['msgs'][-1]}")
        return out
    if st in (3, 0):
        out["msgs"].append(
            f"未开放：当前 {AT_STATE.get(st, st)}"
            f"（挑战期=每周六0点~周日23点，周日23:40结算）")
        log(f"  ⏳ {out['msgs'][-1]}")
        # ★ 结算/展示期仍可领宝箱（客户端 state 3/4 的界面里宝箱照样能领）
        _claim_boxes(r, boxes, log, out, dry)
        return out
    if st == 4:
        out["msgs"].append("结算期（周日23:00~23:40），不能再挑战")
        log(f"  ⏳ {out['msgs'][-1]}")
        _claim_boxes(r, boxes, log, out, dry)
        return out
    if st != 2:
        out["msgs"].append(f"未知 state={st}，按未开放处理")
        log(f"  ⚠️ {out['msgs'][-1]}")
        return out

    # ---- 挑战期 ----
    out["open"] = True
    if not _num(d.get("tid")):
        out["msgs"].append("当前没有队伍（27250 会回「當前沒有隊伍」）")
        log(f"  ⛔ {out['msgs'][-1]}")
        _claim_boxes(r, boxes, log, out, dry)
        return out
    if not out["signed"]:
        if dry:
            log("  (dry) 未报名，将发 27240 报名")
        else:
            sg = r.send(CMD_AT_SIGN, {}, secs=8)
            log(f"  27240 报名 -> {sg}")
            if not _code_ok(sg):
                out["msgs"].append(f"报名失败 {sg}")
                log(f"  ⛔ {out['msgs'][-1]}")
                _claim_boxes(r, boxes, log, out, dry)
                return out

    if out["can"] <= 0:
        # ★ 本玩法客户端没有「买次数」协议（controller 里只有 27224 领宝箱，
        #   次数靠 2 小时恢复 1 次、上限 6 次）。写清楚，不瞎发命令。
        out["msgs"].append("挑战次数=0（每2小时恢复1次，上限6次；本玩法无买次数协议）")
        log(f"  ⏳ {out['msgs'][-1]}")
        _claim_boxes(r, boxes, log, out, dry)
        return out
    if buy:
        log("  ⚠️ 组队竞技场没有买次数协议（客户端 controller 里无对应命令），"
            "buy 参数无效，靠自然恢复")

    target = _num(want) or 3
    rounds = 0
    while out["fights"] < target and rounds < target * 4 + 4:
        rounds += 1
        rl = r.send(CMD_AT_MATCH, {}, secs=12) or {}
        rivals = rl.get("rival_list") or []
        if not rivals:
            out["msgs"].append("27251 没有对手列表")
            log(f"  ⛔ {out['msgs'][-1]}")
            break
        log(f"  27251 对手 {len(rivals)} 队：" + "、".join(
            f"{(x.get('team_name') or '?')}"
            f"(tid={x.get('tid')},rank={x.get('team_rank')},"
            f"pw={x.get('team_power')})" for x in rivals[:5]))
        cand, skipped = _pick_team(rivals, log)
        out["skipped"] += skipped
        if cand is None:
            out["msgs"].append(
                f"{len(rivals)} 队全含自己人，白名单跳过（刷新换一批）")
            log(f"  ⛔ {out['msgs'][-1]}")
            rf = r.send(CMD_AT_REFRESH, {}, secs=8)
            log(f"  27250 刷新 -> {rf}")
            if not _code_ok(rf):
                break
            time.sleep(1.5)
            continue
        tid = _num(cand.get("tid"))
        srv = cand.get("srv_id") or ""
        log(f"    挑对手 {cand.get('team_name')!r} tid={tid} srv={srv} "
            f"战力={cand.get('team_power')} rank={cand.get('team_rank')}")
        if dry:
            log(f"    (dry) 将发 27252 {{tid={tid}, srv_id={srv!r}, is_auto=1}}")
            out["fights"] += 1
            continue
        rr = r.send(CMD_AT_FIGHT, {"tid": tid, "srv_id": srv,
                                   "is_auto": 1}, secs=12)
        if _code_ok(rr):
            out["fights"] += 1
            log(f"    第{out['fights']}次 ✔ -> {rr}")
            _wait_settle(r, bot, CMD_AT_SETTLE, log)
        else:
            out["fails"] += 1
            log(f"    ✗ 27252 -> {rr}")
            msg = (rr or {}).get("msg") or ""
            if any(k in msg for k in ("正在進行", "正在进行", "冷卻", "冷却")):
                time.sleep(8)
                out["fails"] -= 1
                continue
            if out["fails"] >= 3:
                out["msgs"].append(f"连续失败 {msg}")
                break
            time.sleep(1.5)
        # 刷新次数（服务端权威）
        di = r.send(CMD_AT_INFO, {}, secs=8) or {}
        out["can"] = _num(di.get("count"))
        if out["can"] <= 0:
            log("  ⏳ 次数用完，停")
            break

    # ---- 领宝箱（有就领，跟打没打无关）----
    _claim_boxes(r, boxes, log, out, dry)
    return out


def _claim_boxes(r, boxes, log, out, dry):
    """领 `award_list` 里 `status==1`（可领）的宝箱。"""
    todo = [b for b in (boxes or [])
            if isinstance(b, dict) and b.get("status") == 1]
    if not boxes:
        return
    if not todo:
        log(f"  宝箱 {len(boxes)} 档，无可领（status!=1）")
        return
    for b in todo:
        bid = _num(b.get("award_id"))
        if dry:
            log(f"  (dry) 将发 27224 领宝箱 id={bid}")
            continue
        rr = r.send(CMD_AT_BOX, {"id": bid}, secs=8)
        log(f"  27224 领宝箱 id={bid} -> {rr}")
        if _code_ok(rr):
            out.setdefault("claimed", []).append(bid)


def _wait_settle(r, bot, settle_cmd, log, secs=60):
    """pvp_modes"""
    got = None
    busy = 0
    t0 = time.time()
    while time.time() - t0 < secs:
        try:
            for c, d in bot.cli.pump(seconds=1.0):
                if c == settle_cmd:
                    try:
                        got = (bot.cli.codec.decode(c, d)
                               if not isinstance(d, dict) else d)
                    except Exception:
                        got = d
                elif c == 12741:
                    busy += 1          # 「已在戰鬥中」
                elif c in (20002, 20004, 20020):
                    try:
                        bot.cli.send(20005, {}, sign=False)
                    except Exception:
                        pass
                elif c == 20027:
                    try:
                        bot.cli.send(20001, {}, sign=False)
                    except Exception:
                        pass
        except Exception:
            break
        if got:
            break
    spent = time.time() - t0
    if got:
        log(f"    {settle_cmd} 结算（{spent:.0f}s） 结果={got.get('result')} "
            f"胜={got.get('win_count')} 负={got.get('lose_count')} "
            f"积分 {got.get('score') if got.get('score') is not None else got.get('a_score')}"
            f"→{got.get('end_score') if got.get('end_score') is not None else got.get('a_new_score')}"
            f" 段位 {got.get('elite_lev')}→{got.get('new_elite_lev')}")
    else:
        log(f"    {settle_spent_str(spent)} 未收到 {settle_cmd} 结算帧"
            f"{'（收到 ' + str(busy) + ' 次「已在戰鬥中」）' if busy else ''}"
            f"，战斗可能仍在服务端跑")
    return got


def settle_spent_str(sec):
    return f"{sec:.0f}s 内"


def _recent(bot, cmd, since=0):
    """从 cli.frames 里捞某命令帧（`since` 之后的部分，默认全部）。

    ★ 必须传 `since`：`cli.frames` 是**整条连接累积**的，
      不限定范围会把「上一场战斗的 12741」当成本场的。
    """
    out = []
    try:
        frames = list(bot.cli.frames)
        for c, d in frames[since:]:
            if c == cmd:
                out.append((c, d))
    except Exception:
        pass
    return out


def _frame_mark(bot):
    """取当前帧位置（用于 `_recent(..., since=mark)`）。"""
    try:
        return len(bot.cli.frames)
    except Exception:
        return 0


# ======================================================================
# 二、多人竞技（多人擂臺 arenamanypeople，29000~29035）
# ======================================================================
CMD_MP_INFO = 29000       # 主界面
CMD_MP_HALL = 29008       # 推荐玩家
CMD_MP_MATCH = 29016      # ★ 匹配（进战斗）
CMD_MP_REFRESH = 29017    # 刷新对手
CMD_MP_CONFIRM = 29018    # 确认对手
CMD_MP_FIGHT = 29019      # ★ 发起战斗（pos_info）
CMD_MP_SETTLE = 29020     # 战斗结算（推送）
CMD_MP_RANK = 29025       # 排行榜
CMD_MP_LOG = 29026        # 战报
CMD_MP_BUY = 29030        # ★ 买挑战次数
CMD_MP_BOX = 29031        # ★ 领宝箱


def fetch_arenamany(r, log=print):
    from pvp_runtime import team_snapshot
    return team_snapshot(r, "arenamany", log)


def _legacy_fetch_arenamany(r, log=print):
    """只读拉一份多人竞技状态。"""
    out = {"info": {}, "match": {}, "rank": {}, "open": False,
           "state": None, "can": 0, "msg": ""}
    d = _q(r, CMD_MP_INFO, secs=9, log=log) or {}
    out["info"] = d
    out["state"] = d.get("state")
    out["can"] = _num(d.get("count"))
    out["open"] = (d.get("state") == 1)
    m = _q(r, CMD_MP_MATCH, secs=10, log=log) or {}
    out["match"] = m
    out["msg"] = m.get("msg") or ""
    rk = _q(r, CMD_MP_RANK,
            {"start_num": 1, "end_num": 10}, secs=9, log=log) or {}
    out["rank"] = rk
    return out


def run_arenamany(r, bot, log=print, want=2, dry=True, buy=False, stop=None):
    return _run_team_adapter(r, "arenamany", log, want, dry, buy, stop)


def _legacy_run_arenamany(r, bot, log=print, want=2, dry=True, buy=False):
    """★★★ 多人竞技自动打（含白名单）。

    ★ 玩法规则（`holiday_arena_team_data.lua:115`）：55 级开、三局两胜、
      每天 **2 次免费 + 2 次付费**。
    ★ 实测：`29000.state==0` 时 `29016` 回 `{"code":0,"msg":"活動未開啟"}`。
      本玩法是**限时活动**，没开就是没开，不硬打。
    """
    out = {"open": False, "fights": 0, "fails": 0, "skipped": [],
           "msgs": [], "can": 0, "state": None, "bought": 0,
           "boxes": []}

    d = _q(r, CMD_MP_INFO, secs=10, log=log) or {}
    st = d.get("state")
    out["state"] = st
    out["can"] = _num(d.get("count"))
    boxes = d.get("award_list") or []
    out["boxes"] = boxes
    log(f"  29000 state={st} 次数={d.get('count')} 已买={d.get('buy_count')} "
        f"队伍人数={len(d.get('team_members') or [])} "
        f"队伍数={d.get('team_count')} 结束倒计时={d.get('end_time')}s")

    if st != 1:
        m = r.send(CMD_MP_MATCH, {}, secs=10) or {}
        out["msgs"].append(
            f"未开放：state={st}"
            f"（29016 回 {m.get('msg') or '—'}）。"
            f"玩法规则见 holiday_arena_team_data.lua：55级开、"
            f"每天2次免费+2次付费")
        log(f"  ⏳ {out['msgs'][-1]}")
        _claim_boxes_many(r, boxes, log, out, dry)
        return out

    out["open"] = True
    if out["can"] <= 0 and buy:
        for i in range(3):
            rr = r.send(CMD_MP_BUY, {}, secs=9)
            log(f"  29030 买次数#{i+1} -> {rr}")
            if not _code_ok(rr):
                break
            out["bought"] += 1
            out["can"] = _num((rr or {}).get("count"))
            if out["can"] > 0:
                break
            time.sleep(1.0)

    target = _num(want) or 2
    rounds = 0
    while out["fights"] < target and rounds < target * 4 + 4:
        rounds += 1
        m = r.send(CMD_MP_MATCH, {}, secs=12) or {}
        if not _code_ok(m) or not (m.get("atk_team_members") or
                                   m.get("def_team_members")):
            out["msgs"].append(f"29016 匹配失败 {m.get('msg') or m}")
            log(f"  ⛔ {out['msgs'][-1]}")
            break
        atk = m.get("atk_team_members") or []
        dfn = m.get("def_team_members") or []
        log(f"  29016 匹配到对手 攻{len(atk)}人 / 守{len(dfn)}人 "
            f"剩余刷新={m.get('ref_count')} is_enter={m.get('is_enter')}")
        # ★★★ 白名单：攻守两边任何一人是自己人 ⇒ 不打，换（29017）
        bad_a, hit_a = team_is_friend(atk, log, tag="攻方")
        bad_d, hit_d = team_is_friend(dfn, log, tag="守方")
        if bad_a or bad_d:
            out["skipped"].append({"name": "、".join(
                x.get("name") or "?" for x in dfn),
                "hits": hit_a + hit_d})
            rf = r.send(CMD_MP_REFRESH, {}, secs=8)
            log(f"  ⛔ 含自己人，29017 刷新 -> {rf}")
            if not _code_ok(rf):
                out["msgs"].append("对面对手含自己人，刷新失败，停")
                break
            time.sleep(1.5)
            continue
        pos_info = [{"rid": _num(x.get("rid")),
                     "sid": x.get("sid") or "",
                     "pos": _num(x.get("pos"))} for x in atk]
        if dry:
            log(f"    (dry) 将发 29019 pos_info={pos_info[:3]}…")
            out["fights"] += 1
            continue
        rr = r.send(CMD_MP_FIGHT, {"pos_info": pos_info}, secs=12)
        if _code_ok(rr):
            out["fights"] += 1
            log(f"    第{out['fights']}次 ✔ 29019 -> {rr}")
            _wait_settle(r, bot, CMD_MP_SETTLE, log)
        else:
            out["fails"] += 1
            log(f"    ✗ 29019 -> {rr}")
            if out["fails"] >= 3:
                out["msgs"].append(f"连续失败 {(rr or {}).get('msg')}")
                break
            time.sleep(2.0)
        di = r.send(CMD_MP_INFO, {}, secs=8) or {}
        out["can"] = _num(di.get("count"))
        if out["can"] <= 0:
            log("  ⏳ 次数用完，停")
            break

    _claim_boxes_many(r, boxes, log, out, dry)
    return out


def _claim_boxes_many(r, boxes, log, out, dry):
    todo = [b for b in (boxes or [])
            if isinstance(b, dict) and b.get("status") == 1]
    if not boxes:
        return
    if not todo:
        log(f"  宝箱 {len(boxes)} 档，无可领")
        return
    for b in todo:
        bid = _num(b.get("award_id"))
        if dry:
            log(f"  (dry) 将发 29031 领宝箱 id={bid}")
            continue
        rr = r.send(CMD_MP_BOX, {"id": bid}, secs=8)
        log(f"  29031 领宝箱 id={bid} -> {rr}")
        if _code_ok(rr):
            out.setdefault("claimed", []).append(bid)


# ======================================================================
# 三、精英赛（序列排位 / 段位賽 elitematch，24900~24955）
# ======================================================================
CMD_EM_INFO = 24900       # 基础信息
CMD_EM_FIGHTTIME = 24905  # 是否开战
CMD_EM_MATCH = 24902      # ★ 匹配（无回包）
CMD_EM_ENEMY = 24901      # ★ 对手（rand_list）
CMD_EM_FIGHT = 24903      # ★ 挑战（无 body）
CMD_EM_BUY = 24904        # ★ 买次数
CMD_EM_SETTLE = 24906     # 结算（推送）
CMD_EM_REWARD = 24915     # 领段位奖励（{lev}）
CMD_EM_WARORDER = 24952   # 战令信息
CMD_EM_WARCLAIM = 24953   # 战令一键领


def fetch_elitematch(r, log=print):
    """只读拉一份精英赛状态。"""
    out = {"info": {}, "fighttime": {}, "enemy": {}, "reward": {},
           "open": False, "state": None, "can": 0,
           "enemies": [], "warorder": {}}
    d = _q(r, CMD_EM_INFO, secs=9, log=log) or {}
    out["info"] = d
    out["state"] = d.get("state")
    out["can"] = _num(d.get("day_combat_count"))
    s = _q(r, CMD_EM_FIGHTTIME, secs=8, log=log) or {}
    out["fighttime"] = s
    out["open"] = (s.get("state") == 1)
    e = _q(r, CMD_EM_ENEMY, secs=9, log=log) or {}
    out["enemy"] = e
    out["enemies"] = e.get("rand_list") or []
    out["reward"] = d.get("lev_reward") or []
    wo = _q(r, CMD_EM_WARORDER, secs=8, log=log) or {}
    out["warorder"] = wo
    return out


def run_elitematch(r, bot, log=print, want=3, dry=True, buy=False):
    """★★★ 精英赛自动打（含白名单）。

    ★ 开放判定用 `24905.state`（客户端 `setSCDataBack24905` 用它做倒计时），
      `24905.end_time` 是**剩余秒数**，不是时间戳。
    ★ `24902` 无回包是正常的；对手靠 `24901.rand_list`。
    ★ 实测重复 `24902` **不换人** ⇒ 白名单命中时只能放弃，不能「换一个」。
    """
    out = {"open": False, "fights": 0, "fails": 0, "skipped": [],
           "msgs": [], "can": 0, "state": None, "signed": 0,
           "bought": 0, "claimed": [], "enemy": None}

    d = _q(r, CMD_EM_INFO, secs=10, log=log) or {}
    st = d.get("state")
    out["state"] = st
    out["can"] = _num(d.get("day_combat_count"))
    out["signed"] = 1          # 精英赛无报名概念（24900 里没有 is_sign）
    log(f"  24900 段位={d.get('lev')} 积分={d.get('score')} "
        f"排名={d.get('rank')} state={st} 今日可战={d.get('day_combat_count')} "
        f"已买={d.get('day_buy_count')}/{d.get('day_max_buy_count')} "
        f"王者={d.get('is_king')} 跳过布阵={d.get('is_skip')} "
        f"赛季={d.get('period')} 结束={_fmt_ts(d.get('end_time'))}")
    s = _q(r, CMD_EM_FIGHTTIME, secs=8, log=log) or {}
    fstate = s.get("state")
    left = _num(s.get("end_time"))
    log(f"  24905 开战 state={fstate} 剩余={left}s"
        f"（{left // 3600}h{left % 3600 // 60}m）")

    # ★★★ 开放时间判定（`arena_elite_data.lua` open_time/close_time，
    #     并且客户端 model 的 getOpenMatchLessTime 恒返回 true ⇒
    #     真正可信的是服务端 24905.state）
    if fstate != 1:
        out["msgs"].append(
            f"未开战：24905.state={fstate}，剩余 {left}s 后开始"
            f"（配置 open_time={{0,1,0}} close_time={{23,30,0}}，"
            f"角色/世界等级 ≥90 才开）")
        log(f"  ⏳ {out['msgs'][-1]}")
        _claim_elite(r, d, log, out, dry)
        return out

    out["open"] = True
    if out["can"] <= 0 and buy:
        max_buy = _num(d.get("day_max_buy_count")) or 5
        for i in range(max_buy):
            rr = r.send(CMD_EM_BUY, {}, secs=9)
            log(f"  24904 买次数#{i+1} -> {rr}")
            if not _code_ok(rr):
                break
            out["bought"] += 1
            out["can"] = _num((rr or {}).get("day_combat_count"))
            if out["can"] > 0:
                break
            time.sleep(1.0)
    if out["can"] <= 0 and not buy:
        out["msgs"].append(
            f"今日次数=0（免费 3 次 + 可买 {d.get('day_max_buy_count')} 次，"
            f"buy=False 不买）")
        log(f"  ⏳ {out['msgs'][-1]}")
        _claim_elite(r, d, log, out, dry)
        return out

    target = _num(want) or 3
    skip = _num(d.get("is_skip"))
    rounds = 0
    no_reply = 0
    repick = 0
    repick_max = 3
    while out["fights"] < target and rounds < target * 4 + 8:
        rounds += 1
        # ★★★ 先读 24901：有 rand_list 就直接打，没有才发 24902 匹配。
        #   实测：24901 在只发过 24900 之后就已经带 rand_list 了，
        #   无脑发 24902 只是徒增状态变更。
        e = r.send(CMD_EM_ENEMY, {}, secs=9)
        if e is None:
            no_reply += 1
            log(f"    24901 无回包（第 {no_reply} 次）")
            if no_reply >= 3:
                out["msgs"].append("连续无回包（可能被同账号并发登录踢了）")
                break
            time.sleep(2.0)
            continue
        no_reply = 0
        rl = e.get("rand_list") or []
        cd = _num(e.get("match_cd_time"))
        to_combat = _num(e.get("to_combat_time"))
        log(f"  24901 is_match={e.get('is_match')} 对手={len(rl)} "
            f"可战={e.get('day_combat_count')} "
            f"cd={_fmt_ts(cd)} to_combat={_fmt_ts(to_combat)}")
        if not rl:
            m = r.send(CMD_EM_MATCH, {"type": skip}, secs=6, quiet=0.8)
            log(f"  24902 匹配 type(is_skip)={skip} 回包={m}"
                f"（无回包是正常的：客户端 handle24902 是空函数）")
            # ★ 实测：打完一场后服务端要过几秒才给新对手
            #   ⇒ 轮询几次，别一次空就说「没匹配到」
            for _try in range(4):
                time.sleep(2.0)
                e = r.send(CMD_EM_ENEMY, {}, secs=9) or {}
                rl = e.get("rand_list") or []
                cd = _num(e.get("match_cd_time"))
                log(f"  24901(复{_try + 1}) 对手={len(rl)} "
                    f"cd={_fmt_ts(cd)} 可战={e.get('day_combat_count')}")
                if rl:
                    break
        if not rl:
            out["msgs"].append("24901 没匹配到对手")
            log(f"  ⛔ {out['msgs'][-1]}")
            break
        # ★★★ 冷却门（客户端 `onClickRightBtn` 或 `ElitematchMatchingWindow`）
        #   ```lua
        #   local cur_time = GameNet:getInstance():getTime()
        #   if cur_time < self.enemy_scdata.match_cd_time then return end
        #   ```
        #   ⇒ 客户端**根本不会在 cd 到期前发 24902/24903**。
        #   实测：冷却内硬发 24903 回 `{"code":0,"msg":""}`（不是失败，是拒绝）。
        now = int(time.time())
        if cd and now < cd:
            wait = min(cd - now + 1, 90)
            log(f"    ⏳ 匹配冷却中，等 {wait}s（cd={_fmt_ts(cd)}）")
            time.sleep(wait)
        for x in rl:
            log(f"    对手 {x.get('name')}(rid={x.get('rid')}/"
                f"{x.get('srv_id')}) 段位={x.get('elite_lev')} "
                f"积分={x.get('score')} 战力={x.get('power')} "
                f"公会={x.get('gname')}")
        # ★★★ 白名单：单人制，直接用 pick_target
        cand, skipped = WL.pick_target(rl, log=log)
        out["skipped"] += skipped
        if cand is None:
            # ★★ 实测（两个号交叉验证）：
            #   · 冷却**内**重发 24902 **不换人**（同一对手连来 3 次）
            #   · 冷却**过后**发 24902 **会换人**

            #   ⇒ 命中自己人时：**等 match_cd_time 过 + 主动发 24902 重匹配**，
            #     而不是干等（干等只会拿到同一份缓存对手）。
            repick += 1
            if repick <= repick_max:
                now = int(time.time())
                # 服务端返回的 match_cd_time 未到之前，重匹配**不会换人**
                # ⇒ 必须真的等到 cd 之后（客户端也是这么卡门的）
                wait = 6
                if cd and cd > now:
                    wait = min(cd - now + 3, 90)
                log(f"  ⛔ 第{repick}次匹配全是自己人"
                    f"（cd={_fmt_ts(cd)}）⇒ 等 {wait}s 再重匹配 24902")
                out["msgs"].append(
                    f"第{repick}次匹配的 {len(rl)} 个对手全在自己人白名单里"
                    f" ⇒ 等 {wait}s 冷却后重匹配")
                time.sleep(wait)
                r.send(CMD_EM_MATCH, {"type": skip}, secs=6, quiet=0.8)
                time.sleep(2.5)
                continue
            out["msgs"].append(
                f"重匹配 {repick_max} 次对手仍全是自己人 ⇒ 本轮不打"
                f"（宁可不打，也不打自己人）")
            log(f"  ⛔ {out['msgs'][-1]}")
            break
        out["enemy"] = cand
        log(f"    挑对手 {cand.get('name')} rid={cand.get('rid')} "
            f"段位={cand.get('elite_lev')}")
        if dry:
            log("    (dry) 将发 24903 挑战（空 body）")
            out["fights"] += 1
            continue
        mark = _frame_mark(bot)
        rr = r.send(CMD_EM_FIGHT, {}, secs=12)
        before = out["can"]
        if _code_ok(rr):
            out["fights"] += 1
            log(f"    第{out['fights']}次 ✔ 24903 -> {rr}")
            got = _wait_settle(r, bot, CMD_EM_SETTLE, log)
            if got is None:
                # ★★★ 结算帧不一定抓得到（长战斗/丢包）。
                #   以**服务端计数变化**为准：24900 的 day_combat_count
                #   只要变了就说明这一场确实打出去了。
                time.sleep(2.0)
                di = r.send(CMD_EM_INFO, {}, secs=9)
                if isinstance(di, dict):
                    ncan = _num(di.get("day_combat_count"))
                    log(f"    复核 24900 计数 {before}→{ncan}"
                        f"（变化=本场已生效）")
                    out["can"] = ncan
            else:
                out["can"] = _num(got.get("day_combat_count")) or out["can"]
        else:
            # ★★ 实测两种非 1 的情况，都不是「失败」：
            #   ① `{'code':0,'msg':''}` + 推 `12741「已在戰鬥中」`
            #      = 上一场还在服务端跑 ⇒ 等结算
            #   ② `{'code':0,'msg':''}` 且**本场没推 12741** = 冷却边界
            #      ⇒ 等 5s 重试
            #   ★ 12741 必须只看**本次发包之后**的帧，
            #     否则会把上一场的 12741 误当成本场的（实测踩到过）。
            busy = bool(_recent(bot, 12741, since=mark))
            msg = (rr or {}).get("msg") or ""
            log(f"    ✗ 24903 -> {rr}"
                f"{'（本次推了 12741 已在戰鬥中）' if busy else ''}")
            if busy:
                got = _wait_settle(r, bot, CMD_EM_SETTLE, log, secs=40)
                if got:
                    out["fights"] += 1
                time.sleep(1.0)
            elif not msg:
                time.sleep(5)
            else:
                out["fails"] += 1
                if any(k in msg for k in ("冷卻", "冷却", "cd", "CD")):
                    time.sleep(6)
                    continue
                if out["fails"] >= 3:
                    out["msgs"].append(f"连续失败 {msg}")
                    break
                time.sleep(1.5)
        di = _q(r, CMD_EM_INFO, secs=8, log=log)
        if di is None:
            log("    24900 无回包（跳过本次状态刷新）")
            continue
        out["can"] = _num(di.get("day_combat_count"))
        log(f"    24900 服务端计数={out['can']}/{di.get('day_max_buy_count')} "
            f"段位={di.get('lev')} 积分={di.get('score')} "
            f"排名={di.get('rank')}")

    _claim_elite(r, d, log, out, dry, refetch=True)
    return out


def _claim_elite(r, info, log, out, dry, refetch=False):
    """领段位奖励（`lev_reward[].flag == 1` 可领）+ 战令一键领。

    Args:
        info: `24900` 的原始回包（含 `lev_reward[]`）
        refetch: True 时先重发一次 `24900` 拿最新 flag
                 （★ 打完几场段位/奖励状态会变，用开头的旧数据会漏领）
    """
    if refetch and not dry:
        fresh = r.send(CMD_EM_INFO, {}, secs=9)
        if isinstance(fresh, dict) and fresh.get("lev_reward"):
            info = fresh
    todo = [x for x in (info.get("lev_reward") or [])
            if isinstance(x, dict) and x.get("flag") == 1]
    if todo:
        for x in todo:
            lev = _num(x.get("lev"))
            if dry:
                log(f"  (dry) 将发 24915 领段位奖励 lev={lev}")
                continue
            rr = r.send(CMD_EM_REWARD, {"lev": lev}, secs=8)
            log(f"  24915 领段位奖励 lev={lev} -> "
                f"{(rr or {}).get('msg') or rr}")
            if _code_ok(rr):
                out.setdefault("claimed", []).append(lev)
    else:
        n = len(info.get("lev_reward") or [])
        log(f"  段位奖励 {n} 档，无可领（flag!=1）")
    if dry:
        log("  (dry) 将发 24953 战令一键领")
        return
    rr = r.send(CMD_EM_WARCLAIM, {}, secs=8)
    log(f"  24953 战令一键领 -> {rr}")
    if _code_ok(rr) or _num((rr or {}).get("flag")) == 1:
        out.setdefault("claimed", []).append("warorder")


# ======================================================================
# 只读摘要（面板 / CLI 自检用）
# ======================================================================
def snapshot(r, log=lambda s: None):
    """三套玩法一次性只读快照（面板刷新用，绝不发写操作）。"""
    snap = {}
    for k, fn in (("arenateam", fetch_arenateam),
                  ("arenamany", fetch_arenamany),
                  ("elitematch", fetch_elitematch)):
        try:
            snap[k] = fn(r, log)
        except Exception as e:
            snap[k] = {"error": f"{type(e).__name__}: {e}"}
    return snap


def main():
    """pvp_modes"""
    import os
    import json
    import task_feature as TF
    from offline_login3 import OfflineLogin

    acc = "demo_user"
    srv = None
    for i, a in enumerate(sys.argv):
        if a == "--acc" and i + 1 < len(sys.argv):
            acc = sys.argv[i + 1]
        if a == "--srv" and i + 1 < len(sys.argv):
            srv = sys.argv[i + 1]
    roles_db = os.path.join(os.path.dirname(os.path.abspath(__file__)),
                            "all_roles.json")
    ch, pwd, srv2 = "gjx", "demo_user", "ns_472"
    try:
        d = json.load(open(roles_db, encoding="utf-8"))
        if acc in d:
            ch = d[acc].get("channel") or ch
            rs = d[acc].get("roles") or []
            if rs:
                pick_db = max(rs, key=lambda x: x.get("lev") or 0)
                srv2 = pick_db.get("srv") or srv2
    except Exception:
        pass
    srv = srv or srv2
    PWD_DB = {
        "demo_user": "demo_user", "demo_user": "demo_user",
        "demo_user": "demo_user", "demo_user": "demo_user",
        "demo_user": "demo_user", "demo_user": "demo_user",
        "demo_user": "demo_user", "demo_user": "demo_user",
        "demo_user": "demo_user",
    }
    pwd = PWD_DB.get(acc, pwd)

    ol = OfflineLogin(acc, pwd, log=lambda *a: None, channel=ch)
    rs = ol.fetch_roles(srv)
    if not rs:
        print("❌ 无角色")
        return
    pick = next((x for x in rs if str(x.get("srv_id")) == srv),
                max(rs, key=lambda x: x.get("lev") or 0))
    print(f"★ {acc} {pick.get('name')} lev={pick.get('lev')} @{srv}")
    bot = ol.connect(pick)
    try:
        r = TF.make_r(bot, print)
        snap = snapshot(r, print)
        print(json.dumps({k: {kk: vv for kk, vv in (v or {}).items()
                              if kk not in ("info", "myteam", "rivals",
                                            "match", "rank", "enemy",
                                            "fighttime", "reward",
                                            "warorder")}
                          for k, v in snap.items()},
                         ensure_ascii=False, indent=1, default=str))
    finally:
        try:
            bot.close()
        except Exception:
            pass


if __name__ == "__main__":
    main()
