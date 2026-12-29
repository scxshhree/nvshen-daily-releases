"""Durable GUI caretaker planning; no credentials and no gameplay at import."""

from copy import deepcopy
from datetime import datetime, timedelta, timezone
import hashlib
import json
import math
import os
from pathlib import Path
import tempfile

from paths import APP_DIR

STATE_PATH = Path(APP_DIR) / "unattended.json"
TZ = timezone(timedelta(hours=8))
POLL_SECONDS = 15 * 60
CYCLE_DIAMONDS = 120
DAY_DIAMONDS = 600


def account_key(account):
    role = account.get("primary_role")
    if (not isinstance(role, dict) or type(role.get("rid")) is not int or role["rid"] <= 0
            or not isinstance(role.get("srv_id"), str) or not role["srv_id"]
            or not isinstance(role.get("name"), str) or not role["name"]
            or not isinstance(account.get("account"), str) or not account["account"]
            or account.get("channel") not in ("gjx", "h365")):
        label = account.get("note") or account.get("account") or "未命名账号"
        raise ValueError("账号「%s」未绑定有效的托管角色或渠道；请登录后选中角色，"
                         "点击「绑定为托管主号」；暂不托管的账号可在账号管理中取消启用" % label)
    identity = [account["account"], account["channel"], role["rid"], role["srv_id"]]
    return hashlib.sha256(json.dumps(identity).encode()).hexdigest()


def atomic_json(path, value):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=str(path.parent),
                                         delete=False) as stream:
            temporary = Path(stream.name)
            json.dump(value, stream, ensure_ascii=False, indent=2, allow_nan=False)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(str(temporary), str(path))
    finally:
        if temporary is not None and temporary.exists():
            temporary.unlink()


class CareState:
    def __init__(self, path=None):
        self.path = Path(path or STATE_PATH)
        self.handle = None
        self.value = {"schema": 1, "enabled": False, "roles": {}}
        if self.path.exists():
            self.value = json.loads(self.path.read_text(encoding="utf-8"))
        self.validate()

    def validate(self):
        value = self.value
        if (not isinstance(value, dict) or value.get("schema") != 1
                or type(value.get("enabled")) is not bool or not isinstance(value.get("roles"), dict)):
            raise ValueError("全天托管记录无效，未重置记录")
        for key, row in value["roles"].items():
            if (not isinstance(key, str) or len(key) != 64 or not isinstance(row, dict)
                    or any(row.get(field, "") not in ("", "reserved", "done", "blocked")
                           for field in ("daily_state", "maintenance_state", "gem_state",
                                         "interstellar_state", "labyrinth_state", "goldtouch_state"))
                    or type(row.get("spent", 0)) is not int or not 0 <= row.get("spent", 0) <= 100000
                    or type(row.get("next_at", 0)) not in (int, float)
                    or not math.isfinite(row.get("next_at", 0)) or row.get("next_at", 0) < 0
                    or type(row.get("gem_next_at", 0)) not in (int, float)
                    or not math.isfinite(row.get("gem_next_at", 0)) or row.get("gem_next_at", 0) < 0
                    or any(not isinstance(row.get(field, ""), str)
                           for field in ("daily_day", "spend_day"))):
                raise ValueError("全天托管账号记录无效，未自动重跑")
            from daily_runtime import SIMPLE_DAILY_FLOW
            for field in ("daily_next_at", "interstellar_next_at", "labyrinth_next_at", "goldtouch_next_at"):
                item = row.get(field, 0)
                if type(item) not in (int, float) or not math.isfinite(item) or item < 0:
                    raise ValueError("托管下次执行时间无效")
            retries, blocked = row.get("daily_retry", []), row.get("daily_blocked", {})
            protected_keys = row.get("daily_maintenance_keys", [])
            if (not isinstance(retries, list)
                    or any(not isinstance(item, str) or item not in SIMPLE_DAILY_FLOW for item in retries)
                    or len(retries) != len(set(retries))
                    or not isinstance(blocked, dict) or any(
                        item not in SIMPLE_DAILY_FLOW or not isinstance(reason, str)
                        for item, reason in blocked.items())
                    or type(row.get("daily_attempts", 0)) is not int
                    or not 0 <= row.get("daily_attempts", 0) <= 11
                    or type(row.get("daily_owns_maintenance", False)) is not bool
                    or not isinstance(protected_keys, list)
                    or any(key not in ("dispatch", "hangji") for key in protected_keys)):
                raise ValueError("日常分项补做记录无效，未自动重跑")

    def acquire(self):
        if self.handle is not None:
            return
        import msvcrt
        self.path.parent.mkdir(parents=True, exist_ok=True)
        handle = self.path.with_suffix(".lock").open("a+b")
        try:
            handle.seek(0, 2)
            if handle.tell() == 0:
                handle.write(b"0")
                handle.flush()
            handle.seek(0)
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
            # Reload after acquiring ownership, never overwrite another window's ledger.
            if self.path.exists():
                self.value = json.loads(self.path.read_text(encoding="utf-8"))
                self.validate()
            self.handle = handle
        except Exception:
            handle.close()
            raise RuntimeError("全天托管记录正被占用或无法读取，未启动")

    def close(self):
        if self.handle is not None:
            self.handle.close()
            self.handle = None

    def commit(self, value):
        if self.handle is None:
            raise RuntimeError("未取得全天托管记录所有权")
        old = self.value
        self.value = value
        try:
            self.validate()
            atomic_json(self.path, value)
        except Exception:
            self.value = old
            raise

    def enable(self, enabled):
        if type(enabled) is not bool:
            raise ValueError("全天托管开关无效")
        self.acquire()
        self.commit(dict(self.value, enabled=enabled))

    def plan(self, accounts, now=None, settings=None):
        if not self.value["enabled"]:
            return None
        from care_settings import defaults, validate
        if settings is None:
            settings = defaults()
            settings["gem"]["enabled"] = False
            settings["exploration"]["enabled"] = False
            settings["dispatch"]["idle_enabled"] = True
        settings = validate(settings)
        now = now or datetime.now(TZ)
        if settings["roles"]:
            from care_settings import for_account
            selected_keys = [account_key(account) for account in accounts if account.get("enabled") is True]
            usernames = [account["account"] for account in accounts if account.get("enabled") is True]
            if len(selected_keys) != len(set(selected_keys)) or len(usernames) != len(set(usernames)):
                raise ValueError("单号托管账号重复")
            plans = [self.plan([account], now, for_account(settings, account))
                     for account in accounts if account.get("enabled") is True]
            plans = [item for item in plans if item is not None]
            if not plans:
                return None
            def priority(plan):
                field = "next_at" if plan["kind"] == "maintenance" else plan["kind"] + "_next_at"
                row = self.value["roles"].get(account_key(plan["accounts"][0]), {})
                special = plan["kind"] == "gem" and plan["settings"]["gem"]["assassinate"]
                return (not special, plan["kind"] != "daily", row.get(field, 0),
                        0 if plan["kind"] == "gem" and plan["settings"]["gem"]["players_first"]
                        else 1)
            chosen = min(plans, key=priority)
            for item in plans:
                if (item is not chosen and item["kind"] == chosen["kind"]
                        and item["settings"] == chosen["settings"]
                        and item["gold_budget"] == chosen["gold_budget"]):
                    chosen["accounts"].extend(item["accounts"])
                    chosen["daily_excluded"].update(item["daily_excluded"])
                    chosen["daily_retry"].update(item["daily_retry"])
            return chosen
        day = now.strftime("%Y-%m-%d")
        enabled = [deepcopy(row) for row in accounts if row.get("enabled") is True]
        keys = [account_key(row) for row in enabled]
        if len(keys) != len(set(keys)) or len({row["account"] for row in enabled}) != len(enabled):
            raise ValueError("全天托管账号重复，未执行")
        daily, maintenance, gem, goldtouch = [], [], [], []
        exploration = {"interstellar": [], "labyrinth": []}
        exclusions, retries = {}, {}
        hour, minute = map(int, settings["daily"]["time"].split(":"))
        for account, key in zip(enabled, keys):
            row = self.value["roles"].get(key, {})
            if (settings["gem"]["enabled"] and row.get("gem_state") not in ("reserved", "blocked")
                    and row.get("gem_next_at", 0) <= now.timestamp()):
                gem.append(account)
            if (settings["goldtouch"]["enabled"]
                    and row.get("goldtouch_state") not in ("reserved", "blocked")
                    and row.get("goldtouch_next_at", 0) <= now.timestamp()):
                goldtouch.append(account)
            on_time = (now.hour, now.minute) == (hour, minute)
            past_time = (now.hour, now.minute) >= (hour, minute)
            fresh = row.get("daily_day") != day
            retry = (not fresh and bool(row.get("daily_retry"))
                     and row.get("daily_attempts", 0) <= settings["daily"]["max_retries"])
            if (settings["daily"]["enabled"] and row.get("daily_state") not in ("reserved", "blocked")
                    and row.get("daily_next_at", 0) <= now.timestamp()
                    and (fresh or retry)
                    and (on_time or settings["daily"]["catch_up"] and past_time)):
                daily.append(account)
                excluded = list(row.get("daily_blocked", {}))
                if not settings["dispatch"]["enabled"]:
                    excluded.append("dispatch")
                if not settings["dispatch"]["idle_enabled"]:
                    excluded.append("hangji")
                excluded.append("goldtouch")
                if row.get("maintenance_state") in ("reserved", "blocked"):
                    excluded = list(set(excluded) | {"dispatch", "hangji"})
                exclusions[account["account"]] = list(set(excluded))
                retries[account["account"]] = None if fresh else list(row["daily_retry"])
            if ((settings["dispatch"]["enabled"] or settings["dispatch"]["idle_enabled"])
                    and row.get("maintenance_state") not in ("reserved", "blocked")
                    and row.get("next_at", 0) <= now.timestamp()):
                maintenance.append(account)
            exp = settings["exploration"]
            exp_hour, exp_minute = map(int, exp["time"].split(":"))
            for mode in exploration:
                if (exp["enabled"] and exp[mode]
                        and (now.hour, now.minute) >= (exp_hour, exp_minute)
                        and row.get(mode + "_state") not in ("reserved", "blocked")
                        and row.get(mode + "_day") != day
                        and row.get(mode + "_next_at", 0) <= now.timestamp()):
                    exploration[mode].append(account)
        selected = daily or maintenance or gem or goldtouch or exploration["interstellar"] or exploration["labyrinth"]
        if not selected:
            return None
        kind = ("gem" if gem and settings["gem"]["assassinate"] else
                "daily" if daily else "maintenance" if maintenance else "gem" if gem
                else "goldtouch" if goldtouch else "interstellar" if exploration["interstellar"] else "labyrinth")
        if kind == "gem" and settings["gem"]["assassinate"]:
            selected = gem
        elif not daily:
            choices = [("maintenance", maintenance, "next_at"), ("gem", gem, "gem_next_at"),
                       ("goldtouch", goldtouch, "goldtouch_next_at"),
                       ("interstellar", exploration["interstellar"], "interstellar_next_at"),
                       ("labyrinth", exploration["labyrinth"], "labyrinth_next_at")]
            kind, selected, _ = min((item for item in choices if item[1]),
                key=lambda item: min(self.value["roles"].get(account_key(account), {}).get(item[2], 0)
                                     for account in item[1]))
        budgets = [None if settings["dispatch"]["unlimited"] else min(settings["dispatch"]["cycle_gold"], max(0, settings["dispatch"]["day_gold"] - (
            self.value["roles"].get(account_key(account), {}).get("spent", 0)
            if self.value["roles"].get(account_key(account), {}).get("spend_day") == day else 0)))
                   for account in selected]
        budget = budgets[0] if budgets[0] is None else min(budgets)
        if kind == "maintenance":
            # Separate exhausted accounts rather than suppressing every other role's budget.
            budget = budgets[0]
            selected = [account for account, amount in zip(selected, budgets) if amount == budget]
        return {"kind": kind, "accounts": selected, "day": day, "at": now.timestamp(),
                "gold_budget": budget, "settings": settings,
                "daily_excluded": exclusions, "daily_retry": retries}

    def begin(self, plan):
        before, value = deepcopy(self.value), deepcopy(self.value)
        for account in plan["accounts"]:
            row = value["roles"].setdefault(account_key(account), {})
            if plan["kind"] in ("interstellar", "labyrinth", "goldtouch"):
                field = plan["kind"] + "_state"
                if row.get(field) in ("reserved", "blocked"):
                    raise RuntimeError("托管模块存在待核实操作，未重复执行")
                row[field] = "reserved"
                continue
            if plan["kind"] == "gem":
                if row.get("gem_state") in ("reserved", "blocked"):
                    raise RuntimeError("宝石托管存在待核实操作，未重复派发")
                row["gem_state"] = "reserved"
                continue
            if plan["kind"] == "daily":
                if row.get("daily_state") in ("reserved", "blocked"):
                    raise RuntimeError("日常存在待核实的执行，未重复启动")
                row.update(daily_state="reserved", daily_day=plan["day"])
                excluded = plan.get("daily_excluded", {}).get(account["account"], [])
                retry = plan.get("daily_retry", {}).get(account["account"])
                protected_keys = [key for key in ("dispatch", "hangji")
                                  if key not in excluded and (retry is None or key in retry)]
                owns = bool(protected_keys)
                row["daily_owns_maintenance"] = owns
                row["daily_maintenance_keys"] = protected_keys
                if owns:
                    if row.get("maintenance_state") in ("reserved", "blocked"):
                        raise RuntimeError("日常派遣范围含待核实操作，未执行")
                    row["maintenance_state"] = "reserved"
                continue
            if row.get("maintenance_state") in ("reserved", "blocked"):
                raise RuntimeError("派遣存在待核实操作，未重复派发")
            row["maintenance_state"] = "reserved"
        self.commit(value)
        return before

    def finish(self, plan, results, now=None):
        now = now or datetime.now(TZ)
        value = deepcopy(self.value)
        interval = plan.get("settings", {}).get("dispatch", {}).get("interval_min", 15) * 60
        gem_interval = plan.get("settings", {}).get("gem", {}).get("interval_min", 5) * 60
        def tomorrow(section):
            hour, minute = map(int, plan["settings"][section]["time"].split(":"))
            return (now + timedelta(days=1)).replace(hour=hour, minute=minute,
                                                       second=0, microsecond=0).timestamp()
        for account in plan["accounts"]:
            row = value["roles"][account_key(account)]
            result = results.get(account["account"], {})
            kind = plan["kind"]
            row[kind + "_last_at"] = now.timestamp()
            row[kind + "_reason"] = str(result.get("detail") or result.get("state") or "未返回结果")[:2000]
            row[kind + "_observed_at"] = now.timestamp()
            no_gameplay = (result.get("taskResults") == {} and result.get("daily") is None
                           and result.get("state", "").startswith(("❌ 登录失败", "❌ 进服失败")))
            if no_gameplay:
                if kind in ("interstellar", "labyrinth", "goldtouch"):
                    row.update({kind + "_state": "done",
                                kind + "_next_at": now.timestamp()
                                + plan["settings"]["goldtouch" if kind == "goldtouch" else "exploration"]["interval_min"] * 60})
                    continue
                if plan["kind"] == "gem":
                    row.update(gem_state="done", gem_next_at=now.timestamp() + gem_interval)
                    continue
                if plan["kind"] == "daily":
                    row.update(daily_state="", daily_day="", daily_next_at=now.timestamp() + interval)
                    if row.pop("daily_owns_maintenance", False):
                        row.update(maintenance_state="done", next_at=now.timestamp() + interval)
                else:
                    row.update(maintenance_state="done", next_at=now.timestamp() + interval)
                continue
            if kind == "goldtouch":
                task = result.get("taskResults", {}).get(kind, {})
                safe = task.get("ok") is True
                row.update(goldtouch_state="done" if safe else "blocked",
                           goldtouch_next_at=now.timestamp() + plan["settings"]["goldtouch"]["interval_min"] * 60)
                if safe:
                    row["goldtouch_success_at"] = now.timestamp()
                continue
            if kind in ("interstellar", "labyrinth"):
                task = result.get("taskResults", {}).get(kind, {})
                safe = task.get("ok") is True and not task.get("skipped")
                retryable = task.get("retryable") is True
                row.update({kind + "_state": "done" if safe or retryable else "blocked",
                            kind + "_next_at": now.timestamp()
                            + plan["settings"]["exploration"]["interval_min"] * 60})
                if safe:
                    row[kind + "_day"] = plan["day"]
                    row[kind + "_success_at"] = now.timestamp()
                    row[kind + "_next_at"] = tomorrow("exploration")
                continue
            if plan["kind"] == "gem":
                operation = result.get("gemcare") or {}
                row["gem_snapshot"] = deepcopy(operation.get("state", {}))
                safe = operation.get("ok") is True or operation.get("retryable") is True
                row.update(gem_state="done" if safe else "blocked",
                           gem_next_at=now.timestamp() + gem_interval)
                if operation.get("ok") is True:
                    row["gem_success_at"] = now.timestamp()
                    snapshot = row["gem_snapshot"]
                    if (snapshot.get("occupy_page_id") and not plan["settings"]["gem"]["assassinate"]
                            and plan["settings"].get("monitor", {}).get("adaptive", False)):
                        remaining = snapshot.get("end_time", 0) - now.timestamp()
                        if remaining > 0:
                            row["gem_next_at"] = now.timestamp() + min(
                                plan["settings"]["monitor"]["max_interval_min"] * 60,
                                max(60, remaining))
                continue
            retryable = False
            if plan["kind"] == "daily":
                daily = result.get("daily") or {}
                tasks = daily.get("tasks", [])
                from daily_recovery import retry_keys
                pending = retry_keys(daily)
                control = daily.get("control") or {}
                if control.get("retryable") is True:
                    from daily_runtime import SIMPLE_DAILY_FLOW
                    pending = plan.get("daily_retry", {}).get(account["account"]) or list(SIMPLE_DAILY_FLOW)
                blocked = dict(row.get("daily_blocked", {}))
                if (any(item.get("phase") == "daily_finalization" and item.get("ok") is False
                        for item in tasks) or daily.get("errors")):
                    row["daily_finalization_blocked"] = True
                for item in tasks:
                    if item.get("key") and item.get("ok") is False and item.get("retryable") is not True:
                        blocked.setdefault(item["key"], str(item.get("detail", "结果未确认")))
                pending = [key for key in pending if key not in blocked
                           and key not in plan.get("daily_excluded", {}).get(account["account"], [])]
                attempts = row.get("daily_attempts", 0) if row.get("daily_attempt_day") == plan["day"] else 0
                row.update(daily_state="done", daily_retry=pending, daily_blocked=blocked,
                           daily_attempts=attempts + 1, daily_attempt_day=plan["day"],
                           daily_next_at=now.timestamp() + plan["settings"]["daily"]["retry_min"] * 60)
                if not pending or attempts + 1 > plan["settings"]["daily"]["max_retries"]:
                    row["daily_next_at"] = tomorrow("daily")
                if not tasks and control.get("retryable") is not True:
                    row["daily_state"] = "blocked"
                if daily.get("outcome") == "complete":
                    row["daily_success_at"] = now.timestamp()
                # A historical pass fence does not disable independently confirmed dispatch.
                protected = [item for item in tasks if item.get("key") in ("dispatch", "hangji")]
                expected = set(row.get("daily_maintenance_keys", ["dispatch", "hangji"]))
                safe = bool(control.get("retryable") is True
                            or {item["key"] for item in protected} == expected
                            and all(item.get("ok") is True or item.get("retryable") is True
                                    for item in protected))
                if not row.pop("daily_owns_maintenance", False):
                    continue
            else:
                operation = result.get("maintenance") or {}
                row["maintenance_evidence"] = deepcopy(operation)
                safe = operation.get("ok") is True
                retryable = operation.get("retryable") is True
                spent = operation.get("gold", 0)
                limit = plan["gold_budget"]
                if type(spent) is not int or spent < 0 or (limit is not None and spent > limit):
                    safe = False
                    retryable = False
                    spent = limit if limit is not None else 0
                previous = row.get("spent", 0) if row.get("spend_day") == plan["day"] else 0
                row.update(spend_day=plan["day"], spent=previous + spent)
            row.update(maintenance_state="done" if safe or retryable else "blocked",
                       next_at=0 if plan["kind"] == "daily" and safe else now.timestamp() + interval)
            if safe and kind != "daily":
                row[kind + "_success_at"] = now.timestamp()
            if plan["kind"] == "maintenance":
                row["energy"] = operation.get("energy")
                row["maintenance_snapshot"] = {key: deepcopy(operation.get(key)) for key in (
                    "energy", "capacity", "pending_energy", "next_order_at")}
                if safe:
                    from care_observation import maintenance_delay
                    if (plan["settings"].get("monitor", {}).get("adaptive", False)
                            and type(operation.get("server_now")) is int):
                        row["next_at"] = now.timestamp() + maintenance_delay(
                            operation, plan["settings"]["monitor"]["max_interval_min"] * 60)
        self.commit(value)


def run_maintenance(r, log=None, stop=None, gold_budget=CYCLE_DIAMONDS, diamond_refresh=True,
                    options=None):
    """Drain before claiming the idle pool, then drain again within one budget."""
    from daily_fixes import claim_idle, _idle_snapshot
    from dispatch_runtime import run_dispatch
    from guildbox_runtime import _integer
    from query_runtime import QueryReader, validate_fields
    log = log or (lambda _: None)
    out = {"ok": False, "sent": 0, "gold": 0, "claimed": 0, "refreshed": 0,
           "phases": [], "retryable": False}
    reader = QueryReader(r, stop)
    role = deepcopy(getattr(reader.bot, "role", None))
    try:
        from care_settings import defaults, validate
        settings = defaults()
        if options is not None:
            settings["dispatch"] = deepcopy(options)
        else:
            settings["dispatch"]["idle_enabled"] = True
        options = validate(settings)["dispatch"]
        if gold_budget is not None:
            _integer(gold_budget, 0, 100000)
        if type(diamond_refresh) is not bool:
            raise ValueError("派遣钻刷开关无效")
        day = (reader.cli.now() + 28800) // 86400

        def check():
            reader.check()
            if (getattr(reader.bot, "role", None) != role
                    or getattr(reader.cli, "_transport_err", None)
                    or (reader.cli.now() + 28800) // 86400 != day):
                raise RuntimeError("派遣托管连接、角色或日期已变化")
            return False

        def drain():
            check()
            result = run_dispatch(
                reader, log=log, max_orders=max(0, options["max_orders"] - out["sent"]),
                max_rounds=max(0, options["max_refresh"] - out["refreshed"]), quality_min=2,
                only_diamond=True, allow_refresh=True, claim_first=True,
                stop_on_coin=not diamond_refresh, stop=check,
                gold_budget=None if options["unlimited"] or gold_budget is None
                else max(0, gold_budget - out["gold"]),
                unlimited=options["unlimited"])
            out["phases"].append(result)
            for key in ("sent", "gold", "claimed", "refreshed"):
                out[key] += result.get(key, 0)
            if not result["ok"]:
                out["retryable"] = result.get("unknown_write") is False
                raise RuntimeError(result["msg"])

        if options["enabled"]:
            drain()
        check()
        assets = reader.assets(refresh=True)
        energy, capacity = _integer(assets.get("energy")), _integer(assets.get("energy_max"), 1)
        if options["idle_enabled"]:
            pool = reader.send(13017, {}, secs=6)
            validate_fields(reader.cli.codec.recv["13017"], pool)
            _, rewards = _idle_snapshot(pool)
            if energy + rewards.get(7, 0) + options["idle_headroom"] <= capacity:
                idle = claim_idle(reader, log=log, stop=check, headroom=options["idle_headroom"])
                out["phases"].append({"idle": idle})
                if not idle["ok"]:
                    out["retryable"] = idle.get("unknownWrite") is False
                    raise RuntimeError(idle["msg"])
                if options["enabled"]:
                    drain()
            else:
                out["idleDeferred"] = True
                log("  派遣情报空位不足，暂不领取挂机池，等待伙伴空闲后继续")
        check()
        out["energy"] = _integer(reader.assets(refresh=True).get("energy"))
        orders = reader.send(23800, {}, secs=6)
        from guildbox_runtime import order_snapshot
        current_orders = order_snapshot(orders)
        finishes = [row["end_time"] for row in current_orders.values()
                    if row["status"] == 2 and row["end_time"] > reader.cli.now()]
        latest_pool = reader.send(13017, {}, secs=6)
        validate_fields(reader.cli.codec.recv["13017"], latest_pool)
        _, latest_rewards = _idle_snapshot(latest_pool)
        out.update(capacity=capacity, pending_energy=latest_rewards.get(7, 0),
                   next_order_at=min(finishes) if finishes else 0,
                   server_now=reader.cli.now())
        out.update(ok=True, msg=f"派遣托管确认{out['sent']}单，钻刷{out['gold']}钻，剩余情报{out['energy']}")
    except Exception as error:
        out["msg"] = str(error) if isinstance(error, (ValueError, RuntimeError)) else type(error).__name__
    return out
