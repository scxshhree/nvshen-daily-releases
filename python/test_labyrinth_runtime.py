"""Native-schema room fixtures. No live accounts or network."""

from copy import deepcopy
import json
from pathlib import Path
import sys
import threading
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import auto_play as A
import labyrinth_runtime as L
from nvshen_bot import Codec


def fields_default(fields):
    return {row["name"]: [] if row["type"] == "array" else
            "" if row["type"] == "string" else 0 for row in fields}


class LabyrinthFixture:
    def __init__(self):
        self.codec = Codec(json.loads(Path(__file__).with_name("protos.json").read_text(encoding="utf-8")))
        self.rules = L.load_rules()
        self.frames, self.calls, self.queued = [], [], []
        self.stopped = False
        self.on_send, self.on_pump = lambda *args: None, lambda: None
        self.fail_command = None
        self.no_complete = False
        self.auto_open = False
        self.shop_complete = False
        self.settlement_type, self.settlement_room, self.settlement_result = 6, 1, 1
        self.detail_missing = False
        self.question_num = 1
        self.responses = {
            20600: self.value(20600, pass_id=80, pass_num=0, id=80, map_id=1, current_id=80),
            20604: self.value(20604, id=7, partners=[self.hero(7, 17)]),
            20602: self.value(20602, room_list=[self.room(1, 1, self.event(5))]),
            20634: self.value(20634, kill_mon=5, list=[
                {"id": bid, "status": int(bid == 1)} for bid in A.LA_CHEST_THRESHOLDS]),
            11000: self.value(11000, partners=[self.baghero(7, 17)]),
            20030: self.value(20030),
        }
        self.client = SimpleNamespace(codec=self.codec, frames=self.frames, sock=object(), now=lambda: 1793193000,
                                      send=self.raw_send, pump=self.pump, close=Mock())
        self.reader = SimpleNamespace(cli=self.client, send=self.send)

    def value(self, command, **values):
        result = fields_default(self.codec.recv[str(command)])
        result.update(values)
        return result

    def hero(self, ident, bid, **values):
        result = fields_default(next(row["fields"] for row in self.codec.recv["20604"] if row["name"] == "partners"))
        result.update(partner_id=ident, bid=bid, now_hp=100, hp=100, power=1000)
        result.update(values)
        return result

    def baghero(self, ident, bid, **values):
        result = fields_default(next(row["fields"] for row in self.codec.recv["11000"] if row["name"] == "partners"))
        result.update(partner_id=ident, bid=bid, power=1000, lev=100, star=10)
        result.update(values)
        return result

    def event(self, kind, *, free=False):
        return next(row["id"] for row in self.rules["events"].values()
                    if row["type"] == kind and (not free or not row["cost"]))

    def room(self, ident, status, event):
        return {"id": ident, "status": status, "lock": 0, "evt_id": event, "res_id": 1}

    def emit(self, command, value):
        raw = self.codec.enc_fields(self.codec.recv[str(command)], value)
        self.frames.append((command, raw))
        return self.codec.decode(command, raw)

    def finish_room(self, ident):
        if self.no_complete:
            return
        next(row for row in self.responses[20602]["room_list"] if row["id"] == ident)["status"] = 3
        if all(row["status"] == 3 for row in self.responses[20602]["room_list"]):
            if not any(row["evt_id"] == 99999 for row in self.responses[20602]["room_list"]):
                self.responses[20600]["is_all_finish"] = 1

    def send(self, command, body, **kwargs):
        self.calls.append((command, deepcopy(body)))
        self.on_send(command, body)
        if command == self.fail_command:
            return None
        validate = self.codec.enc_fields(self.codec.send[str(command)], body)
        if command in self.responses:
            value = deepcopy(self.responses[command])
            return self.emit(command, value) if value is not None else None
        reply = self.value(command, code=1, msg="")
        if command == 20605:
            self.responses[20604]["partners"] = [self.hero(row["id"], row["id"] + 10) for row in body["plist"]]
            self.responses[20604]["id"] = body["plist"][0]["id"]
        elif command == 20610:
            self.responses[20604]["id"] = body["id"]
            reply["id"] = body["id"]
        elif command == 20635:
            next(row for row in self.responses[20634]["list"] if row["id"] == body["id"])["status"] = 2
        elif command == 20608:
            reply["room_id"] = body["room_id"]
            next(row for row in self.responses[20602]["room_list"] if row["id"] == body["room_id"])["status"] = 2
            if self.auto_open:
                self.finish_room(body["room_id"])
        elif command == 20620:
            reply.update(room_id=body["room_id"], action=body["action"])
            room = next(row for row in self.responses[20602]["room_list"] if row["id"] == body["room_id"])
            kind = self.rules["events"][str(room["evt_id"])]["type"]
            if body["action"] == 0:
                if not self.detail_missing:
                    if kind in (6, 13):
                        self.emit(20627, self.value(20627, evt_id=room["evt_id"], id=1))
                    elif kind == 7:
                        self.emit(20623, self.value(20623, bid=50001, num=1, max=2))
                    elif kind == 14:
                        self.emit(20631, self.value(20631, type=1))
                        if self.shop_complete:
                            self.finish_room(room["id"])
            elif kind == 9:
                self.responses[20600]["id"] += 1
                self.responses[20600]["pass_num"] += 1
                self.responses[20600]["current_id"] += 1
                self.responses[20602]["room_list"] = [self.room(1, 2, self.event(1))]
            elif kind == 7:
                self.question_num += 1
                self.emit(20623, self.value(20623, ret=1, sel_val=1, right=1,
                                           bid=50002 if self.question_num == 2 else 0,
                                           num=self.question_num, max=2))
                if self.question_num > 2:
                    self.finish_room(room["id"])
            elif kind in L.MONSTERS:
                self.queued = [(20027, self.value(20027, combat_type=6)),
                               (20006, self.value(20006, result=self.settlement_result,
                                                  combat_type=self.settlement_type, room_id=self.settlement_room))]
                if self.settlement_result == 1:
                    self.finish_room(room["id"])
            else:
                if kind in (6, 13):
                    self.emit(20628, self.value(20628))
                if kind in (4, 12):
                    self.emit(20630, self.value(20630))
                self.finish_room(room["id"])
        else:
            raise AssertionError("Unexpected fixture command " + str(command))
        # Preserve actual native field shape, not invented acknowledgement fields.
        reply = {row["name"]: reply[row["name"]] for row in self.codec.recv[str(command)]}
        return self.emit(command, reply)

    def raw_send(self, command, body):
        self.calls.append((command, deepcopy(body)))
        self.on_send(command, body)
        if command in (20001, 20028):
            self.emit(command, self.value(command, code=1))

    def pump(self, **kwargs):
        self.on_pump()
        queued, self.queued = self.queued, []
        for command, value in queued:
            self.emit(command, value)
        return queued

    def run(self, **kwargs):
        return A.la_run(self.reader, log=lambda _: None, stop=lambda: self.stopped, **kwargs)

    @property
    def commands(self):
        return [command for command, _ in self.calls]


class NativeLabyrinthTests(unittest.TestCase):
    def test_last_floor_finished_flag_still_clears_remaining_room(self):
        game = LabyrinthFixture()
        game.responses[20600].update(id=100, current_id=100, is_all_finish=1)
        game.responses[20602]['room_list'] = [game.room(1, 2, game.event(1))]
        result = game.run()
        self.assertTrue(result['ok'], result)
        self.assertEqual(result['rooms'], 1)
        self.assertIn(20620, game.commands)

    def test_native_overheal_does_not_invalidate_owned_roster(self):
        game = LabyrinthFixture()
        game.responses[20604]['partners'][0]['now_hp'] = 104
        self.assertTrue(game.run()['ok'])

    def test_boss_win_can_transform_same_room_into_portal(self):
        game = LabyrinthFixture()
        game.responses[20600].update(id=100, current_id=100)
        game.settlement_room = 0
        def finish(ident):
            room = next(row for row in game.responses[20602]['room_list'] if row['id'] == ident)
            room.update(status=3, evt_id=game.event(9))
            game.responses[20600].update(is_kill_boss=1, is_all_finish=1)
        game.finish_room = finish
        result = game.run()
        self.assertTrue(result['ok'], result)
        self.assertEqual(result['fights'], 1)

    def test_zero_room_settlement_requires_exact_completed_room(self):
        game = LabyrinthFixture()
        game.settlement_room = 0
        result = game.run()
        self.assertTrue(result['ok'], result)
        self.assertEqual(result['fights'], 1)
        self.assertTrue(any(a.get('roomSettledByReadback') for a in result['actions']))
        game = LabyrinthFixture()
        game.settlement_room = 0
        game.no_complete = True
        result = game.run()
        self.assertFalse(result['ok'])
        self.assertEqual(result['fights'], 0)

    def test_reset_empty_roster_overrides_stale_completed_flag(self):
        game = LabyrinthFixture()
        game.responses[20600]['is_all_finish'] = 1
        game.responses[20604] = game.value(20604, id=693)
        game.responses[20602]['room_list'] = []
        game.responses[20634].update(kill_mon=0, list=[
            {'id': bid, 'status': 0} for bid in A.LA_CHEST_THRESHOLDS])
        original = game.send
        def send(command, body, **kwargs):
            result = original(command, body, **kwargs)
            if command == 20605:
                game.responses[20600]['is_all_finish'] = 0
                game.responses[20600].update(start_time=1793190000, end_time=1793200000)
                game.responses[20602]['room_list'] = [game.room(1, 2, game.event(1))]
            return result
        game.reader.send = send
        result = game.run()
        self.assertTrue(result['ok'], result)
        self.assertTrue(result['needsEntry'])
        self.assertEqual(game.commands.count(20605), 1)
        self.assertEqual(result['rooms'], 1)

    def game(self, kind=1, status=2):
        game = LabyrinthFixture()
        game.responses[20602]["room_list"] = [game.room(1, status, game.event(kind))]
        return game

    @unittest.skipUnless((Path(__file__).resolve().parents[1] / "tools/export_labyrinth_data.py").is_file(), "需要原始开发工作区：tools/export_labyrinth_data.py")
    def test_exact_config_export_and_frozen_contract(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_labyrinth_data import export
        normalized = json.loads(json.dumps(export()))
        self.assertEqual(L.load_rules(), normalized)
        self.assertEqual(normalized["events"]["99999"]["type"], 9)
        self.assertEqual(len(normalized["questions"]), 435)
        import build_exe as B
        import build_release as R
        self.assertIn("labyrinth_runtime", B.HIDDEN)
        self.assertIn("labyrinth_cfg.json", R.DATA)
        self.assertIn("labyrinth_cfg.json", R.SPLIT_CORE_DATA)
        self.assertTrue(all("labyrinth_runtime.py" in row["files"] for row in R._split_plan(verbose=False)))
        from candidate_entry import config_contract
        self.assertEqual(config_contract()["labyrinthRules"], len(normalized))

    def test_real_codec_battle_and_fresh_room_complete(self):
        game = LabyrinthFixture()
        result = game.run()
        self.assertTrue(result["ok"], result)
        self.assertEqual((result["rooms"], result["fights"]), (1, 1))
        self.assertIn(20001, game.commands)
        self.assertNotIn(20062, game.commands)
        self.assertFalse(L.PUSH_ONLY & set(game.commands))
        self.assertEqual([body["ext_list"] for cmd, body in game.calls if cmd == 20620], [[]])
        self.assertTrue(result["actions"][-1]["confirmed"])

    def test_locked_done_rooms_are_not_opened_or_counted(self):
        game = self.game()
        game.responses[20602]["room_list"] = [game.room(1, 0, game.event(5)), game.room(2, 3, game.event(1))]
        result = game.run()
        self.assertFalse(result["ok"])
        self.assertEqual(result["rooms"], 0)
        self.assertFalse({20608, 20620} & set(game.commands))

    def test_open_ack_without_completion_is_not_a_room_success(self):
        game = self.game(status=1)
        game.no_complete = True
        result = game.run()
        self.assertFalse(result["ok"])
        self.assertEqual(result["rooms"], 0)
        self.assertEqual(game.commands.count(20608), 1)
        self.assertEqual(game.commands.count(20620), 1)

    def test_raw_battle_wrong_type_room_or_loss_never_counts(self):
        for key, value in (("settlement_type", 11), ("settlement_room", 2), ("settlement_result", 2)):
            game = LabyrinthFixture()
            setattr(game, key, value)
            # Force an immediate end for a missing matching settlement, without a live wait.
            with patch("battle_modes.time.monotonic", side_effect=range(0, 1000, 5)):
                result = game.run()
            self.assertFalse(result["ok"], result)
            self.assertEqual(result["fights"], 0)
            self.assertEqual(game.commands.count(20620), 1)

    def test_unknown_event_or_duplicate_room_fails_before_write(self):
        for bad in ("event", "duplicate"):
            game = self.game()
            if bad == "event":
                game.responses[20602]["room_list"][0]["evt_id"] = 88888888
            else:
                game.responses[20602]["room_list"] *= 2
            result = game.run()
            self.assertFalse(result["ok"])
            self.assertNotIn(20620, game.commands)

    def test_ack_unknown_no_retry_and_no_claim(self):
        game = self.game()
        game.fail_command = 20620
        result = game.run()
        self.assertFalse(result["ok"])
        self.assertEqual(game.commands.count(20620), 1)
        self.assertNotIn(20635, game.commands)

    def test_free_chest_correct_option_and_result_push(self):
        game = self.game()
        # Native table currently has only item-cost chests; a free rule fixture
        # exercises ordinary choice 0 without changing production configuration.
        event = game.event(4)
        game.responses[20602]["room_list"][0]["evt_id"] = event
        rules = deepcopy(game.rules)
        rules["events"][str(event)]["cost"] = []
        with patch.object(L, "load_rules", return_value=rules):
            result = game.run()
        self.assertTrue(result["ok"], result)
        self.assertEqual(next(body for cmd, body in game.calls if cmd == 20620)["ext_list"], [{"type": 1, "val": 0}])
        self.assertNotIn(20630, game.commands)

    def test_paid_chests_and_guessing_do_not_spend_or_fake_complete(self):
        for kind in (3, 4):
            game = self.game(kind)
            result = game.run(options={"mora_bet": 0, "open_chests": False})
            self.assertFalse(result["ok"])
            self.assertEqual(result["rooms"], 0)
            self.assertEqual(len(result["pending"]), 1)
            self.assertNotIn(20620, game.commands)

    def test_npc_detail_push_and_free_option(self):
        game = self.game(13)
        result = game.run()
        self.assertTrue(result["ok"], result)
        actions = [body for cmd, body in game.calls if cmd == 20620]
        self.assertEqual([row["action"] for row in actions], [0, 1])
        options = game.rules["npcs"][str(game.event(13))]["1"]
        chosen = next(index for index, row in enumerate(options, 1) if not row["lose"])
        self.assertEqual(actions[1]["ext_list"], [{"type": 1, "val": chosen}])
        self.assertNotIn(20627, game.commands)

    def test_shop_is_not_a_purchase_or_fabricated_room_completion(self):
        game = self.game(14)
        result = game.run()
        self.assertFalse(result["ok"])
        self.assertEqual(result["rooms"], 0)
        self.assertEqual([body["action"] for cmd, body in game.calls if cmd == 20620], [0])
        self.assertNotIn(20633, game.commands)

    def test_question_push_chain_once_per_fresh_question(self):
        game = self.game(7)
        result = game.run()
        self.assertTrue(result["ok"], result)
        self.assertEqual(result["rooms"], 1)
        actions = [body for cmd, body in game.calls if cmd == 20620]
        self.assertEqual([row["action"] for row in actions], [0, 1, 1])
        self.assertEqual([row["ext_list"] for row in actions[1:]], [[{"type": 1, "val": 1}]] * 2)
        self.assertNotIn(20623, game.commands)

    def test_historical_detail_push_cannot_satisfy_current_request(self):
        game = self.game(13)
        game.emit(20627, game.value(20627, evt_id=game.event(13), id=1))
        game.detail_missing = True
        with patch.object(L.time, "monotonic", side_effect=range(0, 1000, 5)):
            result = game.run()
        self.assertFalse(result["ok"])
        self.assertEqual([body["action"] for cmd, body in game.calls if cmd == 20620], [0])

    def test_disabled_mora_does_not_block_cleared_floor(self):
        game = self.game(9, 3)
        game.responses[20600]['is_kill_boss'] = 1
        game.responses[20602]['room_list'].append(game.room(2, 2, game.event(3)))
        result = game.run(max_rooms=1, options={'mora_bet': 0})
        self.assertEqual(result['after']['id'], 81, result['msg'])
        self.assertEqual(result['floors'], 1)
        self.assertNotIn(2, [body['room_id'] for cmd, body in game.calls if cmd == 20620])
        self.assertEqual(result['pending'], [])
        self.assertEqual(result['skippedMora'][0]['room'], 2)

    def test_disabled_mora_does_not_clear_other_pending_events(self):
        game = self.game(9, 3)
        game.responses[20600]['is_kill_boss'] = 1
        game.responses[20602]['room_list'].extend([game.room(2, 2, game.event(3)), game.room(3, 2, game.event(4))])
        result = game.run(options={'mora_bet': 0, 'open_chests': False})
        self.assertEqual(result['floors'], 0)
        self.assertEqual(len(result['pending']), 2)
        self.assertNotIn(20620, game.commands)

    def test_portal_done_is_only_reusable_done_room_and_floor_is_confirmed(self):
        game = self.game(9, 3)
        game.responses[20600]['pass_num'] = 21
        send = game.send
        def reset_counter(command, body, **options):
            result = send(command, body, **options)
            if command == 20620 and game.responses[20600]['id'] == 81:
                game.responses[20600]['pass_num'] = 0
            return result
        game.reader.send = reset_counter
        result = game.run(max_rooms=1)
        self.assertTrue(result["ok"], result)
        self.assertEqual(result["floors"], 1)
        self.assertEqual(result["rooms"], 1)
        self.assertEqual(result["after"]["id"], 81)
        self.assertEqual(result['after']['pass_num'], 0)
        self.assertNotIn(20608, game.commands)

    def test_partial_progress_is_not_erased_by_later_unknown_action(self):
        game = self.game()
        game.responses[20602]["room_list"].append(game.room(2, 2, game.event(1)))
        game.on_send = lambda cmd, body: setattr(game, "fail_command", 20620) if cmd == 20620 and body["room_id"] == 2 else None
        result = game.run()
        self.assertFalse(result["ok"])
        self.assertEqual(result["rooms"], 1)

    def test_room_budget_is_pending_not_full_cycle_success(self):
        game = self.game()
        game.responses[20602]["room_list"].append(game.room(2, 2, game.event(1)))
        result = game.run(max_rooms=1)
        self.assertFalse(result["ok"])
        self.assertEqual(result["rooms"], 1)
        self.assertIn("尚未全部完成", result["msg"])

    def test_empty_team_selects_unique_non_resonant_bids_once(self):
        game = self.game()
        game.responses[20604] = game.value(20604)
        game.responses[11000]["partners"] = [
            game.baghero(7, 17), game.baghero(8, 17), game.baghero(9, 19, end_time=123),
            game.baghero(10, 20)]
        result = game.run()
        self.assertTrue(result["ok"], result)
        self.assertEqual([body for cmd, body in game.calls if cmd == 20605], [{"plist": [{"id": 7}, {"id": 10}]}])

    def test_dead_selected_partner_switch_is_verified(self):
        game = LabyrinthFixture()
        game.responses[20604]["partners"][0]["now_hp"] = 0
        game.responses[20604]["partners"].append(game.hero(8, 18))
        result = game.run()
        self.assertTrue(result["ok"], result)
        self.assertEqual([body for cmd, body in game.calls if cmd == 20610], [{"id": 8}])

    def test_stop_after_every_native_boundary_prevents_followup(self):
        for command in (20600, 20604, 20602, 20608, 20620, 20634, 20635):
            game = LabyrinthFixture()
            game.on_send = lambda code, body: setattr(game, "stopped", True) if code == command else None
            result = game.run()
            self.assertFalse(result["ok"], (command, result))
            self.assertEqual(result.get("halted"), "cancelled", (command, result))
            self.assertEqual(game.commands[-1], command)
            game.client.close.assert_not_called()

    def test_stop_inside_battle_pump_sends_no_ready_or_skip(self):
        game = LabyrinthFixture()
        game.on_pump = lambda: setattr(game, "stopped", True)
        result = game.run()
        self.assertEqual(result.get("halted"), "cancelled", result)
        self.assertFalse({20001, 20062, 20635} & set(game.commands))

    def test_crossday_and_transport_change_stop(self):
        for kind in ("day", "transport", "socket"):
            game = self.game()
            def change(command, body):
                if command == 20604:
                    if kind == "day":
                        game.client.now = lambda: 1793193000 + 86400
                    elif kind == "transport":
                        game.client._transport_err = "fixture"
                    else:
                        game.client.sock = object()
            game.on_send = change
            result = game.run()
            self.assertFalse(result["ok"])
            self.assertEqual(game.commands[-1], 20604)


class NativeLabyrinthGuiTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def fixture(self):
        game = LabyrinthFixture()
        self.bot.cli, game.reader.bot = game.client, self.bot
        self.connect_fixture()
        return game

    def test_actual_main_worker_runs_native_engine_and_keeps_settings(self):
        import task_feature as T
        game, results = self.fixture(), []
        settings, choices = deepcopy(self.window.params), self.window.checked_keys()
        self.window.task_batch_finished.connect(lambda mode, rows: results.append(rows))
        with patch.object(T, "make_r", return_value=game.reader):
            self.assertTrue(self.window._start_worker(
                ["labyrinth"], action="run", params={"labyrinth": {"max_rooms": 2, "dry_run": False}}))
            self.spin(lambda: bool(results))
        result = results[0]["labyrinth"]
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 2)
        self.assertEqual(result.replies[0]["modeResult"]["fights"], 1)
        self.assertEqual(self.window.params, settings)
        self.assertEqual(self.window.checked_keys(), choices)
        self.assertFalse(self.window.worker.isRunning())
        game.client.close.assert_not_called()

    def test_main_stop_during_native_battle_receive_never_readies_or_claims(self):
        import task_feature as T
        game, results = self.fixture(), []
        entered, release = self.event(), self.event()
        game.on_pump = lambda: (entered.set(), release.wait(4))
        self.window.task_batch_finished.connect(lambda mode, rows: results.append(rows))
        with patch.object(T, "make_r", return_value=game.reader):
            self.assertTrue(self.window._start_worker(
                ["labyrinth"], action="run", params={"labyrinth": {"dry_run": False}}))
            self.spin(entered.is_set)
            self.window.on_stop()
            release.set()
            self.spin(lambda: bool(results))
        self.assertFalse(results[0]["labyrinth"].ok)
        self.assertFalse({20001, 20062, 20635} & set(game.commands))
        game.client.close.assert_not_called()


if __name__ == "__main__":
    unittest.main()
