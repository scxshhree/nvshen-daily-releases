"""Native room lifecycle; only independently observed progress counts."""

from copy import deepcopy
from collections import Counter
import json
from pathlib import Path
import time

from paths import res_path
from query_runtime import validate_fields, merge_partner_groups, partner_reply_groups

MONSTERS = frozenset((2, 5, 17, 18, 19))
PUSH_ONLY = frozenset((20621, 20623, 20627, 20628, 20630, 20631))


def load_rules():
    value = json.loads(Path(res_path("labyrinth_cfg.json")).read_text(encoding="utf-8"))
    if (value.get("schema") != 1 or len(value.get("events", {})) != 2003
            or len(value.get("floors", {})) != 100 or len(value.get("questions", {})) != 435
            or len(value.get("npcs", {})) != 200):
        raise ValueError("隕落迷宮原生配置缺失或版本改变")
    for key, row in value["events"].items():
        if (type(row.get("id")) is not int or str(row["id"]) != key
                or type(row.get("type")) is not int or not 0 <= row["type"] <= 20
                or type(row.get("autoOpen")) is not int or row["autoOpen"] not in (0, 1)
                or not isinstance(row.get("cost"), list) or not isinstance(row.get("handle"), list)):
            raise ValueError("隕落迷宮原生事件配置无效")
    return value


class Session:
    """Use the outer mode guard for every send, receive and state transition."""

    def __init__(self, guarded, base, out, log, options=None):
        self.r, self.client, self.base = guarded, guarded.client, deepcopy(base)
        self.out, self.log, self.rules = out, log, load_rules()
        self.records = out.setdefault("actions", [])
        self.options = dict(mora_bet=4, mora_fist=1, answer_try=True,
                            open_chests=True, claim_box=True, advance=True)
        if options:
            self.options.update(options)
        for key in ("answer_try", "open_chests", "claim_box", "advance"):
            if type(self.options[key]) is not bool:
                raise ValueError("隕落迷宮事件开关无效")
        if (type(self.options["mora_bet"]) is not int or not 0 <= self.options["mora_bet"] <= 4
                or type(self.options["mora_fist"]) is not int or not 1 <= self.options["mora_fist"] <= 3):
            raise ValueError("隕落迷宮猜拳档位或出拳无效")
        if not isinstance(getattr(self.client, "frames", None), list):
            raise ValueError("隕落迷宮缺少可关联的本次推送窗口")

    def typed(self, command, value):
        validate_fields(self.client.codec.recv[str(command)], value)
        return deepcopy(value)

    def query(self, command, body=None):
        if command in PUSH_ONLY or str(command) not in self.client.codec.send:
            raise ValueError("隕落迷宮禁止把服务端推送当查询发送")
        return self.typed(command, self.r.send(command, body or {}, secs=6))

    def current(self, *, same_floor=True):
        from daily_plus import labyrinth_base
        value = labyrinth_base(self.query(20600))
        if (any(value[key] != self.base[key] for key in ("start_time", "end_time"))
                or same_floor and (value["id"], value["map_id"]) != (self.base["id"], self.base["map_id"])
                or same_floor and value["pass_num"] < self.base["pass_num"]
                or value["pass_id"] < self.base["pass_id"]):
            raise ValueError("隕落迷宮周期或楼层已变化，未混用进度")
        now = self.client.now()
        if value["start_time"] > now or value["end_time"] and now >= value["end_time"]:
            raise ValueError("隕落迷宮本轮已关闭，未继续操作")
        return value

    def rooms(self):
        rows = self.query(20602)["room_list"]
        seen = set()
        for row in rows:
            if (not row["id"] or row["id"] in seen or row["status"] not in (0, 1, 2, 3)
                    or row["lock"] not in (0, 1)
                    or row["status"] == 2 and str(row["evt_id"]) not in self.rules["events"]):
                raise ValueError("隕落迷宮房间身份、状态或事件未确认")
            seen.add(row["id"])
        if not rows:
            raise ValueError("隕落迷宮当前完整房间列表为空，未判定完成")
        return sorted(rows, key=lambda row: row["id"])

    def team(self):
        value = self.query(20604)
        rows = value["partners"]
        ids, bids = set(), set()
        if len(rows) > 5:
            raise ValueError("隕落迷宮本轮伙伴超过原生容量")
        for row in rows:
            if (not row["partner_id"] or not row["bid"] or row["partner_id"] in ids
                    or row["bid"] in bids or row["hp"] <= 0):
                raise ValueError("隕落迷宮本轮伙伴身份或生命值未确认")
            ids.add(row["partner_id"])
            bids.add(row["bid"])
        if rows and value["id"] and value["id"] not in ids:
            raise ValueError("隕落迷宮当前出战伙伴不在本轮队伍")
        return value

    def ensure_team(self):
        team = self.team()
        if team["partners"]:
            return team
        cursor = len(self.client.frames)
        value = self.query(11000)
        groups = partner_reply_groups(self.client, 11000, self.client.frames[cursor:], value)
        bag = merge_partner_groups(groups, strict=True)
        heroes = sorted(bag["partners"], key=lambda row: (
            -row["star"], -row["power"], -row["lev"], row["partner_id"]))
        selected, bids = [], set()
        for hero in heroes:
            if hero.get("end_time", 0) or hero["bid"] in bids:
                continue
            selected.append({"id": hero["partner_id"]})
            bids.add(hero["bid"])
            if len(selected) == 5:
                break
        if not selected:
            raise ValueError("隕落迷宮没有可选择的非共鸣伙伴，未开启本轮")
        if self.current() != self.base or self.team()["partners"]:
            raise ValueError("隕落迷宮选队前状态已变化，未覆盖本轮队伍")
        record = self.write(20605, {"plist": selected})
        if record["reply"]["code"] != 1:
            raise ValueError("隕落迷宮选队未确认，未重发")
        from daily_plus import labyrinth_base
        fresh = labyrinth_base(self.query(20600))
        now = self.client.now()
        if (not fresh['start_time'] <= now < fresh['end_time']
                or fresh['is_all_finish'] or str(fresh['id']) not in self.rules['floors']
                or fresh['pass_id'] != self.base['pass_id']):
            if (fresh['start_time'], fresh['end_time']) != (self.base['start_time'], self.base['end_time']):
                raise ValueError('隕落迷宮选队后的新周期身份未确认')
            fresh = self.current(same_floor=False)
        team = self.team()
        if {row["partner_id"] for row in team["partners"]} != {row["id"] for row in selected}:
            raise ValueError("隕落迷宮选队后名单未独立确认，未重发")
        if fresh["is_all_finish"] or str(fresh["id"]) not in self.rules["floors"]:
            raise ValueError("隕落迷宮选队后楼层未确认")
        record["confirmed"] = True
        self.base = fresh
        return team

    def write(self, command, body):
        self.r.check()
        validate_fields(self.client.codec.send[str(command)], body)
        record = {"command": command, "request": deepcopy(body), "confirmed": False}
        self.records.append(record)
        record["cursor"] = len(self.client.frames)
        record["reply"] = self.query(command, body)
        return record

    def push(self, cursor, command, *, predicate=lambda _: True, timeout=8):
        index, deadline = cursor, time.monotonic() + timeout
        while True:
            self.r.check()
            batch = self.client.frames[index:]
            index += len(batch)
            for code, raw in batch:
                self.r.check()
                if code != command:
                    continue
                value = self.typed(code, raw if isinstance(raw, dict)
                                   else self.client.codec.decode(code, raw))
                if predicate(value):
                    return value
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise ValueError("隕落迷宮本次事件推送未确认，未重发")
            self.r.call(self.client.pump, seconds=min(0.25, remaining),
                        until=lambda code: code == command)

    def event(self, room, action=1, ext=None):
        record = self.write(20620, {"room_id": room["id"], "action": action,
                                   "ext_list": ext or []})
        ack = record["reply"]
        if (ack["room_id"] != room["id"] or ack["action"] != action
                or ack["code"] not in (1, 2)):
            raise ValueError("隕落迷宮事件应答未确认或身份不符，未重发")
        return record

    def fresh_room(self, room):
        current = self.current()
        if current != self.base:
            raise ValueError("隕落迷宮操作前进度已变化，未继续使用旧事件")
        found = next((row for row in self.rooms() if row["id"] == room["id"]), None)
        if found != room:
            raise ValueError("隕落迷宮操作前房间已变化，未使用旧选项")

    def completed_room_matches(self, room, found, fresh):
        if found is None or found['status'] != 3:
            return False
        if found['evt_id'] == room['evt_id']:
            return True
        return (self.rules['events'].get(str(room['evt_id']), {}).get('type') in MONSTERS
                and self.rules['events'].get(str(found['evt_id']), {}).get('type') == 9
                and not self.base['is_kill_boss'] and fresh['is_kill_boss'] == 1)

    def completed(self, room, record, *, portal=False):
        fresh = self.current(same_floor=not portal)
        if portal:
            if fresh["id"] != self.base["id"] + 1:
                raise ValueError("隕落迷宮下一层未独立确认，未重发")
            self.out["floors"] += 1
        else:
            found = next((row for row in self.rooms() if row["id"] == room["id"]), None)
            if not self.completed_room_matches(room, found, fresh):
                raise ValueError("隕落迷宮房间尚未完成或事件变化，未计成功或重发")
            self.out["rooms"] += 1
        record.update(confirmed=True, before=deepcopy(self.base), after=deepcopy(fresh))
        self.base = fresh
        self.out["after"] = deepcopy(fresh)

    def battle(self, room, record):
        import battle_modes as BM
        outer = self

        class Transport:
            def __getattr__(self, name):
                return getattr(outer.client, name)

            def send(self, command, body):
                outer.r.check()
                if command not in (20001, 20028, 20019, 20005, 10958):
                    raise ValueError("隕落迷宮战斗未允许额外跳过、退出或连续挑战")
                return outer.r.call(outer.client.send, command, body, command=command)

            def pump(self, **kwargs):
                return outer.r.call(outer.client.pump, **kwargs)

        bot = BM.Bot.__new__(BM.Bot)
        bot.cli, bot.log, bot.settle = Transport(), self.log, []
        self.r.check()
        settled = bot.fight({20006}, after=record["cursor"], combat_type=6,
                            deadline=90, idle_timeout=20, stop=lambda: (self.r.check() or False))
        self.r.check()
        settled = self.typed(20006, settled)
        record["settlement"] = settled
        if settled["combat_type"] != 6 or settled["room_id"] not in (0, room["id"]):
            raise ValueError("隕落迷宮战斗结算房间不符，未计成功")
        if settled["result"] != 1:
            raise ValueError(f"隕落迷宮第{self.base['id']}层第{room['id']}房战斗未获胜，保留进度且不自动重打")
        if settled['room_id'] == 0:
            fresh = self.current()
            after = next((row for row in self.rooms() if row['id'] == room['id']), None)
            if not self.completed_room_matches(room, after, fresh):
                raise ValueError('隕落迷宮通用结算缺房号且目标房间未独立完成')
            record['roomSettledByReadback'] = after
        if self.query(20030)["is_in_combat"] != 0:
            raise ValueError("隕落迷宮战斗锁未解除，未继续")

    def handle(self, room):
        config = self.rules["events"].get(str(room["evt_id"]))
        if not config:
            raise ValueError("隕落迷宮当前事件不在原生配置，未猜测协议")
        kind = config["type"]
        if kind == 9:
            if room["status"] != 3 or str(self.base["id"] + 1) not in self.rules["floors"]:
                return False
            self.fresh_room(room)
            record = self.event(room)
            self.completed(room, record, portal=True)
            return True
        if room["status"] != 2:
            return False
        if kind == 3:
            if self.options["mora_bet"] == 0:
                self.pending(room, "猜拳已关闭")
                self.out["pending"][-1]["optionalMora"] = True
                return False
            return self.paid_event(room, config, guessing=True)
        if kind == 4 and config["cost"]:
            if self.options["open_chests"]:
                return self.paid_event(room, config)
            self.out["pending"].append({"floor": self.base["id"], "room": room["id"],
                                        "reason": "道具宝箱已关闭，未消耗钥匙"})
            return False
        if kind in (6, 13):
            self.fresh_room(room)
            detail = self.event(room, action=0)
            npc = self.push(detail["cursor"], 20627, predicate=lambda value: value["evt_id"] == room["evt_id"])
            choices = self.rules["npcs"].get(str(npc["evt_id"]), {}).get(str(npc["id"]))
            if not choices:
                raise ValueError("隕落迷宮本次对话选项未在原生配置中")
            free = [(index, row) for index, row in enumerate(choices, 1) if not row["lose"]]
            if not free:
                self.out["pending"].append({"floor": self.base["id"], "room": room["id"],
                                            "reason": "对话无免费选项，未消费"})
                return False
            detail["confirmed"] = True
            self.fresh_room(room)
            record = self.event(room, ext=[{"type": 1, "val": free[0][0]}])
            record["resultPush"] = self.push(record["cursor"], 20628)
        elif kind == 7:
            if not self.options["answer_try"]:
                self.pending(room, "自动答题已关闭")
                return False
            return self.answer(room)
        elif kind == 14:
            self.fresh_room(room)
            record = self.event(room, action=0)
            record["shop"] = self.push(record["cursor"], 20631, predicate=lambda value: value["type"] == 1)
            from exploration_shop import catalog
            rows = catalog(self.client.codec, record["shop"], 20631)
            self.out.setdefault("shops", []).append(dict(
                floor=self.base["id"], room=room["id"], rows=rows))
            self.out.setdefault("shopsViewed", []).append([self.base["id"], room["id"]])
            current = self.current()
            found = next((row for row in self.rooms() if row["id"] == room["id"]), None)
            if found and found["status"] == 3:
                self.completed(room, record)
                return True
            # Native shops remain reopenable; browsing is not a purchase or room clearance.
            record.update(confirmed=True, browsed=True)
            self.log("  隕落迷宮神秘商店：已记录商品，可在商店总览中手动购买")
            return True
        elif kind in MONSTERS:
            if self.query(20030)["is_in_combat"] != 0:
                raise ValueError("隕落迷宮已有战斗，未再挑战")
            team = self.team()
            living = [hero for hero in team["partners"] if hero["now_hp"] > 0]
            if not living:
                raise ValueError("隕落迷宮本轮伙伴全部阵亡，未重置或购买药剂")
            hero = next((hero for hero in living if hero["partner_id"] == team["id"]), None)
            if hero is None:
                hero = max(living, key=lambda value: (value["power"], value["now_hp"], -value["partner_id"]))
                self.fresh_room(room)
                selected = self.write(20610, {"id": hero["partner_id"]})
                if selected["reply"]["code"] != 1 or selected["reply"]["id"] != hero["partner_id"]:
                    raise ValueError("隕落迷宮出战伙伴应答未确认，未重发")
                if self.team()["id"] != hero["partner_id"]:
                    raise ValueError("隕落迷宮出战伙伴未独立确认")
                selected["confirmed"] = True
            self.fresh_room(room)
            # Native default is an ordinary single encounter, not series/forced skip.
            record = self.event(room)
            self.battle(room, record)
        elif kind in (1, 10, 20, 4, 12):
            if kind != 12 and config["cost"]:
                raise ValueError("隕落迷宮事件有未授权消耗，未发送")
            self.fresh_room(room)
            record = self.event(room, ext=[{"type": 1, "val": 0}] if kind in (4, 12) else [])
            if kind in (4, 12):
                record["resultPush"] = self.push(record["cursor"], 20630)
        else:
            self.out["pending"].append({"floor": self.base["id"], "room": room["id"],
                                        "reason": "事件需手动处理，未猜测或重发"})
            return False
        self.completed(room, record)
        if kind in MONSTERS:
            self.out["fights"] += 1
        else:
            self.out["events"] += 1
        return True

    def pending(self, room, reason):
        self.out["pending"].append(dict(floor=self.base["id"], room=room["id"], reason=reason))

    def paid_event(self, room, config, guessing=False):
        from exploration_shop import ShopSession, SpendReceipt, verify_delta
        from game_data import item_name
        costs = config["cost"]
        if (not costs or any(not isinstance(row, list) or len(row) != 2
                or any(type(value) is not int or value <= 0 for value in row) for row in costs)):
            raise ValueError("迷宫事件原生消耗未确认")
        if guessing:
            index = self.options["mora_bet"]
            if index == 4:
                diamonds = [(number, row) for number, row in enumerate(costs, 1) if row[0] == 3]
                if not diamonds:
                    raise ValueError("猜拳没有原生钻石档位，未下注")
                index, cost = max(diamonds, key=lambda entry: entry[1][1])
            elif index <= len(costs):
                cost = costs[index - 1]
            else:
                raise ValueError("猜拳档位未在当前事件中")
            selected_costs = [cost]
            ext = [{"type": 1, "val": self.options["mora_fist"]}, {"type": 2, "val": index}]
        else:
            if any(bid < 100 for bid, _ in costs):
                self.pending(room, "宝箱要求货币，未授权自动购买")
                return False
            selected_costs, ext = costs, [{"type": 1, "val": 0}]
        resource = ShopSession(self.r.reader, self.r.stopped)
        if resource.cycle() != [self.base["start_time"], self.base["end_time"]]:
            raise ValueError("迷宫消费周期已变化，未发送")
        before, _ = resource.resources()
        required = Counter()
        for bid, amount in selected_costs:
            required[bid] += amount
        if any(before[bid] < amount for bid, amount in required.items()):
            self.pending(room, "不足：" + "、".join(
                "%s × %s" % (item_name(bid), amount) for bid, amount in required.items()))
            return False
        self.fresh_room(room)
        role = getattr(self.r.bot, "role", None)
        from spending import spending
        with spending(self.client, "labyrinth", required[3], before[3]) as debit, \
                SpendReceipt(role, "guess" if guessing else "chest",
                          [self.base["start_time"], self.base["end_time"]],
                          self.base["id"], room["id"], room["evt_id"],
                          allow_confirmed=not self.base["start_time"] and not self.base["end_time"]) as receipt:
            receipt.save("pending", room=room, costs=selected_costs, before=dict(before))
            self.fresh_room(room)
            debit.sent()
            record = self.event(room, ext=ext)
            result = self.push(record["cursor"], 20621 if guessing else 20630)
            if guessing and (result["sel_val"] != self.options["mora_fist"]
                             or result["ret"] not in (0, 1, 2) or result["ret_val"] not in (1, 2, 3)):
                raise ValueError("猜拳结算出拳或结果不符，未重复下注")
            record["eventResult"] = result
            after, money = resource.resources()
            delta = Counter({bid: -amount for bid, amount in required.items()})
            for row in result["items"]:
                if not row["bid"] or not row["num"]:
                    raise ValueError("迷宫事件奖励条目无效")
                delta[row["bid"]] += row["num"]
            self.r.check()
            verify_delta(self.client, record["cursor"], before, after, money, delta)
            debit.confirm(required[3], sum(row["num"] for row in result["items"] if row["bid"] == 3))
            self.completed(room, record)
            self.out["events"] += 1
            receipt.save("confirmed", room=room, costs=selected_costs, result=result,
                         before=dict(before), after=dict(after))
            text = "、".join("%s × %s" % (item_name(bid), amount) for bid, amount in required.items())
            rewards = "、".join("%s × %s" % (item_name(row["bid"]), row["num"])
                               for row in result["items"]) or "无"
            self.log("  隕落迷宮%s：消耗%s，获得%s，余额已复查" % (
                "猜拳" if guessing else "宝箱", text, rewards))
            if guessing and any(after[bid] < before[bid] for bid in required):
                raise ValueError("猜拳本次实际返还低于本金，已记录结果并停止后续下注")
            return True

    def answer(self, room):
        self.fresh_room(room)
        detail = self.event(room, action=0)
        question = self.push(detail["cursor"], 20623)
        detail["confirmed"] = True
        seen, maximum = set(), question["max"]
        if not 1 <= maximum <= 20:
            raise ValueError("隕落迷宮答题总数未确认")
        for _ in range(maximum):
            if not question["bid"]:
                raise ValueError("隕落迷宮答题详情无当前题目，未重复作答")
            identity = question["num"], question["bid"]
            options = self.rules["questions"].get(str(question["bid"]))
            if (identity in seen or not options or question["max"] != maximum
                    or not 1 <= question["num"] <= maximum):
                raise ValueError("隕落迷宮题目重复、序号无效或配置未知，未重复作答")
            seen.add(identity)
            # Client tables contain choices, not a correct-answer key.
            choice = next((i for i, key in enumerate(("a", "b", "c", "d"), 1) if options.get(key)), None)
            if choice is None:
                raise ValueError("隕落迷宮题目无有效选项")
            self.log(f"  隕落迷宮答题第{question['num']}题：使用默认选项{choice}，无已验证答案表")
            self.fresh_room(room)
            record = self.event(room, ext=[{"type": 1, "val": choice}])
            next_question = self.push(record["cursor"], 20623)
            if (next_question["sel_val"] != choice or next_question["ret"] not in (1, 2)
                    or next_question["max"] != maximum
                    or next_question["bid"] and next_question["num"] != question["num"] + 1):
                raise ValueError("隕落迷宮作答结果或下一题未确认，未重答")
            record["answerResult"] = next_question
            if not next_question["bid"]:
                self.completed(room, record)
                self.out["events"] += 1
                return True
            record["confirmed"] = True
            question = next_question
        raise ValueError("隕落迷宮答题已达本次题数但未结束，未重发")


def explore(guarded, log, out, base, max_rooms, options=None):
    session = Session(guarded, base, out, log, options)
    out.update(floors=0, pending=[], after=deepcopy(base))
    if not session.options["advance"]:
        out.update(ok=True, idle=True, msg="推进房间已关闭，未选队或操作事件")
        if session.options["claim_box"]:
            from auto_play import la_claim_chests
            la_claim_chests(guarded, base, out, log)
        return out
    session.ensure_team()
    deferred = set()
    for _ in range(max_rooms * 3 + 1):
        guarded.check()
        current = session.current()
        session.base = current
        rows = session.rooms()
        candidates = [row for row in rows if (current["id"], row["id"]) not in deferred
                      and [current["id"], row["id"]] not in out.get("shopsViewed", [])
                      and (row["status"] in (1, 2) or row["status"] == 3
                           and session.rules["events"].get(str(row["evt_id"]), {}).get("type") == 9
                           and str(current["id"] + 1) in session.rules["floors"])]
        if out["rooms"] >= max_rooms or not candidates:
            break
        # Explore ordinary rooms before leaving the floor permanently.
        candidates.sort(key=lambda row: (
            session.rules["events"].get(str(row["evt_id"]), {}).get("type") == 9, row["id"]))
        target = candidates[0]
        if (session.rules['events'].get(str(target['evt_id']), {}).get('type') == 9
                and any(row['floor'] == current['id']
                        and not (row.get('optionalMora') and current['is_kill_boss'] == 1)
                        and '秘寶鑰匙' not in row['reason'] and '详情查询未返回' not in row['reason']
                        for row in out['pending'])):
            break
        session.fresh_room(target)
        if target["status"] == 1:
            record = session.write(20608, {"room_id": target["id"]})
            if record["reply"]["code"] != 1 or record["reply"]["room_id"] != target["id"]:
                raise ValueError("隕落迷宮开房应答未确认，未重发")
            session.base = session.current()
            fresh = next((row for row in session.rooms() if row["id"] == target["id"]), None)
            if not fresh or fresh["status"] not in (2, 3):
                raise ValueError("隕落迷宮开房后状态未独立确认，未计完成或重发")
            record["confirmed"] = True
            if fresh["status"] == 3:
                session.completed(fresh, record)
                out["events"] += 1
                continue
            target = fresh
        try:
            if not session.handle(target):
                deferred.add((current["id"], target["id"]))
            elif session.base["id"] != current["id"]:
                for entry in out["pending"][:]:
                    if entry["floor"] == current["id"] and entry.get("optionalMora"):
                        out.setdefault("skippedMora", []).append(entry)
                        out["pending"].remove(entry)
        except ValueError:
            last = session.records[-1] if session.records else {}
            if (last.get('command') != 20620 or last.get('request', {}).get('action') != 0
                    or 'reply' in last or session.current() != session.base
                    or next((row for row in session.rooms() if row['id'] == target['id']), None) != target):
                raise
            session.pending(target, '详情查询未返回；已核对房间未变，未发送处理操作')
            deferred.add((current['id'], target['id']))
        log(f"  隕落迷宮：已确认完成{out['rooms']}房、获胜{out['fights']}场、前进{out['floors']}层")
    final = session.current()
    out["after"] = deepcopy(final)
    final_rooms = session.rooms()
    remaining = [row for row in final_rooms if row["status"] in (1, 2)
                 and session.rules["events"].get(str(row["evt_id"]), {}).get("type") != 9
                 and [final["id"], row["id"]] not in out.get("shopsViewed", [])]
    from auto_play import la_claim_chests
    out.setdefault("claimed", [])
    if session.options["claim_box"]:
        la_claim_chests(guarded, final, out, log)
    has_portal = any(row['status'] == 3 and session.rules['events'].get(
        str(row['evt_id']), {}).get('type') == 9 for row in final_rooms)
    complete = (final["is_all_finish"] == 1
                and (str(final['id'] + 1) not in session.rules['floors'] or not has_portal)
                and not out["pending"] and not remaining)
    out.update(ok=complete, idle=complete and not out["rooms"] and not out["claimed"],
               complete=complete,
               msg=f"隕落迷宮确认完成{out['rooms']}房、获胜{out['fights']}场、领取{len(out['claimed'])}档宝箱；"
                   + ("本轮全部完成" if complete else "本轮尚未全部完成，已保留进度"))
    if out.get("skippedMora"):
        out["msg"] += f"；已跳过{len(out['skippedMora'])}次猜拳，未下注"
    if out["pending"]:
        out["msg"] += "；未处理：" + "、".join(dict.fromkeys(row["reason"] for row in out["pending"]))
    if remaining:
        out["remainingRooms"] = [row["id"] for row in remaining]
        out["msg"] += f"；当前层还剩{len(remaining)}个交互未处理"
    return out
