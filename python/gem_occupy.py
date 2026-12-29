"""Saved-main-only automatic occupation, sharing the bounded 寶石秘境 engine."""

from copy import deepcopy
from pathlib import Path
import re

from task_registry import Task, TaskResult

TIER_SENIOR, TIER_MIDDLE, TIER_NORMAL = "高級守衛", "中級守衛", "普通守衛"
CMD_MY, CMD_ROOMS, CMD_DETAIL, CMD_FIGHT = 30704, 30700, 30706, 30703
CMD_FREE, CMD_END, CMD_BUY, CMD_LOG = 30707, 30702, 30701, 30705


def account_entry(row):
    from saved_role_account import _known_channel, select_primary_role
    if not isinstance(row, dict):
        raise ValueError("自动上宝石账号记录无效")
    binding = row.get("primary_role")
    if not isinstance(binding, dict):
        raise ValueError("自动上宝石必须绑定大号，未使用旧名单或默认区服")
    select_primary_role([dict(binding, lev=0)], binding)
    channel = _known_channel(row.get("channel"))
    if channel is None or any(not isinstance(row.get(key), str) or not row[key].strip()
                              for key in ("account", "password")):
        raise ValueError("保存的大号渠道或凭据不完整")
    return dict(deepcopy(row), channel=channel, srv=binding["srv_id"])


def bound_accounts():
    import account_dialog as AD
    if not Path(AD.SAVED).is_file():
        return []
    result, identities, roles = [], set(), set()
    for row in AD.load_accounts():
        if not isinstance(row, dict):
            raise ValueError("自动上宝石名单格式无效")
        if row.get("enabled", True) is not True:
            continue
        entry = account_entry(row)
        identity = (entry["channel"], entry["account"])
        role = (entry["primary_role"]["rid"], entry["srv"])
        if identity in identities or role in roles:
            raise ValueError("自动上宝石存在重复账号或角色，未启动")
        identities.add(identity)
        roles.add(role)
        result.append(entry)
    return result


def server_group(server):
    match = re.fullmatch(r"ns_([1-9][0-9]*)", server)
    if match is None:
        return server
    # Only this shared range is confirmed by the user's observations and receipts.
    return "ns_471-480" if 471 <= int(match[1]) <= 480 else server


def _tier_of(hole):
    number = hole["hole_id"]
    if type(number) is not int or not 1 <= number <= 16:
        raise ValueError("坑位等级身份无效")
    return TIER_SENIOR if number == 1 else TIER_MIDDLE if number <= 4 else TIER_NORMAL


def pick_target(holes, vip, vip_gate=5, prefer=None):
    if type(vip) is not int or not 0 <= vip <= 65535 or type(vip_gate) is not int or not 1 <= vip_gate <= 15:
        raise ValueError("VIP或分界线未确认")
    wanted = prefer or (TIER_SENIOR if vip >= vip_gate else TIER_MIDDLE)
    if wanted not in (TIER_SENIOR, TIER_MIDDLE, TIER_NORMAL):
        raise ValueError("自动上宝石等级选择无效")
    free = [row for row in holes if row.get("rid") == 0 and row.get("left_time") == 0]
    for tier in dict.fromkeys((wanted, TIER_NORMAL)):
        candidates = [row for row in free if _tier_of(row) == tier]
        if candidates:
            return candidates[0], tier, "已确认空闲守卫坑"
    return None, wanted, "没有可确认空坑，未改为掠夺其他玩家"


def run_one(r, bot, vip, log=None, vip_gate=5, prefer=None, dry=False,
            claims=None, my_account=None, seq=0, srv_group="", *,
            buy=False, max_buy=0, stop=None):
    import gem_guard as GG
    import gemrealm_run as G
    log, stop = log or (lambda _: None), stop or (lambda: False)
    out = {"ok": False, "tier": "", "page": None, "hole": None, "vip": vip, "msg": ""}
    chosen = []

    def rank(rows):
        group = server_group(srv_group)
        return GG.rank_holes(rows, accounts_seq=seq, my_account=my_account,
                             claims=claims, srv_group=group)

    def inspect(rows):
        wanted = prefer or (TIER_SENIOR if vip >= vip_gate else TIER_MIDDLE)
        # Room data lacks rid: order provisional targets only; details must confirm rid0.
        ranked = rank([row for row in rows if row["left_time"] == 0])
        return sorted([row for row in ranked if _tier_of(row) in (wanted, TIER_NORMAL)],
                      key=lambda row: _tier_of(row) != wanted)

    def select(rows):
        ranked = rank(rows)
        target, tier, why = pick_target(ranked, vip, vip_gate, prefer)
        out["tier"], out["msg"] = tier, why
        if target is None:
            return []
        chosen.append(target)
        return [target]

    # Validate selection settings even when the character already holds a mine.
    pick_target([], vip, vip_gate, prefer)
    result = G.run_task(
        r, {"dry_run": dry, "do_occupy": True, "do_rob": False, "buy_rob": buy,
            "max_buy": max_buy, "max_act": 1, "max_robs": 0,
            "list_players": False, "scan_max": 80},
        log, stop, select_candidates=select, inspect_candidates=inspect, keep_occupied=True)
    summary = result.replies[0]
    own = summary.get("state", {})
    page, hole = own.get("occupy_page_id", 0), own.get("occupy_hole_id", 0)
    held = type(page) is int and type(hole) is int and page > 0 and hole > 0
    out.update(ok=result.ok, msg=result.detail, page=page or None, hole=hole or None,
               held=held and result.ok, planned=bool(chosen) and dry,
               result=result, done=result.done, dry=dry)
    if chosen and dry:
        out["page"], out["hole"] = chosen[0]["page_id"], chosen[0]["hole_id"]
    if held:
        out["tier"] = _tier_of({"hole_id": hole})
    if result.ok and held and not dry and claims is not None and my_account:
        claims.claim(page, hole, my_account, (getattr(bot, "role", {}) or {}).get("name", ""),
                     srv_group=server_group(srv_group))
    return out


def login(acc, pwd, ch, srv, tries=1, *, role_binding=None, stop=None, log=None):
    from offline_login3 import OfflineLogin
    from saved_role_account import select_primary_role
    entry = account_entry({"account": acc, "password": pwd, "channel": ch, "primary_role": role_binding})
    if srv != entry["srv"]:
        raise ValueError("区服与绑定大号不同，未登录")
    stopped, ol = stop or (lambda: False), None
    try:
        if stopped():
            raise RuntimeError("已停止，未登录")
        ol = OfflineLogin(acc, pwd, log=log or (lambda _: None), channel=entry["channel"])
        roles = ol.fetch_roles(entry["srv"])
        if stopped():
            raise RuntimeError("已停止，未连接角色")
        return ol, select_primary_role(roles, entry["primary_role"])
    except Exception:
        pending = getattr(ol, "_pending_cli", None)
        if pending is not None:
            pending.close()
        raise


def run_account(acc, pwd, ch, srv, log=None, vip_gate=5, prefer=None, dry=False,
                claims=None, seq=0, *, role_binding=None, borrowed_bot=None,
                buy=False, max_buy=0, stop=None):
    from saved_role_account import shared_login_session
    from session_log import redact
    stopped, sink = stop or (lambda: False), log or (lambda _: None)
    def clean(text):
        text = redact(str(text), secrets=(acc, pwd))
        sink(re.sub(r"(user_id=|uuid=|userSn=|openId[=:]\s*)\S+", r"\1[redacted]", text))
    out = {"name": role_binding.get("name", "") if isinstance(role_binding, dict) else "",
           "vip": None, "ok": False,
           "tier": "", "page": None, "hole": None, "msg": "", "err": "", "done": 0}
    bot, ol, owns = None, None, False
    try:
        entry = account_entry({"account": acc, "password": pwd, "channel": ch, "primary_role": role_binding})
        if srv != entry["srv"] or type(dry) is not bool or type(buy) is not bool:
            raise ValueError("区服或执行开关无效")
        if stopped():
            raise RuntimeError("已停止，未执行")
        if borrowed_bot is not None:
            bot = shared_login_session([borrowed_bot], acc, entry["channel"], role_binding)
            if bot is None:
                raise ValueError("借用连接与绑定大号不同，未重复登录")
        else:
            ol, pick = login(acc, pwd, entry["channel"], srv, role_binding=role_binding,
                             stop=stopped, log=clean)
            owns = True
            bot = ol.connect(pick)
            if bot is None:
                raise RuntimeError("进服未返回有效连接")
            if stopped():
                raise RuntimeError("已停止，未执行玩法")
            if shared_login_session([bot], acc, entry["channel"], role_binding) is not bot:
                raise ValueError("进服连接与保存大号身份不同，未执行")
        import game_data as GD
        import license_guard as LG
        import task_feature as TF
        import task_runner as TR
        allowed, action, _ = LG.check(bot, log=clean)
        if not allowed or action != "pass":
            raise RuntimeError("正常授权未通过，未执行自动上宝石")

        def execute(current_bot, ctx):
            if stopped():
                return TaskResult(False, 0, "已停止", skipped=True)
            reader = TF.make_r(current_bot, clean)
            info = GD.role_info(reader)
            if (not isinstance(info, dict) or info.get("_dec_err") or info.get("_trailing")
                    or type(info.get("rid")) is not int
                    or any(info.get(key) != role_binding[key] for key in ("rid", "srv_id", "name"))
                    or type(info.get("vip_lev")) is not int or not 0 <= info["vip_lev"] <= 65535):
                return TaskResult(False, 0, "角色VIP或身份未确认，未猜测坑位等级")
            out["vip"] = info["vip_lev"]
            result = run_one(reader, current_bot, info["vip_lev"], clean, vip_gate, prefer, dry,
                             claims, acc, seq, srv, buy=buy, max_buy=max_buy, stop=stopped)
            out.update(result)
            return result["result"]

        task = Task("gem_auto_occupy", "自動上寶石", "活动", execute, default=False)
        runner = TR.Runner(bot, log=clean, params={})
        runner.ctx["stop"] = stopped
        result = runner.run_task(task)
        if not isinstance(result, TaskResult):
            raise RuntimeError("自动上宝石未返回有效结果")
        out.update(ok=result.ok, done=result.done, msg=result.detail, result=result,
                   borrowed=not owns)
    except Exception as error:
        out["ok"] = False
        out["err"] = redact(str(error) if isinstance(error, (ValueError, RuntimeError))
                            else type(error).__name__, secrets=(acc, pwd))
    finally:
        if owns and bot is not None:
            try:
                bot.close()
            except Exception:
                out.update(ok=False, err="自有连接关闭未确认")
        pending = getattr(ol, "_pending_cli", None)
        if owns and bot is None and pending is not None:
            pending.close()
    return out


def main():
    import argparse
    import gem_guard as GG
    import license_guard as LG
    import license_remote as LR
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("role", nargs="?")
    parser.add_argument("--check", "--dry", dest="dry", action="store_true")
    parser.add_argument("--vip-gate", type=int, default=5)
    parser.add_argument("--tier", choices=(TIER_SENIOR, TIER_MIDDLE, TIER_NORMAL))
    args = parser.parse_args()
    if LR.urls():
        LR.fetch(log=lambda _: None)
    if not LG.install(log=lambda _: None):
        raise RuntimeError("正常授权入口未安装")
    rows = [row for row in bound_accounts() if not args.role or row["primary_role"]["name"] == args.role]
    claims = GG.ClaimTable()
    for index, row in enumerate(rows):
        result = run_account(
            row["account"], row["password"], row["channel"], row["srv"],
            vip_gate=args.vip_gate, prefer=args.tier, dry=args.dry, claims=claims, seq=index,
            role_binding=row["primary_role"])
        print(f"{row['primary_role']['name']}：{result['msg'] or result['err']}")


if __name__ == "__main__":
    main()
