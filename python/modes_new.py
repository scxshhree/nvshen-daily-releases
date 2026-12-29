#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""女神转生 · 第二轮新增玩法协议（各分支验证范围见交接文档）

相对第一轮（星命塔/竞技场/無盡試煉/試煉之境/剧情副本）新增：

| 玩法 | 起手 | 结算/回执 | 规则出处（客户端 Lua） |
|---|---|---|---|
| 天界扫荡 | `25208 {id,order_id}` | 回包 count 递减 | heaven_controller.lua:388 |
| 赤壁之战 | `25001 {type,boss_id,formation_type,pos_info[],hallows_id}` | `25005` 推进 boss_id | element_model.lua:121 |
| 龙珠孵化 | `26500` → `26506 {id}` | 回包 awards[] | elfin_const.lua:12 (Over=2) |
| 無盡首通 | `23903 {type}` → `23904 {id,type}` | 回包 code | endless_data.lua data_first_data |
| 好友体力 | `13300` → `13317 {code,list[]}` | 回包 list[].is_present/is_draw | friend_controller.lua:353 |
| 天界章节奖励 | `25200` → `25215 {id,award_id}` | award_info.flag→2 | heaven_model.lua:157 |
| 精英赛奖励 | `24900` → `24915 {lev}` | lev_reward.flag→2 | elitematch_main_window.lua:361 |
| 位面战令 | `28616` → `28617 {id}` | 回包 flag | planesafk_orderaction_window.lua:433 |
| 段位赛战令 | `24952` → `24953 {id}` | 回包 flag | elitematch_orderaction_window.lua:415 |
| 公会战宝箱 | `24220` → `24221 {order}` | 回包 result | guildwar_model.lua:287 |

每个函数都是「先查状态 → 只对确定可领的动手 → 复核」，不留假阳性。
"""
import json
import os
import sys
import time
from task_registry import TaskResult

try:
    from paths import APP_DIR as HERE          # ★ EXE 兼容（exe 所在目录，可写）
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if not getattr(sys, "frozen", False):
    sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")   # ★ EXE 兼容
except Exception:
    pass

from paths import res_path

ENDLESS_CFG = res_path("endless_first.json")

# 赤壁阵营 -> 专属阵法类型（partner_const.lua:58-62）
ELE_FORM = {1: 12, 2: 13, 3: 14, 4: 15, 5: 16}       # 吴 魏 蜀 神 魔
# 無盡試煉 endless_type：1水 2火 3風 4神魔 5老版
ENDLESS_TYPES = (5, 1, 2, 3, 4)


def _q(bot, cmd, vals=None, secs=6.0):
    out = None
    for received, d in bot.ask(cmd, {} if vals is None else vals, want={cmd}, secs=secs):
        if received == cmd:
            out = d
    if not isinstance(out, dict) or out.get("_dec_err"):
        raise ValueError(f"协议 {cmd} 回包未确认")
    return out


def _rows(data, field, key="id", status=None, allowed=(0, 1, 2), minimum=1):
    if not isinstance(data.get(field), list):
        raise ValueError(f"{field} 列表缺失")
    result = {}
    for row in data[field]:
        if (not isinstance(row, dict) or type(row.get(key)) is not int
                or row[key] < minimum or row[key] in result):
            raise ValueError(f"{field} 条目标识无效")
        if status is not None and (type(row.get(status)) is not int
                                   or row[status] not in allowed):
            raise ValueError(f"{field} 状态无效")
        result[row[key]] = row
    return result


class _Claims:
    """Per-chain cancellation, preview and independently confirmed claim count."""

    def __init__(self, bot, stop=None, dry=False, log=None):
        self.bot = bot
        self.stopped = stop or (lambda: False)
        self.dry = dry
        self.log = log or bot.log
        self.done = 0
        self.planned = 0
        self.records = []

    def check(self):
        if self.stopped():
            raise InterruptedError("已停止；未执行剩余查询或领取")

    def query(self, cmd, values=None):
        self.check()
        record = {"cmd": cmd, "kind": "query", "confirmed": False}
        self.records.append(record)
        data = _q(self.bot, cmd, values)
        record["confirmed"] = True
        return data

    def claim(self, cmd, values, query, query_values, verify, ack=None, count=True):
        self.check()
        self.planned += 1
        if self.dry:
            return
        record = {"cmd": cmd, "kind": "claim" if count else "setup", "confirmed": False}
        self.records.append(record)
        reply = _q(self.bot, cmd, values)
        verdict = {24953: "flag", 28617: "flag", 29333: "flag",
                   24221: "result", 26506: "result"}.get(cmd, "code")
        if (type(reply.get(verdict)) is not int or reply[verdict] != 1
                or (ack is not None and not ack(reply))):
            raise ValueError(f"领取协议 {cmd} 未被确认；未重发")
        after = self.query(query, query_values)
        if not verify(after):
            raise ValueError(f"领取协议 {cmd} 复查未确认；未重发")
        record["confirmed"] = True
        if count:
            self.done += 1
        self.log(f"  协议 {cmd} 回包及状态复查均已确认")
        return after


def _heaven_rewards(data):
    result = {}
    for chapter, row in _rows(data, "chapter_info").items():
        for award, reward in _rows(row, "award_info", status="flag").items():
            result[(chapter, award)] = reward["flag"]
    return result


def _friends(data):
    if not isinstance(data.get("friend_list"), list):
        raise ValueError("好友列表缺失")
    result = {}
    for row in data["friend_list"]:
        if (not isinstance(row, dict) or type(row.get("rid")) is not int
                or row["rid"] <= 0 or not isinstance(row.get("srv_id"), str)
                or not row["srv_id"] or type(row.get("is_present")) is not int
                or row["is_present"] not in (0, 1)
                or type(row.get("is_draw")) is not int
                or row["is_draw"] not in (0, 1)):
            raise ValueError("好友身份或赠领状态无效")
        key = (row["rid"], row["srv_id"])
        if key in result:
            raise ValueError("好友列表有重复身份")
        result[key] = row
    return result


def _guild_boxes(data):
    boxes = _rows(data, "guild_war_box", "order")
    if any(type(row.get("rid")) is not int or row["rid"] < 0
           or not isinstance(row.get("sid"), str)
           or (row["rid"] > 0 and not row["sid"])
           for row in boxes.values()):
        raise ValueError("公会战宝箱所属角色无效")
    return boxes


# ------------------------------------------------------------------ 天界
def heaven_info(bot):
    """25200 基础 + 可用扫荡关卡（三星才能扫荡，dungeon_heaven_data.lua const）。"""
    d = _q(bot, 25200)
    if not d:
        return None
    sweeps = []
    for ch in sorted(d.get("chapter_info") or [], key=lambda x: -x["id"]):
        st = _q(bot, 25201, {"id": ch["id"]}, secs=4.0)
        if not st:
            continue
        three = [dn for dn in (st.get("dun_info") or []) if dn.get("star") == 3]
        if three:
            sweeps.append((ch["id"], three[-1]["id"]))
        if len(sweeps) >= 3:
            break
        time.sleep(0.2)
    return {"raw": d, "sweeps": sweeps}


def heaven_sweep(bot, once=True):
    """天界扫荡（消耗挑战次数 1）。"""
    info = heaven_info(bot)
    if not info:
        bot.log("[天界] 拿不到 25200")
        return 0
    d = info["raw"]
    bot.log(f"[天界] 次数={d.get('count')} 已买={d.get('buy_count')} "
            f"max_dun={d.get('max_dun_id')} 可扫荡={info['sweeps'][:3]}")
    if not d.get("count"):
        bot.log("[天界] 次数为 0，跳过")
        return 0
    n = 0
    for cid, oid in info["sweeps"]:
        r = _q(bot, 25208, {"id": cid, "order_id": oid}, secs=7.0)
        ok = bool(r) and r.get("code") in (1, 256)
        bot.log(f"[天界] 扫荡 章{cid} 关{oid} -> "
                f"{json.dumps(r, ensure_ascii=False) if r else '无应答'}")
        n += ok
        if once and ok:
            break
        time.sleep(0.5)
    after = _q(bot, 25200)
    if after:
        bot.log(f"[天界] 复核 次数={after.get('count')}（扫荡 {n} 次）")
    return n


def heaven_award(bot, _audit=None):
    """天界章节星级奖励：25200.chapter_info[].award_info[].flag == 1 可领。"""
    audit = _audit or _Claims(bot)
    rewards = _heaven_rewards(audit.query(25200))
    for (chapter, award), status in rewards.items():
        if status == 1:
            audit.claim(25215, {"id": chapter, "award_id": award}, 25200, {},
                        lambda after: _heaven_rewards(after).get((chapter, award)) == 2,
                        ack=lambda reply: reply.get("id") == chapter)
    return audit.done


# ------------------------------------------------------------------ 赤壁
def element_battle(bot, tries=1):
    """赤壁之战：只打「今日开放」的阵营，用该阵营专属阵法。"""
    d = _q(bot, 25000)
    if not d:
        bot.log("[赤壁] 拿不到 25000")
        return 0
    bot.log(f"[赤壁] day={d.get('day')} 次数={d.get('num')} 已买={d.get('buy_num')}")
    n = 0
    for it in (d.get("list") or []):
        t = it.get("type")
        if not (it.get("endtime") or 0) > 0:
            continue                     # 今日未开放
        nxt = (it.get("boss_id") or 0) + 1
        if not nxt:
            continue
        f = bot.formation(ELE_FORM.get(t, 1))
        if not f or not f.get("pos_info"):
            bot.log(f"[赤壁] type={t} 无专属阵容，跳过")
            continue
        pos = [{"pos": x["pos"], "id": x["id"]} for x in f["pos_info"]]
        r = _q(bot, 25001, {"type": t, "boss_id": nxt,
                            "formation_type": f.get("formation_type", ELE_FORM[t]),
                            "pos_info": pos, "hallows_id": f.get("hallows_id", 0)},
               secs=7.0)
        bot.log(f"[赤壁] 挑战 type={t} 关{nxt} -> "
                f"{json.dumps(r, ensure_ascii=False) if r else '无应答'}")
        if r and r.get("code") in (1, 256):
            settled = bot.fight({20006, 13016}, deadline=150.0, tag="element",
                                combat_type=25)
            if settled is None:
                bot.log("[赤壁] 结算未确认；未将次数刷新或关卡推送计作完成")
                break
            n += 1
            if n >= tries:
                break
        time.sleep(0.8)
    after = _q(bot, 25000)
    if after:
        t3 = next((x for x in (after.get("list") or []) if x.get("type") == 3), None)
        bot.log(f"[赤壁] 复核 type3.boss_id={t3.get('boss_id') if t3 else '?'} "
                f"次数={after.get('num')}")
    return n


# ------------------------------------------------------------------ 龙珠
def elfin_claim(bot, _audit=None):
    """龙珠孵化产物：26500.sprite_hatchs[].state==2(Over) 可领。"""
    audit = _audit or _Claims(bot)
    slots = _rows(audit.query(26500), "sprite_hatchs", status="state")
    for ident, row in slots.items():
        if row["state"] != 2:
            continue
        audit.claim(
            26506, {"id": ident}, 26500, {},
            lambda after: _rows(after, "sprite_hatchs", status="state")
            .get(ident, {}).get("state") == 0,
            ack=lambda reply: reply.get("id") == ident
            and isinstance(reply.get("awards"), list) and bool(reply["awards"]))
    return audit.done


# ------------------------------------------------------------------ 無盡首通
def endless_first_rewards(bot, _audit=None):
    """無盡試煉首通奖励：23903 {type} -> 23904 {id,type}。

    ★ 规则（endless_trail_panel.lua:319 / endless_reward_window.lua:191）：
        can_receive = (first_data.max_id >= cfg.limit_id and first_data.status == 1)
      而 23903 回包里的 id **就是**下一档可领的配置 id，不需要自己累加。
    """
    audit = _audit or _Claims(bot)
    audit.check()
    with open(ENDLESS_CFG, encoding="utf-8") as stream:
        cfg = json.load(stream)
    if not isinstance(cfg, dict):
        raise ValueError("神将试炼首通配置无效")
    for t in ENDLESS_TYPES:
        d = audit.query(23903, {"type": t})
        if (d.get("type") != t or type(d.get("id")) is not int
                or d["id"] < 0 or type(d.get("status")) is not int
                or d["status"] not in (0, 1)
                or type(d.get("max_id")) is not int or d["max_id"] < 0):
            raise ValueError(f"神将试炼类型 {t} 的首通状态无效")
        rewarded = _rows(d, "rewarded")
        fid = d["id"]
        if d["status"] != 1 or fid in rewarded:
            continue
        rows = _rows({"rows": cfg.get(str(t))}, "rows")
        row = rows.get(fid)
        if not row or type(row.get("limit_id")) is not int:
            raise ValueError(f"神将试炼类型 {t} 的首通配置未匹配")
        if row["limit_id"] > d["max_id"]:
            continue
        audit.claim(23904, {"id": fid, "type": t}, 23903, {"type": t},
                    lambda after: after.get("type") == t
                    and fid in _rows(after, "rewarded"),
                    ack=lambda reply: reply.get("type") == t)
    return audit.done


# ------------------------------------------------------------------ 好友体力
def friend_stamina(bot, do_give=True, do_draw=True, _audit=None):
    """好友体力一键赠送/领取（13317 code=0 赠送 / code=1 领取）。"""
    audit = _audit or _Claims(bot)
    for mode, enabled, count_field, field, eligible, claimed in (
            (0, do_give, "present_count", "is_present", 0, 1),
            (1, do_draw, "draw_count", "is_draw", 1, 0)):
        if not enabled:
            continue
        data = audit.query(13300)
        friends = _friends(data)
        if type(data.get(count_field)) is not int or data[count_field] < 0:
            raise ValueError("好友赠领剩余次数无效")
        selected = [key for key, row in friends.items() if row[field] == eligible][
            :data[count_field]]
        if not selected:
            continue
        values = [{"rid": rid, "srv_id": server} for rid, server in selected]
        audit.claim(
            13317, {"code": mode, "list": values}, 13300, {},
            lambda after: all(_friends(after).get(key, {}).get(field) == claimed
                              for key in selected),
            ack=lambda reply: reply.get("type") == mode
            and all(_friends({"friend_list": reply.get("list")})
                    .get(key, {}).get(field) == claimed for key in selected))
    return audit.done


# ------------------------------------------------------------------ 精英赛 / 战令 / 公会战宝箱
def elite_rewards(bot, _audit=None):
    """精英赛等级奖励 24915 + 段位赛战令 24953。"""
    audit = _audit or _Claims(bot)
    levels = _rows(audit.query(24900), "lev_reward", "lev", "flag")
    for level, row in levels.items():
        if row["flag"] == 1:
            audit.claim(
                24915, {"lev": level}, 24900, {},
                lambda after: _rows(after, "lev_reward", "lev", "flag")
                .get(level, {}).get("flag") == 2)
    _order_rewards(audit, 24952, 24953)
    return audit.done


def _order_rewards(audit, query, claim):
    def snapshot(data):
        if (type(data.get("lev")) is not int or data["lev"] < 0
                or type(data.get("period")) is not int or data["period"] <= 0):
            raise ValueError("战令等级或周期未确认")
        return _rows(data, "list", status="award_status", allowed=(0, 1))

    data = audit.query(query)
    rows = snapshot(data)
    period = data["period"]
    # The client defaults absent level rows to unclaimed, gated by current level.
    for ident in range(1, data["lev"] + 1):
        if rows.get(ident, {}).get("award_status", 0) != 0:
            continue

        def verified(after):
            updated = snapshot(after)
            return (after["period"] == period
                    and updated.get(ident, {}).get("award_status") == 1)

        audit.claim(claim, {"id": ident}, query, {}, verified)


def planes_order(bot, _audit=None):
    """位面战令 28616 -> 28617。"""
    audit = _audit or _Claims(bot)
    _order_rewards(audit, 28616, 28617)
    return audit.done


def guildwar_box(bot, _audit=None):
    """公会战宝箱 24220 -> 24221 {order}。

    ★ 一期只能开**一个**（服务端鉴权，第十一轮实测）：
        已有我方箱位时再开 → 「您已開啟過寶箱，請在下次公會戰中繼續努力！」
        重复开同一 order   → 「該寶箱已被領取」
        开不存在的 order   → 「參數錯誤, 沒有該寶箱」
        开他人已开的 order → 「該寶箱已被領取」
      客户端 `guildwar_model.lua:329 checkIsGetBoxAward` 也是遍历全部箱位判「我是否
      有任意一个」，语义一致（UI 拦 + 服务端也拦，双保险）。

    判定条件（三者同时满足才开）：
        status == 1（本期已结算）
        end_time > 服务端当前时间（未过期）← 第十一轮补：原来只查 status
        我方在**任意**箱位上都没有名字（一期一箱）
    """
    from guildwar_runtime import box_snapshot, claimable_order, box_claim_confirmed, identity
    audit = _audit or _Claims(bot)
    owner = identity(bot.role)
    before = box_snapshot(audit.query(24220))
    order = claimable_order(before, owner, bot.cli.now())
    if order is None:
        return 0
    audit.claim(
        24221, {"order": order}, 24220, {},
        lambda after: box_claim_confirmed(before, after, order, owner))
    return audit.done


# ------------------------------------------------------------------ 一键跑全部
def run_all_result(bot, skip=(), stop=None, dry=False, log=None):
    """Preserve partial claims and per-chain errors instead of replacing them with zero."""
    log = log or bot.log
    records = []
    done = 0
    steps = [
        ("heaven_award", heaven_award), ("elite", elite_rewards),
        ("planes", planes_order), ("guildwar", guildwar_box),
        ("elfin", elfin_claim), ("endless", endless_first_rewards),
        ("friend", friend_stamina),
    ]
    for name, fn in steps:
        if name in skip:
            continue
        audit = _Claims(bot, stop=stop, dry=dry, log=log)
        error = ""
        try:
            audit.check()
            fn(bot, _audit=audit)
        except Exception as e:
            error = f"{type(e).__name__}: {e}"
        done += audit.done
        records.append({"key": name, "ok": not error, "done": audit.done,
                        "planned": audit.planned, "detail": error,
                        "operations": audit.records})
        log(f"[{name}] 确认领取 {audit.done} 项" + ("；" + error if error else ""))
    errors = [row["key"] for row in records if not row["ok"]]
    detail = f"检查 {len(records)} 条链路，独立确认领取 {done} 项"
    if errors:
        detail += "；未完成：" + "、".join(errors)
    log("[新增链路汇总] " + detail)
    return TaskResult(not errors, done, detail, records, skipped=dry and not errors,
                      idle=not errors and not dry and done == 0)


def run_all(bot, skip=()):
    """Legacy count mapping; incomplete execution is an error, not a zero-count pass."""
    result = run_all_result(bot, skip=skip)
    if not result.ok:
        error = RuntimeError(result.detail)
        error.result = result
        raise error
    return {row["key"]: row["done"] for row in result.replies}


if __name__ == "__main__":
    import battle_modes as BM
    from nvshen_bot import Codec

    codec = Codec(json.load(open(os.path.join(HERE, "protos.json"), encoding="utf-8")))
    cfg = json.load(open(os.path.join(HERE, "config.json"), encoding="utf-8"))
    bot = BM.Bot(codec, cfg)
    bot.login()
    run_all(bot)
    bot.close()
