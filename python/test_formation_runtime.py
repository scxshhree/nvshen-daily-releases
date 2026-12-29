"""Actual formation schemas, safe previews/saves and homepage worker lifecycle."""

from copy import deepcopy
import threading
import unittest
from unittest.mock import patch, Mock

from PyQt5 import QtCore, QtWidgets
import formation_runtime as F
import gui_bridge as GB
import query_runtime as Q
import task_feature as TF
import test_detail_runtime as D
from test_partner_reader_runtime import hero, group


def team(formation=11, ids=range(1, 7), hallows=5, flags=False):
    return {"formation_type": formation, "hallows_id": hallows,
            "pos_info": [dict({"pos": i + 1, "id": pid}, **({"flag": 0} if flags else {}))
                         for i, pid in enumerate(ids)]}


class FormationSession(D.DetailSession):
    def __init__(self):
        super().__init__()
        self.heroes = [hero(i, power=i * 100, bid=30500 + i) for i in range(1, 13)]
        self.common = {1: dict(team(), type=1)}
        self.heaven = {"type": 2, "formations": [
            dict(team(1, range(1, 6), 3), order=1),
            dict(team(1, range(6, 11), 4), order=2)]}
        self.planes = team(1, range(1, 6), 3, flags=True)
        self.plane_heroes = [dict(row, flag=1 if row["partner_id"] >= 7 else 0,
                                  hp_per=0 if row["partner_id"] == 12 else 100)
                             for row in self.heroes]
        self.adventure = {"id": 0, "combat_num": 0, "partners": []}
        self.update, self.ack = True, "normal"
        self.after_reply = lambda command: None

    def route(self, command, values):
        self.after_send(command)
        if command == 11211:
            result = deepcopy(self.common.setdefault(values["type"], dict(team(), type=values["type"])))
        elif command == 11212:
            if self.update:
                self.common[values["type"]] = deepcopy(values)
            result = {"code": 1, "type": values["type"], "msg": ""}
        elif command in (11025, 11000):
            # Two real reply groups, not a stubbed merged roster.
            return [(command, group(deepcopy(self.heroes[:6]))),
                    (command, group(deepcopy(self.heroes[6:])))]
        elif command == 25210:
            result = deepcopy(self.heaven)
        elif command == 25211:
            if self.update:
                self.heaven = deepcopy(values)
            result = {"code": 1, "msg": ""}
        elif command == 28612:
            result = deepcopy(self.planes)
        elif command == 28613:
            result = {"partners": deepcopy(self.plane_heroes)}
        elif command == 28611:
            if self.update:
                self.planes = deepcopy(values)
            result = {"flag": 1, "msg": ""}
        elif command == 20604:
            result = deepcopy(self.adventure)
        else:
            raise AssertionError(command)
        if command in (11212, 25211, 28611) and self.ack != "normal":
            result = deepcopy(self.ack)
        self.after_reply(command)
        return result


class FormationRuntimeTests(unittest.TestCase):
    def setUp(self):
        self.game = FormationSession()
        self.stopped = False
        self.reader = Q.QueryReader(self.game.reader, lambda: self.stopped)
        original = TF._ask
        def immediate(client, command, values=None, **options):
            options["quiet"] = 0
            return original(client, command, values, **options)
        self.patcher = patch.object(TF, "_ask", side_effect=immediate)
        self.patcher.start()
        self.addCleanup(self.patcher.stop)

    def calls(self):
        return [command for command, _ in self.game.client.sent]

    def test_query_common_keeps_six_slots_and_hallows_with_frontend_summary(self):
        info = F.query(self.reader, "arena")
        self.assertEqual(info["teams"], [dict(team(), order=1)])
        self.assertEqual(info["label"], "競技場")
        self.assertIn("6 人", F.summary(info))
        self.assertNotIn("arena", F.summary(info))
        self.assertEqual(self.calls(), [11211])

    def test_real_codec_common_heaven_and_rental_flag_schemas_round_trip(self):
        codec = self.game.client.codec
        for command, data in ((11211, self.game.common[1]), (25210, self.game.heaven),
                              (28612, self.game.planes)):
            raw = codec.enc_fields(codec.recv[str(command)], data)
            self.assertEqual(codec.decode(command, raw), data)

    def test_heaven_preserves_both_teams_orders_and_independent_hallows(self):
        info = F.query(self.reader, "heavenboss")
        self.assertEqual(len(info["teams"]), 2)
        self.assertEqual([row["hallows_id"] for row in info["teams"]], [3, 4])
        self.assertIn("天界副本", F.summary(info))

    def test_special_queries_use_their_own_protocols_and_labyrinth_has_no_hidden_start(self):
        self.assertEqual(F.query(self.reader, "planes")["kind"], "planes")
        info = F.query(self.reader, "labyrinth")
        self.assertEqual(info["party"], [])
        self.assertIn("隕落迷宮", F.summary(info))
        self.assertEqual(self.calls(), [28612, 20604])
        with self.assertRaisesRegex(ValueError, "开启冒险"):
            F.preview(self.reader, "labyrinth")
        self.assertNotIn(20605, self.calls())

    def test_missing_wrong_mode_bool_duplicate_and_outside_positions_never_publish(self):
        bad = [None, {}, dict(self.game.common[1], type=4),
               dict(self.game.common[1], type=True), dict(self.game.common[1], _trailing=1),
               dict(self.game.common[1], formation_type=0),
               dict(self.game.common[1], formation_type=99),
               dict(self.game.common[1], hallows_id=True)]
        for positions in ([{"pos": 7, "id": 1}], [{"pos": True, "id": 1}],
                          [{"pos": 1, "id": True}], [{"pos": 1, "id": 1}] * 2,
                          [{"pos": 1, "id": 1}, {"pos": 2, "id": 1}]):
            bad.append(dict(self.game.common[1], pos_info=positions))
        original = self.game.route
        for value in bad:
            self.game.client.handler = lambda cmd, values: value if cmd == 11211 else original(cmd, values)
            with self.subTest(value=value), self.assertRaises(ValueError):
                F.query(self.reader, "arena")

    def test_heaven_wrong_type_and_duplicate_orders_do_not_drop_second_team(self):
        for data in (dict(self.game.heaven, type=1),
                     dict(self.game.heaven, formations=self.game.heaven["formations"][:1] * 2),
                     dict(self.game.heaven, formations=None)):
            self.game.client.handler = lambda *_: data
            with self.assertRaises(ValueError):
                F.query(self.reader, "heavenboss")

    def test_empty_saved_formation_can_be_displayed_but_not_guessed_for_preview(self):
        self.game.common[1] = dict(team(0, []), type=1)
        self.assertEqual(F.query(self.reader, "arena")["teams"][0]["formation_type"], 0)
        with self.assertRaisesRegex(ValueError, "未猜测"):
            F.preview(self.reader, "arena")
        self.assertNotIn(11212, self.calls())

    def test_preview_reads_merged_roster_without_saving_or_clearing_hallows(self):
        plan = F.preview(self.reader, "arena")
        target = plan["target"][0]
        self.assertEqual(target["formation_type"], 11)
        self.assertEqual(target["hallows_id"], 5)
        self.assertEqual([row["id"] for row in target["pos_info"]], list(range(12, 6, -1)))
        self.assertEqual(self.calls(), [11211, 11025])
        self.assertEqual(len(plan["selected"]), 6)

    def test_preview_excludes_bound_partner_in_either_direction(self):
        for first, second in ((12, 11), (11, 12)):
            with self.subTest(binding=(first, second)):
                heroes = [dict(row) for row in self.game.heroes]
                heroes[first - 1]["raw"] = {"sp_bind": second}
                with patch.object(F, "roster", return_value=heroes):
                    plan = F.preview(self.reader, "arena")
                selected = [row["id"] for row in plan["selected"]]
                self.assertIn(12, selected)
                self.assertNotIn(11, selected)
                self.assertEqual(len(selected), 6)

    def test_heaven_preview_assigns_two_distinct_teams_instead_of_one_generic_team(self):
        plan = F.preview(self.reader, "heavenboss")
        self.assertEqual(len(plan["target"]), 2)
        ids = [row["id"] for t in plan["target"] for row in t["pos_info"]]
        self.assertEqual(len(ids), len(set(ids)))
        self.assertEqual(len(ids), 10)
        self.assertEqual([t["hallows_id"] for t in plan["target"]], [3, 4])

    def test_planes_preview_uses_only_alive_mode_roster_and_keeps_rental_flag(self):
        plan = F.preview(self.reader, "planes")
        ids = plan["target"][0]["pos_info"]
        self.assertEqual([row["id"] for row in ids], [11, 10, 9, 8, 7])
        self.assertTrue(all(row["flag"] == 1 for row in ids))
        self.assertEqual(self.calls(), [28612, 28613])
        self.assertNotIn(11025, self.calls())

    def test_missing_or_bad_mode_roster_never_saves(self):
        self.game.plane_heroes[0]["hp_per"] = True
        with self.assertRaises(ValueError):
            F.preview(self.reader, "planes")
        self.assertNotIn(28611, self.calls())

    def test_actual_save_requires_matching_ack_and_independent_same_mode_snapshot(self):
        plan = F.preview(self.reader, "arena")
        self.game.client.sent.clear()
        result, snapshot = F.save(self.reader, "arena", plan)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.calls(), [11211, 11025, 11211, 11212, 11211])
        self.assertTrue(result.replies[0]["confirmed"])
        self.assertEqual(snapshot["teams"], plan["target"])
        body = next(values for cmd, values in self.game.client.sent if cmd == 11212)
        self.assertEqual(body["hallows_id"], 5)
        self.game.client.close.assert_not_called()
        self.game.bot.ol.connect.assert_not_called()

    def test_heaven_save_keeps_both_teams_and_starships_in_one_atomic_payload(self):
        plan = F.preview(self.reader, "heavenboss")
        result, snapshot = F.save(self.reader, "heavenboss", plan)
        self.assertTrue(result.ok, result.detail)
        bodies = [values for cmd, values in self.game.client.sent if cmd == 25211]
        self.assertEqual(bodies, [{"type": 2, "formations": plan["target"]}])
        self.assertEqual(snapshot["teams"], plan["target"])

    def test_planes_save_uses_flag_ack_not_generic_code_and_confirms_rentals(self):
        plan = F.preview(self.reader, "planes")
        result, snapshot = F.save(self.reader, "planes", plan)
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(all(row["flag"] == 1 for row in snapshot["teams"][0]["pos_info"]))
        self.assertEqual(self.calls().count(28611), 1)

    def test_unknown_bool_trailing_rejected_or_wrong_mode_ack_never_retries(self):
        plan = F.preview(self.reader, "arena")
        original = deepcopy(self.game.common[1])
        for ack in (None, {}, {"code": True, "type": 1}, {"code": 0, "type": 1},
                    {"code": 1, "type": 4}, {"code": 1, "type": 1, "_trailing": 1}):
            self.game.common[1] = deepcopy(original)
            self.game.client.sent.clear()
            self.game.ack = ack
            result, info = F.save(self.reader, "arena", plan)
            self.assertFalse(result.ok)
            self.assertEqual(result.done, 0)
            self.assertIsNone(info)
            self.assertEqual(self.calls().count(11212), 1)
            self.assertEqual(self.calls()[-1], 11212)

    def test_accepted_but_unchanged_or_different_poststate_is_not_save_success(self):
        plan = F.preview(self.reader, "arena")
        self.game.update = False
        result, _ = F.save(self.reader, "arena", plan)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertTrue(result.replies[0]["acknowledged"])
        self.assertFalse(result.replies[0]["confirmed"])
        self.assertEqual(self.calls().count(11212), 1)

    def test_changed_base_before_or_during_roster_check_never_overwrites(self):
        plan = F.preview(self.reader, "arena")
        self.game.common[1]["hallows_id"] = 4
        self.game.client.sent.clear()
        result, _ = F.save(self.reader, "arena", plan)
        self.assertFalse(result.ok)
        self.assertEqual(self.calls(), [11211])
        self.game.common[1] = dict(team(), type=1)
        original = self.game.route
        def route(command, values):
            value = original(command, values)
            if command == 11025:
                self.game.common[1]["hallows_id"] = 4
            return value
        self.game.client.handler = route
        result, _ = F.save(self.reader, "arena", plan)
        self.assertFalse(result.ok)
        self.assertNotIn(11212, self.calls())

    def test_malformed_wrong_mode_or_changed_formation_preview_fails_before_queries(self):
        plan = F.preview(self.reader, "arena")
        bad = [None, {}, dict(plan, mode="guildboss")]
        changed = deepcopy(plan)
        changed["target"][0]["hallows_id"] = 0
        bad.append(changed)
        changed = deepcopy(plan)
        changed["target"][0]["formation_type"] = 12
        bad.append(changed)
        for value in bad:
            self.game.client.sent.clear()
            result, _ = F.save(self.reader, "arena", value)
            self.assertFalse(result.ok)
            self.assertEqual(self.calls(), [])

    def test_identical_preview_is_idle_without_unnecessary_save_or_roster_query(self):
        plan = F.preview(self.reader, "arena")
        plan["target"] = deepcopy(plan["base"]["teams"])
        self.game.client.sent.clear()
        result, _ = F.save(self.reader, "arena", plan)
        self.assertTrue(result.ok and result.idle)
        self.assertEqual(result.done, 0)
        self.assertEqual(self.calls(), [11211])

    def test_stop_or_connection_change_prevents_save_without_reconnect(self):
        plan = F.preview(self.reader, "arena")
        self.stopped = True
        self.game.client.sent.clear()
        result, _ = F.save(self.reader, "arena", plan)
        self.assertFalse(result.ok)
        self.assertEqual(self.calls(), [])
        self.game.bot.ol.connect.assert_not_called()
        self.game.client.close.assert_not_called()


class FormationMainTests(unittest.TestCase):
    setUpClass = classmethod(D.DetailMainTests.setUpClass.__func__)
    cleanup_window = D.DetailMainTests.cleanup_window
    connect_fixture = D.DetailMainTests.connect_fixture
    spin = D.DetailMainTests.spin
    event = D.DetailMainTests.event
    cleanup_details = D.DetailMainTests.cleanup_details

    def setUp(self):
        D.DetailMainTests.setUp(self)
        self.game = FormationSession()
        self.bot = self.game.bot
        self.connect_fixture()
        self.extra.append(patch.object(TF, "make_r", return_value=self.game.reader))
        self.extra[-1].start()

    def settle(self):
        self.spin(lambda: not self.window._operation_active())

    def preview(self):
        self.window.dash.btn_form_auto.click()
        self.settle()
        self.assertTrue(self.window._last_formation_result.ok)
        self.assertTrue(self.window.dash.btn_form_save.isEnabled())

    def test_actual_query_button_uses_background_worker_and_frontend_label(self):
        entered, release, threads = self.event(), self.event(), []
        original = F.query
        def query(*args):
            threads.append(threading.get_ident())
            entered.set()
            release.wait(4)
            return original(*args)
        with patch.object(F, "query", side_effect=query):
            self.window.dash.btn_form_query.click()
            self.spin(entered.is_set)
            self.assertNotEqual(threads, [threading.get_ident()])
            worker = self.window.worker
            self.assertFalse(self.window.btn_daily.isEnabled())
            self.assertFalse(self.window.dash.isEnabled())
            self.window.on_simple_daily()
            self.assertIs(self.window.worker, worker)
            release.set()
            self.settle()
        self.assertTrue(self.window._last_formation_result.ok)
        self.assertIn("競技場", self.window.dash.lb_form.text())
        self.assertNotIn("arena", self.window.dash.lb_form.text())
        self.assertFalse(self.window.dash.btn_form_save.isEnabled())
        self.assertTrue(self.window.btn_daily.isEnabled())

    def test_actual_preview_and_confirmed_save_consume_plan_and_preserve_hallows(self):
        self.preview()
        self.assertIn("尚未保存", self.window.dash.lb_form.text())
        self.assertNotIn(11212, [cmd for cmd, _ in self.game.client.sent])
        with patch.object(QtWidgets.QMessageBox, "question",
                          return_value=QtWidgets.QMessageBox.Yes) as confirm:
            self.window.dash.btn_form_save.click()
            self.settle()
        self.assertIn("競技場", confirm.call_args.args[2])
        self.assertNotIn("arena", confirm.call_args.args[2])
        self.assertTrue(self.window._last_formation_result.ok)
        self.assertEqual(self.window._last_formation_result.done, 1)
        self.assertIsNone(self.window._dash_lineup)
        self.assertFalse(self.window.dash.btn_form_save.isEnabled())
        self.assertEqual(self.game.common[1]["hallows_id"], 5)
        self.assertIn("独立确认", self.window.dash.lb_form.text())

    def test_confirmation_no_preserves_preview_without_network(self):
        self.preview()
        self.game.client.sent.clear()
        with patch.object(QtWidgets.QMessageBox, "question", return_value=QtWidgets.QMessageBox.No):
            self.window.dash.btn_form_save.click()
        self.assertIsNotNone(self.window._dash_lineup)
        self.assertEqual(self.game.client.sent, [])

    def test_switching_modes_or_role_or_socket_invalidates_old_preview_before_save(self):
        self.preview()
        self.window.dash.cb_mode.setCurrentIndex(1)
        self.assertIsNone(self.window._dash_lineup)
        self.assertFalse(self.window.dash.btn_form_save.isEnabled())
        self.window.dash.cb_mode.setCurrentIndex(0)
        self.preview()
        self.bot.role["rid"] += 1
        self.game.client.sent.clear()
        self.assertFalse(self.window._dash_formation("save"))
        self.assertEqual(self.game.client.sent, [])

    def test_role_or_mode_change_during_confirmation_never_sends_save(self):
        self.preview()
        self.game.client.sent.clear()
        def confirm(*_args):
            self.window.dash.cb_mode.setCurrentIndex(1)
            return QtWidgets.QMessageBox.Yes
        with patch.object(QtWidgets.QMessageBox, "question", side_effect=confirm):
            self.assertFalse(self.window._dash_formation("save"))
        self.assertEqual(self.game.client.sent, [])

    def test_unknown_save_disables_retry_until_new_preview(self):
        self.preview()
        self.game.ack = None
        with patch.object(QtWidgets.QMessageBox, "question", return_value=QtWidgets.QMessageBox.Yes):
            self.window.dash.btn_form_save.click()
            self.settle()
        self.assertFalse(self.window._last_formation_result.ok)
        self.assertIsNone(self.window._dash_lineup)
        self.assertFalse(self.window.dash.btn_form_save.isEnabled())
        self.assertEqual([cmd for cmd, _ in self.game.client.sent].count(11212), 1)

    def test_account_change_during_confirmation_cannot_save_on_previous_session(self):
        self.preview()
        self.game.client.sent.clear()
        def confirm(*_args):
            self.window.ed_account.setText("other-fixture")
            return QtWidgets.QMessageBox.Yes
        with patch.object(QtWidgets.QMessageBox, "question", side_effect=confirm):
            self.assertFalse(self.window._dash_formation("save"))
        self.assertEqual(self.game.client.sent, [])

    def test_mode_change_during_query_discards_late_result_and_keeps_socket(self):
        entered, release = self.event(), self.event()
        original = F.query
        def query(*args):
            entered.set()
            release.wait(4)
            return original(*args)
        with patch.object(F, "query", side_effect=query):
            self.window.dash.btn_form_query.click()
            self.spin(entered.is_set)
            self.window.dash.cb_mode.setCurrentIndex(1)
            release.set()
            self.settle()
        self.assertFalse(self.window._last_formation_result.ok)
        self.assertIsNone(self.window._dash_lineup)
        self.game.client.close.assert_not_called()

    def test_stop_close_and_start_failure_follow_main_actual_finished_lifetime(self):
        entered, release = self.event(), self.event()
        original = F.query
        def query(*args):
            entered.set()
            release.wait(4)
            return original(*args)
        self.window.show()
        with patch.object(F, "query", side_effect=query):
            self.window.dash.btn_form_query.click()
            self.spin(entered.is_set)
            self.assertFalse(self.window.close())
            self.bot.close.assert_not_called()
            release.set()
            self.spin(lambda: not self.window.isVisible())
        self.assertFalse(self.window._last_formation_result.ok)
        self.bot.close.assert_called_once()

    def test_constructor_and_prestart_errors_restore_controls_and_invalidate_plan(self):
        for method in ("__init__", "start"):
            with patch.object(GB.GuiFormationWorker, method, side_effect=RuntimeError("Fixture")):
                self.assertFalse(self.window._dash_formation("auto"))
            self.assertFalse(self.window._operation_active())
            self.assertTrue(self.window.btn_daily.isEnabled())
            self.assertIsNone(self.window._dash_lineup)

    def test_denied_authorization_or_other_selected_account_never_sends(self):
        with patch.object(D.MAIN.LG, "check", return_value=(False, "fake", "Fixture")):
            self.window.dash.btn_form_query.click()
            self.settle()
        self.assertFalse(self.window._last_formation_result.ok)
        self.assertEqual(self.game.client.sent, [])
        self.window.ed_account.setText("different")
        self.assertFalse(self.window._dash_formation("query"))
        self.assertEqual(self.game.client.sent, [])


if __name__ == "__main__":
    unittest.main()
