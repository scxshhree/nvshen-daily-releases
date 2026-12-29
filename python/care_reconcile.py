"""Explicit read-only investigation; only proof-backed scheduler fences are released."""

from copy import deepcopy
from datetime import datetime
import hashlib
import json
from PyQt5 import QtCore

from query_runtime import QueryReader, validate_fields
from unattended_runtime import TZ, account_key


def token(row):
    return hashlib.sha256(json.dumps(row, sort_keys=True, ensure_ascii=False,
                                    allow_nan=False).encode()).hexdigest()


def investigate(reader, account, kind, row, stop=None):
    role = account["primary_role"]
    reader = QueryReader(reader, stop)
    initial_role = deepcopy(reader.bot.role)
    day = (reader.cli.now() + 28800) // 86400
    def check():
        reader.check()
        if (reader.bot.role != initial_role or any(initial_role.get(key) != role[key]
                for key in ("rid", "srv_id", "name")) or getattr(reader.cli, "_transport_err", None)):
            raise RuntimeError("核查角色或连接已变化")
        if (reader.cli.now() + 28800) // 86400 != day:
            raise RuntimeError("核查已跨服务日，未应用结果")
    def query(command, values=None):
        check()
        value = reader.send(command, values or {}, secs=8)
        validate_fields(reader.cli.codec.recv[str(command)], value)
        check()
        return value
    check()
    server_now = reader.cli.now()
    if type(server_now) is not int or server_now < 0:
        raise ValueError("服务器时间未确认")
    result = {"schema": 1, "key": account_key(account), "kind": kind, "before": token(row),
              "at": datetime.now(TZ).timestamp(), "server_day": (server_now + 28800) // 86400,
              "resolved": [], "release": False, "detail": "", "queries": []}
    if kind == "daily":
        same_day = row.get("daily_day") == datetime.fromtimestamp(server_now, TZ).strftime("%Y-%m-%d")
        for key in row.get("daily_blocked", {}):
            if key == "dailygift":
                from daily_rewards_runtime import daily_gift_state
                value = query(21008)
                result["queries"].append({"command": 21008, "reply": value})
                if same_day and daily_gift_state(value) == 1:
                    result["resolved"].append(key)
            elif key == "sign":
                value = query(14100)
                result["queries"].append({"command": 14100, "reply": value})
                if same_day and value["status"] in (1, 2):
                    result["resolved"].append(key)
        result["detail"] = ("当前已领取状态确认：" + "、".join(result["resolved"]) if result["resolved"]
                             else "未取得足够的同日已完成证据，保留原暂停记录")
    elif kind == "maintenance":
        from guildbox_runtime import order_snapshot
        from daily_fixes import _idle_saved, _idle_receipt_path
        current = order_snapshot(query(23800))
        phases = row.get("maintenance_evidence", {}).get("phases", [])
        pending = phases[-1].get("pendingDispatch") if phases and isinstance(phases[-1], dict) else None
        if pending is not None:
            target = pending.get("target", {})
            order = current.get(target.get("order_id"))
            identity = (role["rid"], role["srv_id"], role["name"])
            if (order and order["order_bid"] == target.get("order_bid") and order["status"] in (2, 3)
                    and sorted(item["partner_id"] for item in order["assign_ids"]) == sorted(pending.get("partners", []))
                    and bool(pending.get("partners"))
                    and type(pending.get("at")) is int
                    and pending["at"] <= server_now <= pending["at"] + 86400
                    and order["end_time"] > pending["at"]
                    and (pending["at"] + 28800) // 86400 == result["server_day"]
                    and not _idle_receipt_path(identity).with_suffix(".lock").exists()
                    and _idle_saved(identity)["pending"] is None):
                result["release"] = True
                result["queries"].append({"command": 23800, "confirmedOrder": deepcopy(order)})
                repeated = order_snapshot(query(23800)).get(target.get("order_id"))
                if repeated != order:
                    result["release"] = False
        result["detail"] = ("原派单的订单与伙伴归属已确认，可恢复后续派遣" if result["release"] else
                             "订单已查询；缺少匹配的原派单证据或仍有领取待核实，未解锁")
    elif kind == "goldtouch":
        from daily_rewards_runtime import point_state
        value = query(23606)
        _state, tiers = point_state(value)
        result["queries"].append({"command": 23606, "reply": value})
        result["detail"] = (f"当前免费点金已用 {tiers[1]['num']}/{tiers[1]['max']}；"
                            "原操作未确认，保持暂停")
    elif kind in ("interstellar", "labyrinth"):
        # Native mode state is useful to investigate, but does not resolve unknown event/claim receipts.
        command = 28603 if kind == "interstellar" else 20600
        value = query(command)
        result["queries"].append({"command": command, "reply": value})
        result["detail"] = "当前探索进度已查询；不能仅凭终态解除未知战斗或领奖记录，保持暂停"
    elif kind == "gem":
        import gemrealm_run as G
        state = G.state(query(30704))
        result["queries"].append({"command": 30704, "reply": state})
        if state["occupy_page_id"]:
            owner = query(30706, {"page_id": state["occupy_page_id"], "hole_id": state["occupy_hole_id"]})
            result["queries"].append({"command": 30706, "reply": owner})
            result["detail"] = ("当前坑位仍归本号；原操作的次数或奖励未全部核清，保持暂停"
                                 if owner["rid"] == role["rid"] and owner["name"] == role["name"] else
                                 "当前坑位归属不符，保持暂停")
        else:
            result["detail"] = "当前无占领；不能由此判断上次退坑或抢占结果，保持暂停"
    else:
        raise ValueError("核查项目无效")
    check()
    return result


def apply_result(state, account, result):
    key = account_key(account)
    row = state.value["roles"].get(key, {})
    if result.get("key") != key or token(row) != result.get("before"):
        raise RuntimeError("托管记录已变化，未应用过期核查结果")
    updated = deepcopy(state.value)
    target = updated["roles"].setdefault(key, {})
    audit = deepcopy(result)
    audit["appliedAt"] = datetime.now(TZ).isoformat()
    # Preserve the entire prior row and proof before releasing a scheduler fence.
    from pathlib import Path
    from unattended_runtime import atomic_json
    import uuid
    path = Path(state.path).parent / "care_reconciliation" / (uuid.uuid4().hex + ".json")
    atomic_json(path, {"before": deepcopy(row), "proof": audit})
    if result["kind"] == "daily":
        blocked = target.get("daily_blocked", {})
        for task in result["resolved"]:
            blocked.pop(task, None)
    elif result["kind"] == "maintenance" and result["release"]:
        if target.get("maintenance_state") in ("blocked", "reserved"):
            target.update(maintenance_state="done", next_at=0)
    target["reconcile_reason"] = result["detail"]
    target["reconcile_at"] = result["at"]
    state.commit(updated)


class ReconcileWorker(QtCore.QThread):
    ready = QtCore.pyqtSignal(dict)
    def __init__(self, account, kind, row, parent=None):
        super().__init__(parent)
        self.account, self.kind, self.row = deepcopy(account), kind, deepcopy(row)
        self.result = None
        self.cancelled = False

    def cancel(self):
        self.cancelled = True
        self.requestInterruption()

    def run(self):
        from offline_login3 import OfflineLogin
        from saved_role_account import select_primary_role
        import license_guard as LG
        from task_feature import make_r
        login, bot = None, None
        try:
            if self.isInterruptionRequested():
                return
            login = OfflineLogin(self.account["account"], self.account["password"],
                                 channel=self.account["channel"], log=lambda _: None)
            roles = login.fetch_roles(self.account["primary_role"]["srv_id"])
            role = select_primary_role(roles, self.account["primary_role"])
            if self.isInterruptionRequested():
                return
            bot = login.connect(role)
            if bot is None or LG.check(bot)[:2] != (True, "pass"):
                raise RuntimeError("核查登录或正常授权未通过")
            self.result = investigate(make_r(bot, lambda _: None), self.account, self.kind, self.row,
                                      self.isInterruptionRequested)
        except Exception as error:
            self.result = {"error": str(error) if isinstance(error, (ValueError, RuntimeError))
                           else type(error).__name__}
        finally:
            if bot is not None:
                bot.close()
            pending = getattr(login, "_pending_cli", None)
            if pending is not None:
                pending.close()
            if self.result is not None:
                self.ready.emit(self.result)
