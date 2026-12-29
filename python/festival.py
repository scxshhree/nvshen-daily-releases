#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★★★ 盛典活動 / 元宵冒險（取钻石）—— `24810~24812`

## ★ 权威身份（`action_constants.lua:211`）
```lua
yuanzhen_adventure = 93018,   --元宵冒險、逐浪之夏、松果大作戰
limit_yuanzhen     = 93017,   --元宵兌換
```
⇒ `16601` 里名字叫「**盛典活躍挑戰**」的 bid=93018，就是**换皮的元宵冒險**
（名字随季节活动变：元宵冒險 / 逐浪之夏 / 松果大作戰 / 盛典活躍挑戰…）

## 协议（`action_controller.lua` 注释原文）
```
24810 {}        元宵冒險-數據 → {quest_list:[{id,finish,progress}], camp_id}
24811           推送任務
24812 {id}      ★ 完成任務（提交）→ {code,msg,id}
24813 {}        試煉之境-數據
24814/24816/24818 {id}   試煉之境/其它档位
```

## ★★★ 钻石在哪（配置表原文）
`config/holiday_lanterm_adventure_data.lua`：
```lua
-- 共 266 条任务的 award 是 {{3,N}}（★ 3 = 鑽石）
["26002_202"] = {title="潛心修行", desc="每日獲取100活躍度", award={{3,50}}}
["27010_303"] = {title="夏日新裝", desc="觀看「水色悠夢」皮膚預覽", award={{3,100}}}
["25013_105"] = {title="陽光，沙灘，保衛戰！", desc="通關沙灘保衛戰第五關",
                 award={{3,50}}}
```
物品 id 3 = **鑽石**（`item_data1.lua:1820`：「較之其他貨幣更珍貴一些」）

## ★ `finish` 语义（同 `TaskConst.task_status`）
```
0 = 進行中     1 = 可提交（★ 只提这个）    2 = 已提交
```

## ★★★ 安全边界
**只提交 `finish==1`（已完成）的**，不做任何花钻/花道具的操作。
`24812` 对未完成的会回「任務未完成」⇒ 本任务跳过。
"""
import os
import sys

sys.stdout.reconfigure(encoding="utf-8") if sys.stdout else None

# ★ 活动 config 表（钻石任务在这）
CFG_FILE = "holiday_lanterm_adventure_data.lua"

# ★ finish 语义（`TaskConst.task_status`）
ST_UNFINISH = 0      # 進行中
ST_FINISH = 1        # ★ 可提交
ST_COMPLETED = 2     # 已提交
ST_OVER = 3          # 已過期

# ★ 钻石的物品 id（`item_data1.lua:1820`）
ITEM_DIAMOND = 3


def parse_quests(d):
    """★ 解析 `24810` 回包 → `{camp_id, list:[...], claimable:[...]}`。"""
    ql = (d or {}).get("quest_list") or []
    out = []
    for q in ql:
        if not isinstance(q, dict):
            continue
        pr = (q.get("progress") or [{}])[0] if q.get("progress") else {}
        out.append({
            "id": q.get("id"),
            "finish": q.get("finish"),
            "value": pr.get("value") or 0,
            "target": pr.get("target_val") or 0,
            "end_time": q.get("end_time") or 0,
        })
    return {
        "camp_id": (d or {}).get("camp_id"),
        "list": out,
        "claimable": [x for x in out if x["finish"] == ST_FINISH],
        "unfinished": [x for x in out if x["finish"] == ST_UNFINISH],
        "done": [x for x in out if x["finish"] == ST_COMPLETED],
    }


def _iter_keyed_entries(text):
    """★ 括号配平扫描 `["camp_id_id"] = { ... }`（能处理嵌套 `{{}}`）。

    ★ 为什么不用正则：`award={{3,50}}` 里有**嵌套 `}}`**，
      非贪婪正则会提前收住 ⇒ 漏条目
      （实测：正则抓 62 条，实际 266 条）。

    Yields:
        `(camp_id_str, id_str, body)` —— body 是 `{` 和 `}` **之间**的内容
    """
    import re as _re
    i, n = 0, len(text)
    while i < n:
        m = _re.compile(r'\["(\d+)_(\d+)"\]\s*=\s*\{').search(text, i)
        if not m:
            return
        j = m.end() - 1          # 指向 `{`
        depth, k = 0, j
        while k < n:
            c = text[k]
            if c == "{":
                depth += 1
            elif c == "}":
                depth -= 1
                if depth == 0:
                    break
            k += 1
        yield m.group(1), m.group(2), text[j + 1:k]
        i = k + 1


def diamond_quests(cfg_dir=None):
    """★ 从配置表里抽「奖励含钻石」的任务（供参考/规划）。

    Returns:
        `{key: {"camp_id":.., "id":.., "title":.., "desc":..,
                "diamond":N, "cond":..}}`
    """
    import os
    import re
    base = cfg_dir or os.path.join(
        os.path.dirname(os.path.dirname(
            os.path.abspath(__file__))), "src_lua", "config")
    p = os.path.join(base, CFG_FILE)
    try:
        t = open(p, encoding="utf-8", errors="replace").read()
    except Exception:
        return {}
    out = {}
    # ★★★ 用**括号配平**（不是正则）：`award={{3,50}}` 有嵌套 `}}`，
    #   非贪婪正则会在内层 `}}` 提前收住 ⇒ 漏条目。
    #   （实测：正则只抓到 62 条，实际有 266 条）
    for key, qid, body in _iter_keyed_entries(t):
        aw = re.search(r"award=\{\{\s*3\s*,\s*(\d+)", body)
        if not aw:
            continue
        title = re.search(r'title\s*=\s*"([^"]*)"', body)
        desc = re.search(r'desc\s*=\s*"([^"]*)"', body)
        cond = re.search(r'cli_label\s*=\s*"([^"]*)"', body)
        tv = re.search(r"target_val\s*=\s*(\d+)", body)
        # ★★★ key 必须用 **camp_id_id**（不是只 camp_id）！
        #   `getNorKey(camp_id, id)` = "camp_id_id"
        #   原来只用 key（camp_id）⇒ **同一 camp 的多条钻石任务被覆盖**，
        #   实测只返回 62 条（实际 266 条）。
        full_key = f"{key}_{qid}"
        out[full_key] = {
            "camp_id": int(key),
            "id": int(qid),
            "title": title.group(1) if title else "",
            "desc": desc.group(1) if desc else "",
            "diamond": int(aw.group(1)),
            "cond": cond.group(1) if cond else "",
            "target_val": int(tv.group(1)) if tv else 0,
        }
    return out



def diagnose_camp(r, log=None):
    """★★★ 诊断本 camp 是否在配置表里（盛典活动）。

    ★ 为什么需要（本轮真服发现）：
        `24810` 回的 `camp_id`（本号 = 80632）**可能在客户端配置表里没有**
        ——「服务端开了新活动，客户端配置没同步」。
        客户端映射方式（`action_limit_yuanzhen_panel.lua` 注释原文）：
        ```lua
        local key = getNorKey(self.action_id, data.id)   -- action_id = camp_id
        local config = Config.HolidayLantermAdventureData.data_lanterm_adventure_fun(key)
        ```
        ⇒ `key = "camp_id_id"`（如 `80632_13790`）

    ★ 本函数把这个判断**显式化**：
        · camp 不在配置 ⇒ **明确报警**（不是静默「没找到钻石任务」）
        · camp 在配置 ⇒ 列出本 camp 的**钻石任务**（能拿多少钻）

    Returns:
        `{"camp_id":..., "in_config": bool, "diamond_total": N,
          "diamond_quests": {...}, "msg": str}`
    """
    log = log or (lambda s: None)
    out = {"camp_id": None, "in_config": False, "diamond_total": 0,
           "diamond_quests": {}, "msg": ""}
    try:
        d = r.send(24810, {}, secs=9)
        if not d:
            out["msg"] = "24810 无回包"
            return out
        camp = d.get("camp_id")
        out["camp_id"] = camp
        ql = d.get("quest_list") or []
        out["quest_count"] = len(ql)

        # 配置里的全部 camp_id
        try:
            import re as _re
            import os as _os
            base = _os.path.join(
                _os.path.dirname(_os.path.dirname(
                    _os.path.abspath(__file__)))),
            base = _os.path.join(_os.path.dirname(_os.path.dirname(
                _os.path.abspath(__file__))), "src_lua", "config")
            p = _os.path.join(base, CFG_FILE)
            txt = open(p, encoding="utf-8", errors="replace").read()
            cfg_camps = sorted(set(
                int(x) for x in _re.findall(r"camp_id=(\d+)", txt)))
            out["cfg_camps"] = len(cfg_camps)
            out["cfg_max"] = cfg_camps[-1] if cfg_camps else 0
        except Exception as e:
            log(f"    （读配置失败 {type(e).__name__}）")
            cfg_camps = []
            out["cfg_camps"] = 0

        # ★ 判断 camp 是否在配置
        dq = diamond_quests()
        mine = {k: v for k, v in dq.items() if v["camp_id"] == camp}
        out["diamond_quests"] = mine
        out["diamond_total"] = sum(v["diamond"] for v in mine.values())
        out["in_config"] = bool(mine) or (camp in cfg_camps)

        if out["in_config"]:
            log(f"    ★ camp={camp} **在配置里**，钻石任务 "
                f"{len(mine)} 条（合计 {out['diamond_total']} 钻）")
            for k, v in list(mine.items())[:8]:
                log(f"      {v['title']} → **{v['diamond']} 钻**"
                    f"（{v['desc']}）")
        else:
            out["msg"] = (f"camp={camp} **不在客户端配置表**"
                          f"（配置里 camp_id {out['cfg_camps']} 个，"
                          f"最大 {out.get('cfg_max')}）")
            log(f"    ⚠️ {out['msg']}")
            log(f"       ⇒ 服务端开了新活动，客户端配置未同步"
                f"（★ 正是 config_sync 该抓的场景）")
    except Exception as e:
        out["msg"] = f"{type(e).__name__}: {e}"
    return out


def run_festival(r, log=None, max_claim=60, dry=True):
    """★ 執行盛典活動（元宵冒險）：**只提交已完成的（finish==1）**。

    Args:
        max_claim: 最多提交几条（防无限循环）
        dry: True=只看不发

    Returns:
        `{ok, total, claimable, claimed, camp_id, rewarded}`
    """
    log = log or (lambda s: None)
    d = r.send(24810, {}, secs=9)
    if not d:
        return {"ok": False, "total": 0, "claimable": 0, "claimed": 0,
                "camp_id": None, "rewarded": [], "msg": "24810 无回包"}

    info = parse_quests(d)
    camp = info.get("camp_id")
    log(f"  24810 camp_id={camp} 任务 {len(info['list'])} 条 "
        f"（可提交 {len(info['claimable'])} / 已提交 {len(info['done'])} "
        f"/ 进行中 {len(info['unfinished'])}）")

    # ★★★ 诊断本 camp（在配置里就报钻石任务；不在就**明确报警**）
    try:
        _diag = diagnose_camp(r, log=log)
        if not _diag.get("in_config"):
            log(f"  ⚠️ {_diag.get('msg')}")
    except Exception as e:
        log(f"  （camp 诊断跳过：{type(e).__name__}）")

    todo = info["claimable"][:max_claim]
    if not todo:
        return {"ok": True, "total": len(info["list"]), "claimable": 0,
                "claimed": 0, "camp_id": camp, "rewarded": [],
                "msg": "没有可提交的（都未完成 / 已提交）"}

    if dry:
        log(f"  (dry) 将提交 {len(todo)} 条: "
            f"{[x['id'] for x in todo[:10]]}")
        return {"ok": True, "total": len(info["list"]),
                "claimable": len(todo), "claimed": 0, "camp_id": camp,
                "rewarded": [], "msg": "dry"}

    claimed, rewarded = 0, []
    for x in todo:
        rr = r.send(24812, {"id": x["id"]}, secs=9)
        good = (rr or {}).get("code") in (1, 256)
        claimed += 1 if good else 0
        if good:
            rewarded.append(x["id"])
        log(f"    24812 提交 id={x['id']} "
            f"({x['value']}/{x['target']}) -> code={(rr or {}).get('code')}"
            f" {(rr or {}).get('msg') or ''}")
        # ★ 安全阀：回「任務未完成」说明判断错，立刻停
        if not good and "未完成" in ((rr or {}).get("msg") or ""):
            log("      ⛔ 服务端说未完成 ⇒ 停止（避免瞎试）")
            break
        import time as _t
        _t.sleep(1.0)

    return {"ok": True, "total": len(info["list"]),
            "claimable": len(todo), "claimed": claimed,
            "camp_id": camp, "rewarded": rewarded, "msg": ""}
