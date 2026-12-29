"""Caretaker settings, occupation-only PvP, persistent fences and native GUI controls."""

from copy import deepcopy
from datetime import datetime, timedelta
import json
from pathlib import Path
from types import SimpleNamespace
import tempfile
import unittest
from unittest.mock import Mock, patch

from PyQt5 import QtCore, QtWidgets
import account_dialog as AD
import care_dialog as CD
import care_settings as CS
import gem_care as GC
import gemrealm_run as G
import multi_instance as MI
import nvshen_bot as NB
import nvshen_gui as GUI
import task_feature as TF
import unattended_runtime as U
import test_main_daily_entry as MAIN
from test_gemrealm_runtime import GemSession, hole
from test_multi_daily_entry import accounts


def protected():
    return set(), set(), [], {}


class GemGame(GemSession):
    def __init__(self, occupied=False, count=1):
        super().__init__(occupied, count)
        self.cli.codec = NB.Codec(json.loads(Path("protos.json").read_text(encoding="utf-8")))
        self.cli.now = lambda: 1793340000
        self.bot = SimpleNamespace(cli=self.cli, role=dict(MAIN.ROLE))
        self.my_power = 1000
        self.update_owner = True
        self.native_send = super().send
        self.refresh_role()

    def typed(self, command, value):
        return self.cli.codec.decode(command, self.cli.codec.enc_fields(
            self.cli.codec.recv[str(command)], value))

    def refresh_role(self):
        self.cli.frames = [(10301, self.typed(10301, dict(MAIN.ROLE, power=self.my_power)))]

    def send(self, command, values=None, **kwargs):
        result = self.native_send(command, values, **kwargs)
        if command == 30703 and not self.missing and self.update_owner and values["rob_type"] == 2:
            row = next(row for row in self.holes if (row["page_id"], row["hole_id"]) == (
                values["page_id"], values["hole_id"]))
            row.update(rid=self.bot.role["rid"], name=self.bot.role["name"])
        return None if result is None else self.typed(command, result)


class SettingsTests(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        self.path = Path(self.folder.name) / "settings.json"
        self.patch = patch.object(CS, "SETTINGS_PATH", self.path)
        self.patch.start()
        self.addCleanup(self.patch.stop)

    def test_defaults_are_independent_and_loading_does_not_write(self):
        value = CS.load_settings()
        value["gem"]["tiers"].clear()
        self.assertEqual(CS.load_settings()["gem"]["tiers"], [3, 2, 1])
        self.assertFalse(self.path.exists())

    def test_existing_special_target_and_cutoff_are_retained_without_mutating_legacy(self):
        old = {"gemrealm": {"nemesis_id": 77, "target_name": "Target",
                            "assassinate": True, "cutoff_hours": 6}}
        before = deepcopy(old)
        result = CS.load_settings(old)
        self.assertEqual((result["gem"]["target_rid"], result["gem"]["target_name"],
                          result["gem"]["cutoff_hours"], result["gem"]["assassinate"]),
                         (77, "Target", 6, True))
        self.assertEqual(old, before)

    def test_invalid_tiers_switches_time_budget_names_and_missing_target_rejected(self):
        for path, bad in (
                (("gem", "tiers"), []), (("gem", "tiers"), [True]),
                (("gem", "tiers"), [3, 3]), (("gem", "allow_players"), "false"),
                (("gem", "white_names"), [{}]), (("gem", "white_rids"), [True]),
                (("gem", "black_rids"), [1, 1]), (("gem", "power_percent"), -1),
                (("gem", "assassinate"), True), (("daily", "time"), "24:00"),
                (("daily", "time"), "8:00"), (("dispatch", "cycle_gold"), True),
                (("dispatch", "interval_min"), 0)):
            value = CS.defaults()
            value[path[0]][path[1]] = bad
            with self.subTest(path=path, bad=bad), self.assertRaises(ValueError):
                CS.validate(value)

    def test_reversed_time_range_rejected(self):
        value = CS.defaults()
        value["gem"].update(min_left_min=421, max_left_min=420)
        with self.assertRaises(ValueError):
            CS.validate(value)

    def test_atomic_save_and_stale_editor_refusal_keep_newer_settings(self):
        CS.save_settings(CS.defaults(), None)
        token = CS.fingerprint()
        newer = CS.defaults()
        newer["gem"]["tiers"] = [2]
        CS.save_settings(newer, token)
        with self.assertRaises(RuntimeError):
            CS.save_settings(CS.defaults(), token)
        self.assertEqual(CS.load_settings()["gem"]["tiers"], [2])

    def test_replace_failure_preserves_previous_bytes(self):
        CS.save_settings(CS.defaults())
        before = self.path.read_bytes()
        with patch.object(U.os, "replace", side_effect=OSError("local")):
            with self.assertRaises(OSError):
                CS.save_settings(CS.defaults())
        self.assertEqual(self.path.read_bytes(), before)

    def test_corrupt_settings_are_not_silently_replaced_or_enabled(self):
        self.path.write_text("not-json", encoding="utf-8")
        with self.assertRaises(ValueError):
            CS.load_settings()
        self.assertEqual(self.path.read_text(encoding="utf-8"), "not-json")


class TargetPolicyTests(unittest.TestCase):
    def setUp(self):
        self.ps = CS.defaults()["gem"]
        self.day = 100

    def policy(self, **options):
        return GC.TargetPolicy(dict(self.ps, **options), 1000, protected(), [], self.day)

    def test_power_descending_within_enabled_tier(self):
        low, high = hole(rid=10), hole(page=2, rid=20)
        low["power"], high["power"] = 100, 900
        self.assertEqual(self.policy(empty_first=False).select([low, high]), [high])

    def test_white_wins_over_black_and_special_target(self):
        row = hole(rid=99)
        p = self.policy(white_rids=[99], black_rids=[99], assassinate=True, target_rid=99)
        self.assertEqual(p.select([row]), [])

    def test_own_role_name_id_and_global_keywords_are_never_attacked(self):
        row = hole(rid=99)
        for names, ids, keys in (({"FixtureTarget"}, set(), []), (set(), {99}, []),
                                 (set(), set(), ["Fixture"])):
            p = GC.TargetPolicy(self.ps, 1000, (names, ids, keys, {}), [], self.day)
            self.assertFalse(p.allowed(row))

    def test_blacklist_priority_and_only_mode_do_not_ignore_power_ceiling(self):
        other, black = hole(page=2, rid=10), hole(rid=99)
        other["power"], black["power"] = 900, 500
        self.assertEqual(self.policy(black_rids=[99]).select([other, black]), [black])
        black["power"] = 1001
        self.assertEqual(self.policy(policy="only_blacklist", black_rids=[99]).select([other, black]), [])

    def test_disabled_player_attacks_still_allow_empty_guard(self):
        guard, player = hole(rid=0, left=0), hole(page=2)
        self.assertEqual(self.policy(allow_players=False).select([player, guard]), [guard])

    def test_mid_only_never_falls_back_to_low_or_high(self):
        high, mid, low = hole(hid=1), hole(hid=2), hole(hid=5)
        self.assertEqual(self.policy(tiers=[2]).select([high, mid, low]), [mid])

    def test_time_limits_do_not_filter_free_guards(self):
        guard, early, mature = hole(rid=0, left=0), hole(page=2, left=8 * 3600), hole(page=3)
        self.assertFalse(self.policy().allowed(early))
        self.assertTrue(self.policy(min_left_min=10).allowed(guard))
        self.assertTrue(self.policy().allowed(mature))

    def test_confirmed_losses_not_replayed_until_next_day(self):
        row = hole(rid=99)
        p = GC.TargetPolicy(self.ps, 1000, protected(),
                            [{"day": self.day, "rid": 99, "page": 1, "hole": 1}], self.day)
        self.assertFalse(p.allowed(row))
        p.day += 1
        self.assertTrue(p.allowed(row))

    def test_external_protection_file_change_refuses_before_action(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "white.json"
            p = GC.TargetPolicy(self.ps, 1000, (set(), set(), [], {path: None}), [], self.day)
            path.write_text("{}", encoding="utf-8")
            with self.assertRaises(RuntimeError):
                p.allowed(hole())


class GemCaretakerTests(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        self.path = Path(self.folder.name)
        self.patch = patch.object(GC, "RECEIPT_DIR", self.path)
        self.patch.start()
        self.addCleanup(self.patch.stop)
        self.protection = patch.object(GC, "read_protection", return_value=protected())
        self.protection.start()
        self.addCleanup(self.protection.stop)
        self.game, self.ps = GemGame(), CS.defaults()["gem"]

    def run_gem(self, **options):
        return GC.run_gem_care(self.game, dict(self.ps, **options))

    def sent(self, command):
        return [value for code, value in self.game.calls if code == command]

    def test_takeover_player_sends_occupation_not_rob_only_and_reads_ownership(self):
        self.game.holes = [hole(rid=99, name="OtherPlayer")]
        result = self.run_gem()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.sent(30703), [{"page_id": 1, "hole_id": 1, "rob_type": 2}])
        self.assertTrue(result.replies[0]["occupancy_verified"])
        self.assertEqual(self.game.current["occupy_page_id"], 1)
        self.assertEqual(self.sent(30701), [])
        self.assertIsNone(json.loads(next(self.path.glob("*.json")).read_text())["pending"])

    def test_strongest_eligible_player_is_selected_after_all_details(self):
        self.game.holes = [hole(rid=99), hole(page=2, rid=100)]
        self.game.holes[1]["power"] = 900
        result = self.run_gem(empty_first=False)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.sent(30703)[0]["page_id"], 2)
        commands = [code for code, _ in self.game.calls]
        self.assertGreater(commands.index(30703), 6)

    def test_run_local_location_exclusion_preserves_saved_settings(self):
        self.game.holes = [hole(rid=99), hole(page=2, rid=100)]
        before = deepcopy(self.ps)
        result = GC.run_gem_care(self.game, self.ps, exclude_locations=[(1, 1)])
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.sent(30703), [{"page_id": 2, "hole_id": 1, "rob_type": 2}])
        self.assertEqual(self.ps, before)

    def test_confirmed_rejection_releases_receipt_and_next_run_uses_a_different_pit(self):
        self.game.holes = [hole(), hole(page=2)]
        send = self.game.send

        def reject_first(command, values=None, **kwargs):
            if command == G.CMD_ROB and values["page_id"] == 1:
                self.game.calls.append((command, deepcopy(values)))
                return {"code": 0, "msg": "當前位置正在被挑戰中"}
            return send(command, values, **kwargs)

        self.game.send = reject_first
        first = self.run_gem()
        self.assertFalse(first.ok)
        self.assertTrue(first.replies[0]["retryable"])
        self.assertFalse(first.replies[0]["unknown_write"])
        receipt = json.loads(next(self.path.glob("*.json")).read_text(encoding="utf-8"))
        self.assertIsNone(receipt["pending"])
        self.assertEqual(receipt["rejectedPits"], [{"page": 1, "hole": 1,
                                                    "until": self.game.cli.now() + 2700}])
        self.game.cli.now = lambda: 1793341800
        second = self.run_gem()
        self.assertTrue(second.ok, second.detail)
        self.assertEqual([row["page_id"] for row in self.sent(30703)], [1, 2])

    def test_rejection_with_changed_count_does_not_clear_pending(self):
        self.game.holes = [hole()]
        send = self.game.send

        def reject_after_debit(command, values=None, **kwargs):
            if command == G.CMD_ROB:
                self.game.current["rob_cnt"] = 0
                self.game.current["rob_free_cnt"] = 0
                return {"code": 0, "msg": "當前位置正在被挑戰中"}
            return send(command, values, **kwargs)

        self.game.send = reject_after_debit
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertTrue(result.replies[0]["unknown_write"])
        receipt = json.loads(next(self.path.glob("*.json")).read_text(encoding="utf-8"))
        self.assertIsNotNone(receipt["pending"])

    def test_invalid_run_local_location_exclusion_sends_nothing(self):
        result = GC.run_gem_care(self.game, self.ps, exclude_locations=[(0, 1)])
        self.assertFalse(result.ok)
        self.assertEqual(self.game.calls, [])

    def test_existing_occupation_is_not_abandoned_for_upgrade_or_normal_robbery(self):
        self.game = GemGame(occupied=True)
        result = self.run_gem()
        self.assertTrue(result.ok)
        self.assertTrue(result.replies[0]["held"])
        self.assertEqual([code for code, _ in self.game.calls], [30704])

    def test_white_target_is_never_attacked_even_when_blacklisted(self):
        result = self.run_gem(white_rids=[99], black_rids=[99])
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.sent(30703), [])
        self.assertEqual(self.sent(30702), [])

    def test_no_quota_does_not_buy_abandon_or_scan_eighty_details(self):
        self.game = GemGame(count=0)
        result = self.run_gem()
        self.assertTrue(result.ok)
        self.assertEqual([code for code, _ in self.game.calls], [30704])

    def test_explicit_target_purchase_and_abandon_are_opt_in(self):
        self.game = GemGame(occupied=True, count=0)
        result = GC.run_gem_care(self.game, dict(self.ps, assassinate=True,
            target_name="FixtureTarget"), buy_rob=True)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(len(self.sent(30701)), 1)
        self.assertEqual(len(self.sent(30702)), 1)
        self.assertEqual(self.sent(30703)[0]["rob_type"], 2)

    def test_protected_target_filter_does_not_buy_or_abandon(self):
        self.game = GemGame(occupied=True, count=0)
        result = GC.run_gem_care(self.game, dict(self.ps, assassinate=True,
            target_name="FixtureTarget"), buy_rob=True, target_filter=lambda _: False)
        self.assertTrue(result.ok, result.detail)
        self.assertFalse(self.sent(30701) or self.sent(30702) or self.sent(30703))

    def test_missing_target_does_not_attack_someone_else_or_release_own_pit(self):
        self.game = GemGame(occupied=True)
        result = self.run_gem(assassinate=True, target_name="Absent")
        self.assertTrue(result.ok, result.detail)
        self.assertFalse(self.sent(30703) or self.sent(30702))

    def test_special_target_takes_priority_over_old_cutoff(self):
        self.game = GemGame(occupied=True)
        result = self.run_gem(assassinate=True, target_name="FixtureTarget")
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(len(self.sent(30702)), 1)
        self.assertEqual(self.sent(30703)[0]["rob_type"], 2)
        self.game = GemGame(occupied=True)
        self.game.holes[0]["left_time"] = 7 * 3600
        result = self.run_gem(assassinate=True, target_name="FixtureTarget")
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(len(self.sent(30702)), 1)

    def test_special_target_matches_simplified_name_and_ignores_normal_filters(self):
        self.game.holes = [hole(hid=5, rid=99, name="葉落翩然")]
        self.game.holes[0]["power"] = 9000
        result = self.run_gem(assassinate=True, target_name="叶落翩然", target_rid=0,
                              tiers=[3], allow_players=False, power_percent=1,
                              policy="only_blacklist")
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(len(self.sent(30703)), 1)

    def test_unknown_ack_is_persistent_and_never_replayed_on_restart(self):
        self.game.missing = True
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertTrue(result.replies[0]["unknown_write"])
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertEqual(len(self.sent(30703)), 1)

    def test_confirmed_loss_is_recorded_and_same_player_not_attacked_again_that_day(self):
        self.game.update_owner = False
        native_send, native_battle = self.game.send, self.game.cli.send
        def send(command, *args, **kwargs):
            result = native_send(command, *args, **kwargs)
            if command == 30703:
                self.game.current["occupy_page_id"] = self.game.current["occupy_hole_id"] = 0
            return result
        def battle(command, values):
            if command == 20062:
                self.game.calls.append((command, values))
                self.game.cli.frames.extend([(20062, {"code": 1}),
                                             (20006, {"combat_type": 30, "result": 0})])
            else:
                native_battle(command, values)
        self.game.send, self.game.cli.send = send, battle
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertTrue(result.replies[0]["retryable"])
        value = json.loads(next(self.path.glob("*.json")).read_text())
        self.assertIsNone(value["pending"])
        self.assertEqual(value["losses"][0]["rid"], 99)
        self.game.current["rob_free_cnt"] = 1
        result = self.run_gem()
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(len(self.sent(30703)), 1)

    def test_wrong_owner_after_winning_is_not_reported_as_occupied(self):
        self.game.update_owner = False
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertTrue(result.replies[0]["unknown_write"])
        self.assertIsNotNone(json.loads(next(self.path.glob("*.json")).read_text())["pending"])

    def test_target_gets_stronger_during_team_preflight_no_action_or_abandon(self):
        native = self.game.send
        def send(command, *args, **kwargs):
            result = native(command, *args, **kwargs)
            if command == 11211:
                self.game.holes[0]["power"] = 1001
            return result
        self.game.send = send
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertTrue(result.replies[0]["retryable"])
        self.assertEqual(self.sent(30703), [])
        self.assertEqual(self.sent(30702), [])

    def test_incomplete_current_state_can_retry_without_a_mutation_reservation(self):
        self.game.send = Mock(return_value={})
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertTrue(result.replies[0]["retryable"])
        self.assertEqual(list(self.path.glob("*.json")), [])

    def test_stale_role_push_cannot_be_used_for_relative_power_limit(self):
        self.game.cli.frames[0][1]["rid"] += 1
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertEqual(self.sent(30703), [])

    def test_changed_target_while_selecting_never_switches_to_another_victim(self):
        self.game.changed = True
        result = self.run_gem()
        self.assertFalse(result.ok)
        self.assertEqual(self.sent(30703), [])
        self.assertTrue(result.replies[0]["retryable"])

    def test_registered_entry_routes_only_explicit_caretaker_mode(self):
        with patch.object(TF, "make_r", return_value=self.game):
            result = TF.mk_gemrealm().run(self.game.bot, {"params": {
                "gemrealm": {"caretaker": True, "rules": self.ps}}})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["kind"], "gem-caretaker")


class PlannerTests(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        self.state = U.CareState(Path(self.folder.name) / "ledger.json")
        self.state.enable(True)
        self.addCleanup(self.state.close)
        self.options = CS.defaults()
        self.options["daily"]["enabled"] = False
        self.options["dispatch"]["enabled"] = False
        self.options["exploration"]["enabled"] = False
        self.now = datetime(2026, 10, 30, 12, 0, tzinfo=U.TZ)

    def plan(self, roles=None, now=None):
        return self.state.plan(roles or [MAIN.ACCOUNT], now or self.now, self.options)

    def test_gem_has_own_interval_and_does_not_run_daily_or_dispatch(self):
        plan = self.plan()
        self.assertEqual(plan["kind"], "gem")
        self.state.begin(plan)
        self.state.finish(plan, {"fixture": {"gemcare": {"ok": True}}}, self.now)
        self.assertIsNone(self.plan())
        self.assertEqual(self.plan(now=self.now + timedelta(minutes=5))["kind"], "gem")

    def test_unknown_gem_does_not_disable_dispatch_and_survives_restart(self):
        self.state.begin(self.plan())
        self.state.close()
        self.state.acquire()
        self.assertIsNone(self.plan())
        self.options["dispatch"]["enabled"] = True
        self.assertEqual(self.plan()["kind"], "maintenance")

    def test_unknown_dispatch_does_not_disable_gem(self):
        key = U.account_key(MAIN.ACCOUNT)
        value = deepcopy(self.state.value)
        value["roles"][key] = {"maintenance_state": "blocked"}
        self.state.commit(value)
        self.assertEqual(self.plan()["kind"], "gem")

    def test_custom_daily_clock_and_disabled_catchup(self):
        self.options["gem"]["enabled"] = False
        self.options["daily"].update(enabled=True, time="13:10", catch_up=False)
        self.assertIsNone(self.plan())
        self.assertEqual(self.plan(now=self.now.replace(hour=13, minute=10))["kind"], "daily")
        self.assertIsNone(self.plan(now=self.now.replace(hour=14)))

    def test_all_jobs_disabled_is_idle_without_creating_reservations(self):
        self.options["gem"]["enabled"] = False
        self.assertIsNone(self.plan())
        self.assertEqual(self.state.value["roles"], {})

    def test_idle_and_gold_are_independent_modules(self):
        self.options["gem"]["enabled"] = False
        self.options["dispatch"]["idle_enabled"] = True
        self.assertEqual(self.plan()["kind"], "maintenance")
        self.options["dispatch"]["idle_enabled"] = False
        self.options["goldtouch"]["enabled"] = True
        plan = self.plan()
        self.assertEqual(plan["kind"], "goldtouch")
        self.state.begin(plan)
        self.state.finish(plan, {"fixture": {"taskResults": {
            "goldtouch": {"ok": True}}}}, self.now)
        self.assertIsNone(self.plan())
        self.assertEqual(self.plan(now=self.now + timedelta(minutes=15))["kind"], "goldtouch")

    def test_special_target_precedes_daily_and_maintenance(self):
        self.options["daily"]["enabled"] = True
        self.options["dispatch"]["enabled"] = True
        self.options["gem"].update(assassinate=True, target_name="叶落翩然")
        self.assertEqual(self.plan()["kind"], "gem")

    def test_failed_gem_can_retry_only_when_no_unknown_mutation_remains(self):
        plan = self.plan()
        self.state.begin(plan)
        self.state.finish(plan, {"fixture": {"gemcare": {"ok": False, "retryable": True}}}, self.now)
        later = self.now + timedelta(minutes=5)
        plan = self.plan(now=later)
        self.assertEqual(plan["kind"], "gem")
        self.state.begin(plan)
        self.state.finish(plan, {"fixture": {"gemcare": {"ok": False, "retryable": False}}}, later)
        self.assertIsNone(self.plan(now=later + timedelta(days=1)))

    def test_exhausted_role_does_not_remove_other_roles_individual_budget(self):
        self.options["gem"]["enabled"] = False
        self.options["dispatch"]["enabled"] = True
        self.options["dispatch"]["unlimited"] = False
        rows = accounts()
        value = deepcopy(self.state.value)
        value["roles"][U.account_key(rows[0])] = {"spent": 600, "spend_day": "2026-10-30"}
        self.state.commit(value)
        plan = self.plan(rows)
        self.assertEqual(plan["gold_budget"], 0)
        self.assertEqual(len(plan["accounts"]), 1)
        self.state.begin(plan)
        self.state.finish(plan, {"fixture": {"maintenance": {"ok": True, "gold": 0}}}, self.now)
        second = self.plan(rows)
        self.assertEqual(second["accounts"], [rows[1]])
        self.assertEqual(second["gold_budget"], 120)


class DialogTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)

    def test_full_roundtrip_preserves_every_setting_and_uint32_power(self):
        value = CS.defaults()
        value["gem"]["max_power"] = 0xffffffff
        dialog = CD.CareSettingsDialog(value)
        self.addCleanup(dialog.deleteLater)
        self.assertEqual(value, dialog.result_settings())

    def test_cancel_and_tab_changes_do_not_mutate_input(self):
        value = CS.defaults()
        dialog = CD.CareSettingsDialog(value)
        self.addCleanup(dialog.deleteLater)
        dialog.widgets["gem.allow_players"].setChecked(False)
        dialog.tabs.setCurrentIndex(3)
        dialog.reject()
        self.assertTrue(value["gem"]["allow_players"])

    def test_invalid_lists_or_empty_tiers_keep_dialog_open_and_show_error(self):
        dialog = CD.CareSettingsDialog(CS.defaults())
        self.addCleanup(dialog.deleteLater)
        dialog.widgets["gem.white_rids"].setPlainText("123\nbad")
        dialog.accept()
        self.assertNotEqual(dialog.result(), QtWidgets.QDialog.Accepted)
        self.assertTrue(dialog.error.text())
        dialog.widgets["gem.white_rids"].clear()
        for check in dialog.tiers.values():
            check.setChecked(False)
        dialog.accept()
        self.assertTrue(dialog.error.text())


class MainSettingsTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)
    cleanup_window = MAIN.MainDailyTests.cleanup_window
    spin = MAIN.MainDailyTests.spin
    event = MAIN.MainDailyTests.event

    def setUp(self):
        MAIN.MainDailyTests.setUp(self)
        self.settings_path = Path(self.folder.name) / "care-settings.json"
        self.extra = [patch.object(CS, "SETTINGS_PATH", self.settings_path),
                      patch.object(U, "STATE_PATH", Path(self.folder.name) / "care-ledger.json")]
        for item in self.extra:
            item.start()
            self.addCleanup(item.stop)

    def test_settings_modal_owns_main_and_timer_cannot_reenter(self):
        def accept(dialog):
            self.assertTrue(self.window._operation_active())
            with patch.object(self.window, "_start_multi") as start:
                self.window._care_tick()
                start.assert_not_called()
            dialog.widgets["gem.allow_players"].setChecked(False)
            return QtWidgets.QDialog.Accepted
        with patch.object(CD.CareSettingsDialog, "exec_", accept):
            self.window._edit_care()
        self.assertFalse(CS.load_settings()["gem"]["allow_players"])
        self.assertFalse(self.window._operation_active())
        GUI.save_choices.assert_not_called()

    def test_stop_rejects_stale_accepted_settings_without_writing(self):
        def stale(dialog):
            self.window.on_stop()
            return QtWidgets.QDialog.Accepted
        with patch.object(CD.CareSettingsDialog, "exec_", stale):
            self.window._edit_care()
        self.assertFalse(self.settings_path.exists())

    def test_gem_phase_runs_serially_and_uses_saved_policy_without_changing_manual_tasks(self):
        state = U.CareState(Path(self.folder.name) / "plan.json")
        self.addCleanup(state.close)
        state.enable(True)
        value = CS.defaults()
        value["daily"]["enabled"] = value["dispatch"]["enabled"] = False
        value["gem"]["tiers"] = [2]
        plan = state.plan([MAIN.ACCOUNT], settings=value)
        original = self.window.checked_keys()
        with patch.object(MI.MultiWorker, "start"):
            self.assertTrue(self.window._start_multi(care_plan=plan))
            runner = self.window.multi_worker.mr
            self.assertEqual(runner.keys, ["gemrealm"])
            self.assertEqual(runner.concurrency, 1)
            self.assertEqual(runner.params["gemrealm"]["rules"]["tiers"], [2])
        self.window._multi_active = False
        self.window.multi_worker = None
        self.assertEqual(self.window.checked_keys(), original)


if __name__ == "__main__":
    unittest.main()
