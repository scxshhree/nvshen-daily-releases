"""Pinned star-god equipment plans, typed confirmations and explicit restoration."""

from contextlib import contextmanager
from copy import deepcopy
from datetime import datetime
import hashlib
import json
from pathlib import Path
import uuid

from daily_rewards_runtime import _PinnedClaimSession
from paths import APP_DIR, res_path
from query_runtime import validate_fields

RECEIPTS = Path(APP_DIR) / "stargod_equipment_receipts"


def rules():
    value = json.loads(Path(res_path("stargod_equipment_cfg.json")).read_text(encoding="utf-8"))
    if (value.get("schema") != 1 or set(value.get("slots", {})) != {str(i) for i in range(1, 9)}
            or "38" not in value.get("fish", {}) or not value.get("stars")):
        raise ValueError("星神穿戴原生配置缺失")
    return value


def equipment(value, codec):
    validate_fields(codec.recv["31604"], value)
    result = {}
    for row in value["list"]:
        pid = row["partner_id"]
        if not pid or pid in result:
            raise ValueError("星神穿戴伙伴身份重复或无效")
        parts = {}
        for field in ("fishing_list", "fishing_ext_list"):
            slots = {}
            for item in row[field]:
                if not 1 <= item["slot_id"] <= 16 or item["slot_id"] in slots:
                    raise ValueError("星神穿戴槽位重复或无效")
                if item["fish_id"]:
                    slots[item["slot_id"]] = item["fish_id"]
            parts[field] = slots
        if any(parts.values()):
            result[pid] = parts
    return result


def canonical(value):
    return json.dumps({str(pid): {field: {str(slot): fish for slot, fish in sorted(rows.items())}
                                  for field, rows in parts.items()}
                       for pid, parts in sorted(value.items()) if any(parts.values())}, sort_keys=True)


def changed(value, operation):
    value = deepcopy(value)
    pid, slot, fish = operation
    row = value.setdefault(pid, {"fishing_list": {}, "fishing_ext_list": {}})
    row["fishing_list"].pop(slot, None)
    if fish:
        row["fishing_list"][slot] = fish
    return value


def interrupted_duplicate_state(receipt, current, codec):
    """Recognize only missing earlier copies from an interrupted apply batch."""
    if receipt.get("status") != "pending":
        return False
    operations = receipt.get("operations")
    attempted, confirmed = receipt.get("attempted"), receipt.get("confirmed")
    states = receipt.get("states")
    if (not isinstance(operations, list) or type(attempted) is not int
            or type(confirmed) is not int or not 0 <= confirmed < attempted <= len(operations)
            or attempted - confirmed > 3 or not isinstance(states, list)
            or len(states) != attempted + 1):
        return False
    expected = equipment(receipt["before"], codec)
    if canonical(expected) != states[0]:
        return False
    for index, operation in enumerate(operations[:attempted]):
        if (not isinstance(operation, list) or len(operation) != 3
                or any(type(value) is not int for value in operation)):
            return False
        expected = changed(expected, operation)
        if canonical(expected) != states[index + 1]:
            return False
    pid, last_slot, fish = operations[attempted - 1]
    targets = {row[0] for row in receipt.get("combination", [[receipt["target"], receipt["copies"]]])
               if isinstance(row, (list, tuple)) and len(row) == 2 and row[1] > 1}
    if pid != receipt["partner"] or fish not in targets or not fish:
        return False
    actual_slots = current.get(pid, {}).get("fishing_list", {})
    if actual_slots.get(last_slot) != fish:
        return False
    attempted_slots = {slot for hero, slot, ident in operations[:attempted]
                       if hero == pid and ident == fish}
    expected_slots = expected.get(pid, {}).get("fishing_list", {})
    missing = {slot for slot in attempted_slots
               if expected_slots.get(slot) == fish and slot not in actual_slots}
    if not missing:
        return False
    adjusted = deepcopy(expected)
    for slot in missing:
        adjusted[pid]["fishing_list"].pop(slot)
    return canonical(adjusted) == canonical(current)


def identity(role):
    if (not isinstance(role, dict) or type(role.get("rid")) is not int or role["rid"] <= 0
            or not isinstance(role.get("srv_id"), str) or not role["srv_id"]):
        raise ValueError("星神穿戴角色身份缺失")
    return [role["rid"], role["srv_id"]]


def receipt_dir(role):
    return RECEIPTS / hashlib.sha256(json.dumps(identity(role)).encode()).hexdigest()


def saved_receipts(role):
    folder = receipt_dir(role)
    rows = []
    for path in sorted(folder.glob("*.json")):
        value = json.loads(path.read_text(encoding="utf-8"))
        if value.get("schema") != 1 or value.get("identity") != identity(role):
            raise ValueError("星神穿戴恢复记录损坏")
        rows.append((path, value))
    return rows


@contextmanager
def exclusive(role):
    folder = receipt_dir(role)
    folder.mkdir(parents=True, exist_ok=True)
    path = folder / "operation.lock"
    handle = path.open("a+b")
    try:
        import msvcrt
        if path.stat().st_size == 0:
            handle.write(b"\0")
            handle.flush()
        handle.seek(0)
        try:
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError as error:
            raise RuntimeError("此角色有另一项星神穿戴操作") from error
        try:
            yield folder
        finally:
            handle.seek(0)
            msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
    finally:
        handle.close()


class EquipmentSession:
    def __init__(self, r, stop=None, progress=None):
        self.session = _PinnedClaimSession(r, stop, "星神穿戴")
        self.progress = progress or (lambda _: None)
        self.rules = rules()
        self.codec = self.session.reader.client.codec
        for side, commands in self.rules["protocols"].items():
            for command, fields in commands.items():
                existing = getattr(self.codec, side).get(command)
                if existing is not None and existing != fields:
                    raise ValueError("星神穿戴协议定义冲突")
                getattr(self.codec, side)[command] = deepcopy(fields)

    def query(self, command, values=None):
        value = self.session.query(command, values)
        validate_fields(self.codec.recv[str(command)], value)
        return value

    def snapshot(self):
        from panel_partner import fetch_partners
        r = self.session.reader.reader
        partners = fetch_partners(r, log=lambda _: None, stop=self.session.reader.stop, cmd=11000)
        self.session.check()
        library = self.query(31600)
        seen = set()
        for row in library["list"]:
            key = str(row["fish_id"])
            if (row["fish_id"] in seen or key not in self.rules["fish"]
                    or str(row["star"]) not in self.rules["stars"][key]):
                raise ValueError("星神图鉴身份或星级未知")
            seen.add(row["fish_id"])
        raw = self.query(31604)
        current = equipment(raw, self.codec)
        receipts = saved_receipts(getattr(self.session.bot, "role", None))
        return {"partners": partners, "library": library, "equipment": raw,
                "canonical": canonical(current),
                "identity": list(self.session.identity[:2]),
                "receipts": [{"file": path.name, "status": row["status"], "partner": row["partner"],
                              "target": row["target"], "copies": row["copies"],
                              "combination": deepcopy(row.get("combination",
                                                           [[row["target"], row["copies"]]]))}
                             for path, row in receipts]}

    def verify_detail(self, pid, current):
        role = self.session.bot.role
        value = self.query(31626, {"rid": role["rid"], "srv_id": role["srv_id"], "partner_id": pid})
        if (value["rid"], value["srv_id"], value["partner_id"]) != (role["rid"], role["srv_id"], pid):
            raise ValueError("星神穿戴独立详情身份不符")
        parts = current.get(pid, {"fishing_list": {}, "fishing_ext_list": {}})
        for field in parts:
            actual = {row["slot_id"]: row["fish_id"] for row in value[field] if row["fish_id"]}
            if len(actual) != len(value[field]) or actual != parts[field]:
                raise ValueError("星神穿戴独立详情与全体列表不符")

    def execute(self, plan):
        from unattended_runtime import atomic_json
        self.session.check()
        role = self.session.bot.role
        with exclusive(role) as folder:
            if any(row["status"] in ("pending", "restoring") for _, row in saved_receipts(role)):
                raise ValueError("有未完成的星神穿戴记录，请先恢复原方案")
            fresh = self.snapshot()
            if "combination" in plan:
                rebuilt = make_combo_plan(fresh, plan["partner"], plan["combination"],
                                          plan["release"], self.rules, self.codec)
            else:
                rebuilt = make_plan(fresh, plan["partner"], plan["target"], plan["copies"],
                                    plan["release"], self.rules, self.codec)
            if rebuilt != plan:
                raise ValueError("角色、图鉴或穿戴状态已变化，请重新预览")
            if self.query(20030)["is_in_combat"]:
                raise ValueError("当前有战斗进行中，未修改星神穿戴")
            name = datetime.now().strftime("%Y%m%d-%H%M%S-%f-") + uuid.uuid4().hex[:8] + ".json"
            path = folder / name
            receipt = {"schema": 1, "identity": identity(role), "partner": plan["partner"],
                       "target": plan["target"], "copies": plan["copies"], "status": "pending",
                       "before": fresh["equipment"], "operations": plan["operations"],
                       "attempted": 0, "confirmed": 0, "states": [fresh["canonical"]]}
            if "combination" in plan:
                receipt["combination"] = deepcopy(plan["combination"])
            atomic_json(path, receipt)
            expected = equipment(fresh["equipment"], self.codec)
            self._apply(path, receipt, expected, plan["operations"])
            final = equipment(self.query(31604), self.codec)
            if canonical(final) != plan["after"]:
                raise ValueError("穿戴最终结果未确认，请保留记录并恢复")
            self.verify_detail(plan["partner"], final)
            receipt["status"] = "applied"
            atomic_json(path, receipt)
            count = sum(row[1] for row in plan.get("combination", [[plan["target"], plan["copies"]]]))
            return {"detail": f"已确认穿戴{count}份；原方案已保存",
                    "snapshot": self.snapshot(), "receipt": path.name}

    def _apply(self, path, receipt, expected, operations):
        from unattended_runtime import atomic_json
        fresh = equipment(self.query(31604), self.codec)
        if canonical(fresh) != canonical(expected):
            raise ValueError("穿戴过程中服务端状态已变化，未继续")
        for index, operation in enumerate(operations):
            self.session.check()
            after = changed(expected, operation)
            receipt["attempted"] += 1
            receipt["states"].append(canonical(after))
            atomic_json(path, receipt)
            pid, slot, fish = operation
            reply = self.query(31607, {"partner_id": pid, "slot_id": slot, "fish_id": fish})
            if (reply["code"] != 1 or reply["fish_id"] != fish or reply["slot_id"] != slot):
                raise ValueError("服务端未确认穿戴，未重发；可使用恢复原方案")
            actual = equipment(self.query(31604), self.codec)
            if canonical(actual) != canonical(after):
                raise ValueError(f"第{slot}格穿戴后状态不符，未继续；请刷新并查看待恢复记录")
            receipt["confirmed"] += 1
            atomic_json(path, receipt)
            expected = after
            self.progress(f"已核对{index + 1}/{len(operations)}个槽位操作")

    def restore(self, filename):
        from unattended_runtime import atomic_json
        role = self.session.bot.role
        with exclusive(role):
            receipts = saved_receipts(role)
            if any(path.name != filename and row["status"] in ("pending", "restoring")
                   for path, row in receipts):
                raise ValueError("请先恢复未完成的星神穿戴记录，未使用旧备份")
            match = [(path, row) for path, row in receipts if path.name == filename]
            if len(match) != 1 or match[0][1]["status"] == "restored":
                raise ValueError("恢复记录不存在或已经恢复")
            path, receipt = match[0]
            current = equipment(self.query(31604), self.codec)
            allowed = receipt["states"]
            if receipt["status"] == "pending":
                confirmed = receipt.get("confirmed")
                if type(confirmed) is not int or not 0 <= confirmed < len(allowed):
                    raise ValueError("星神穿戴恢复记录损坏")
                allowed = allowed[confirmed:]
            if canonical(current) not in allowed:
                if not interrupted_duplicate_state(receipt, current, self.codec):
                    raise ValueError("当前穿戴已被其他操作修改，未覆盖新方案")
                self.verify_detail(receipt["partner"], current)
                receipt["states"].append(canonical(current))
                receipt["recovery_observation"] = "missing_attempted_duplicate_slots"
            before = equipment(receipt["before"], self.codec)
            if self.query(20030)["is_in_combat"]:
                raise ValueError("当前有战斗进行中，未恢复星神穿戴")
            touched = {op[0] for op in receipt["operations"]}
            operations = []
            differences = {}
            repeated = set()
            for pid in touched:
                rows = before.get(pid, {}).get("fishing_list", {})
                repeated.update(ident for ident in rows.values() if list(rows.values()).count(ident) > 1)
            for pid in sorted(touched):
                old = before.get(pid, {"fishing_list": {}, "fishing_ext_list": {}})["fishing_list"]
                now = current.get(pid, {"fishing_list": {}, "fishing_ext_list": {}})["fishing_list"]
                differences[pid] = sorted(slot for slot in set(old) | set(now)
                                           if old.get(slot) != now.get(slot)
                                           or old.get(slot) in repeated or now.get(slot) in repeated)
                operations.extend([pid, slot, 0] for slot in differences[pid] if slot in now)
            additions = []
            for pid in sorted(touched):
                old = before.get(pid, {"fishing_list": {}, "fishing_ext_list": {}})["fishing_list"]
                additions.extend([pid, slot, old[slot]] for slot in differences[pid] if slot in old)
            # Restore repeated wearers before adding the final single-copy wearer.
            multiplicity = {}
            for hero, parts in before.items():
                for ident in parts["fishing_list"].values():
                    multiplicity[hero, ident] = multiplicity.get((hero, ident), 0) + 1
            additions.sort(key=lambda op: (op[2], -multiplicity[op[0], op[2]], op[0], op[1]))
            operations.extend(additions)
            receipt["status"] = "restoring"
            atomic_json(path, receipt)
            self._apply(path, receipt, current, operations)
            final = equipment(self.query(31604), self.codec)
            if canonical(final) != canonical(before):
                raise ValueError("原穿戴方案未完整恢复")
            for pid in touched:
                self.verify_detail(pid, final)
            receipt["status"] = "restored"
            atomic_json(path, receipt)
            return {"detail": "原穿戴方案已完整恢复", "snapshot": self.snapshot(),
                    "receipt": path.name}


def make_plan(snapshot, pid, fish, copies, release, native=None, codec=None):
    return _make_plan(snapshot, pid, [[fish, copies]], release, native, codec, False)


def make_combo_plan(snapshot, pid, combination, release, native=None, codec=None):
    return _make_plan(snapshot, pid, combination, release, native, codec, True)


def _make_plan(snapshot, pid, combination, release, native, codec, include_combination):
    native = rules() if native is None else native
    if (type(pid) is not int or type(release) is not bool or not isinstance(combination, list)
            or not 1 <= len(combination) <= 4
            or any(not isinstance(row, (list, tuple)) or len(row) != 2
                   or type(row[0]) is not int or type(row[1]) is not int
                   or not 1 <= row[1] <= 8 for row in combination)):
        raise ValueError("伙伴、星神或重复数量无效")
    combination = [list(row) for row in combination]
    if len({row[0] for row in combination}) != len(combination):
        raise ValueError("组合中的星神不能重复选择")
    total = sum(row[1] for row in combination)
    if total > 8:
        raise ValueError("组合份数合计不能超过8")
    fish, copies = combination[0]
    if codec is None:
        from nvshen_bot import Codec
        codec = Codec(native["protocols"])
    before = equipment(snapshot["equipment"], codec)
    if canonical(before) != snapshot["canonical"]:
        raise ValueError("穿戴快照已失效")
    partner = next((row for row in snapshot["partners"] if row["partner_id"] == pid), None)
    library = {row["fish_id"]: row for row in snapshot["library"]["list"]}
    if (partner is None or any(ident not in library or str(ident) not in native["fish"]
            or (not include_combination and native["fish"][str(ident)]["career_type"] != 3)
            for ident, _ in combination)):
        raise ValueError("请选择当前伙伴及已激活的星神")
    slots = [int(slot) for slot, star in native["slots"].items() if star <= partner["star"]]
    if len(slots) < max(4, total):
        raise ValueError("已解锁槽位不足，无法完成准备穿戴及所选重复份数")
    own = before.get(pid, {"fishing_list": {}, "fishing_ext_list": {}})
    if own["fishing_ext_list"] or any(slot > 8 for slot in own["fishing_list"]):
        raise ValueError("此伙伴带龙门扩展或链接星神，暂不改动该方案")
    used = {}
    for hero, parts in before.items():
        for field, rows in parts.items():
            for slot, ident in rows.items():
                used.setdefault(ident, []).append((hero, slot, field))
    powers = {row["partner_id"]: row["power"] for row in snapshot["partners"]}
    displaced, temporary, returns = [], [], []
    for ident, count in combination:
        capacity = native["stars"][str(ident)][str(library[ident]["star"])]["capacity"]
        others = [row for row in used.get(ident, []) if row[0] != pid]
        other_partners = {row[0] for row in others}
        reserve = 2 if count > 1 else 1
        if capacity and capacity < reserve:
            raise ValueError("当前穿戴人数上限不足以完成重复穿戴")
        required = max(0, len(other_partners) + reserve - capacity) if capacity else 0
        if required and not release:
            raise ValueError(f"需从其他伙伴腾出{required}人穿戴额度（含重复穿戴期间的临时额度）")
        removable = [hero for hero in other_partners if all(
            field == "fishing_list" and slot <= 8 for pid2, slot, field in others if pid2 == hero)]
        removable.sort(key=lambda hero: (powers.get(hero, 0), hero))
        if len(removable) < required:
            raise ValueError("可腾出的普通穿戴额度不足；未拆链接或扩展星神")
        released = set(removable[:required])
        removed = sorted((row for row in others if row[0] in released),
                         key=lambda row: (powers.get(row[0], 0), row[0], row[1]))
        displaced.extend(removed)
        permanent = max(0, len(other_partners) + 1 - capacity) if capacity else 0
        if required > permanent:
            single = [hero for hero in released if sum(row[0] == hero for row in others) == 1]
            if single:
                hero = min(single, key=lambda value: (powers.get(value, 0), value))
                for pid2, slot, _ in removed:
                    if pid2 == hero:
                        temporary.append([hero, slot])
                        returns.append([hero, slot, ident])
    candidates = list(dict.fromkeys(list(own["fishing_list"].values()) + sorted(library)))

    def available(ident):
        if ident in {row[0] for row in combination} or ident not in library:
            return False
        cap = native["stars"][str(ident)][str(library[ident]["star"])]["capacity"]
        other_uses = len({hero for hero, _, _ in used.get(ident, []) if hero != pid})
        return not cap or other_uses < cap

    fillers = [ident for ident in candidates if available(ident)
               and native["fish"][str(ident)]["career_type"] != 3][:3]
    if len(fillers) < 3:
        raise ValueError("没有三种可用的非辅助星神放在前三格")
    retained = min(3, len(slots) - total)
    targets = [ident for ident, count in combination for _ in range(count)]
    selected = fillers[:retained] + targets
    remainder = [ident for ident in own["fishing_list"].values()
                 if available(ident) and ident not in selected]
    selected += list(dict.fromkeys(remainder))[:len(slots) - len(selected)]
    operations = [[hero, slot, 0] for hero, slot, _ in displaced]
    operations += [[pid, slot, 0] for slot in sorted(own["fishing_list"])]
    # Prepare the original three fillers before replacing them for six to eight copies.
    prepared = fillers + selected[3:]
    operations += [[pid, slot, ident] for slot, ident in zip(sorted(slots), prepared)]
    operations += [[pid, slot, ident] for slot, old, ident in zip(sorted(slots), prepared, selected)
                   if old != ident]
    operations += returns
    after = deepcopy(before)
    for operation in operations:
        after = changed(after, operation)
    plan = {"partner": pid, "target": fish, "copies": copies, "release": release,
            "identity": deepcopy(snapshot["identity"]), "before": snapshot["canonical"],
            "library": deepcopy(snapshot["library"]["list"]),
            "star": partner["star"], "displaced": [list(row[:2]) for row in displaced],
            "temporary": temporary,
            "operations": operations, "after": canonical(after),
            "layout": [[slot, ident] for slot, ident in zip(sorted(slots), selected)]}
    if include_combination:
        plan["combination"] = combination
    return plan
