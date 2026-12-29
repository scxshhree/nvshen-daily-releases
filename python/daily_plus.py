#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""日常Plus的周期状态和真实任务结果，不属于17项短日常。

星際開拓用28602.list及28603.floor判断是否参与；
隕落迷宮核对本轮队伍、房间及后续传送门，区分未开局、单层完成和末层完成。
完整状态未确认不执行，即使force也不能绕过回包校验。
results保存真实TaskResult；ran/skipped保留旧调用者的摘要接口。
"""
from copy import deepcopy
import os
import sys
import time

sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)

try:
    from paths import APP_DIR as HERE
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

# ★ 2 天周期的任务
PLUS_KEYS = ["interstellar", "labyrinth"]

def _send(r, cmd, body=None, secs=9.0, stop=None):
    if stop and stop():
        raise RuntimeError("已停止，未继续查询")
    value = r.send(cmd, body or {}, secs=secs)
    if stop and stop():
        raise RuntimeError("已停止，查询结果未继续使用")
    if (not isinstance(value, dict) or not value
            or value.get("_dec_err") or value.get("_trailing")):
        raise ValueError("状态回包缺失或不完整")
    return value


def _uint(value, maximum=0xffffffff):
    if type(value) is not int or not 0 <= value <= maximum:
        raise ValueError("状态计数无效")
    return value


def labyrinth_base(value):
    fields = ("pass_id", "pass_num", "id", "room", "is_kill_boss", "map_id",
              "is_all_finish", "start_time", "end_time", "current_id")
    if not isinstance(value, dict) or set(value) != set(fields):
        raise ValueError("隕落迷宮基础状态回包未完整确认")
    for key in fields:
        _uint(value[key], 0xffffffff if key in ("start_time", "end_time") else
              1 if key in ("is_kill_boss", "is_all_finish") else 255)
    if value["start_time"] and value["end_time"] and value["end_time"] < value["start_time"]:
        raise ValueError("隕落迷宮周期起止时间无效")
    return value


# ======================================================================
# 一、星際開拓（planesafk）：28602 拿 end_time
# ======================================================================
def pa_status(r, log=None, stop=None):
    """★ 星際開拓狀態。

    ## ★★★ 2026-10-24 實測正確字段
    ```
    28602 {} -> {is_holiday:1, list:[], look_id:0,
                 update_time:1792857600}     ★ 本輪刷新時刻（= 下次刷新）
    28603 {} -> {floor:0, line:0, index:0, tile_list:[],
                 is_can_reward:0, is_reward:0}
                 ★ floor=0 + tile_list=[] ⇒ 本輪沒打
    ```
    ⇒ **判斷：`28602.list` 空 或 `28603.floor == 0` ⇒ 本輪沒打過 ⇒ 要做**
    """
    log = log or (lambda s: None)
    out = {"key": "interstellar", "name": "星際開拓", "open": False,
           "end": 0, "left_h": 0.0, "progress": 0, "total": 0,
           "should": False, "verified": False, "why": ""}
    try:
        d = _send(r, 28602, secs=9, stop=stop)
        ut = _uint(d.get("update_time"))
        _uint(d.get("look_id"))
        _uint(d.get("is_holiday"), 1)
        lst = d.get("list")
        if not isinstance(lst, list):
            raise ValueError("本轮进度列表无效")
        ids = [_uint(row.get("id")) for row in lst if isinstance(row, dict)]
        if len(ids) != len(lst) or len(ids) != len(set(ids)):
            raise ValueError("本轮进度身份重复或缺失")
        t2 = _send(r, 28603, secs=9, stop=stop)
        fl = _uint(t2.get("floor"))
        for key in ("line", "index", "map_id"):
            _uint(t2.get(key))
        for key in ("is_can_reward", "is_reward"):
            _uint(t2.get(key), 1)
        tl = t2.get("tile_list")
        if not isinstance(tl, list):
            raise ValueError("地图列表无效")
        positions = set()
        for row in tl:
            if not isinstance(row, dict):
                raise ValueError("地图行无效")
            values = {key: _uint(row.get(key)) for key in
                      ("line", "index", "evt_id", "combat_power")}
            for key in ("is_hide", "is_walk"):
                _uint(row.get(key), 1)
            pos = (values["line"], values["index"])
            if pos in positions:
                raise ValueError("地图位置重复")
            positions.add(pos)
    except Exception as error:
        out["why"] = ("星際開拓状态未确认：" +
                      (str(error) if isinstance(error, (ValueError, RuntimeError))
                       else type(error).__name__))
        out["error"] = True
        log("  " + out["why"])
        return out
    out["end"] = ut
    out["open"] = True
    now = int(getattr(getattr(r, "cli", None), "now", time.time)())
    if ut > 0:
        out["left_h"] = round(max(0.0, (ut - now) / 3600.0), 1)
    out["verified"] = True
    out["progress"] = fl
    out["total"] = len(tl)
    out["floor"] = fl
    out["list_n"] = len(lst)
    # 28602.list is the activated appearance list, not exploration progress.
    from planes_runtime import load_rules
    rules = load_rules()
    pending_relic = any(row["is_hide"] == 0 and
                        rules["events"].get(str(row["evt_id"]), {}).get("type") == 6 for row in tl)
    if fl == rules["maxFloor"] and t2["is_reward"] == 1 and not pending_relic:
        out["should"] = False
        out["why"] = f"第{fl}层通关奖励已领，本轮已完成"
    else:
        if fl:
            try:
                from planes_runtime import hero_state
                heroes = hero_state(_send(r, 28613, secs=9, stop=stop))
                if not heroes:
                    raise ValueError("伙伴列表为空，未当作全员阵亡")
                if not any(hero["hp_per"] for hero in heroes):
                    if (_send(r, 20030, secs=9, stop=stop).get("is_in_combat") != 0
                            or hero_state(_send(r, 28613, secs=9, stop=stop)) != heroes
                            or _send(r, 28602, secs=9, stop=stop) != d
                            or _send(r, 28603, secs=9, stop=stop) != t2):
                        raise ValueError("全员阵亡复查期间状态变化")
                    out.update(should=False, exhausted=True, reward_check=True,
                               why=f"第{fl}层，本轮伙伴全员阵亡，本轮已结束")
                    return out
            except Exception as error:
                out.update(verified=False, error=True, why="星際開拓伙伴状态未确认：" +
                           (str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__))
                return out
        out["should"] = True
        out["why"] = f"第{fl}层，本轮尚未完成，剩{out['left_h']}h"
    log(f"  星際開拓 list={len(lst)} floor={fl} 剩{out['left_h']}h "
        f"⇒ {'要做' if out['should'] else '跳過'}")
    return out

# ======================================================================
# 二、隕落迷宮（adventure）：20600 拿 start/end + pass_id
# ======================================================================
def labyrinth_entry_needed(r, base, stop=None):
    """The client opens team selection when the current-cycle roster is empty."""
    team = _send(r, 20604, secs=6, stop=stop)
    if not isinstance(team.get("partners"), list):
        raise ValueError("隕落迷宮本轮队伍未确认")
    _uint(team.get("id"))
    if team["partners"]:
        return False
    rooms = _send(r, 20602, secs=6, stop=stop)
    if not isinstance(rooms.get("room_list"), list):
        raise ValueError("隕落迷宮房间列表未确认")
    if rooms["room_list"]:
        raise ValueError("隕落迷宮无队伍但有房间，未覆盖旧进度")
    from auto_play import la_chests
    chests = la_chests(_send(r, 20634, secs=6, stop=stop))
    if chests["kill_mon"] or any(row["status"] != 0 for row in chests["list"]):
        return False
    if labyrinth_base(_send(r, 20600, secs=6, stop=stop)) != base:
        raise ValueError("隕落迷宮开局检查期间基础状态变化")
    second = _send(r, 20604, secs=6, stop=stop)
    _uint(second.get("id"))
    if second.get("partners") != []:
        raise ValueError("隕落迷宮开局检查期间队伍变化")
    return True


def la_status(r, log=None, stop=None):
    """★ 隕落迷宮状态。

    ```
    20600 {} -> {pass_id, pass_num, id, room, is_all_finish,
                 start_time, end_time, current_id}
      pass_id = 历史最高层，pass_num = 当前层计数，换层会归零。
      start_time / end_time = 本轮起止；两者为0时周期时间未知。
    ```
    """
    log = log or (lambda s: None)
    out = {"key": "labyrinth", "name": "隕落迷宮", "open": False,
           "end": 0, "left_h": 0.0, "progress": 0, "total": 0,
           "should": False, "verified": False, "why": ""}
    try:
        d = labyrinth_base(_send(r, 20600, secs=9, stop=stop))
        et = _uint(d.get("end_time"))
        st = _uint(d.get("start_time"))
        pid = _uint(d.get("pass_id"), 255)
        pnum = _uint(d.get("pass_num"), 255)
        for key in ("id", "room", "map_id", "current_id"):
            _uint(d.get(key), 255)
        for key in ("is_kill_boss", "is_all_finish"):
            _uint(d.get(key), 1)
        if et and st and et < st:
            raise ValueError("周期起止时间无效")
    except Exception as error:
        out["why"] = ("隕落迷宮状态未确认：" +
                      (str(error) if isinstance(error, (ValueError, RuntimeError))
                       else type(error).__name__))
        out["error"] = True
        log("  " + out["why"])
        return out
    out["verified"] = True
    out["end"] = et
    out["start"] = st
    out["progress"] = pnum
    out["pass_id"] = pid
    out["pass_num"] = pnum
    now = int(getattr(getattr(r, "cli", None), "now", time.time)())
    if et > 0:
        left = et - now
        out["left_h"] = round(max(0.0, left / 3600.0), 1)
        out["open"] = True
    elif st > 0:
        # No end timestamp: do not invent a reset time.
        out["left_h"] = -1.0
        out["open"] = True
    else:
        # Reset roles may retain old floor flags until native team selection.
        out["open"] = True
        out["no_time"] = True
        out["left_h"] = -1.0      # ★ -1 = 未知（不是 0）
        out["why"] = "服務端未下發時間戳"
    if (st > now) or (et > 0 and now >= et):
        out["open"] = False
        out["should"] = False
        out["why"] = "本轮尚未开放或已经结束，未启动"
    elif not out["open"]:
        out["should"] = False
    elif d["is_all_finish"] == 1:
        try:
            needs_entry = labyrinth_entry_needed(r, d, stop)
        except Exception as error:
            out.update(verified=False, error=True, should=False,
                       why="隕落迷宮开局状态未确认：" + str(error))
            return out
        from labyrinth_runtime import load_rules
        more_floors = str(d['id'] + 1) in load_rules()['floors']
        out["should"] = needs_entry or more_floors
        out["reward_check"] = not out['should']
        out["needs_entry"] = needs_entry
        out["why"] = ("本轮队伍和房间为空、击杀宝箱已重置，需要选队开局" if needs_entry
                      else "当前层完成，仍需检查房间并进入后续层" if more_floors
                      else "已到最后一层，检查剩余奖励")
    else:
        out["should"] = True
        out["why"] = (f"当前第{d['id']}层，层内计数{pnum}，尚未全部完成（"
                      f"剩{out['left_h']}h）")
    _left_s = "未知" if out["left_h"] < 0 else f"{out['left_h']}h"
    log(f"  隕落迷宫 pass_num={pnum} pass_id={pid} "
        f"剩{_left_s} ⇒ {'要做' if out['should'] else '跳過'}")
    return out


def status(r, log=None, stop=None, only=None):
    """★ 全部 Plus 任务的状态。"""
    readers = {"interstellar": pa_status, "labyrinth": la_status}
    return {key: readers[key](r, log=log, stop=stop)
            for key in (PLUS_KEYS if only is None else only)}


def should_run(r, key, log=None):
    """★ 单个任务要不要跑。"""
    st = status(r, log=log, only=[key])
    return bool(st[key].get("verified") and st[key].get("should"))


# ======================================================================
# 三、跑 Plus
# ======================================================================
def run_plus(bot, ctx=None, log=None, only=None, force=False):
    """★★★ 跑日常 Plus（自动判断要不要跑）。

    Args:
        only: 只跑指定 key（None = 全部）
        force: True = 不看判断，强制跑

    Returns:
        `{"ran": [(key, msg)], "skipped": [(key, why)], "msg": ""}`
    """
    log = log or (lambda s: None)
    from task_registry import TaskResult
    ctx = ctx if ctx is not None else {}
    stopped = ctx.get("stop") or (lambda: False)
    keys = list(PLUS_KEYS if only is None else only)
    out = {"ran": [], "skipped": [], "results": {}, "states": {}, "msg": "", "ok": False}
    names = {"interstellar": "星際開拓", "labyrinth": "隕落迷宮"}
    if len(keys) != len(set(keys)) or any(key not in PLUS_KEYS for key in keys):
        raise ValueError("日常Plus任务选择无效")

    def record(key, result):
        out["results"][key] = result
        progress = ctx.get("on_progress")
        if callable(progress):
            progress({"key": key, "state": "ok" if result.ok else "skip" if result.skipped else "err",
                      "detail": result.detail})

    try:
        if stopped():
            for key in keys:
                record(key, TaskResult(False, 0, "已停止，未执行该任务", skipped=True))
            return out
        import task_feature as TF
        import task_runner as TR
        import task_config as TC
        p = deepcopy(ctx["params"] if "params" in ctx else TC.load_params())
        # Only fill absent defaults; never override explicit preview/zero budgets.
        p.setdefault("labyrinth", {}).setdefault("dry_run", False)
        p.setdefault("interstellar", {}).setdefault("dry_run", False)
        p["interstellar"].setdefault("floors", 3)
        r = TF.make_r(bot, log)
        from query_runtime import QueryReader
        original_client = getattr(r, "cli", None)
        original_role = deepcopy(getattr(bot, "role", None))
        original_day = (original_client.now() + 28800) // 86400 if original_client else None

        def reward_stopped():
            return (stopped() or getattr(bot, "role", None) != original_role
                    or bool(getattr(original_client, "_transport_err", None))
                    or original_client is not None
                    and (original_client.now() + 28800) // 86400 != original_day)

        reward_reader = QueryReader(r, reward_stopped)
        st = status(r, log=log, stop=stopped, only=keys)
        out["states"] = st
        ts = TR.build_tasks()
        rn = TR.Runner(bot, log=log, params=p)
        rn.ctx["stop"] = stopped
        for key in keys:
            state = st[key]
            if stopped():
                record(key, TaskResult(False, 0, "已停止，未执行该任务", skipped=True))
                continue
            if not state.get("verified"):
                record(key, TaskResult(False, 0, state["why"]))
                continue
            if not force and not state.get("should") and not state.get("reward_check"):
                out["skipped"].append((key, state["why"]))
                record(key, TaskResult(True, 0, state["why"], idle=True))
                continue
            t = ts.get(key)
            if t is None:
                record(key, TaskResult(False, 0, names[key] + "任务未注册，未执行"))
                continue
            progress = ctx.get("on_progress")
            if callable(progress):
                progress({"key": key, "state": "running", "detail": names[key]})
            try:
                res = rn.run_task(t)
                if not isinstance(res, TaskResult):
                    res = TaskResult(False, 0, "任务未返回有效结果")
            except Exception as e:
                res = TaskResult(False, 0, "执行异常：" + type(e).__name__)
            out["ran"].append((key, res.status_text))
            record(key, res)
            log(f"    {names[key]} -> {res.status_text}：{res.detail}")
        if (keys and not stopped()
                and p.get("actchain", {}).get("claim_festival", True)
                and any(key in out["results"] and not out["results"][key].skipped
                        and p.get(key, {}).get("dry_run", False) is False
                        and (out["results"][key].ok or out["results"][key].done > 0)
                        for key in keys)):
            from festival_runtime import run_festival
            options = dict(p.get("festival") or {})
            options.setdefault("allow_closed", True)
            reward = run_festival(reward_reader, options, log)
            out["rewardResults"] = {"festival": reward}
            log("    盛典活躍挑戰 -> " + reward.detail)
    except Exception as e:
        for key in keys:
            if key not in out["results"]:
                record(key, TaskResult(False, 0, "日常Plus初始化失败：" + type(e).__name__))
    finally:
        out["ok"] = (all(result.ok for result in out["results"].values())
                     and len(out["results"]) == len(keys)
                     and all(result.ok for result in out.get("rewardResults", {}).values()))
        out["msg"] = ("日常Plus：%d/%d 已确认；待办 %d 项" %
                      (sum(bool(result.ok) for result in out["results"].values()), len(keys),
                       sum(not result.ok for result in out["results"].values())))
        if "rewardResults" in out:
            out["msg"] += "；" + out["rewardResults"]["festival"].detail
    log("  ⇒ " + out["msg"])
    return out


if __name__ == "__main__":
    import argparse
    ap = argparse.ArgumentParser(description="日常 Plus（2 天周期重活）")
    ap.add_argument("-a", "--account", default="")
    ap.add_argument("-p", "--password", default="")
    ap.add_argument("--srv", default="")
    ap.add_argument("--channel", default="gjx")
    ap.add_argument("--only", default="")
    ap.add_argument("--force", action="store_true")
    ap.add_argument("--status", action="store_true")
    a = ap.parse_args()
    if not a.account:
        print(__doc__)
        sys.exit(0)
    import fast_runner as FR
    from offline_login3 import OfflineLogin
    FR.turbo(True, log=lambda s: None)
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
    if a.status:
        import task_feature as TF
        r = TF.make_r(bot, print)
        st = status(r, log=print)
        for k, v in st.items():
            print(f"  {v['name']}: 要做={v['should']}  {v['why']}")
    else:
        run_plus(bot, log=print,
                 only=[a.only] if a.only else None, force=a.force)
    try:
        bot.close()
    except Exception:
        pass
