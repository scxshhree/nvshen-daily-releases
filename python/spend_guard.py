"""★★ 消费保护层 —— 防止用户误勾任务导致钻石被花光。

## 为什么需要（真实用户视角发现的问题）

实测发现：`date`（酒吧约会）默认 `dry_run=False` + `times=5` + 两个 200 钻档，
用户**勾一下就会花掉 2000 钻**，而且**全程没有任何确认**。

这类「不可逆消费」任务还有：
    date       酒吧约会      200钻 × 5 = 1000钻/档
    blackshop  黑市自动购买    按配置买（已默认只读）
    usegift    使用自选礼包    消耗礼包（已默认只读）
    starup     升星计划       改伙伴状态（已默认只读）

## 设计

两道防线：
  ① **预算上限**（`spend_budget`）：任务开始前声明「最多花多少钻」，
     超了就**拒绝执行**并提示。默认 0 = 一分不花。
  ② **执行前确认**（GUI）：预估花费 > 0 时弹窗让用户确认。

## 用法

```python
from spend_guard import SpendGuard

g = SpendGuard(budget=0)          # 0 = 不许花钱
g.want(1000, "酒吧约会 200钻×5")   # 声明想花 1000
if not g.ok():
    return TaskResult(...)        # 超预算，拒绝
```
"""
import os
import sys

sys.stdout.reconfigure(encoding="utf-8") if sys.stdout else None

# ★ 每个任务的「单次花费」上限（钻石）。None = 不花钱
#
# ★★★ 重要纠正（用户指出，我搞错了）：
#   `date`（酒吧约会）**不在这个表里** —— 它是「花次数、**拿**钻石」！
#

#   > 「酒吧约会这个本来就是花费次数，拿钻石的啊？一直都不需要花钻石的」
#
#   原始实测记录（`date_task.py` 开头）：
#       11024 {progress:21} -> rewards=[{item_id:3, item_num:100}]  ★ 100 钻
#       11024 {progress:40} -> rewards=[{item_id:3, item_num:100}]  ★ 又 100 钻
#   `rewards` = **收入**。我把 `dia` 当成了花费 ⇒ 那个守卫是**反的**，
#   会把用户本来能拿的钻石挡掉。已删除。
SPEND_LIMITS = {
    "blackshop": 0,     # ★ 黑市：免费 5 次，第 6 次才花钻石 ⇒ 默认只刷免费的
    "usegift": 0,
    # ★★★ 注意：`starup`（升星计划）**不在这里** ——
    #   用户指出：「starup 升星计划 **是领奖的**，改变伙伴状态的只有升星，
    #              升星计划就**单纯领奖**」
    #   ⇒ 它是领奖任务，不改伙伴状态、不花钻石。
    "recruit": 0,       # 招募默认只用免费次数
    "lucky": 0,         # 转盘默认只用免费次数
    "helper": 0,        # 小助手默认关掉花钻的开关
    "dispatch": 0,      # 派遣：有刷新券就免费，没有就停
    "trial": 0,
}

# 各任务的「一次操作大概花多少钻」（用于预估）
UNIT_COST = {
    "blackshop": 0,     # 免费 5 次内不花
    "recruit": 280,     # 十连大概
    "lucky": 50,
}

# ★★ 各任务的「免费次数」（超过才花钱）
#
# ★ 用户指出：
#   「派遣里面有个**刷新券**，有那个道具就可以免费刷新，
#     如果是**黑市**刷新的话，刷完 **5 次免费**就要花钻石了」
FREE_TIMES = {
    "blackshop": 5,     # ★ 黑市：刷完 5 次免费才花钻石
    "dispatch": 2,      # 派遣：免费 2 次（有刷新券则不受限）
}

# ★ 派遣的「刷新券」道具 bid（`refresh_cost = {{10002,1}}`）
DISPATCH_REFRESH_ITEM = 10002


class SpendGuard:
    """消费守卫：声明想花多少，超预算就拒绝。"""

    def __init__(self, budget=0, key="", log=None):
        self.budget = int(budget or 0)
        self.key = key
        self.log = log or (lambda s: None)
        self.wanted = 0
        self.items = []

    def want(self, amount, what=""):
        """声明想花 amount 钻做 what。"""
        amount = int(amount or 0)
        if amount <= 0:
            return True
        self.wanted += amount
        self.items.append((amount, what))
        return self.ok()

    def ok(self):
        return self.wanted <= self.budget

    def reason(self):
        if self.ok():
            return ""
        return (f"预估花费 {self.wanted} 钻 > 预算 {self.budget} 钻"
                + ("（" + "、".join(w for _a, w in self.items[:3]) + "）"
                   if self.items else ""))

    def summary(self):
        if not self.items:
            return "不花钱"
        return (f"预估花 {self.wanted} 钻（预算 {self.budget}）: "
                + "、".join(f"{w} {a}钻" for a, w in self.items[:4]))


def budget_of(params, key, default=0):
    """从任务参数里读预算（用户可在「任务设置」里改）。"""
    ps = (params or {}).get(key) or {}
    v = ps.get("spend_budget")
    if v is None:
        # 没设过 ⇒ 用该任务的默认上限
        return SPEND_LIMITS.get(key, default)
    try:
        return int(v)
    except (TypeError, ValueError):
        return default


def estimate(params, key):
    """预估某任务这次会花多少钻（给 GUI 弹窗用）。

    ★★ 注意（用户纠正）：`date`（酒吧约会）**不在这里** ——
       它是「花次数、**拿**钻石」，收入不是花费。
       用 `income_of()` 单独算它能拿多少。
    """
    ps = (params or {}).get(key) or {}
    if ps.get("dry_run"):
        return 0
    if key == "date":
        return 0            # ★★ 不花钻石（原来是算成 200×times，错的）
    if key == "blackshop":
        # ★ 黑市：免费 5 次内不花；超了才花（保守起见估 0，除非用户明确要买）
        return 0
    if key == "recruit":
        # 只用免费次数 ⇒ 0
        return 0 if ps.get("free_only", True) else UNIT_COST["recruit"]
    if key == "lucky":
        return 0 if ps.get("free_only", True) else UNIT_COST["lucky"]
    if key == "helper":
        # 点金 dj_2/dj_3 花钻
        n = 0
        if ps.get("dj_2"):
            n += 20
        if ps.get("dj_3"):
            n += 50
        return n
    return 0


def income_of(params, key):
    """★ 预估某任务这次能**拿到**多少钻（与花费相反）。

    ★ 为什么加：`date`（酒吧约会）是**收入**任务 ——
       用户指出「酒吧约会这个本来就是花费次数，拿钻石的啊」。
       实测：`11024 {progress:21} -> rewards=[{3,100}]` ⇒ 一次 100 钻。
    """
    ps = (params or {}).get(key) or {}
    if key != "date":
        return 0
    if ps.get("dry_run"):
        return 0
    tiers = ps.get("tiers")
    if tiers:
        return sum(int(t.get("dia") or 0) * int(t.get("times") or 0)
                   for t in tiers)
    # 兼容单档
    dia = 200 if int(ps.get("plot", 103) or 103) in (103, 104) else 100
    return dia * int(ps.get("times", 5) or 5)


def audit(keys, params, log=None):
    """批量审计：返回 [(key, 预估花费, 说明)]。

    ★ `date` 会被**排除**（它是收入，不是花费）。
    """
    out = []
    for k in keys:
        if k == "date":         # ★ 不花钻石，不进消费告警
            continue
        c = estimate(params, k)
        if c > 0:
            out.append((k, c, f"预估 {c} 钻"))
    return out
