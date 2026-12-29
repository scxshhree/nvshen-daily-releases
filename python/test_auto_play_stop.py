"""Actual optional-mode engines: cancellation boundaries, no live gameplay."""

import copy
import os
import threading
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PyQt5 import QtCore, QtTest, QtWidgets

import auto_play as AP
import license_guard as LG
import panel_daily_dungeon as D
import task_config as TC
import task_feature as TF
import task_runner as TR
from test_planes_runtime import PlanesFixture
from test_labyrinth_runtime import LabyrinthFixture


class EngineFixture:
    def __init__(self):
        self.stopped = False
        self.calls = []
        self.on_send = lambda command, body: None
        self.on_pump = lambda: None
        self.tile_reads = 0
        self.empty_team = False
        self.empty_bag = False
        self.relic = True
        self.event_code = 1
        self.raw_frames = None
        self.client = SimpleNamespace(send=self.raw_send, pump=self.pump, close=Mock())
        self.planes = PlanesFixture()
        self.client.codec = self.planes.codec
        self.client.frames = self.planes.frames
        self.client.sock = object()
        self.client.now = self.planes.now
        self.planes.init_floor(1)
        self.planes.current["tile_list"][1].update(evt_id=3021, combat_power=0)
        self.reader = SimpleNamespace(cli=self.client, send=self.send)
        self.responses = {
            AP.C_PA_PASSALL: {"flag": 1},
            AP.C_PA_TEAM: {"formation_type": 1, "hallows_id": 0,
                           "pos_info": [{"pos": 1, "id": 7}]},
            AP.C_PA_BAG: {"partners": [{"partner_id": 7, "bid": 17, "hp_per": 100, "power": 1}]},
            AP.C_PA_SAVE: {"flag": 1},
            AP.C_PA_ACT: {"code": 1},
            AP.C_PA_AWARD: {"flag": 1},
            AP.C_PA_NEXT: {"flag": 1},
            AP.C_LA_INFO: {"pass_id": 1, "pass_num": 0, "id": 1, "room": 0,
                           "is_kill_boss": 0, "map_id": 1, "is_all_finish": 0,
                           "start_time": 0, "end_time": 0, "current_id": 1},
            AP.C_LA_TEAM: {"partners": [{"partner_id": 7}]},
            11000: {"partners": [{"partner_id": 7, "power": 1}]},
            AP.C_LA_PICK: {"code": 1},
            AP.C_LA_ROOMS: {"room_list": [{"id": 1, "status": 1, "evt_id": 107}]},
            AP.C_LA_ENTER: {"code": 1},
            AP.C_LA_QUIZ: {"code": 1},
            AP.C_LA_BOXTASK: {"kill_mon": 5, "list": [
                {"id": bid, "status": int(bid == 1)} for bid in AP.LA_CHEST_THRESHOLDS]},
            AP.C_LA_BOXGET: {"code": 1, "msg": ""},
        }
        self.labyrinth = LabyrinthFixture()
        self.labyrinth.frames = self.client.frames
        self.responses.update(self.labyrinth.responses)
        for command in (20605, 20608):
            self.responses.pop(command, None)

    def stop(self):
        self.stopped = True

    def send(self, command, body, **kwargs):
        self.calls.append((command, copy.deepcopy(body)))
        self.on_send(command, body)
        if command == 20030 or 28600 <= command <= 28626:
            if command == AP.C_PA_TILE:
                self.tile_reads += 1
                if not self.relic and self.tile_reads == 1:
                    self.planes.current["tile_list"][1].update(evt_id=810201, combat_power=100)
            value = self.planes.send(command, body, **kwargs)
            if command == AP.C_PA_ACT:
                self.on_pump()
            return value
        if command == AP.C_PA_TILE:
            self.tile_reads += 1
            tiles = ([{"line": 1, "index": 2, "evt_id": 3021 if self.relic else 811101,
                       "combat_power": 0 if self.relic else 10}]
                     if self.tile_reads == 1 else [])
            return {"floor": 1, "line": 1, "index": 1, "tile_list": tiles}
        if self.empty_team and command in (AP.C_PA_TEAM, AP.C_LA_TEAM):
            if command == AP.C_LA_TEAM:
                return self.labyrinth.value(20604)
            return {}
        if self.empty_bag and command == 11000:
            return self.labyrinth.value(11000)
        if command == AP.C_LA_BOXGET:
            for row in self.responses[AP.C_LA_BOXTASK]["list"]:
                if row["id"] == body["id"]:
                    row["status"] = 2
        if command in (20600, 20634, 20635):
            # Corrupt replies must reach validators unchanged, not be normalized
            # by the fixture's real-Codec encoder.
            return copy.deepcopy(self.responses[command])
        if command == 11000 or 20600 <= command <= 20635:
            self.labyrinth.responses = self.responses
            self.labyrinth.fail_command = 20620 if self.event_code != 1 else None
            return self.labyrinth.send(command, body, **kwargs)
        return copy.deepcopy(self.responses[command])

    def raw_send(self, command, body):
        self.calls.append((command, copy.deepcopy(body)))
        self.on_send(command, body)
        if command in (20001, 20028):
            self.labyrinth.emit(command, self.labyrinth.value(command, code=1))

    def pump(self, **kwargs):
        self.on_pump()
        if self.raw_frames is not None:
            return self.raw_frames
        if self.labyrinth.queued:
            return self.labyrinth.pump(**kwargs)
        if self.calls[-1][0] == AP.C_PA_ACT:
            return [(AP.C_PA_ACT, {"code": 1}),
                    (AP.C_PA_EVT, {"ext_list": [{"val1": 9}] if self.relic else []})]
        return [(AP.C_LA_EVENT, {"code": self.event_code}), (20006, {"result": 1})]

    @property
    def commands(self):
        return [command for command, _ in self.calls]


class AutoPlayStopTests(unittest.TestCase):
    def setUp(self):
        self.fixture = EngineFixture()
        self.clock = 0.0
        sleep_patch = patch.object(AP.time, "sleep", side_effect=self.advance)
        clock_patch = patch.object(AP.time, "monotonic", side_effect=lambda: self.clock)
        self.sleep = sleep_patch.start()
        clock_patch.start()
        self.addCleanup(sleep_patch.stop)
        self.addCleanup(clock_patch.stop)

    def advance(self, seconds):
        self.clock += seconds

    def run_engine(self, mode, **kwargs):
        return (AP.pa_run if mode == "pa" else AP.la_run)(
            self.fixture.reader, stop=lambda: self.fixture.stopped, **kwargs)

    def assert_halted(self, result, reason="cancelled"):
        self.assertFalse(result["ok"])
        self.assertEqual(result["halted"], reason)
        self.fixture.client.close.assert_not_called()

    def test_pre_cancel_both_engines_and_previews_send_nothing(self):
        self.fixture.stop()
        for mode in ("pa", "la"):
            for dry in (False, True):
                with self.subTest(mode=mode, dry=dry):
                    self.assert_halted(self.run_engine(mode, dry=dry))
        self.assertEqual(self.fixture.calls, [])

    def test_pa_stop_after_each_query_or_write_never_sends_next_operation(self):
        for command in (28617, 28612, 28613, 28611, 28603, 28600, 28605, 28604):
            with self.subTest(command=command):
                self.fixture = EngineFixture()
                if command in (28613, 28611):
                    self.fixture.empty_team = True
                self.fixture.on_send = lambda cmd, body: (
                    self.fixture.stop() if cmd == command else None)
                result = self.run_engine("pa", max_floors=2, max_rounds=30)
                self.assert_halted(result)
                self.assertEqual(self.fixture.commands[-1], command)
                if command in (28617, 28611, 28600, 28605, 28604):
                    self.assertEqual(result["attemptedCommands"][-1], command)

    def test_pa_stop_after_movement_pump_prevents_relic_or_fight(self):
        for relic in (True, False):
            with self.subTest(relic=relic):
                self.fixture = EngineFixture()
                self.fixture.relic = relic
                self.fixture.on_pump = self.fixture.stop
                result = self.run_engine("pa", max_rounds=1)
                self.assert_halted(result)
                self.assertEqual(self.fixture.commands.count(28600), 1)
                self.assertEqual(self.fixture.commands[-1], 28600)

    def test_pa_stop_after_action_reply_prevents_final_award(self):
        for relic in (True, False):
            with self.subTest(relic=relic):
                self.fixture = EngineFixture()
                self.fixture.relic = relic
                self.fixture.on_send = lambda cmd, body: (
                    self.fixture.stop() if cmd == 28600 and body["action"] == 1 else None)
                self.assert_halted(self.run_engine("pa", max_rounds=1))
                self.assertEqual(self.fixture.commands.count(28600), 2 if relic else 1)
                self.assertNotIn(28605, self.fixture.commands)

    def test_pa_wait_stop_preserves_returned_partial_count(self):
        original = self.fixture.on_send
        self.fixture.on_send = lambda cmd, body: (
            self.fixture.stop() if cmd == 28616 and self.fixture.planes.current["line"] == 2 else None)
        result = self.run_engine("pa", max_rounds=1)
        self.assert_halted(result)
        self.assertEqual(result["relics"], 1)
        self.assertNotIn(28605, self.fixture.commands)

    def test_pa_final_map_stop_does_not_claim_or_advance(self):
        self.fixture.on_send = lambda cmd, body: (
            self.fixture.stop() if cmd == 28616 and self.fixture.planes.current["line"] == 2 else None)
        result = self.run_engine("pa", max_rounds=1)
        self.assert_halted(result)
        self.assertEqual(result["relics"], 1)
        self.assertNotIn(28605, self.fixture.commands)

    def test_la_stop_after_each_query_or_write_never_sends_next_operation(self):
        for command in (20600, 20604, 11000, 20605, 20602, 20608, 20620, 20634, 20635):
            with self.subTest(command=command):
                self.fixture = EngineFixture()
                if command in (11000, 20605):
                    self.fixture.empty_team = True
                self.fixture.on_send = lambda cmd, body: (
                    self.fixture.stop() if cmd == command else None)
                result = self.run_engine("la", max_rooms=1)
                self.assert_halted(result)
                self.assertEqual(self.fixture.commands[-1], command)
                if command in (20605, 20608, 20620, 20635):
                    self.assertEqual(result["attemptedCommands"][-1], command)

    def test_la_cancel_pump_before_playback_frame_does_not_skip(self):
        self.fixture.raw_frames = [(20002, {}), (20620, {"code": 1})]
        self.fixture.on_pump = self.fixture.stop
        result = self.run_engine("la", max_rooms=1)
        self.assert_halted(result)
        self.assertEqual(self.fixture.commands[-1], 20620)
        self.assertNotIn(20062, self.fixture.commands)

    def test_la_cancel_after_ready_does_not_handle_more_frames_or_claim(self):
        self.fixture.on_send = lambda cmd, body: (
            self.fixture.stop() if cmd == 20001 else None)
        result = self.run_engine("la", max_rooms=1)
        self.assert_halted(result)
        self.assertEqual(self.fixture.commands[-1], 20001)
        self.assertNotIn(20062, self.fixture.commands)
        self.assertNotIn(20634, self.fixture.commands)

    def test_la_unknown_event_never_sends_fake_query_or_retries(self):
        self.fixture.event_code = 0
        result = self.run_engine("la", max_rooms=1)
        self.assertFalse(result["ok"])
        self.assertEqual(self.fixture.commands[-1], 20620)
        self.assertNotIn(20623, self.fixture.commands)
        self.assertEqual(self.fixture.commands.count(20620), 1)

    def test_la_stop_after_enter_before_independent_read_does_not_start_event(self):
        self.fixture.on_send = lambda cmd, body: (
            self.fixture.stop() if cmd == 20608 else None)
        result = self.run_engine("la", max_rooms=1)
        self.assert_halted(result)
        self.assertEqual(self.fixture.commands[-1], 20608)

    def test_la_stop_during_partner_read_prevents_requery(self):
        self.fixture.empty_team = self.fixture.empty_bag = True
        self.fixture.on_send = lambda cmd, body: (
            self.fixture.stop() if cmd == 11000 else None)
        result = self.run_engine("la")
        self.assert_halted(result)
        self.assertEqual(self.fixture.commands.count(11000), 1)
        self.assertNotIn(20605, self.fixture.commands)

    def test_la_wait_stop_preserves_partial_and_avoids_chest(self):
        self.fixture.on_send = lambda cmd, body: (
            self.fixture.stop() if cmd == 20634 else None)
        result = self.run_engine("la", max_rooms=1)
        self.assert_halted(result)
        self.assertEqual(result["rooms"], 1)
        self.assertEqual(result["fights"], 1)
        self.assertEqual(self.fixture.commands[-1], 20634)
        self.assertNotIn(20635, self.fixture.commands)

    def test_connection_replacement_after_query_never_uses_new_client(self):
        for mode in ("pa", "la"):
            with self.subTest(mode=mode):
                self.fixture = EngineFixture()
                replacement = SimpleNamespace(send=Mock(), pump=Mock())
                self.fixture.on_send = lambda cmd, body: setattr(
                    self.fixture.reader, "cli", replacement)
                result = self.run_engine(mode)
                self.assert_halted(result, "connection_changed")
                self.assertEqual(len(self.fixture.calls), 1)
                replacement.send.assert_not_called()

    def test_connection_replacement_inside_raw_receive_prevents_followup(self):
        for mode in ("pa", "la"):
            with self.subTest(mode=mode):
                self.fixture = EngineFixture()
                self.fixture.on_pump = lambda: setattr(self.fixture.reader, "cli", object())
                self.assert_halted(self.run_engine(mode), "connection_changed")
                self.assertEqual(self.fixture.commands[-1], 28600 if mode == "pa" else 20620)

    def test_socket_loss_or_replacement_with_same_client_prevents_followup(self):
        for mode in ("pa", "la"):
            for socket in (None, object()):
                with self.subTest(mode=mode, disconnected=socket is None):
                    self.fixture = EngineFixture()
                    self.fixture.client.sock = object()
                    self.fixture.on_pump = lambda: setattr(self.fixture.client, "sock", socket)
                    self.assert_halted(self.run_engine(mode), "connection_changed")
                    self.assertEqual(self.fixture.commands[-1], 28600 if mode == "pa" else 20620)

    def test_disconnected_client_is_not_used_at_start(self):
        self.fixture.client.sock = None
        self.assert_halted(self.run_engine("pa"), "transport_error")
        self.assertEqual(self.fixture.calls, [])

    def test_bot_client_disappearance_cannot_fall_back_to_old_reader_client(self):
        self.fixture.reader.bot = SimpleNamespace(cli=self.fixture.client)
        self.fixture.on_send = lambda cmd, body: setattr(self.fixture.reader.bot, "cli", None)
        self.assert_halted(self.run_engine("pa"), "connection_changed")
        self.assertEqual(len(self.fixture.calls), 1)

    def test_transport_exception_after_write_is_not_swallowed_or_retried(self):
        for mode, command in (("pa", 28600), ("la", 20620)):
            with self.subTest(mode=mode):
                self.fixture = EngineFixture()
                def fail(cmd, body):
                    if cmd == command:
                        raise OSError("fixture connection lost")
                self.fixture.on_send = fail
                result = self.run_engine(mode)
                self.assert_halted(result, "transport_error")
                self.assertEqual(self.fixture.commands[-1], command)
                self.assertEqual(self.fixture.commands.count(command), 1)
                self.assertEqual(result["attemptedCommands"][-1], command)

    def test_preview_cancel_inside_query_sends_no_more_queries(self):
        self.fixture.responses.update({
            28602: {"update_time": 0, "look_id": 0, "list": [], "is_holiday": 1}})
        for mode in ("pa", "la"):
            with self.subTest(mode=mode):
                self.fixture.calls.clear()
                self.fixture.stopped = False
                self.fixture.on_send = lambda cmd, body: self.fixture.stop()
                self.assert_halted(self.run_engine(mode, dry=True))
                self.assertEqual(len(self.fixture.calls), 1)

    def test_preview_status_catch_cannot_swallow_transport_failure(self):
        def fail(command, body):
            raise OSError("fixture transport error")
        self.fixture.on_send = fail
        for mode in ("pa", "la"):
            with self.subTest(mode=mode):
                self.fixture.calls.clear()
                self.assert_halted(self.run_engine(mode, dry=True), "transport_error")
                self.assertEqual(len(self.fixture.calls), 1)

    def test_explicit_zero_engine_limits_do_not_send(self):
        for mode, limits in (("pa", {"max_floors": 0}), ("pa", {"max_rounds": 0}),
                             ("la", {"max_rooms": 0})):
            with self.subTest(mode=mode, limits=limits):
                self.assertFalse(self.run_engine(mode, **limits)["ok"])
                self.assertEqual(self.fixture.calls, [])

    def test_labyrinth_receive_wait_is_cancelled_before_next_frame(self):
        self.fixture.on_pump = self.fixture.stop
        result = self.run_engine("la", max_rooms=1)
        self.assert_halted(result)
        self.assertNotIn(20001, self.fixture.commands)

    def test_normal_engine_paths_remain_bounded_and_keep_attempts(self):
        for mode in ("pa", "la"):
            with self.subTest(mode=mode):
                self.fixture = EngineFixture()
                kwargs = {"max_floors": 1, "max_rounds": 1} if mode == "pa" else {"max_rooms": 1}
                result = self.run_engine(mode, **kwargs)
                self.assertTrue(result["ok"])
                self.assertNotIn("halted", result)
                self.assertEqual(self.fixture.commands[-1], 28616 if mode == "pa" else 20634)
                self.assertEqual(result["attemptedCommands"][-1], 28600 if mode == "pa" else 20635)
                self.fixture.client.close.assert_not_called()


class AutoPlayQtStopTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QtWidgets.QApplication.instance() or QtWidgets.QApplication([])

    def spin(self, predicate):
        deadline = time.monotonic() + 5
        while not predicate() and time.monotonic() < deadline:
            self.app.processEvents()
            QtTest.QTest.qWait(2)
        self.assertTrue(predicate())
        self.app.processEvents()

    def test_actual_registered_engine_stops_from_real_stop_and_close(self):
        for mode, factory, command in (
                ("interstellar", AP._mk_interstellar3, 28603),
                ("labyrinth", AP._mk_labyrinth3, 20602)):
            for closing in (False, True):
                with self.subTest(mode=mode, closing=closing):
                    fixture = EngineFixture()
                    entered, release = threading.Event(), threading.Event()
                    bot = SimpleNamespace(cli=fixture.client, role={}, close=Mock())
                    def block(cmd, body):
                        if cmd == command:
                            entered.set()
                            release.wait(4)
                    fixture.on_send = block
                    panel = None
                    with patch.object(D.DailyDungeonPanel, "_load_accounts"), \
                            patch.object(TF, "make_r", return_value=fixture.reader), \
                            patch.object(TC, "load_params", return_value={}), \
                            patch.object(TR, "build_tasks", return_value={mode: factory()}), \
                            patch.object(TR.Runner, "ensure_alive", return_value=True), \
                            patch.object(LG, "check", return_value=(True, "pass", "fixture")), \
                            patch.object(QtCore.QThread, "terminate", side_effect=AssertionError):
                        try:
                            panel = D.DailyDungeonPanel(bot_getter=lambda: bot)
                            panel.show()
                            panel._cards[mode].btn_run.click()
                            self.spin(entered.is_set)
                            self.assertTrue(panel.btn_stop.isEnabled())
                            if closing:
                                self.assertFalse(panel.close())
                            else:
                                panel.btn_stop.click()
                            self.assertTrue(panel.has_active_work())
                            release.set()
                            self.spin(lambda: not panel.has_active_work())
                            result = panel._last_manual_results[0][1]
                            self.assertFalse(result.ok)
                            self.assertEqual(result.replies[0]["modeResult"]["halted"], "cancelled")
                            self.assertEqual(fixture.commands[-1], command)
                            bot.close.assert_not_called()
                            fixture.client.close.assert_not_called()
                            if closing:
                                self.spin(lambda: not panel.isVisible())
                        finally:
                            release.set()
                            if panel is not None:
                                panel.stop()
                                if panel._worker is not None:
                                    panel._worker.wait(5000)
                                self.app.processEvents()
                                panel.close()
                                panel.deleteLater()
                                self.app.processEvents()


if __name__ == "__main__":
    unittest.main()
