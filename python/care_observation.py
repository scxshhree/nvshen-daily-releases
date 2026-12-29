"""Pure caretaker timing and status derived from timestamped observations."""

from datetime import datetime


def maintenance_delay(operation, maximum):
    delay = maximum
    now, finish = operation.get("server_now"), operation.get("next_order_at")
    if type(now) is int and type(finish) is int and finish > now:
        delay = min(delay, max(60, finish - now))
    energy, capacity = operation.get("energy"), operation.get("capacity")
    pending = operation.get("pending_energy", 0)
    if (type(energy) is int and type(capacity) is int and capacity > 0
            and type(pending) is int and energy + pending >= capacity * .9):
        delay = min(delay, 60)
    return max(60, delay)


def enabled(settings, kind):
    if kind in ("interstellar", "labyrinth"):
        return settings["exploration"]["enabled"] and settings["exploration"][kind]
    if kind == "maintenance":
        return settings["dispatch"]["enabled"] or settings["dispatch"]["idle_enabled"]
    return settings[{"maintenance": "dispatch"}.get(kind, kind)]["enabled"]


def status(row, kind, settings, account_enabled=True, caretaker_enabled=True, active=False, now=None):
    now = now or datetime.now().astimezone()
    state = row.get(kind + "_state", "")
    if active:
        return "执行中"
    if state in ("blocked", "reserved"):
        return "暂停待核实" if state == "blocked" else "中断待核实"
    if not account_enabled or not caretaker_enabled or not enabled(settings, kind):
        return "已关闭"
    if kind == "daily":
        if row.get("daily_blocked") or row.get("daily_finalization_blocked"):
            return "部分项目待核实"
        if row.get("daily_retry") and row.get("daily_day") == now.strftime("%Y-%m-%d"):
            return ("补做次数已用完" if row.get("daily_attempts", 0) > settings["daily"]["max_retries"]
                    else "等待补做")
    if kind in ("daily", "interstellar", "labyrinth") and row.get(kind + "_day") == now.strftime("%Y-%m-%d"):
        return "今日计划已结束"
    return "等待检查" if state == "done" else "尚未执行"
