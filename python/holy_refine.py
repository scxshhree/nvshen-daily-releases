"""Battle-body refinement with pinned reads and durable operation receipts."""

from contextlib import contextmanager
from copy import deepcopy
from datetime import datetime
import hashlib
import json
from pathlib import Path
import uuid

from daily_rewards_runtime import _PinnedClaimSession
from holy_refine_policy import item_state, next_step
from paths import APP_DIR, res_path
from query_runtime import validate_fields

RECEIPTS = Path(APP_DIR) / "holy_refine_receipts"


def rules():
    value = json.loads(Path(res_path("holy_refine_cfg.json")).read_text(encoding="utf-8"))
    if (value.get("schema") != 1 or not value.get("items") or not value.get("maximums")
            or value.get("lock_gold") != {"0": 0, "1": 50, "2": 200}):
        raise ValueError("戰體洗練配置缺失")
    return value


def role_folder(role):
    if (not isinstance(role, dict) or type(role.get("rid")) is not int or role["rid"] <= 0
            or not isinstance(role.get("srv_id"), str) or not role["srv_id"]):
        raise ValueError("角色身份未确认")
    key = json.dumps([role["rid"], role["srv_id"]]).encode()
    return RECEIPTS / hashlib.sha256(key).hexdigest()


@contextmanager
def exclusive(role):
    import msvcrt
    folder = role_folder(role)
    folder.mkdir(parents=True, exist_ok=True)
    with (folder / "operation.lock").open("a+b") as handle:
        if not handle.seek(0, 2):
            handle.write(b"\0")
            handle.flush()
        handle.seek(0)
        try:
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError as error:
            raise ValueError("此角色已有戰體洗練操作") from error
        try:
            yield folder
        finally:
            handle.seek(0)
            msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)


def check_receipts(folder):
    for path in folder.glob("*.json"):
        receipt = json.loads(path.read_text(encoding="utf-8"))
        if receipt.get("schema") != 1 or receipt.get("status") not in ("finished", "pending"):
            raise ValueError("戰體洗練记录损坏，未继续")
        if receipt["status"] == "pending":
            raise ValueError("存在未确认的戰體洗練记录，请先核对游戏状态：" + path.name)


class RefineSession:
    def __init__(self, reader, stop=None, progress=None):
        self.session = _PinnedClaimSession(reader, stop, "戰體洗練")
        self.codec = self.session.reader.client.codec
        self.native = rules()
        self.progress = progress or (lambda _: None)

    def query(self, command, values=None):
        value = self.session.query(command, values)
        validate_fields(self.codec.recv[str(command)], value)
        return value

    def partners(self):
        from panel_partner import fetch_partners
        return fetch_partners(self.session.reader, log=lambda _: None, cmd=11000)

    def equipment(self, partner):
        if type(partner) is not int or partner <= 0:
            raise ValueError("伙伴身份无效")
        value = self.query(11092, {"partner_ids": [{"partner_id": partner}]})
        rows = value["partner_ids"]
        if len(rows) != 1 or rows[0]["partner_id"] != partner:
            raise ValueError("伙伴戰體回包身份未确认")
        items = rows[0]["holy_eqm"]
        if (any(not row["id"] or str(row["base_id"]) not in self.native["items"] for row in items)
                or len({row["id"] for row in items}) != len(items)):
            raise ValueError("戰體实例或配置未确认")
        return deepcopy(items)

    def item(self, partner, ident):
        items = [row for row in self.equipment(partner) if row["id"] == ident]
        if len(items) != 1:
            raise ValueError("战体已变更或未穿戴")
        row = items[0]
        info = self.native["items"][str(row["base_id"])]
        state = item_state(row)
        if set(state["saved"]) != set(range(1, info["slots"] + 1)):
            raise ValueError("战体属性槽位与配置不符")
        return row, state, info

    def assets(self):
        from nvshen_bot import valid_asset_snapshot
        self.session.check()
        value = self.session.reader.assets(refresh=True)
        self.session.check()
        if not valid_asset_snapshot(value) or not {"gold", "coin", "red_gold"} <= set(value):
            raise ValueError("鑽石或金幣余额未确认")
        return value

    def execute(self, partner, ident, desired, original, limit, diamonds, unlimited=False):
        from spending import spending
        from unattended_runtime import atomic_json
        if (type(limit) is not int or not 1 <= limit <= 500
                or type(diamonds) is not int or not 0 <= diamonds <= 1000000
                or type(unlimited) is not bool):
            raise ValueError("洗練次数或鑽石上限无效")
        role = self.session.bot.role
        spent = rolls = 0
        with exclusive(role) as folder:
            check_receipts(folder)
            row, state, info = self.item(partner, ident)
            if row != original:
                raise ValueError("戰體状态已变化，请重新读取")
            maximums = {int(k): v for k, v in self.native["maximums"][str(info["group"])].items()}
            decision = next_step(state["count"], state["saved"], state["pending"], desired, maximums)
            while decision.action != "done":
                self.session.check()
                if decision.action == "roll" and rolls >= limit:
                    return {"detail": f"已到本次上限：洗練{rolls}次，消耗鑽石{spent}", "item": row}
                cost = self.native["lock_gold"][str(len(decision.locks))] if decision.action == "roll" else 0
                if not unlimited and spent + cost > diamonds:
                    return {"detail": f"鑽石上限不足：已洗練{rolls}次，消耗鑽石{spent}", "item": row}
                money = self.assets() if decision.action == "roll" else None
                if money and (money["gold"] < cost or money["red_gold"]):
                    raise ValueError("鑽石不足或存在紅鑽，未确认扣款顺序")
                fresh, _, _ = self.item(partner, ident)
                if fresh != row:
                    raise ValueError("戰體状态已变化，未继续")
                path = folder / (datetime.now().strftime("%Y%m%d-%H%M%S-%f-") + uuid.uuid4().hex[:8] + ".json")
                receipt = {"schema": 1, "status": "pending", "partner": partner, "item": ident,
                           "action": decision.action, "locks": list(decision.locks),
                           "before": row, "assets": money, "cost": cost}
                command = 11094 if decision.action == "roll" else 11090
                args = {"partner_id": partner, "holy_eqm_id": ident}
                if command == 11094:
                    args["pos"] = [{"pos": pos} for pos in decision.locks]
                else:
                    args["type"] = 1
                if command == 11094:
                    with spending(self.session.reader.client, "other", cost, money["gold"],
                                  unlimited=unlimited, allow_accounted_quickbattle=True) as debit:
                        atomic_json(path, receipt)
                        debit.sent()
                        reply = self.query(command, args)
                        if reply["result"] != 1:
                            raise ValueError("洗練未获确认：" + reply["msg"])
                        after, newstate, _ = self.item(partner, ident)
                        after_money = self.assets()
                        if (newstate["saved"] != state["saved"]
                                or newstate["count"] != state["count"] + 1
                                or set(newstate["pending"]) != set(state["saved"])
                                or any(newstate["pending"][p][0] != state["saved"][p][0]
                                       for p in decision.locks)
                                or money["gold"] - after_money["gold"] != cost
                                or after_money["red_gold"] != money["red_gold"]):
                            raise ValueError("洗練状态或扣鑽未确认，已停止且未重发")
                        debit.confirm(cost)
                    spent += cost
                    rolls += 1
                else:
                    atomic_json(path, receipt)
                    reply = self.query(command, args)
                    if reply["result"] != 1:
                        raise ValueError("保存未获确认：" + reply["msg"])
                    after, newstate, _ = self.item(partner, ident)
                    if (newstate["saved"] != state["pending"] or newstate["pending"]
                            or newstate["count"] != state["count"]):
                        raise ValueError("保存后属性未确认，已停止且未重发")
                receipt.update(status="finished", after=after)
                atomic_json(path, receipt)
                row, state = after, newstate
                self.progress(f"已洗練{rolls}次，累计消耗鑽石{spent}；装备次数{state['count']}")
                if (command == 11094 and item_state(receipt["before"])["count"] >= 36
                        and any(maximums.get(ident) != value
                                for ident, value in state["pending"].values())):
                    raise ValueError("36次后洗出属性未达到配置满值，已停止")
                decision = next_step(state["count"], state["saved"], state["pending"], desired, maximums)
            return {"detail": f"目标属性已满值；本次洗練{rolls}次，消耗鑽石{spent}", "item": row}
