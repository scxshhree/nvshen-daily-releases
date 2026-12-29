#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""gem_guard"""
import json
import os
import random
import sys
import time

sys.stdout.reconfigure(encoding="utf-8")

try:
    from paths import APP_DIR as HERE
except Exception:
    HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    if not getattr(sys, "frozen", False):
        sys.path.insert(0, HERE)

CLAIMS = os.path.join(HERE, "gem_claims.json")
TTL_HOURS = 8           # `rob_time=8`，超过就没意义
TTL = TTL_HOURS * 3600


class ClaimTable(object):
    """★ 坑位认领表（进程内 + 落盘）。

    作用：多号并发时，让 B 号知道「这个坑是 A 号（自己人）占的」，
    ⇒ 不抢、不掠夺、不白打自己人。
    """

    def __init__(self, path=None, load=True):
        self.path = path or CLAIMS
        self._d = {}        # {"page,hole": {"account","name","ts"}}
        if load:
            self.load()

    # ---------- 持久化 ----------
    def load(self):
        try:
            raw = json.load(open(self.path, encoding="utf-8"))
            if isinstance(raw, dict):
                self._d = raw
        except Exception:
            self._d = {}
        self._gc()
        return self._d

    def save(self):
        try:
            json.dump(self._d, open(self.path, "w", encoding="utf-8"),
                      ensure_ascii=False, indent=1)
        except Exception:
            pass

    def _gc(self):
        """★ 清掉过期认领（超过 8 小时的）。"""
        now = time.time()
        dead = [k for k, v in self._d.items()
                if (now - float((v or {}).get("ts") or 0)) > TTL]
        for k in dead:
            self._d.pop(k, None)
        return len(dead)

    @staticmethod
    def key(page, hole, srv_group=""):
        """gem_guard"""
        g = str(srv_group or "").strip()
        base = "%s,%s" % (int(page or 0), int(hole or 0))
        return ("%s@%s" % (g, base)) if g else base

    @staticmethod
    def split_key(k):
        """把 `"ns_471@2,3"` 拆成 `("ns_471", 2, 3)`；兼容旧格式。"""
        k = str(k or "")
        g = ""
        if "@" in k:
            g, k = k.split("@", 1)
        try:
            a, b = k.split(",", 1)
            return g, int(a), int(b)
        except Exception:
            return g, 0, 0

    # ---------- 查/写 ----------
    def owner(self, page, hole, srv_group=""):
        """★ 这个坑被谁认领了（同一区服组内才算）。"""
        k = self.key(page, hole, srv_group)
        v = self._d.get(k)
        if not v:
            return None
        if (time.time() - float(v.get("ts") or 0)) > TTL:
            self._d.pop(k, None)
            return None
        return v

    def claim(self, page, hole, account, name="", srv_group=""):
        self._d[self.key(page, hole, srv_group)] = {
            "account": account, "name": name,
            "srv_group": str(srv_group or ""), "ts": time.time()}
        self.save()

    def release(self, page, hole, srv_group=""):
        self._d.pop(self.key(page, hole, srv_group), None)
        self.save()

    def mine_pages(self, account, srv_group=None):
        """★ 这个号已经占了哪些房间（可按组限定）。"""
        out = set()
        for k, v in self._d.items():
            if (v or {}).get("account") != account:
                continue
            kg, pg, _hl = self.split_key(k)
            if srv_group is not None and kg != str(srv_group or ""):
                continue
            out.add(pg)
        return out

    def mine_holes(self, account):
        out = set()
        for k, v in self._d.items():
            if (v or {}).get("account") == account:
                out.add(k)
        return out

    def all_taken(self, srv_group=None):
        """★ 所有被自己人占的坑（用于排除）。

        ★ `srv_group=None` ⇒ 返回全部（兼容旧调用）
        ★ `srv_group="ns_471"` ⇒ 只返回该组，并自动展开成 `"page,hole"` 形式
          （因为调用方 `filter_own`/`rank_holes` 按裸 key 比对）
        """
        self._gc()
        if srv_group is None:
            return set(self._d.keys())
        g = str(srv_group or "").strip()
        out = set()
        for k in self._d.keys():
            kg, pg, hl = self.split_key(k)
            if kg == g:
                out.add("%d,%d" % (pg, hl))
        return out

    def stat(self):
        self._gc()
        return {"claimed": len(self._d), "path": self.path}


def prefer_pages(seed, n_rooms=5):
    """★★ 房间错开：按账号序号给「房间优先序」。

    13 个号分到 5 个房间 ⇒ 每个房间约 2~3 个号，
    碰撞概率从 1/5² 降到 ~1/25。

    Returns:
        `[3,4,5,1,2]` 这种轮转顺序（seed=2 时从 3 开始）
    """
    try:
        s = int(seed or 0) % max(1, n_rooms)
    except Exception:
        s = 0
    return [(s + i) % n_rooms + 1 for i in range(n_rooms)]


def jitter(lo=0.4, hi=1.0):
    """★ 抢坑失败退避：多号重试时错开。"""
    time.sleep(lo + random.random() * (hi - lo))


def filter_own(holes, claims, my_account=None, srv_group=""):
    """★★ 过滤掉「自己人已占」的坑（防自己打自己人）。

    Args:
        holes: `gem_occupy.scan_all()` 结果
        claims: ClaimTable
        my_account: 自己的账号（自己的坑也算「已占」，但可选保留）

    Returns:
        `(kept, skipped)` —— skipped 是 [(hole, owner_info), ...]
    """
    taken = claims.all_taken(srv_group) if claims else set()
    kept, skipped = [], []
    for h in (holes or []):
        if not isinstance(h, dict):
            continue
        pg, hl = h.get("page_id"), h.get("hole_id")
        k = ClaimTable.key(pg, hl)          # 裸 key（不带组）
        if k in taken:
            owner = None
            if claims:
                owner = (claims._d.get(ClaimTable.key(pg, hl, srv_group))
                         or claims._d.get(k))
            skipped.append((h, owner))
            continue
        kept.append(h)
    return kept, skipped


def rank_holes(holes, accounts_seq=0, my_account=None, claims=None,
               n_rooms=5, srv_group=""):
    """★★★ 给候选坑打分排序（防冲突核心）。

    打分规则（分越高越优先）：
      +1000  房间在「本号优先序」第 1 位
      + 800  第 2 位 … 依次递减
      + 500  被自己人占过 ⇒ **直接排除**（不是加分，是踢掉）
      + 200  该房间已经有本号的其他坑（集中占，省得散）
      -power/1e6  战力越低越好打
      -随机 0~50  轻微打散，避免两个号同时选同一个

    Returns:
        排序后的 list（已排除自己人占的）
    """
    prefs = prefer_pages(accounts_seq, n_rooms)
    pmap = {pg: (n_rooms - i) for i, pg in enumerate(prefs)}   # 1->最高
    taken = claims.all_taken(srv_group) if claims else set()
    mine = claims.mine_pages(my_account) if (claims and my_account) else set()
    out = []
    for h in (holes or []):
        if not isinstance(h, dict):
            continue
        pg, hl = h.get("page_id"), h.get("hole_id")
        k = ClaimTable.key(pg, hl)
        # ★ 踢掉自己人占的（含自己）
        if k in taken:
            continue
        score = 0.0
        score += pmap.get(int(pg or 0), 0) * 100      # 房间优先
        if int(pg or 0) in mine:
            score += 200                               # 本号已有坑的房间
        score -= (h.get("power") or 0) / 1e6           # 战力越低越好
        score -= random.random() * 50                  # 轻微打散
        out.append((score, h))
    out.sort(key=lambda x: -x[0])
    return [h for _s, h in out]


if __name__ == "__main__":
    print("=" * 68)
    print("★ gem_guard 自检")
    print("=" * 68)
    ct = ClaimTable(load=False)
    ct.claim(1, 2, "demo_user", "demo_user")
    ct.claim(2, 3, "demo_user", "demo_user")
    print(f"  认领 {ct.stat()['claimed']} 个坑")
    print(f"  page=1,hole=2 -> {ct.owner(1, 2)}")
    print(f"  page=9,hole=9 -> {ct.owner(9, 9)}")
    print(f"  mine_pages(demo_user) = {ct.mine_pages('demo_user')}")
    print()
    print("  ★ 房间错开（seed 0..5）:")
    for s in range(6):
        print(f"    seed={s} -> {prefer_pages(s)}")
    print()
    holes = [
        {"page_id": 1, "hole_id": 1, "name": "高級守衛", "power": 1540748},
        {"page_id": 2, "hole_id": 1, "name": "高級守衛", "power": 1540748},
        {"page_id": 3, "hole_id": 1, "name": "高級守衛", "power": 1540748},
        {"page_id": 2, "hole_id": 3, "name": "中級守衛", "power": 471980},
        {"page_id": 1, "hole_id": 2, "name": "中級守衛", "power": 471980},
    ]
    kept, skipped = filter_own(holes, ct)
    print(f"  过滤后 {len(kept)} 个（跳过 {len(skipped)} 个自己人的）")
    for h, ow in skipped:
        print(f"    跳过 page={h['page_id']} hole={h['hole_id']} "
              f"<- {(ow or {}).get('name')}")
    print()
    print("  排序（seed=1）:")
    for h in rank_holes(kept, accounts_seq=1, my_account="x", claims=ct):
        print(f"    page={h['page_id']} hole={h['hole_id']} "
              f"{h['name']} power={h['power']:,}")
    # ★ 清理自检写的（自检用 load=False，不落盘）
    print()
    print("  （自检用 load=False，未写 gem_claims.json）")
