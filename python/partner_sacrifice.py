#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""partner_sacrifice"""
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

CMD_PARTNERS = 11000       # 所有伙伴
CMD_RESOLVE_PREVIEW = 11075  # 预览分解材料
CMD_RESOLVE_DO = 11076     # ★ 执行分解
CMD_BUY_SLOT = 11009       # 买槽位上限

# ★ 安全阀：只献 1~4 星（5★ 及以上不碰）
MAX_STAR = 4
# ★ 单次最多发多少个（服务端 list 上限实测约 50）
BATCH = 40


def _send(r, cmd, body=None, secs=10.0):
    try:
        return r.send(cmd, body or {}, secs=secs) or {}
    except Exception:
        return {}


def slot_state(r):
    """★ 查伙伴槽位状态。

    Returns:
        `{"num": 已用, "buy": 已买扩容, "total": len(partners), "list": [...]}`
    """
    d = _send(r, CMD_PARTNERS, secs=10)
    ps = d.get("partners") or []
    return {"num": int(d.get("num") or 0),
            "buy": int(d.get("buy_num") or 0),
            "total": len(ps),
            "list": ps}


def _star_of(p):
    """取伙伴星级（不同字段名兼容）。"""
    for k in ("star", "init_star", "star_lev", "lev_star"):
        v = p.get(k)
        if isinstance(v, int) and v > 0:
            return v
    return 0


def _is_protected(p):
    """★ 受保护的伙伴（不能献）。

    规则：
      · `is_lock=1`      —— 已锁定
      · `is_use=1`       —— 上阵中
      · `open_love=1`    —— 可约会（酒吧约会要用）
      · 星级 >= 5        —— 高星别碰
    """
    if p.get("is_lock"):
        return True, "锁定"
    if p.get("is_use"):
        return True, "上阵"
    if p.get("open_love"):
        return True, "可约会"
    s = _star_of(p)
    if s >= 5:
        return True, "5星+"
    return False, ""


def pick_sacrifice(partners, limit=BATCH):
    """★ 挑出可献祭的伙伴（低星优先）。

    Returns:
        `(picked, skipped)` —— picked 是 `[{"partner_id": id}]` 列表
    """
    cands = []
    skipped = []
    for p in (partners or []):
        pid = p.get("partner_id") or p.get("id")
        if not pid:
            continue
        bad, why = _is_protected(p)
        if bad:
            skipped.append((pid, _star_of(p), why))
            continue
        cands.append((_star_of(p), pid, p.get("bid")))
    # ★ 星级升序（1★ 先），同级按 partner_id 升序（老号先）
    cands.sort(key=lambda x: (x[0], x[1]))
    picked = [{"partner_id": c[1]} for c in cands[:max(1, limit)]]
    return picked, skipped


def sacrifice(r, log=None, rounds=2, limit=BATCH, dry=False, max_star=MAX_STAR):
    """★★★ 一键献祭（低星优先，自动跳过受保护的）。

    Args:
        rounds: 献几轮（用户说「献祭两次」）
        limit: 每轮最多献几个
        dry: 只预览不执行

    Returns:
        `{"ok":, "rounds":, "sacrificed":, "before":, "after":, "msg":}`
    """
    log = log or (lambda s: None)
    out = {"ok": False, "rounds": 0, "sacrificed": 0,
           "before": None, "after": None, "msg": ""}
    st0 = slot_state(r)
    out["before"] = st0.get("num")
    log(f"  11000 槽位：已用 {st0.get('num')} 买过 {st0.get('buy')} "
        f"伙伴 {st0.get('total')} 个")

    for i in range(max(1, int(rounds))):
        st = slot_state(r) if i else st0
        picked, skipped = pick_sacrifice(st.get("list"), limit)
        if not picked:
            log(f"  第{i+1}轮：没有可献祭的（受保护 {len(skipped)} 个）")
            break
        # 统计星级分布
        from collections import Counter
        cnt = Counter()
        for p in (st.get("list") or []):
            pid = p.get("partner_id") or p.get("id")
            if any(x["partner_id"] == pid for x in picked):
                cnt[_star_of(p)] += 1
        log(f"  第{i+1}轮：挑出 {len(picked)} 个，星级分布 {dict(cnt)}")
        if dry:
            log(f"    (dry) 将献祭：{picked[:10]}")
            continue
        # ① 预览
        pv = _send(r, CMD_RESOLVE_PREVIEW, {"list": picked}, secs=10)
        if pv:
            log(f"    11075 预览 -> code={pv.get('code')} "
                f"材料 {str(pv.get('list'))[:60]}")
        # ② 执行
        rr = _send(r, CMD_RESOLVE_DO, {"list": picked}, secs=12)
        code = (rr or {}).get("code")
        if code in (1, 256):
            out["sacrificed"] += len(picked)
            out["rounds"] += 1
            log(f"    11076 献祭 {len(picked)} 个 -> ★ 成功")
        else:
            log(f"    11076 献祭失败 code={code} "
                f"msg={str((rr or {}).get('msg'))[:40]}")
            break
        time.sleep(1.0)

    st1 = slot_state(r)
    out["after"] = st1.get("num")
    out["ok"] = out["sacrificed"] > 0
    out["msg"] = (f"献祭 {out['sacrificed']} 个"
                  f"（{out['before']} -> {out['after']}）")
    log("  ⇒ " + out["msg"])
    return out


def ensure_slot(r, log=None, need=20, rounds=2, dry=False):
    """★ 槽位不够就献祭（抽卡前调）。

    Args:
        need: 需要腾出多少个空位

    Returns:
        `{"ok":, "freed":, "msg":}`
    """
    log = log or (lambda s: None)
    st = slot_state(r)
    # ★★★ 2026-10-19 实测修正：判「满不满」要用 **`total`**，不是 `num`
    #
    #   实测：`11000` 返 `{num: 820, buy_num: 15, partners: [...800 个...]}`
    #   献祭 40 个后：`num` 仍是 820，`partners` 变 760
    #   ⇒ `num` 是「已买容量计数」，**`len(partners)` 才是真实伙伴数**
    used = st.get("num") or 0
    total = st.get("total") or 0
    log(f"  槽位检查：伙伴 {total} 个（num={used} buy={st.get('buy')}）"
        f"，需要腾 {need} 个")
    if total <= 0:
        log("  无伙伴数据，跳过")
        return {"ok": True, "freed": 0, "msg": "无数据"}
    # ★ 用 total 判：伙伴数 >= 一个阈值就献（默认 300）
    if total < 300:
        log(f"  槽位充足（{total} < 300），不用献祭")
        return {"ok": True, "freed": 0, "msg": "槽位够"}
    log(f"  ⚠️ 槽位紧张（{used}/{total}）⇒ 开始献祭")
    s = sacrifice(r, log=log, rounds=rounds, dry=dry)
    return {"ok": s.get("ok"), "freed": s.get("sacrificed"),
            "msg": s.get("msg")}


if __name__ == "__main__":
    import argparse
    ap = argparse.ArgumentParser(description="伙伴献祭")
    ap.add_argument("-a", "--account", default="")
    ap.add_argument("-p", "--password", default="")
    ap.add_argument("--srv", default="")
    ap.add_argument("--channel", default="gjx")
    ap.add_argument("--rounds", type=int, default=2)
    ap.add_argument("--dry", action="store_true")
    ap.add_argument("--state", action="store_true", help="只看槽位")
    a = ap.parse_args()
    if not a.account:
        print(__doc__)
        sys.exit(0)
    from offline_login3 import OfflineLogin
    import task_feature as TF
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
    r = TF.make_r(bot, print)
    if a.state:
        st = slot_state(r)
        print(f"  已用 {st['num']}  买过 {st['buy']}  伙伴 {st['total']} 个")
    else:
        sacrifice(r, log=print, rounds=a.rounds, dry=a.dry)
    try:
        bot.close()
    except Exception:
        pass
