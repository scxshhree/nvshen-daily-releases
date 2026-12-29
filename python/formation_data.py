#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""★ 阵法配置 —— 直接照搬游戏 `config/formation_data.lua`。

## 来源

`Config.FormationData.data_form_data`，12 种阵法，每种带：
    type / order / name / pos / need_lev / desc / pos_list

其中 **`pos_list = {{order, x, y}, ...}`** 是**游戏里的真实屏幕坐标** ——
可以直接用来画「战前布阵」界面，位置与游戏一致。

## 12 种阵法

| type | 名字 | 人数 | 需求等级 |
|---|---|---|---|
| 1 | 尖峰 | 5 | 1 |
| 2 | 分兵 | 5 | 20 |
| 3 | 推進 | 5 | 30 |
| 5 | 掠陣 | 5 | 40 |
| 6 | 守護 | 5 | 50 |
| 4 | 壓陣 | 5 | 60 |
| 11 | 破鋒陣 | 6 | 1 |
| 12 | 雁展陣 | 6 | 20 |
| 13 | 摧城陣 | 6 | 30 |
| 14 | 厚地陣 | 6 | 40 |
| 15 | 魔絕陣 | 6 | 50 |
| 16 | 神降陣 | 6 | 60 |

`pos` 是 9 宫格编号（1..9），`pos_list` 是像素坐标。
"""
import os
import re
import sys

from paths import APP_DIR as HERE, lua_config_path, res_path
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)
try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

# 配置源（开发时读源码；打包后读缓存）
LUA = lua_config_path("formation_data.lua")
CACHE = os.path.join(HERE, "formation_cache.json")

# ★ 游戏屏幕坐标的参考系（用于把 pos_list 的 x/y 换算成 0..1 相对坐标）
#   实测 pos_list 的 x 范围约 39..365，y 范围约 98..299
X_MIN, X_MAX = 30.0, 375.0
Y_MIN, Y_MAX = 90.0, 310.0


def _parse_lua(path):
    """从 `formation_data.lua` 解析阵法。

    ★★ 有**两张表**（踩过一次 —— 只解析到 6 个）：
        `data_form_data`   → 5 人阵（type 1/2/3/4/5/6，名字：尖峰/分兵/推進/壓陣/掠陣/守護）
        `data_form6_data`  → 6 人阵（type 11..16，名字：破鋒陣/雁展陣/摧城陣/厚地陣/魔絕陣/神降陣）

    ★ 不能用一个大 regex —— `desc` 里可能有嵌套引号/大括号。
      改成：先定位每条 `[N] = {type=…}`，再做**括号配对**取整条。
    """
    try:
        t = open(path, encoding="utf-8", errors="replace").read()
    except Exception:
        return {}

    out = {}
    for tbl in ("data_form_data", "data_form6_data"):
        i = t.find(tbl + " = {")
        if i < 0:
            continue
        j = t.find(tbl + "_fun", i)
        body = t[i:j if j > i else len(t)]
        _parse_table(body, out)
    return out


def _parse_table(body, out):
    """解析一张阵法表，结果写进 `out`。"""
    for m in re.finditer(r"\[(\d+)\]\s*=\s*\{", body):
        start = m.end() - 1
        depth, k = 0, start
        while k < len(body):
            if body[k] == "{":
                depth += 1
            elif body[k] == "}":
                depth -= 1
                if depth == 0:
                    break
            k += 1
        ent = body[start:k + 1]
        tid = int(m.group(1))

        def g(pat, cast=str, default=None):
            mm = re.search(pat, ent)
            if not mm:
                return default
            try:
                return cast(mm.group(1))
            except (TypeError, ValueError):
                return default

        name = g(r'name="([^"]*)"', str, "")
        need = g(r"need_lev=(\d+)", int, 0)
        # ★ pos 是 `{{order,格号},...}`；**别在组内再放 `\}`**（踩过 ——
        #   那要求两个连续 `}`，导致全部解析成空）
        pos = []
        mp = re.search(r"pos=\{((?:\{\d+,\d+\},?)+|\d+(?:,\d+)*)\}", ent)
        if mp:
            seg = mp.group(1)
            if "{" in seg:
                pos = [int(x[1]) for x in
                       re.findall(r"\{(\d+),(\d+)\}", seg)]
            else:
                pos = [int(x) for x in seg.split(",")]
        # pos_list = {{order,x,y},...}
        ml = re.search(r"pos_list=\{((?:\{\d+,\d+,\d+\},?)+)\}", ent)
        coords = []
        if ml:
            for c in re.findall(r"\{(\d+),(\d+),(\d+)\}", ml.group(1)):
                coords.append({"order": int(c[0]), "x": int(c[1]),
                               "y": int(c[2])})
        if not coords:
            continue
        out[tid] = {
            "type": g(r"type=(\d+)", int, tid),
            "order": g(r"order=(\d+)", int, 0),
            "name": name,
            "pos": pos,
            "need_lev": need,
            "pos_list": coords,
            "slots": len(coords),
        }


def load():
    """读阵法配置（优先缓存，退化到源码）。"""
    import json
    for path in dict.fromkeys((CACHE, res_path("formation_cache.json"))):
        if not os.path.exists(path):
            continue
        try:
            with open(path, encoding="utf-8") as stream:
                cached = json.load(stream)
            if isinstance(cached, dict) and cached:
                return cached
        except Exception:
            pass
    d = _parse_lua(LUA)
    if d:
        try:
            json.dump(d, open(CACHE, "w", encoding="utf-8"),
                      ensure_ascii=False, indent=1)
        except Exception:
            pass
    return d


def formations(team_size=None):
    """返回阵法列表（可按人数过滤 5/6）。"""
    d = load()
    out = [v for _k, v in sorted(d.items())]
    if team_size:
        out = [x for x in out if x["slots"] == team_size]
    return out


def by_type(t):
    return load().get(str(t)) or load().get(t)


def rel_coords(f):
    """★ 把游戏的像素坐标换算成 0..1 相对坐标（用于任意尺寸画布）。

    返回 `[(order, rx, ry), ...]`，`rx/ry ∈ [0,1]`，
    `ry=0` 在**底部**（与游戏坐标系一致）。
    """
    out = []
    for c in (f.get("pos_list") or []):
        rx = (c["x"] - X_MIN) / (X_MAX - X_MIN)
        ry = (c["y"] - Y_MIN) / (Y_MAX - Y_MIN)
        out.append((c["order"], max(0.0, min(1.0, rx)),
                    max(0.0, min(1.0, ry))))
    return out


def sort_key(hero):
    """★ 一键布阵的排序（**照搬游戏**）。

    出处 `game/adventure/evt_view/adventure_form_window.lua:157`：
    ```lua
    local sort_func = SortTools.tableUpperSorter(
        {"star", "power", "lev", "sort_order"})
    table_sort(show_list, sort_func)
    ```
    ⇒ 按 **星级 → 战力 → 等级 → sort_order** 降序。

    `hero` 是 dict，接受多种字段名（`star`/`power`/`lev`/`level`）。
    """
    def g(*names, default=0):
        for n in names:
            v = hero.get(n)
            if v is not None:
                try:
                    return int(v)
                except (TypeError, ValueError):
                    continue
        return default
    return (-g("star", "star_lev"),
            -g("power", "fight_power", "combat"),
            -g("lev", "level"),
            -g("sort_order", default=0))


def auto_lineup(heroes, team_size=5):
    """★★ 一键布阵 —— **照搬游戏的算法**。

    游戏逻辑（`adventure_form_window.lua:173-196`）：
    ```lua
    for i=1,5 do
        if self.five_hero_vo[i] == nil then
            local hero_vo = self:getFreeHero()   -- 取第一个「不在阵上」的
            ...
        end
    end
    ```
    而 `getFreeHero` 是**按 `show_list` 的顺序**取第一个没上阵的，
    `show_list` 已按 `{star, power, lev, sort_order}` 降序排好。

    ⇒ 等价于：**按星级/战力降序，取前 N 个**（跳过已选的重复）。

    返回 `[(order, hero), ...]`（`order` 是阵位序号 1..N）。
    """
    f = None
    for x in formations(team_size):
        if x["slots"] == team_size:
            f = x
            break
    if not f:
        return []
    # 去重（同一伙伴不能上阵两次 —— 游戏也这么判，见 :225）
    seen, picked = set(), []
    for h in sorted(heroes, key=sort_key):
        pid = h.get("partner_id") or h.get("bid") or h.get("id")
        if pid in seen:
            continue
        seen.add(pid)
        picked.append(h)
        if len(picked) >= team_size:
            break
    orders = [c["order"] for c in f["pos_list"]]
    return list(zip(orders, picked))


def slot_names(f):
    """返回阵位的可读名（前/中/后排）。

    `pos` 是 9 宫格编号：
        1 2 3
        4 5 6
        7 8 9
    ⇒ 1-3 前排 / 4-6 中排 / 7-9 后排（与游戏 `restrain_des` 一致）。
    """
    out = {}
    pos = f.get("pos") or []
    for i, p in enumerate(pos):
        row = "前排" if p <= 3 else ("中排" if p <= 6 else "后排")
        out[i + 1] = f"{row}{p}"
    return out


def print_all():
    """打印全部阵法（CLI）。"""
    d = load()
    if not d:
        print("没解析到阵法（检查 config/formation_data.lua）")
        return
    print("=" * 78)
    print(f"★ 阵法配置（{len(d)} 种，照搬 config/formation_data.lua）")
    print("=" * 78)
    for k, f in sorted(d.items(), key=lambda x: x[1]["order"]):
        names = slot_names(f)
        print(f"\n  [{f['type']:>2}] {f['name']:<8} {f['slots']} 人 "
              f"需 {f['need_lev']} 级")
        for c in f["pos_list"]:
            rx, ry = 0, 0
            print(f"      阵位{c['order']}  {names.get(c['order'],''):<8} "
                  f"像素({c['x']},{c['y']})")


if __name__ == "__main__":
    if "--json" in sys.argv:
        import json
        print(json.dumps(load(), ensure_ascii=False, indent=1)[:3000])
    else:
        print_all()
