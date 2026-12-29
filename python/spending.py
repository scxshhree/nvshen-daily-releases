"""Durable gross diamond budgets shared by manual and caretaker actions."""

from contextlib import closing, contextmanager
import hashlib
import json
from pathlib import Path
import sqlite3
import threading
import time
import uuid

from paths import APP_DIR

DB_PATH = Path(APP_DIR) / "diamond_spending.sqlite3"
CATEGORIES = {"dispatch": "派遣刷新", "tower": "通天塔", "guildboss": "公會Boss",
              "labyrinth": "隕落迷宮猜拳", "pass": "初級戰令",
              "merchant": "商店购买", "other": "其他付费操作", "stargod": "星神副本",
              "quickbattle": "快速作戰"}
GUARDED_COMMANDS = {11094, 11321, 21317, 23804, 20633, 29332, 29621,
                    13402, 13405, 13407, 16661, 20207, 21312, 29104, 23803, 28803}
CATEGORY_COMMANDS = {"dispatch": {23804}, "tower": {11321}, "guildboss": {21317},
                     "labyrinth": {20620}, "pass": {29332, 29621},
                     "merchant": {20633, 13402, 13405, 13407, 16661}, "other": {29104, 11094, 20207, 28803},
                     "stargod": {13032}, "quickbattle": {13004}}
AUTO_ACCOUNT_MAX = 50
PASS_ACTIVATION_ACCOUNT_MAX = 150
PASS_ACTIVATION_AUDIT_PREFIX = "pass-activation-max-v1:"


def defaults():
    return {"day_limit": 3000, "reserve": 1000,
            "categories": {"dispatch": 600, "tower": 20, "guildboss": 20,
                           "labyrinth": 2000, "pass": 400, "merchant": 0, "other": 0,
                           "stargod": 700, "quickbattle": 50}}


def validate(value):
    if (not isinstance(value, dict) or set(value) != {"day_limit", "reserve", "categories"}
            or not isinstance(value["categories"], dict)
            or set(value["categories"]) != set(CATEGORIES)
            or any(type(number) is not int or not 0 <= number <= 10000000
                   for number in [value["day_limit"], value["reserve"],
                                  *value["categories"].values()])):
        raise ValueError("每日钻石预算无效")
    return value


class BudgetError(RuntimeError):
    pass


class BudgetGate:
    def __init__(self, account, channel, role, clock, path=None, policy=None,
                 default_allow=False):
        if (not isinstance(account, str) or not account or not isinstance(channel, str)
                or not channel or not isinstance(role, dict) or type(role.get("rid")) is not int
                or role["rid"] <= 0 or not isinstance(role.get("srv_id"), str) or not role["srv_id"]):
            raise BudgetError("钻石预算缺少精确账号与角色身份，未执行付费操作")
        self.identity = hashlib.sha256(json.dumps(
            [account, channel, role["rid"], role["srv_id"]]).encode()).hexdigest()
        self.account = {"account": account, "channel": channel, "primary_role": dict(role)}
        if type(default_allow) is not bool:
            raise BudgetError("默认放行开关无效")
        self.clock, self.path, self.policy = clock, Path(path or DB_PATH), policy
        self.default_allow = default_allow

    def settings(self):
        if self.policy is not None:
            return validate(self.policy)
        import care_settings as CS
        value = CS.load_settings()
        # The identity digest uses the same stable fields as caretaker profiles.
        profile = value["roles"].get(self.identity) or value
        return validate(profile["spending"])

    def day(self):
        now = self.clock()
        if type(now) is not int or not 1600000000 <= now <= 4102444800:
            raise BudgetError("服务器日期未确认，未执行付费操作")
        return (now + 28800) // 86400

    @contextmanager
    def database(self):
        self.path.parent.mkdir(parents=True, exist_ok=True)
        connection = sqlite3.connect(str(self.path), timeout=5, isolation_level=None)
        try:
            connection.execute("PRAGMA synchronous=FULL")
            connection.execute("""CREATE TABLE IF NOT EXISTS entries (
                id TEXT PRIMARY KEY, identity TEXT NOT NULL, day INTEGER NOT NULL,
                category TEXT NOT NULL, reserved INTEGER NOT NULL,
                spent INTEGER, income INTEGER NOT NULL DEFAULT 0,
                state TEXT NOT NULL, created INTEGER NOT NULL, updated INTEGER NOT NULL)""")
            connection.execute("""CREATE TABLE IF NOT EXISTS expired_pass_archives (
                id TEXT PRIMARY KEY, identity TEXT NOT NULL, day INTEGER NOT NULL,
                reserved INTEGER NOT NULL, original_state TEXT NOT NULL,
                receipt_hash TEXT NOT NULL, archived_at INTEGER NOT NULL)""")
            connection.execute("""CREATE TABLE IF NOT EXISTS expired_dispatch_archives (
                id TEXT PRIMARY KEY, identity TEXT NOT NULL, day INTEGER NOT NULL,
                reserved INTEGER NOT NULL, original_updated INTEGER NOT NULL,
                archived_at INTEGER NOT NULL)""")
            connection.execute("""CREATE TABLE IF NOT EXISTS resolution_audit (
                entry_id TEXT PRIMARY KEY, identity TEXT NOT NULL, original_state TEXT NOT NULL,
                resolution TEXT NOT NULL, reserved INTEGER NOT NULL, evidence TEXT NOT NULL,
                created INTEGER NOT NULL)""")
            connection.execute("""CREATE TABLE IF NOT EXISTS historical_debit_archives (
                id TEXT PRIMARY KEY, identity TEXT NOT NULL, day INTEGER NOT NULL,
                category TEXT NOT NULL, reserved INTEGER NOT NULL,
                original_updated INTEGER NOT NULL, archived_at INTEGER NOT NULL,
                authority TEXT NOT NULL)""")
            connection.execute("BEGIN IMMEDIATE")
            yield connection
            connection.commit()
        except Exception:
            connection.rollback()
            raise
        finally:
            connection.close()

    def begin(self, category, amount, balance, *, unlimited=False,
              allow_accounted_quickbattle=False, allow_accounted_pass=False):
        if (category not in CATEGORIES or type(amount) is not int or amount <= 0
                or type(balance) is not int or balance < 0):
            raise BudgetError("钻石价格或余额未确认，未执行付费操作")
        policy, day = self.settings(), self.day()
        ident = uuid.uuid4().hex
        with self.database() as database:
            if category != "pass":
                self._account_pass_activation(database, day)
            pending = [] if self.default_allow else database.execute("""SELECT category, SUM(reserved), COUNT(*) FROM entries
                WHERE identity=? AND (state='pending' OR
                  (state='accounted' AND NOT (category='quickbattle' AND ?)
                   AND NOT (category='pass' AND reserved<=100 AND ?)
                   AND (reserved>? OR category=?)))
                AND NOT (category='pass' AND ?<>'pass' AND state='accounted'
                  AND spent=reserved AND income=0 AND reserved BETWEEN 1 AND ? AND EXISTS (
                  SELECT 1 FROM resolution_audit a WHERE a.entry_id=entries.id
                    AND a.identity=entries.identity AND a.reserved=entries.reserved
                    AND a.original_state='pending' AND a.resolution='accounted'
                    AND a.evidence GLOB ?))
                AND NOT (category='pass' AND day < ? AND EXISTS (
                  SELECT 1 FROM expired_pass_archives a WHERE a.id=entries.id
                    AND a.identity=entries.identity AND a.day=entries.day
                    AND a.reserved=entries.reserved AND a.original_state=entries.state))
                AND NOT (category='dispatch' AND state='accounted' AND spent=reserved
                  AND reserved=30 AND day < ? AND EXISTS (
                    SELECT 1 FROM expired_dispatch_archives a WHERE a.id=entries.id
                      AND a.identity=entries.identity AND a.day=entries.day
                      AND a.reserved=entries.reserved AND a.original_updated=entries.updated))
                AND NOT (state='accounted' AND spent=reserved AND day < ? AND EXISTS (
                  SELECT 1 FROM historical_debit_archives a WHERE a.id=entries.id
                    AND a.identity=entries.identity AND a.day=entries.day
                    AND a.category=entries.category AND a.reserved=entries.reserved
                    AND a.original_updated=entries.updated))
                GROUP BY category ORDER BY category""",
                (self.identity, category == "other" and allow_accounted_quickbattle is True,
                 category == "other" and allow_accounted_pass is True,
                 AUTO_ACCOUNT_MAX, category, category, PASS_ACTIVATION_ACCOUNT_MAX,
                 PASS_ACTIVATION_AUDIT_PREFIX + "*", day, day, day)).fetchall()
            if pending:
                details = "、".join(
                    f"{CATEGORIES.get(key, key)} {amount}鑽石（{count}笔）"
                    for key, amount, count in pending)
                raise BudgetError(f"此角色有待核实的钻石扣款：{details}；暂停付费操作，免费任务可继续")
            if not self.default_allow:
                total, part = database.execute("""SELECT COALESCE(SUM(spent),0),
                    COALESCE(SUM(CASE WHEN category=? THEN spent ELSE 0 END),0)
                    FROM entries WHERE identity=? AND day=? AND state IN ('confirmed','accounted')""",
                    (category, self.identity, day)).fetchone()
                if not unlimited and total + amount > policy["day_limit"]:
                    raise BudgetError("单号每日钻石总预算已用完，未发送付费操作")
                if not unlimited and part + amount > policy["categories"][category]:
                    raise BudgetError(CATEGORIES[category] + "每日额度不足，未发送付费操作")
                if (not unlimited or category == "dispatch") and balance - amount < policy["reserve"]:
                    raise BudgetError("本次消费会低于最低保留钻石，未发送付费操作")
            now = int(time.time())
            database.execute("INSERT INTO entries VALUES (?,?,?,?,?,NULL,0,'pending',?,?)",
                             (ident, self.identity, day, category, amount, now, now))
        return Debit(self, ident, amount, day)

    def _account_pass_activation(self, database, day):
        rows = database.execute("""SELECT id,day,reserved,created FROM entries
            WHERE identity=? AND category='pass' AND state='pending' AND spent IS NULL
              AND income=0 AND day<=? AND reserved BETWEEN 1 AND ?""",
            (self.identity, day, PASS_ACTIVATION_ACCOUNT_MAX)).fetchall()
        if not rows:
            return False
        role = self.account["primary_role"]
        from pass_unlock import pending_activation_accounting
        proof = pending_activation_accounting((role["rid"], role["srv_id"]), rows, self.clock())
        if proof is None:
            return False
        ident, amount, digest = proof
        now = int(time.time())
        database.execute("INSERT INTO resolution_audit VALUES (?,?,?,?,?,?,?)",
                         (ident, self.identity, "pending", "accounted", amount,
                          PASS_ACTIVATION_AUDIT_PREFIX + digest, now))
        database.execute("""UPDATE entries SET state='accounted',spent=reserved,updated=?
            WHERE id=? AND identity=? AND state='pending'""", (now, ident, self.identity))
        return True

    def account_pass_activation(self):
        with self.database() as database:
            return self._account_pass_activation(database, self.day())

    def account_small_pending(self):
        """Reserve the maximum for small uncertain debits without discarding evidence."""
        with self.database() as database:
            database.execute("""CREATE TABLE IF NOT EXISTS resolution_audit (
                entry_id TEXT PRIMARY KEY, identity TEXT NOT NULL, original_state TEXT NOT NULL,
                resolution TEXT NOT NULL, reserved INTEGER NOT NULL, evidence TEXT NOT NULL,
                created INTEGER NOT NULL)""")
            rows = database.execute("""SELECT id,reserved FROM entries
                WHERE identity=? AND state='pending' AND reserved BETWEEN 1 AND ?""",
                (self.identity, AUTO_ACCOUNT_MAX)).fetchall()
            now = int(time.time())
            for ident, amount in rows:
                database.execute("INSERT INTO resolution_audit VALUES (?,?,?,?,?,?,?)",
                                 (ident, self.identity, "pending", "accounted", amount,
                                  "用户授权小额待核实扣款按上限自动记账", now))
                database.execute("""UPDATE entries SET state='accounted',spent=?,updated=?
                    WHERE id=? AND identity=? AND state='pending'""",
                    (amount, now, ident, self.identity))
        return len(rows)

    def summary(self):
        with self.database() as database:
            rows = database.execute("""SELECT day,category,reserved,spent,income,state
                FROM entries WHERE identity=? ORDER BY created,id""", (self.identity,)).fetchall()
        day = self.day()
        return {"day": day, "spent": sum(row[3] or 0 for row in rows
                                         if row[0] == day and row[5] in ("confirmed", "accounted")),
                "accounted": sum(row[3] or 0 for row in rows
                                 if row[0] == day and row[5] == "accounted"),
                "income": sum(row[4] for row in rows if row[0] == day and row[5] == "confirmed"),
                "pending": sum(row[2] for row in rows if row[5] == "pending"),
                "categories": {key: sum(row[3] or 0 for row in rows
                                        if row[0] == day and row[1] == key
                                        and row[5] in ("confirmed", "accounted"))
                               for key in CATEGORIES}}

    def _dispatch_table(self, database):
        database.execute("""CREATE TABLE IF NOT EXISTS dispatch_rewards (
            identity TEXT NOT NULL, order_key TEXT NOT NULL, day INTEGER NOT NULL,
            diamonds INTEGER, state TEXT NOT NULL,
            PRIMARY KEY(identity, order_key))""")

    def dispatch_prepare(self, orders, rules):
        """Record expected rewards before claiming; amounts are configuration, not balance."""
        day = self.day()
        prepared = {}
        with self.database() as database:
            self._dispatch_table(database)
            for order in orders:
                key = hashlib.sha256(json.dumps(
                    [order["order_id"], order["order_bid"], order["end_time"]],
                    separators=(",", ":")).encode()).hexdigest()
                config = rules.get(str(order["order_bid"]))
                awards = config.get("award") if isinstance(config, dict) else None
                valid = isinstance(awards, list) and all(
                    isinstance(item, (list, tuple)) and len(item) == 2
                    and type(item[0]) is int and type(item[1]) is int and item[1] >= 0
                    for item in awards)
                amount = sum(item[1] for item in awards if item[0] == 3) if valid else None
                database.execute("""INSERT OR IGNORE INTO dispatch_rewards
                    (identity,order_key,day,diamonds,state) VALUES (?,?,?,?,'pending')""",
                    (self.identity, key, day, amount))
                prepared[order["order_id"]] = key
        return prepared

    def dispatch_confirm(self, prepared, claimed):
        with self.database() as database:
            self._dispatch_table(database)
            for oid in claimed:
                database.execute("""UPDATE dispatch_rewards SET state='confirmed'
                    WHERE identity=? AND order_key=?""", (self.identity, prepared[oid]))

    def dispatch_assigned(self, order, rules):
        prepared = self.dispatch_prepare([order], rules)
        with self.database() as database:
            self._dispatch_table(database)
            database.execute("""UPDATE dispatch_rewards SET state='assigned'
                WHERE identity=? AND order_key=? AND state='pending'""",
                (self.identity, prepared[order["order_id"]]))

    def dispatch_summary(self):
        with closing(sqlite3.connect(self.path.resolve().as_uri() + "?mode=ro", uri=True)) as database:
            tables = {row[0] for row in database.execute(
                "SELECT name FROM sqlite_master WHERE type='table'")}
            rows = (database.execute("""SELECT day,diamonds,state FROM dispatch_rewards
                WHERE identity=?""", (self.identity,)).fetchall()
                    if "dispatch_rewards" in tables else [])
            expenses = (database.execute("""SELECT spent,state FROM entries
                WHERE identity=? AND category='dispatch'""", (self.identity,)).fetchall()
                        if "entries" in tables else [])
        day = self.day()
        return {
            "today_reward": sum(amount or 0 for date, amount, state in rows
                                if date == day and state == "confirmed"),
            "reward": sum(amount or 0 for _, amount, state in rows if state == "confirmed"),
            "orders": sum(state == "confirmed" for _, _, state in rows),
            "expected": sum(amount or 0 for _, amount, state in rows
                            if state in ("assigned", "confirmed")),
            "assigned": sum(state == "assigned" for _, _, state in rows),
            "uncertain": sum(state == "pending" or amount is None for _, amount, state in rows),
            "spent": sum(amount or 0 for amount, state in expenses if state == "confirmed"),
            "accounted": sum(amount or 0 for amount, state in expenses if state == "accounted"),
            "pending": sum(state == "pending" for _, state in expenses),
        }

    def account_pending_at_maximum(self, ident, category, amount, day, evidence):
        """Keep an uncertain debit as a conservative budget charge, with an audit."""
        if (not isinstance(ident, str) or not ident or category not in CATEGORIES
                or type(amount) is not int or amount <= 0 or type(day) is not int
                or not isinstance(evidence, str) or not evidence.strip()):
            raise BudgetError("待核实扣款的身份或核查依据无效")
        with self.database() as database:
            row = database.execute("""SELECT identity, day, category, reserved, spent, income, state
                FROM entries WHERE id=?""", (ident,)).fetchone()
            if row != (self.identity, day, category, amount, None, 0, "pending"):
                raise BudgetError("待核实扣款已变化，未处理")
            database.execute("""CREATE TABLE IF NOT EXISTS resolution_audit (
                entry_id TEXT PRIMARY KEY, identity TEXT NOT NULL, original_state TEXT NOT NULL,
                resolution TEXT NOT NULL, reserved INTEGER NOT NULL, evidence TEXT NOT NULL,
                created INTEGER NOT NULL)""")
            now = int(time.time())
            database.execute("INSERT INTO resolution_audit VALUES (?,?,?,?,?,?,?)",
                             (ident, self.identity, "pending", "accounted", amount, evidence, now))
            cursor = database.execute("""UPDATE entries SET state='accounted',spent=?,updated=?
                WHERE id=? AND identity=? AND state='pending'""",
                (amount, now, ident, self.identity))
            if cursor.rowcount != 1:
                raise BudgetError("待核实扣款已变化，未处理")


class Debit:
    def __init__(self, gate=None, ident=None, amount=0, day=None):
        self.gate, self.ident, self.amount, self.day = gate, ident, amount, day
        self.attempted, self.finished = False, False

    def sent(self):
        if self.finished or self.attempted:
            raise BudgetError("付费操作不能重复发送")
        if self.gate is not None and self.gate.day() != self.day:
            raise BudgetError("付费操作已跨日，未发送")
        self.attempted = True

    def confirm(self, spent, income=0):
        if (self.finished or not self.attempted or type(spent) is not int
                or not 0 <= spent <= self.amount or type(income) is not int or income < 0):
            raise BudgetError("钻石实际支出或奖励记录无效，保留待核实")
        self._finish("confirmed", spent, income)

    def reward(self, income):
        if not self.finished or type(income) is not int or income < 0:
            raise BudgetError("钻石奖励尚未独立确认")
        if self.gate is not None:
            with self.gate.database() as database:
                cursor = database.execute("""UPDATE entries SET income=?,updated=?
                    WHERE id=? AND identity=? AND state='confirmed' AND income=0""",
                    (income, int(time.time()), self.ident, self.gate.identity))
                if cursor.rowcount != 1:
                    raise BudgetError("钻石奖励记录已变化，未覆盖")

    def _finish(self, state, spent=None, income=0):
        if self.gate is not None:
            with self.gate.database() as database:
                cursor = database.execute("""UPDATE entries SET state=?,spent=?,income=?,updated=?
                    WHERE id=? AND identity=? AND state='pending'""",
                    (state, spent, income, int(time.time()), self.ident, self.gate.identity))
                if cursor.rowcount != 1:
                    raise BudgetError("钻石账本记录已变化，未覆盖")
        self.finished = True


@contextmanager
def spending(client, category, amount, balance, *, unlimited=False,
             allow_accounted_quickbattle=False):
    gate = getattr(client, "_budget_gate", None)
    if getattr(client, "_requires_budget", False) and gate is None:
        raise BudgetError("钻石预算未就绪，未执行付费操作")
    debit = (gate.begin(category, amount, balance, unlimited=unlimited,
                        allow_accounted_quickbattle=allow_accounted_quickbattle)
             if gate is not None and amount else Debit(amount=amount))
    debit.commands, debit.thread, debit.used = CATEGORY_COMMANDS[category], threading.get_ident(), False
    previous = getattr(client, "_budget_debit", None)
    client._budget_debit = debit
    try:
        yield debit
    finally:
        client._budget_debit = previous
        # A crash after reservation deliberately leaves pending, even before send.
        if not debit.attempted and not debit.finished:
            debit._finish("cancelled")
        elif (debit.attempted and not debit.finished and gate is not None
              and amount <= AUTO_ACCOUNT_MAX):
            gate.account_pending_at_maximum(
                debit.ident, category, amount, debit.day,
                "用户授权小额待核实扣款按上限自动记账")


def check_wire(client, command, body=None):
    if not getattr(client, "_requires_budget", False):
        return
    if command == 13004:
        permit = getattr(client, "_quick_battle_permit", None)
        if (body not in (None, b"") or not isinstance(permit, dict)
                or permit.get("thread") != threading.get_ident()
                or permit.get("socket") is not getattr(client, "sock", None)
                or permit.get("used") or permit.get("mode") not in ("free", "item", "paid")):
            raise BudgetError("快速作戰缺少当前单次许可，未发送")
        permit["used"] = True
        if permit["mode"] != "paid":
            return
    elif command == 13032:
        from stonedun_runtime import state, load_rules
        fields = client.codec.send["13032"]
        values, consumed = client.codec.dec_fields(fields, body or b"")
        rules = load_rules()
        if consumed != len(body or b""):
            raise BudgetError("副本扫荡请求无效")
        if str(values["id"]) not in rules["types"]["6"]["stages"]:
            return
        value = next((body if isinstance(body, dict) else client.codec.decode(code, body)
                      for code, body in reversed(client.frames) if code == 13030), None)
        current = state(client.codec, value, rules)
        star = next((row for row in current["list"] if row["type"] == 6), None)
        if star is None:
            raise BudgetError("星神副本次数未确认")
        if star["day_num"] < rules["free"]:
            return
    elif command not in GUARDED_COMMANDS:
        return
    debit = getattr(client, "_budget_debit", None)
    if (getattr(client, "_budget_gate", None) is None or debit is None
            or debit.thread != threading.get_ident() or not debit.attempted or debit.finished
            or debit.used or command not in debit.commands):
        raise BudgetError("此付费入口缺少单次预算许可，未发送")
    debit.used = True
