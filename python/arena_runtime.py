"""Arena actions and verified settlements, shared by registered/fast tasks."""

import threading
import time
import sqlite3
from pathlib import Path
from contextlib import contextmanager

from paths import APP_DIR

DAILY_WINS_DB = Path(APP_DIR) / "arena_daily_wins.sqlite3"


class DailyWins:
    """Persist confirmed wins and an unresolved battle for one role and server day."""
    def __init__(self, role, day, baseline):
        if (not isinstance(role, dict) or type(role.get("rid")) is not int
                or role["rid"] <= 0 or not isinstance(role.get("srv_id"), str)
                or not role["srv_id"] or type(day) is not int or day < 0):
            raise ValueError("竞技场每日胜场缺少角色或服务器日期")
        self.rid, self.server, self.day = role["rid"], role["srv_id"], day
        with self._connection() as db:
            db.execute("INSERT OR IGNORE INTO daily_wins VALUES (?, ?, ?, ?, 0)",
                       (self.rid, self.server, day, baseline))
            db.execute("UPDATE daily_wins SET wins=MAX(wins, ?) WHERE rid=? AND server=? AND day=? AND pending=0",
                       (baseline, self.rid, self.server, day))

    @contextmanager
    def _connection(self):
        db = sqlite3.connect(str(DAILY_WINS_DB), timeout=10)
        try:
            db.execute("PRAGMA synchronous=FULL")
            db.execute("""CREATE TABLE IF NOT EXISTS daily_wins
                (rid INTEGER NOT NULL, server TEXT NOT NULL, day INTEGER NOT NULL,
                 wins INTEGER NOT NULL, pending INTEGER NOT NULL,
                 PRIMARY KEY (rid, server, day))""")
            with db:
                yield db
        finally:
            db.close()

    def state(self):
        with self._connection() as db:
            return db.execute("SELECT wins,pending FROM daily_wins WHERE rid=? AND server=? AND day=?",
                              (self.rid, self.server, self.day)).fetchone()

    def reserve(self, goal):
        with self._connection() as db:
            result = db.execute("UPDATE daily_wins SET pending=1 WHERE rid=? AND server=? AND day=? "
                                "AND pending=0 AND wins<?",
                                (self.rid, self.server, self.day, goal))
            if result.rowcount != 1:
                raise ValueError("竞技场胜场已达标或有未确认战斗，未重复挑战")

    def settle(self, won):
        with self._connection() as db:
            result = db.execute("UPDATE daily_wins SET wins=wins+?,pending=0 "
                                "WHERE rid=? AND server=? AND day=? AND pending=1",
                                (int(won), self.rid, self.server, self.day))
            if result.rowcount != 1:
                raise ValueError("竞技场胜场记录已变化")


def _valid(data):
    return (isinstance(data, dict) and not data.get("_dec_err")
            and not data.get("_trailing"))


def _count(data, key):
    value = data.get(key)
    if type(value) is not int or value < 0:
        raise ValueError(f"竞技场字段 {key} 无效")
    return value


def run_arena(r, log=None, target_wins=5, max_fights=12, dry=False,
              pick_lowest=True, max_buy=0, stop=None, target_fights=None,
              daily_only=False, pick=None, allow_skip=True, daily_five=False, retry_busy=False):
    """A single bounded run; acceptance never counts as a battle or a win."""
    log = log or (lambda _: None)
    stopped = stop or (lambda: False)
    out = {"ok": False, "idle": False, "fights": 0, "completed": 0,
           "wins": 0, "bought": 0, "refreshed": 0, "before": None, "after": None,
           "claimed": [], "gold": 0, "msg": ""}

    def finish(message, ok=False, idle=False):
        out.update(ok=ok, idle=idle, msg=message)
        log("  " + message)
        return out

    def check_stop():
        if stopped():
            raise InterruptedError("竞技场已停止；未重发挑战或退出战斗")

    def request(command, values=None, secs=8):
        check_stop()
        data = r.send(command, values or {}, secs=secs)
        check_stop()
        if not _valid(data):
            raise ValueError(f"竞技场 {command} 回包未确认；未重发")
        return data

    def daily():
        data = request(10400)
        rows = data.get("quest_list")
        if not isinstance(rows, list):
            raise ValueError("竞技场日常列表无效")
        matches = [row for row in rows if isinstance(row, dict) and row.get("id") == 90005]
        if len(matches) != 1:
            raise ValueError("竞技场日常状态未确认")
        row = matches[0]
        if type(row.get("finish")) is not int or row["finish"] not in (0, 1, 2):
            raise ValueError("竞技场日常完成状态无效")
        return row

    def ticket_count():
        cli = getattr(r, "cli", None)
        frames = getattr(cli, "frames", None)
        if not isinstance(frames, list):
            raise ValueError("竞技场挑战券缺少可关联的背包帧")
        socket = getattr(cli, "sock", None)
        after = len(frames)
        reply = request(10500, secs=9)
        if (r.cli is not cli or getattr(cli, "sock", None) is not socket
                or getattr(cli, "_transport_err", None)):
            raise ValueError("竞技场挑战券查询连接已变化，未使用部分背包")
        from query_runtime import bag_snapshot_rows, merge_bag_reply
        pages = []
        for command, body in frames[after:]:
            if command not in (10500, 10504):
                continue
            page = body if isinstance(body, dict) else cli.codec.decode(command, body)
            pages.append((command, page))
        merged = merge_bag_reply(10500, pages) if pages else reply
        if merged != reply:
            raise ValueError("竞技场挑战券完整背包与本次分包不匹配")
        return sum(row["quantity"] for row in bag_snapshot_rows(merged) if row["base_id"] == 10103)

    def opponent_list():
        opponents = request(20201, secs=9).get("f_list")
        if not isinstance(opponents, list):
            raise ValueError("竞技场对手列表无效")
        for opponent in opponents:
            if (not isinstance(opponent, dict) or _count(opponent, "rid") == 0
                    or not isinstance(opponent.get("srv_id"), str)):
                raise ValueError("竞技场对手身份无效")
            # The original client passes an empty server unchanged for robots.
            _count(opponent, "power")
        return opponents

    try:
        check_stop()
        if type(daily_five) is not bool or type(retry_busy) is not bool:
            raise ValueError("竞技场每日胜场开关无效")
        wins_goal = max(0, int(target_wins))
        fight_goal = None if target_fights is None else max(0, int(target_fights))
        limit = max(0, int(max_fights))
        buy_limit = max(0, int(max_buy))
        strategy = pick or ("weakest" if pick_lowest else "first")
        if strategy not in ("weakest", "highest", "first"):
            raise ValueError("竞技场选对手策略无效")
        current = daily()
        out["before"] = out["after"] = current
        ledger = None
        if daily_five and not dry:
            progress = current.get("progress")
            if not isinstance(progress, list) or len(progress) > 1:
                raise ValueError("竞技场日常胜场进度无效")
            baseline = 0
            if progress:
                entry = progress[0]
                if not isinstance(entry, dict) or type(entry.get("value")) is not int or entry["value"] < 0:
                    raise ValueError("竞技场日常胜场进度无效")
            bot = getattr(r, "bot", None) or getattr(r, "_bot", None)
            now = r.cli.now()
            if type(now) is not int or not 1600000000 <= now <= 4102444800:
                raise ValueError("竞技场服务器日期未确认")
            ledger = DailyWins(getattr(bot, "role", None), (now + 28800) // 86400, baseline)
            total, pending = ledger.state()
            out["dailyWinsBefore"] = out["dailyWins"] = total
            if pending:
                return finish("竞技场有未确认的当日战斗，未重复挑战")
            if total >= wins_goal:
                return finish(f"竞技场今日已确认 {total} 胜", True, True)
        if daily_only and current["finish"] in (1, 2):
            return finish("竞技场日常已达标；未发起新挑战", True, True)
        if dry:
            return finish("预览：未挑战、购买、刷新对手或领取盛典奖励", True)
        if (fight_goal == 0 or (fight_goal is None and wins_goal == 0)):
            return finish("竞技场目标为零；未发起挑战", True, True)
        if limit == 0:
            return finish("竞技场挑战上限为零；未发起挑战", True, True)

        state = request(20030)
        if type(state.get("is_in_combat")) is not int or state["is_in_combat"] != 0:
            return finish("竞技场起战前未确认为空闲；未挑战或退出当前战斗")
        history = request(20208)
        had = _count(history, "had_combat_num")
        bot = getattr(r, "bot", None) or getattr(r, "_bot", None)
        if bot is None or not callable(getattr(bot, "fight", None)):
            raise ValueError("竞技场缺少实际战斗结算读取器")
        seen = set()
        while out["fights"] < limit:
            check_stop()
            info = request(20200)
            free = _count(info, "can_combat_num")
            tickets = None
            if free == 0:
                tickets = ticket_count()
                if tickets == 0:
                    if out["bought"] >= buy_limit:
                        return finish(
                            f"竞技场免费次数和挑战券已用完；已结算 {out['completed']} 场",
                            ok=out["fights"] == 0 and ledger is None,
                            idle=out["fights"] == 0 and ledger is None)
                    old_buys = _count(info, "buy_combat_num")
                    bought = request(20207, {"num": 1}, secs=9)
                    if type(bought.get("code")) is not int or bought["code"] != 1:
                        return finish("竞技场购买未确认；未重发或挑战")
                    out["bought"] += 1
                    updated = request(20200)
                    new_free = _count(updated, "can_combat_num")
                    new_tickets = ticket_count()
                    if (_count(updated, "buy_combat_num") <= old_buys
                            or new_free + new_tickets <= 0):
                        return finish("竞技场购买后次数未独立确认；未重发或挑战")
            opponents = opponent_list()
            if not opponents:
                return finish("竞技场没有可挑战对手", ok=out["fights"] == 0,
                              idle=out["fights"] == 0)
            candidates = [row for row in opponents if (row["rid"], row["srv_id"]) not in seen]
            if not candidates:
                # The original client gates refresh on server ref_time (3s CD).
                refresh_at = _count(info, "ref_time")
                now = getattr(r.cli, "now", None)
                if not callable(now):
                    raise ValueError("竞技场刷新冷却时间未确认")
                cooldown = refresh_at - now()
                if cooldown > 20:
                    return finish("竞技场刷新仍在冷却；未刷新或重复挑战")
                end = time.monotonic() + max(0, cooldown)
                while time.monotonic() < end:
                    check_stop()
                    threading.Event().wait(max(0, min(0.1, end - time.monotonic())))
                refreshed = request(20206)
                if type(refreshed.get("code")) is not int or refreshed["code"] != 1:
                    return finish("竞技场刷新未确认；未重发或挑战")
                out["refreshed"] += 1
                candidates = opponent_list()
                if not candidates:
                    return finish("竞技场刷新后没有对手；未重复刷新")
                seen.clear()
            if strategy == "first":
                target = candidates[0]
            else:
                choose = max if strategy == "highest" else min
                target = choose(candidates, key=lambda row: row["power"])
            cli = r.cli
            if not isinstance(getattr(cli, "frames", None), list) or bot.cli is not cli:
                raise ValueError("竞技场战斗帧来源未确认")
            check_stop()
            after = len(cli.frames)
            if ledger:
                ledger.reserve(wins_goal)
            out["fights"] += 1
            accepted = request(20203, {"rid": target["rid"], "srv_id": target["srv_id"],
                                     "is_auto": int(bool(allow_skip) and had >= 1)}, secs=12)
            out["lastChallenge"] = {"target": {"rid": target["rid"], "srv_id": target["srv_id"]},
                                    "reply": accepted}
            if type(accepted.get("code")) is not int or accepted["code"] != 1:
                if ledger and type(accepted.get("code")) is int and accepted["code"] == 0:
                    ledger.settle(False)
                if (retry_busy and accepted == {"code": 0, "msg": "該玩家正忙著其他挑戰，請稍後再試"}
                        and request(20030) == {"is_in_combat": 0}
                        and _count(request(20208), "had_combat_num") == had
                        and daily() == current
                        and _count(request(20200), "can_combat_num") == free
                        and (tickets is None or tickets > 0 and ticket_count() == tickets)):
                    seen.add((target["rid"], target["srv_id"]))
                    out["busyRejected"] = out.get("busyRejected", 0) + 1
                    continue
                return finish("竞技场挑战被拒绝或未确认；未换对手、重试或切换模式")
            check_stop()
            settlement = bot.fight({20210, 20006}, deadline=90, tag="竞技场",
                                    after=after, combat_type=2, stop=stopped,
                                    idle_timeout=20)
            check_stop()
            if (not _valid(settlement) or type(settlement.get("result")) is not int
                    or settlement["result"] not in (0, 1, 2)):
                return finish("竞技场实际结算未确认；受理不算胜场，未再次挑战")
            out["completed"] += 1
            out["wins"] += int(settlement["result"] == 1)
            if ledger:
                ledger.settle(settlement["result"] == 1)
                out["dailyWins"] = ledger.state()[0]
            seen.add((target["rid"], target["srv_id"]))
            # The original arena result handler requests fresh personal data.
            request(20200)
            current = daily()
            out["after"] = current
            log(f"  竞技场已结算 {out['completed']} 场，胜 {out['wins']} 场")
            if daily_only and current["finish"] in (1, 2):
                return finish("竞技场日常已独立确认达标", True)
            if ((ledger and out["dailyWins"] >= wins_goal)
                    or (not ledger and fight_goal is not None and out["completed"] >= fight_goal)
                    or (not ledger and fight_goal is None and out["wins"] >= wins_goal)):
                return finish(f"竞技场已结算 {out['completed']} 场，胜 {out['wins']} 场", True)
            # Never enable skipping from acceptance or an assumed local count.
            had = _count(request(20208), "had_combat_num")
        return finish(f"竞技场达到本次挑战上限；结算 {out['completed']} 场，"
                      f"胜 {out['wins']} 场，目标未满")
    except InterruptedError as error:
        return finish(str(error))
    except Exception as error:
        # Do not stringify arbitrary transport exceptions containing account data.
        message = str(error) if isinstance(error, ValueError) else type(error).__name__
        return finish(f"竞技场未完成：{message}；未重复消耗请求")
