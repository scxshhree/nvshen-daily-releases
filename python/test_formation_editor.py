"""Manual board editing shares the pinned Main lifetime and exact readback."""

from copy import deepcopy
import threading
import unittest
from unittest.mock import patch

from PyQt5 import QtCore, QtWidgets
import formation_runtime as F
import gui_bridge as GB
import task_feature as TF
import query_runtime as Q
from task_registry import TaskResult
import test_formation_runtime as T
import test_detail_runtime as D


def ship(ident, step=1):
    return {"id": ident, "step": step, "lucky": 0, "lucky_endtime": 0,
            "seal": 0, "add_attr": [], "skill": [], "look_id": 0, "refine_lev": 0}


class EditorSession(T.FormationSession):
    def __init__(self):
        super().__init__()
        self.ships = [ship(ident) for ident in (3, 4, 5, 7, 8)]

    def route(self, command, values):
        if command == 24100:
            self.after_send(command)
            return {"hallows": deepcopy(self.ships)}
        return super().route(command, values)


class EditorRuntimeTests(unittest.TestCase):
    setUp = T.FormationRuntimeTests.setUp
    calls = T.FormationRuntimeTests.calls

    def game_with_ships(self):
        self.game = EditorSession()
        self.reader = Q.QueryReader(self.game.reader)

    def test_names_include_all_eight_actual_client_ships(self):
        names = F.hallows_names()
        self.assertEqual(len(names), 8)
        self.assertEqual(names[7], "蓋亞")
        self.assertEqual(names[8], "伊西斯")

    def test_editor_snapshot_reads_current_mode_full_roster_active_ships_and_level(self):
        self.game_with_ships()
        info = F.editor_snapshot(self.reader, "heavenboss")
        self.assertEqual(len(info["current"]["teams"]), 2)
        self.assertEqual(len(info["heroes"]), 12)
        self.assertEqual([row["id"] for row in info["hallows"]], [3, 4, 5, 7, 8])
        self.assertGreater(info["level"], 0)
        self.assertEqual(self.calls(), [25210, 11025, 24100])

    def test_bad_or_duplicate_hallows_never_publish_partial_list(self):
        self.game_with_ships()
        original = self.game.route
        for value in (None, {}, {"hallows": None}, {"hallows": [ship(7)] * 2},
                      {"hallows": [dict(ship(7), step=True)]},
                      {"hallows": [dict(ship(7), _trailing=1)]}):
            self.game.client.handler = lambda cmd, values: value if cmd == 24100 else original(cmd, values)
            with self.subTest(value=value), self.assertRaises(ValueError):
                F.active_hallows(self.reader)

    def test_editor_can_change_settings_only_with_explicit_capability_and_fresh_activation(self):
        self.game_with_ships()
        plan = F.preview(self.reader, "arena")
        plan["target"][0]["hallows_id"] = 7
        plan["target"][0]["formation_type"] = 14
        result, _ = F.save(self.reader, "arena", plan)
        self.assertFalse(result.ok)
        self.assertNotIn(11212, self.calls())
        result, info = F.save(self.reader, "arena", plan, allow_settings=True)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(info["teams"][0]["hallows_id"], 7)
        self.assertEqual(info["teams"][0]["formation_type"], 14)
        self.assertEqual(self.calls().count(24100), 1)
        self.assertEqual(self.calls().count(11212), 1)

    def test_unactivated_ship_or_locked_formation_is_refused_before_save(self):
        self.game_with_ships()
        plan = F.preview(self.reader, "arena")
        plan["target"][0]["hallows_id"] = 6
        result, _ = F.save(self.reader, "arena", plan, allow_settings=True)
        self.assertFalse(result.ok)
        self.assertNotIn(11212, self.calls())
        plan["target"][0]["hallows_id"] = 5
        plan["target"][0]["formation_type"] = 14
        with patch.object(self.reader, "assets", return_value={"lev": 1}):
            result, _ = F.save(self.reader, "arena", plan, allow_settings=True)
        self.assertFalse(result.ok)
        self.assertNotIn(11212, self.calls())

    def test_manual_heaven_edit_preserves_other_team_in_atomic_save(self):
        self.game_with_ships()
        base = F.query(self.reader, "heavenboss")
        target = deepcopy(base["teams"])
        target[0]["pos_info"][0], target[0]["pos_info"][1] = (
            dict(target[0]["pos_info"][0], id=2), dict(target[0]["pos_info"][1], id=1))
        result, after = F.save(self.reader, "heavenboss", {
            "mode": "heavenboss", "base": base, "target": target}, allow_settings=True)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(after["teams"][1], base["teams"][1])
        self.assertEqual(self.calls().count(25211), 1)

    def test_existing_empty_second_team_can_be_preserved_but_not_created_by_clearing(self):
        self.game_with_ships()
        self.game.heaven["formations"][1]["pos_info"] = []
        base = F.query(self.reader, "heavenboss")
        target = deepcopy(base["teams"])
        target[0]["pos_info"][0]["id"] = 12
        plan = {"mode": "heavenboss", "base": base, "target": target}
        result, after = F.save(self.reader, "heavenboss", plan, allow_settings=True)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(after["teams"][1], base["teams"][1])
        bad = deepcopy(plan)
        bad["target"][0]["pos_info"] = []
        with self.assertRaisesRegex(ValueError, "为空"):
            F.validate_plan(bad, "heavenboss", allow_settings=True)
        with self.assertRaisesRegex(ValueError, "为空"):
            F.validate_plan(plan, "heavenboss")


class EditorMainTests(unittest.TestCase):
    setUpClass = classmethod(D.DetailMainTests.setUpClass.__func__)
    cleanup_window = D.DetailMainTests.cleanup_window
    connect_fixture = D.DetailMainTests.connect_fixture
    spin = D.DetailMainTests.spin
    event = D.DetailMainTests.event
    cleanup_details = D.DetailMainTests.cleanup_details

    def setUp(self):
        D.DetailMainTests.setUp(self)
        self.game = EditorSession()
        self.bot = self.game.bot
        self.connect_fixture()
        self.extra.append(patch.object(TF, "make_r", return_value=self.game.reader))
        self.extra[-1].start()

    def open_editor(self):
        self.window.on_content(3)
        self.editor = self.window.content_tabs.p_form
        self.dialogs.append(self.window.content_win)
        self.settle()
        self.assertTrue(self.editor.last_result.ok, self.editor.lb.text())
        return self.editor

    def settle(self):
        self.spin(lambda: not self.window._operation_active())

    def commands(self):
        return [cmd for cmd, _ in self.game.client.sent]

    def test_actual_content_menu_opens_editor_without_loading_unrelated_panels(self):
        editor = self.open_editor()
        self.assertEqual(self.commands(), [11211, 11025, 24100])
        self.assertEqual(len(editor.heroes), 12)
        self.assertEqual(len(editor.cur), 6)
        self.assertEqual(editor.cur_hallows(), 5)
        self.assertIn("競技場", editor.txt.toPlainText())
        self.assertTrue(editor.btn_save.isEnabled())
        self.assertFalse(editor.btn_stop.isEnabled())

    def test_query_off_gui_keeps_main_and_content_reserved_until_true_finished(self):
        editor = self.open_editor()
        entered, release, threads = self.event(), self.event(), []
        original = F.editor_snapshot
        def query(*args):
            threads.append(threading.get_ident())
            entered.set()
            release.wait(4)
            return original(*args)
        with patch.object(F, "editor_snapshot", side_effect=query):
            editor.btn_query.click()
            self.spin(entered.is_set)
            self.assertNotEqual(threads, [threading.get_ident()])
            worker = self.window.worker
            self.assertTrue(editor.has_active_work())
            self.assertFalse(self.window.btn_daily.isEnabled())
            self.assertFalse(editor.btn_save.isEnabled())
            self.assertTrue(editor.btn_stop.isEnabled())
            self.assertFalse(self.window.content_tabs.tabBar().isEnabled())
            self.window.on_simple_daily()
            self.window.content_tabs.refresh_all()
            self.assertIs(self.window.worker, worker)
            release.set()
            self.settle()
        self.assertTrue(editor.last_result.ok)
        self.assertTrue(self.window.content_tabs.tabBar().isEnabled())

    def test_heaven_second_team_is_visible_and_preserved_while_editing_first(self):
        editor = self.open_editor()
        editor.cb_mode.setCurrentIndex(editor.cb_mode.findData("heavenboss"))
        editor.btn_query.click()
        self.settle()
        self.assertEqual(editor.cb_team.count(), 2)
        other = deepcopy(editor._teams[1])
        editor._on_swap(1, 2)
        first = deepcopy(editor._teams[0])
        editor.cb_team.setCurrentIndex(1)
        self.assertEqual(editor.cur[1]["partner_id"], other["pos_info"][0]["id"])
        self.assertEqual(editor.cur_hallows(), 4)
        editor.cb_team.setCurrentIndex(0)
        self.assertEqual(editor._teams[0], first)
        with patch.object(QtWidgets.QMessageBox, "question", return_value=QtWidgets.QMessageBox.Yes):
            editor.btn_save.click()
            self.settle()
        self.assertTrue(editor.last_result.ok, editor.lb.text())
        self.assertEqual(self.game.heaven["formations"][1], other)
        self.assertEqual(self.commands().count(25211), 1)

    def test_query_preserves_sparse_saved_positions_instead_of_renumbering(self):
        self.game.common[1]["pos_info"] = [{"pos": 2, "id": 1}, {"pos": 6, "id": 2}]
        editor = self.open_editor()
        self.assertEqual(set(editor.cur), {2, 6})
        self.assertEqual(editor.cur[2]["partner_id"], 1)

    def test_team_switch_hides_retired_slots_before_the_next_event_loop(self):
        editor = self.open_editor()
        board = editor.board
        old = list(board.slots.values())
        board.set_formation(F.FD.by_type(1))
        self.assertTrue(all(slot.isHidden() for slot in old))
        newer = list(board.slots.values())
        board.set_formation(F.FD.by_type(12))
        self.assertTrue(all(slot.isHidden() for slot in newer))
        self.assertEqual(len(board.slots), 6)
        geometry = [slot.geometry() for slot in board.slots.values()]
        for index, rect in enumerate(geometry):
            self.assertFalse(any(rect.intersects(other) for other in geometry[index + 1:]))

    def test_empty_second_team_displays_and_stays_empty_when_editing_first(self):
        self.game.heaven["formations"][1]["pos_info"] = []
        editor = self.open_editor()
        editor.cb_mode.setCurrentIndex(editor.cb_mode.findData("heavenboss"))
        editor.btn_query.click()
        self.settle()
        editor.btn_auto.click()
        first = deepcopy(editor._teams[0])
        editor.cb_team.setCurrentIndex(1)
        self.assertEqual(editor.cur, {})
        editor.cb_team.setCurrentIndex(0)
        self.assertEqual(editor._teams[0], first)
        with patch.object(QtWidgets.QMessageBox, "question", return_value=QtWidgets.QMessageBox.Yes):
            editor.btn_save.click()
            self.settle()
        self.assertTrue(editor.last_result.ok, editor.lb.text())
        self.assertEqual(self.game.heaven["formations"][1]["pos_info"], [])

    def test_local_drag_swap_auto_clear_never_send_without_confirmation(self):
        editor = self.open_editor()
        self.game.client.sent.clear()
        editor._place(1, editor.heroes[-1])
        editor._on_swap(1, 2)
        editor.btn_auto.click()
        self.assertEqual(len(editor.cur), 6)
        with patch.object(QtWidgets.QMessageBox, "question", return_value=QtWidgets.QMessageBox.No):
            editor.btn_save.click()
        editor.btn_clear.click()
        self.assertEqual(editor.cur, {})
        self.assertEqual(self.commands(), [])

    def test_confirmed_save_requeries_exact_state_and_unknown_ack_requires_new_query(self):
        editor = self.open_editor()
        editor.btn_auto.click()
        self.game.ack = None
        with patch.object(QtWidgets.QMessageBox, "question", return_value=QtWidgets.QMessageBox.Yes):
            editor.btn_save.click()
            self.settle()
        self.assertFalse(editor.last_result.ok)
        self.assertFalse(editor.btn_save.isEnabled())
        self.assertFalse(editor.save())
        self.assertEqual(self.commands().count(11212), 1)
        editor.btn_query.click()
        self.settle()
        self.assertTrue(editor.btn_save.isEnabled())

    def test_modal_role_mode_or_account_change_never_writes(self):
        for change in ("mode", "role", "account"):
            editor = self.open_editor()
            self.game.client.sent.clear()
            def confirm(*_args):
                if change == "mode":
                    editor.cb_mode.setCurrentIndex(1)
                elif change == "role":
                    self.bot.role["rid"] += 1
                else:
                    self.window.ed_account.setText("other-fixture")
                return QtWidgets.QMessageBox.Yes
            with patch.object(QtWidgets.QMessageBox, "question", side_effect=confirm):
                self.assertFalse(editor.save())
            self.assertEqual(self.commands(), [])
            self.window.ed_account.setText(self.window._connected_account[0])

    def test_hallows_refresh_only_lists_active_eight_table_names_preserving_selection(self):
        editor = self.open_editor()
        editor.cb_hallows.setCurrentIndex(editor.cb_hallows.findData(8))
        editor.btn_hallows.click()
        self.settle()
        self.assertTrue(editor.last_result.ok)
        self.assertEqual(editor.cur_hallows(), 8)
        self.assertIn("伊西斯", editor.cb_hallows.currentText())
        self.assertEqual(editor.cb_hallows.findData(6), -1)

    def test_labyrinth_is_current_party_readonly_and_cannot_start_adventure(self):
        editor = self.open_editor()
        editor.cb_mode.setCurrentIndex(editor.cb_mode.findData("labyrinth"))
        editor.btn_query.click()
        self.settle()
        self.assertTrue(editor.last_result.ok)
        self.assertFalse(editor.btn_save.isEnabled())
        self.assertFalse(editor.save())
        self.assertNotIn(20605, self.commands())

    def test_planes_rental_flag_and_names_survive_local_placement_and_save(self):
        editor = self.open_editor()
        editor.cb_mode.setCurrentIndex(editor.cb_mode.findData("planes"))
        editor.btn_query.click()
        self.settle()
        editor.btn_auto.click()
        self.assertTrue(all(row["flag"] == 1 for row in editor.cur.values()))
        with patch.object(QtWidgets.QMessageBox, "question", return_value=QtWidgets.QMessageBox.Yes):
            editor.btn_save.click()
            self.settle()
        self.assertTrue(editor.last_result.ok, editor.lb.text())
        self.assertTrue(all(row["flag"] == 1 for row in self.game.planes["pos_info"]))

    def test_content_close_stops_nonblocking_and_keeps_borrowed_transport(self):
        editor = self.open_editor()
        entered, release = self.event(), self.event()
        original = F.editor_snapshot
        def query(*args):
            entered.set()
            release.wait(4)
            return original(*args)
        with patch.object(F, "editor_snapshot", side_effect=query):
            editor.btn_query.click()
            self.spin(entered.is_set)
            self.assertFalse(self.window.content_win.close())
            self.game.client.close.assert_not_called()
            release.set()
            self.spin(lambda: not editor.has_active_work()
                      and self.window.content_win.isHidden())
        self.assertFalse(editor.last_result.ok)
        self.bot.close.assert_not_called()

    def test_early_done_cannot_publish_or_unlock_before_real_thread_finish(self):
        editor = self.open_editor()
        old = deepcopy(editor.cur)
        entered, release = self.event(), self.event()
        def run(worker):
            worker.snapshot = {"current": {"invalid": True}}
            worker.done.emit({"formation": TaskResult(True, 0, "Fixture")})
            entered.set()
            release.wait(4)
            worker.snapshot = None
            worker._stop = True
        with patch.object(GB.GuiFormationWorker, "run", run):
            editor.btn_query.click()
            self.spin(entered.is_set)
            self.assertTrue(editor.has_active_work())
            self.assertEqual(editor.cur, old)
            self.assertFalse(editor.btn_save.isEnabled())
            release.set()
            self.settle()
        self.assertFalse(editor.last_result.ok)

    def test_constructor_or_start_failure_restores_editor_and_main(self):
        editor = self.open_editor()
        for method in ("__init__", "start"):
            with patch.object(GB.GuiFormationWorker, method, side_effect=RuntimeError("Fixture")):
                self.assertFalse(editor.refresh())
            self.assertFalse(editor.has_active_work())
            self.assertTrue(editor.btn_query.isEnabled())
            self.assertTrue(self.window.btn_daily.isEnabled())
            self.assertFalse(editor.btn_save.isEnabled())

    def test_main_close_stops_editor_before_closing_original_session(self):
        editor = self.open_editor()
        self.window.show()
        entered, release = self.event(), self.event()
        original = F.editor_snapshot
        def query(*args):
            entered.set()
            release.wait(4)
            return original(*args)
        with patch.object(F, "editor_snapshot", side_effect=query):
            editor.btn_query.click()
            self.spin(entered.is_set)
            self.assertFalse(self.window.close())
            self.bot.close.assert_not_called()
            release.set()
            self.spin(lambda: not self.window.isVisible())
        self.bot.close.assert_called_once()

    def test_poststart_failure_keeps_both_reservations_until_thread_finished(self):
        editor = self.open_editor()
        entered, release = self.event(), self.event()
        original, original_start = F.editor_snapshot, GB.GuiFormationWorker.start
        def query(*args):
            entered.set()
            release.wait(4)
            return original(*args)
        def start(worker):
            original_start(worker)
            entered.wait(2)
            raise RuntimeError("Fixture post-start failure")
        with patch.object(F, "editor_snapshot", side_effect=query), \
                patch.object(GB.GuiFormationWorker, "start", start):
            self.assertFalse(editor.refresh())
            self.assertTrue(editor.has_active_work())
            self.assertTrue(self.window._operation_active())
            self.assertFalse(editor.btn_query.isEnabled())
            release.set()
            self.settle()
        self.assertFalse(editor.last_result.ok)

    def test_denied_authorization_or_other_selected_account_never_queries(self):
        editor = self.open_editor()
        self.game.client.sent.clear()
        with patch.object(D.MAIN.LG, "check", return_value=(False, "fake", "Fixture")):
            editor.btn_query.click()
            self.settle()
        self.assertFalse(editor.last_result.ok)
        self.assertEqual(self.commands(), [])
        self.window.ed_account.setText("other-fixture")
        self.assertFalse(editor.refresh())
        self.assertEqual(self.commands(), [])

    def test_mode_change_during_query_cancels_late_snapshot_without_redisplay(self):
        editor = self.open_editor()
        entered, release = self.event(), self.event()
        original = F.editor_snapshot
        def query(*args):
            entered.set()
            release.wait(4)
            return original(*args)
        with patch.object(F, "editor_snapshot", side_effect=query):
            editor.btn_query.click()
            self.spin(entered.is_set)
            editor.cb_mode.setCurrentIndex(1)
            release.set()
            self.settle()
        self.assertFalse(editor.last_result.ok)
        self.assertEqual(editor.heroes, [])
        self.assertFalse(editor.btn_save.isEnabled())
        self.game.client.close.assert_not_called()

    def test_bad_refresh_never_reuses_previous_roster_as_new_save_authority(self):
        editor = self.open_editor()
        old = deepcopy(editor.cur)
        original = self.game.route
        self.game.client.handler = lambda cmd, values: None if cmd == 11025 else original(cmd, values)
        editor.btn_query.click()
        self.settle()
        self.assertFalse(editor.last_result.ok)
        self.assertEqual(editor.cur, old)
        self.assertFalse(editor.btn_save.isEnabled())
        self.assertFalse(editor.save())
        self.assertNotIn(11212, self.commands())

    def test_drag_cannot_inject_unknown_hero_or_duplicate_another_teams_partner(self):
        editor = self.open_editor()
        old = deepcopy(editor.cur)
        editor._on_drop_partner(1, {"partner_id": 999, "flag": 0, "bid": 999})
        self.assertEqual(editor.cur, old)
        editor.cb_mode.setCurrentIndex(editor.cb_mode.findData("heavenboss"))
        editor.btn_query.click()
        self.settle()
        old = deepcopy(editor.cur)
        other_id = editor._teams[1]["pos_info"][0]["id"]
        hero = next(row for row in editor.heroes if row["partner_id"] == other_id)
        editor._on_drop_partner(1, hero)
        self.assertEqual(editor.cur, old)
        self.assertIn("另一支队伍", editor.lb.text())


if __name__ == "__main__":
    unittest.main()
