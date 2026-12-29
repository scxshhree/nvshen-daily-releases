"""Cycle-scoped activity rewards through the shared, verified reward router."""

from copy import deepcopy
import time

from daily_rewards_runtime import _PinnedClaimSession, _options, _error
from query_runtime import PinnedTaskBot, _PinnedTaskClient, dashboard_snapshot, validate_fields
from task_registry import TaskResult

KINDS = {"weekly": ("act_weekly", "每周活动"), "biweekly": ("act_biweekly", "双周活动"),
         "daily": ("act_daily", "每日活动"), "permanent": ("act_perm", "常驻活动"),
         "other": ("act_other", "其他活动")}


def event_identity(row):
    return {key: row[key] for key in ("bid", "camp_id", "panel_type", "cli_type")}


class _LoggedCategoryClient(_PinnedTaskClient):
    def __init__(self, reader, records):
        super().__init__(reader)
        self.records, self.current = records, None

    def send(self, command, values=None):
        pace = getattr(self.reader.reader, "_pace", None)
        if callable(pace):
            self.reader.call(pace)
        self.current = {"cmd": command, "vals": deepcopy(values or {}), "reply": None}
        self.records.append(self.current)
        return super().send(command, values or {})

    def pump(self, **kwargs):
        if self.current is not None:
            expected = self.current["cmd"]
            # Resource pushes must not trigger quiet-break before the reply.
            kwargs.setdefault("until", lambda command: command == expected)
        frames = super().pump(**kwargs)
        for command, raw in frames:
            if self.current is None or command != self.current["cmd"]:
                continue
            value = raw if isinstance(raw, dict) else self.reader.client.codec.decode(command, raw)
            self.current["reply"] = deepcopy(value)
            if not isinstance(value, dict) or any(not isinstance(key, str) or key.startswith("_") for key in value):
                raise ValueError("分类活动回包缺失或含异常标记，未继续执行")
            if command == 16604:
                validate_fields(self.reader.client.codec.recv["16604"], value)
        return frames


def run_category(bot, reader, ctx, kind):
    session = _PinnedClaimSession(reader, ctx.get("stop"), "分类活动")
    summary = {"kind": "activity-category", "category": kind, "selectedBids": [],
               "confirmed": 0, "sharedRouter": "actclaim", "catalogQueries": 0, "requests": []}
    records = [summary]
    child = None
    started = time.monotonic()
    try:
        if kind not in KINDS:
            raise ValueError("活动分类无效")
        key, title = KINDS[kind]
        ps = _options((ctx.get("params") or {}).get(key), ("do", "dry_run"))
        preview = ps.get("dry_run", True) or not ps.get("do", True)
        client, role = session.reader.client, session.identity
        day = (client.now() + 28800) // 86400
        external_stop = ctx.get("stop") or (lambda: False)
        expiries = []

        def stop():
            return (external_stop() or bool(getattr(client, "_transport_err", None))
                    or getattr(bot, "cli", None) is not client
                    or getattr(client, "sock", None) is not session.reader.socket
                    or role != tuple((getattr(bot, "role", {}) or {}).get(field)
                                     for field in ("rid", "srv_id", "name"))
                    or (client.now() + 28800) // 86400 != day
                    or any(expiry and expiry <= client.now() for expiry in expiries))

        session.reader.stop = stop
        snapshot = dashboard_snapshot(session.reader)
        summary["catalogQueries"] = 1
        summary["activities"] = snapshot["activities"]
        summary["ends"] = snapshot["ends"]
        session.check()
        try:
            from activity_discovery import record_snapshot
            summary["discovery"] = record_snapshot(bot, snapshot)
        except (OSError, ValueError) as error:
            # Discovery storage cannot change the reward router's result.
            ctx.get("log", print)("[活动发现] 记录未保存：" + str(error))
        selected = snapshot["groups"][kind]
        summary["selectedBids"] = [row["bid"] for row in selected]
        summary["selectedEvents"] = [event_identity(row) for row in selected]
        if not selected:
            return TaskResult(True, 0, title + "：当前无此分类活动", records,
                              skipped=preview, idle=not preview)
        expiries.extend(snapshot["ends"][row["bid"]]["end_time"] for row in selected)
        session.check()
        summary["scopeVerified"] = True
        params = deepcopy(ctx.get("params") or {})
        params["actclaim"] = {"bids": list(summary["selectedBids"]), "dry_run": preview}
        nested = dict(ctx, params=params, stop=stop,
                      expected_activity_events=deepcopy(summary["selectedEvents"]))
        from task_runner import _mk_actclaim
        borrowed = PinnedTaskBot(bot, session.reader, ctx.get("log", print))
        borrowed._client = _LoggedCategoryClient(session.reader, summary["requests"])
        child = _mk_actclaim().run(borrowed, nested)
        summary["confirmed"] = child.done
        summary["manualPending"] = child.manual
        records.extend(child.replies)
        session.check()
        return TaskResult(child.ok, child.done, title + "：" + child.detail, records,
                          skipped=child.skipped, idle=child.idle, manual=child.manual)
    except Exception as error:
        if child is not None and len(records) == 1:
            records.extend(child.replies)
        return TaskResult(False, child.done if child else 0,
                          "分类活动未完成：" + _error(error), records)
    finally:
        summary["seconds"] = round(time.monotonic() - started, 3)
