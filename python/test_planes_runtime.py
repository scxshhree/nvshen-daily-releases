"""Typed native protocol fixture for the actual exploration task."""

import copy
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import auto_play as AP
import nvshen_bot as NB
import planes_runtime as P
import task_feature as TF


def blank(fields):
    return {field["name"]: [] if field["type"] == "array" else
            "" if field["type"] == "string" else 0 for field in fields}


def tile(line, index, event=0, power=0):
    return dict(line=line, index=index, evt_id=event, combat_power=power,
                is_hide=0, is_walk=int(event == 0))


class PlanesFixture:
    def __init__(self):
        self.codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        self.calls, self.frames = [], []
        self.cli = self
        self.sock = object()
        self.stopped = False
        self.on_send = lambda *_: None
        self.unknown = None
        self.reject = None
        self.bad_post = False
        self.win = 1
        self.missing_result = False
        self.empty_team = True
        self.shop_selected = False
        self.shop_move_on_select = False
        self.in_combat = 0
        self.current = dict(floor=0, line=0, index=0, map_id=0, tile_list=[],
                            is_can_reward=0, is_reward=0)
        self.team = dict(formation_type=0, hallows_id=5, pos_info=[])
        self.order = dict(period=1, cur_day=1, end_time=2000000100, lev=1,
                          rmb_status=0, win_count=0, list=[])
        self.cycle = 2000000000
        self.hero_rows = [dict(flag=0, partner_id=i, bid=100 + i, lev=100, star=10,
                               power=1000 - i, hp_per=100, ext_data=[]) for i in range(1, 8)]

    def now(self):
        return self.cycle - 36000

    def init_floor(self, floor):
        self.current = dict(floor=floor, line=1, index=3, map_id=2000 + floor,
                            tile_list=[tile(1, 3), tile(2, 2, 810201, 100),
                                       tile(3, 3, 811101, 200)],
                            is_can_reward=0, is_reward=0)

    def push(self, command, **values):
        data = dict(blank(self.codec.recv[str(command)]), **values)
        raw = self.codec.enc_fields(self.codec.recv[str(command)], data)
        self.frames.append((command, raw))
        return data

    def pump(self, **_):
        return []

    def send(self, command, body=None, **_):
        body = body or {}
        self.calls.append((command, copy.deepcopy(body)))
        self.on_send(command, body)
        data = blank(self.codec.recv[str(command)])
        if command == 28602:
            data.update(update_time=self.cycle, is_holiday=1)
        elif command == 28603:
            data.update(copy.deepcopy(self.current))
        elif command == 20030:
            data["is_in_combat"] = self.in_combat
        elif command == 28601:
            self.init_floor(1)
            data["flag"] = 1
        elif command == 28616:
            data.update(copy.deepcopy(self.order))
        elif command == 28617:
            assert body == {"id": 0}
            self.order["list"] = [dict(id=1, award_status=1, rmb_award_status=0)]
            data["flag"] = 1
        elif command == 28612:
            data.update(copy.deepcopy(self.team))
        elif command == 28613:
            data["partners"] = copy.deepcopy(self.hero_rows)
        elif command == 28611:
            self.team = copy.deepcopy(body)
            data["flag"] = 1
        elif command == 28605:
            self.current["is_reward"] = 1
            data["flag"] = 1
        elif command == 28604:
            if any(row["evt_id"] in (3021, 3023) and row["is_hide"] == 0
                   for row in self.current["tile_list"]):
                raise AssertionError("Native next floor requires collecting remaining relics")
            self.init_floor(body["floor"])
            data["flag"] = 1
        elif command == 28600:
            data.update(code=1, line=body["line"], index=body["index"], action=body["action"])
            t = next(row for row in self.current["tile_list"] if
                     (row["line"], row["index"]) == (body["line"], body["index"]))
            kind = P.load_rules()["events"][str(t["evt_id"])]["type"]
            if body["action"] == 0:
                if kind == 6:
                    self.push(28614, floor=self.current["floor"], line=t["line"], index=t["index"],
                              ext_list=[dict(type=1, val1=10101, val2=0), dict(type=1, val1=10103, val2=0)])
                elif kind == 7:
                    self.push(28621, line=t["line"], index=t["index"],
                              is_select=int(self.shop_selected))
                elif kind == 5:
                    hero = blank(self.codec.recv["28622"][2]["fields"])
                    hero.update(pos=1, bid=101, power=100)
                    self.push(28622, line=t["line"], index=t["index"], planes_load_partner=[hero])
            elif kind == 7 and body["ext_list"][0]["type"] == 6:
                self.shop_selected = True
                if self.shop_move_on_select:
                    self.current.update(line=t["line"], index=t["index"])
                self.push(28621, line=t["line"], index=t["index"], is_select=1)
            elif kind == 7 and not self.shop_selected:
                data.update(code=0, msg="Select this event first")
            elif kind in (1, 2):
                if not self.missing_result:
                    self.push(28608, line=t["line"], index=t["index"], result=self.win)
                if self.win == 1 and not self.bad_post:
                    t["evt_id"] = 3023 if t["line"] == 3 else 3021
                    t["combat_power"] = 0
                    if t["line"] == 3:
                        self.current["is_can_reward"] = 1
            else:
                if not self.bad_post:
                    t.update(evt_id=0, is_walk=1)
                    self.current.update(line=t["line"], index=t["index"])
        else:
            raise AssertionError(command)
        if command == self.reject:
            data["code" if command == 28600 else "flag"] = 0
            data["msg"] = "Fixture rejected"
        if command == self.unknown:
            return None
        raw = self.codec.enc_fields(self.codec.recv[str(command)], data)
        self.frames.append((command, raw))
        return self.codec.decode(command, raw)


class PlanesTests(unittest.TestCase):
    def setUp(self):
        self.f = PlanesFixture()

    def run_mode(self, **kwargs):
        return AP.pa_run(self.f, stop=lambda: self.f.stopped, **kwargs)

    def sent(self, command):
        return [body for cmd, body in self.f.calls if cmd == command]

    def test_three_floors_with_real_codec_exact_rewards_and_no_purchases(self):
        result = self.run_mode()
        self.assertTrue(result["ok"], result["msg"])
        self.assertTrue(result["allFinished"])
        self.assertEqual(result["fights"], 6)
        self.assertEqual(result["relics"], 6)
        self.assertEqual(result["chests"], 3)
        self.assertEqual(result["floors"], 3)
        self.assertEqual(result["orderRewards"], 1)
        self.assertEqual(self.sent(28604), [dict(floor=2, difficulty=1), dict(floor=3, difficulty=1)])
        self.assertEqual(self.sent(28617), [dict(id=0)])
        self.assertEqual(len(self.sent(28611)), 1)
        self.assertEqual(self.sent(28611)[0]["formation_type"], 11)
        self.assertEqual(len(self.sent(28611)[0]["pos_info"]), 6)
        self.assertEqual(self.sent(28611)[0]["hallows_id"], 5)
        for row in result["actions"]:
            if row["command"] == 28600 and row["request"]["action"] == 0:
                continue
            self.assertTrue(row["confirmed"], row)
        self.assertFalse(set(cmd for cmd, _ in self.f.calls) & {10515, 20062, 23100})

    def test_existing_final_reward_is_idle_without_reenter_or_fight(self):
        self.f.init_floor(3)
        self.f.current["is_reward"] = 1
        self.f.current["is_can_reward"] = 1
        result = self.run_mode()
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["fights"], 0)
        self.assertEqual(self.sent(28601), [])
        self.assertEqual(self.sent(28605), [])
        self.assertEqual(self.sent(28600), [])

    def test_dry_readonly_never_enters_or_claims(self):
        result = self.run_mode(dry=True)
        self.assertTrue(result["ok"])
        self.assertEqual([cmd for cmd, _ in self.f.calls], [28602, 28603])

    def test_registered_honors_saved_fight_off_and_preserves_settings(self):
        ps = dict(do_fight=False, next_floor=False, claim_order=False, floors=3)
        before = copy.deepcopy(ps)
        with patch.object(TF, "make_r", return_value=self.f):
            result = AP._mk_interstellar3().run(object(), {"params": {"interstellar": ps}})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 0)
        self.assertEqual(self.sent(28600), [])
        self.assertEqual(ps, before)

    def test_unreachable_boss_not_chosen_before_adjacent_guard(self):
        self.f.init_floor(1)
        chosen = P.choose_tile(self.f.current, P.load_rules())
        self.assertEqual((chosen["line"], chosen["index"]), (2, 2))
        self.f.current["tile_list"][1]["is_hide"] = 1
        self.assertIsNone(P.choose_tile(self.f.current, P.load_rules()))

    def test_current_uncollected_relic_precedes_any_forward_move(self):
        self.f.init_floor(1)
        self.f.current.update(line=2, index=2)
        self.f.current["tile_list"][1]["evt_id"] = 3021
        chosen = P.choose_tile(self.f.current, P.load_rules())
        self.assertEqual((chosen["line"], chosen["index"]), (2, 2))

    def test_ack_without_map_change_stops_after_one_fight(self):
        self.f.bad_post = True
        result = self.run_mode()
        self.assertFalse(result["ok"])
        self.assertEqual(result["fights"], 0)
        self.assertEqual(len(self.sent(28600)), 1)
        self.assertEqual(self.sent(28605), [])

    def test_actual_loss_stops_without_retry_or_revival(self):
        self.f.win = 2
        result = self.run_mode()
        self.assertFalse(result["ok"])
        self.assertEqual(result["fights"], 0)
        self.assertEqual(len(self.sent(28600)), 1)

    def test_confirmed_losses_at_one_tile_respect_fail_limit(self):
        self.f.win = 2
        def apply_damage(command, body):
            if command == 28600 and body["action"] == 1:
                for hero in self.f.hero_rows:
                    if any(row["id"] == hero["partner_id"] for row in self.f.team["pos_info"]):
                        hero["hp_per"] -= 1
        self.f.on_send = apply_damage
        result = self.run_mode(options={"fail_limit": 2})
        self.assertEqual(result["losses"], 2, result.get("msg"))
        self.assertIn("连续战败上限", result["pending"])
        self.assertEqual(result["fights"], 0)
        self.assertEqual(len(self.sent(28600)), 2)

    def test_unknown_or_rejected_entry_save_claim_never_repeats(self):
        for command in (28601, 28611, 28617, 28605, 28604, 28600):
            for flag in ("unknown", "reject"):
                with self.subTest(command=command, flag=flag):
                    self.setUp()
                    setattr(self.f, flag, command)
                    result = self.run_mode()
                    self.assertFalse(result["ok"], result)
                    self.assertEqual(len(self.sent(command)), 1)

    def test_stop_after_every_query_or_write_sends_nothing_more(self):
        for command in (28602, 28603, 28616, 28617, 28601, 28612, 28613,
                        28611, 28600, 28605, 28604):
            with self.subTest(command=command):
                self.setUp()
                self.f.on_send = lambda cmd, _: setattr(self.f, "stopped", cmd == command)
                result = self.run_mode()
                self.assertFalse(result["ok"])
                self.assertTrue(result["cancelled"])
                self.assertEqual(self.f.calls[-1][0], command)

    def test_invalid_budget_or_options_sends_nothing(self):
        for updates in ({"max_floors": True}, {"max_floors": 4}, {"dry": "false"},
                        {"options": {"do_fight": 1}}, {"max_rounds": 501}):
            with self.subTest(updates=updates):
                self.setUp()
                result = self.run_mode(**updates)
                self.assertFalse(result["ok"])
                self.assertEqual(self.f.calls, [])

    def test_cycle_change_or_last_ten_minutes_stops_before_writes(self):
        self.f.now = lambda: self.f.cycle - 600
        result = self.run_mode()
        self.assertFalse(result["ok"])
        self.assertEqual(result["attemptedCommands"], [])

    def test_existing_dead_or_invalid_team_never_overwritten(self):
        for row in (dict(pos=6, id=1, flag=0), dict(pos=1, id=999, flag=0)):
            with self.subTest(row=row):
                self.setUp()
                self.f.team.update(formation_type=1, pos_info=[row])
                result = self.run_mode()
                self.assertFalse(result["ok"])
                self.assertEqual(self.sent(28611), [])
                self.assertEqual(self.sent(28600), [])

    def test_hired_partner_ext_is_not_misrepresented_as_owned(self):
        self.f.init_floor(1)
        self.f.team = dict(formation_type=11, hallows_id=0,
                           pos_info=[dict(pos=1, id=1, flag=1)])
        original = self.f.send
        def send(command, body=None, **kw):
            value = original(command, body, **kw)
            if command == 28613:
                value["partners"][0]["flag"] = 1
            return value
        self.f.send = send
        result = self.run_mode(max_rounds=1)
        self.assertTrue(result["ok"], result["msg"])
        ext = self.sent(28600)[0]["ext_list"]
        self.assertIn(dict(type=4, val1=1, val2=1), ext)
        self.assertNotIn(dict(type=3, val1=1, val2=1), ext)

    def test_literal_export_matches_current_native_rules(self):
        import sys
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_planes_data import build_config
        self.assertEqual(P.load_rules(), json.loads(json.dumps(build_config())))
        rules = P.load_rules()
        self.assertEqual(len(rules["events"]), 446)
        self.assertEqual(len(rules["buffs"]), 143)
        from parse_proto_mate import parse
        self.assertEqual(parse('{["x"]={1,[[asset]],"a\\\"b",0.30}}')[0],
                         {"x": [1, "asset", 'a"b', .3]})

    def test_old_result_and_missing_new_settlement_never_credit_or_replay(self):
        self.f.push(28608, line=2, index=2, result=1)
        self.f.missing_result = True
        with patch.object(P.time, "monotonic", side_effect=[0, 21]):
            result = self.run_mode()
        self.assertFalse(result["ok"])
        self.assertEqual(result["fights"], 0)
        self.assertEqual(len(self.sent(28600)), 1)

    def test_no_skip_mode_drives_native_playback_to_dedicated_result(self):
        original = self.f.send
        saved_result = []
        def send(command, body=None, **kw):
            if command in (20001, 20019, 20005):
                self.f.calls.append((command, body))
                if command == 20001:
                    self.f.push(20001, code=1)
                    self.f.push(20002, combat_type=40)
                elif command == 20019:
                    self.f.push(20004, combat_type=40)
                else:
                    self.f.frames.append(saved_result.pop())
                return None
            value = original(command, body, **kw)
            if command == 28600 and body.get("action") == 1 and any(
                    row["type"] == 1 for row in body["ext_list"]):
                for index, row in enumerate(self.f.frames):
                    if row[0] == 28608:
                        saved_result.append(self.f.frames.pop(index))
                        break
                self.f.push(20027, combat_type=40)
            return value
        self.f.send = send
        result = self.run_mode(max_rounds=1, options={"skip_fight": False})
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["fights"], 1)
        self.assertEqual([cmd for cmd, _ in self.f.calls if cmd in (20001, 20019, 20005)],
                         [20001, 20019, 20005])
        self.assertFalse(any(row["type"] == 10 for row in self.sent(28600)[0]["ext_list"]))

    def test_playback_accepts_native_signed_and_64bit_object_fields(self):
        session = P.Session(self.f, lambda: False, {})
        initial = blank(self.f.codec.recv["20027"])
        fields = next(f["fields"] for f in self.f.codec.recv["20027"] if f["name"] == "objects")
        obj = blank(fields)
        obj.update(hp=2**40, hp_max=2**41, sex=-1, career=-1, face_id=-1)
        initial.update(combat_type=40, objects=[obj])
        session.validate(20027, initial)
        initial["objects"][0]["hp"] = 2**64
        with self.assertRaises(ValueError):
            session.validate(20027, initial)

    def test_explicit_playback_skip_is_once_and_requires_acknowledgement(self):
        original = self.f.send
        def send(command, body=None, **kw):
            if command in (20001, 20062):
                self.f.calls.append((command, body))
                self.f.push(command, code=1)
                if command == 20001:
                    self.f.push(20002, combat_type=40)
                else:
                    self.f.push(28608, line=2, index=2, result=1)
                return None
            return original(command, body, **kw)
        self.f.send = send
        self.f.push(20027, combat_type=40)
        session = P.Session(self.f, lambda: False, {})
        result = session.frames(0, 28608, playback=True, skip_playback=True)
        self.assertEqual(result["result"], 1)
        self.assertEqual([c for c, _ in self.f.calls], [20001, 20062])

    def test_real_failed_route_never_targets_destroyed_sibling(self):
        import hashlib
        path = Path(__file__).resolve().parents[1] / (
            "reports/python-planes-main14-first-20261028/summary.json")
        self.assertEqual(hashlib.sha256(path.read_bytes()).hexdigest(),
                         "9d354910d243cfa8df1660a1fe9b94f7f93d8fc7c10375f4e3b1ac0aa54b31a6")
        result = json.loads(path.read_text(encoding="utf-8"))["roles"][0]["planesResult"]
        state = result["evidence"][0]["modeResult"]["after"]
        chosen = P.choose_tile(state, P.load_rules())
        self.assertEqual((chosen["line"], chosen["index"]), (8, 4))
        self.assertEqual(chosen["is_hide"], 0)

    def test_final_boss_relic_is_collected_before_next_floor(self):
        self.f.init_floor(1)
        self.f.current["is_reward"] = 1
        self.f.current["is_can_reward"] = 1
        self.f.current["tile_list"][1]["evt_id"] = 0
        self.f.current["tile_list"][2]["evt_id"] = 3023
        self.f.current.update(line=2, index=2)
        result = self.run_mode(max_rounds=1)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(result["relics"], 1)
        self.assertEqual(self.sent(28604), [])
        self.assertEqual(self.sent(28605), [])

    def test_shop_select_then_abandon_is_not_a_purchase(self):
        self.f.init_floor(1)
        self.f.current["tile_list"][1].update(evt_id=810206, combat_power=0)
        result = self.run_mode(max_rounds=1)
        self.assertTrue(result["ok"], result["msg"])
        actions = self.sent(28600)
        self.assertEqual([row["action"] for row in actions], [0, 1, 0, 1])
        self.assertEqual([row["ext_list"][0]["type"] for row in actions if row["action"] == 1], [6, 8])
        self.assertEqual(result["events"], 1)
        self.assertEqual(result["moves"], 1)
        self.assertFalse(any(row["type"] == 7 for action in actions for row in action["ext_list"]))

    def test_already_selected_shop_resumes_with_abandon_not_select_again(self):
        self.f.init_floor(3)
        self.f.current["tile_list"][1].update(evt_id=810206, combat_power=0)
        self.f.shop_selected = True
        result = self.run_mode(max_rounds=1)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual([row["action"] for row in self.sent(28600)], [0, 1])
        self.assertEqual(self.sent(28600)[1]["ext_list"], [dict(type=8, val1=0, val2=0)])
        self.assertEqual(result["moves"], 1)

    def test_other_unfinished_combat_prevents_challenge(self):
        self.f.in_combat = 1
        result = self.run_mode()
        self.assertFalse(result["ok"])
        self.assertEqual(self.sent(28600), [])
        self.assertEqual(result["fights"], 0)

    def test_free_hire_uses_only_position_offered_in_current_reply(self):
        self.f.init_floor(1)
        self.f.current["tile_list"][1].update(evt_id=810205, combat_power=0)
        result = self.run_mode(max_rounds=1)
        self.assertTrue(result["ok"], result["msg"])
        self.assertEqual(self.sent(28600)[1]["ext_list"], [dict(type=9, val1=1, val2=0)])
        self.assertEqual(result["events"], 1)


if __name__ == "__main__":
    unittest.main()
