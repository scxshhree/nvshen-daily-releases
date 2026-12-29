"""Malformed daily settings must never turn into an executable default plan."""

from copy import deepcopy
import unittest
from unittest.mock import Mock, patch

import daily_runtime as DR
import multi_instance as MI
import task_feature as TF
import test_main_daily_entry as MAIN
from test_multi_daily_entry import accounts


class DailyProfileSafetyTests(unittest.TestCase):
    def test_falsey_or_nonmapping_roots_are_not_default_profiles(self):
        for value in (False, [], "", 0, 1, "fixture", ["mail"]):
            with self.subTest(value=value), self.assertRaises(ValueError):
                DR.simple_daily_profile(value)

    def test_none_and_empty_mapping_still_use_independent_defaults(self):
        keys, params = DR.simple_daily_profile(None)
        other_keys, other = DR.simple_daily_profile({})
        self.assertEqual(keys, other_keys)
        self.assertEqual(params, other)
        params["dispatch"]["max_orders"] = 0
        self.assertEqual(other["dispatch"]["max_orders"], 100)

    def test_daily_dispatch_uses_unlimited_refresh_without_changing_other_spending(self):
        _, params = DR.simple_daily_profile({})
        dispatch = params["dispatch"]
        self.assertIsNone(dispatch["gold_budget"])
        self.assertTrue(dispatch["unlimited"])
        self.assertTrue(dispatch["options"]["unlimited"])
        self.assertEqual(dispatch["options"]["max_refresh"], 1000)
        self.assertEqual(params["fastcombat"]["max_buy_gold"], 0)
        self.assertFalse(params["fastcombat"]["buy_50"])
        self.assertFalse(params["element"]["buy_count"])

    def test_daily_task_settings_must_be_mappings_even_when_falsey(self):
        for key in (*DR.SIMPLE_DAILY_FLOW, "actchain", "festivalclaim"):
            for value in (None, False, [], ""):
                with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                    DR.simple_daily_profile({key: value})

    def test_world_boss_runs_before_other_battles_and_can_keep_free_only(self):
        keys, params = DR.simple_daily_profile({})
        self.assertLess(keys.index("valentine"), keys.index("arena"))
        self.assertEqual((params["valentine"]["max_fights"], params["valentine"]["max_buy"],
                          params["valentine"]["max_diamonds"]), (4, 2, 400))
        self.assertTrue(params["valentine"]["skip_after_first"])
        _, free = DR.simple_daily_profile({"valentine": {"daily_buy": False}})
        self.assertEqual(free["valentine"]["max_buy"], 0)
        self.assertFalse(free["valentine"]["allow_buy"])

    def test_capped_budgets_do_not_accept_bool_float_string_or_negative(self):
        for key, field in (("tower", "max_buy"), ("stonedun", "max_sweep"),
                           ("dispatch", "max_orders"), ("dispatch", "refresh_max")):
            for value in (True, False, -1, 1.0, "0", None):
                with self.subTest(key=key, field=field, value=value), self.assertRaises(ValueError):
                    DR.simple_daily_profile({key: {field: value}})

    def test_zero_budgets_are_preserved_and_high_integer_limits_are_capped(self):
        saved = {"tower": {"max_buy": 0}, "stonedun": {"max_sweep": 0},
                 "dispatch": {"max_orders": 0, "refresh_max": 0}}
        original = deepcopy(saved)
        _, result = DR.simple_daily_profile(saved)
        for key, fields in saved.items():
            for field, value in fields.items():
                self.assertEqual(result[key][field], value)
        self.assertEqual(saved, original)
        _, result = DR.simple_daily_profile({
            "tower": {"max_buy": 9}, "stonedun": {"max_sweep": 99},
            "dispatch": {"max_orders": 99, "refresh_max": 99}})
        self.assertEqual((result["tower"]["max_buy"], result["stonedun"]["max_sweep"],
                          result["dispatch"]["max_orders"], result["dispatch"]["refresh_max"]),
                         (1, 2, 100, 99))

    def test_dispatch_diamond_override_requires_an_explicit_bool(self):
        for value in (0, 1, "False", "True", [], {}):
            with self.subTest(value=value), self.assertRaises(ValueError):
                DR.simple_daily_profile(dispatch_refresh_diamonds=value)

    def test_direct_flow_rejects_invalid_roots_and_switches_before_reader_creation(self):
        values = (False, [], "", 1, {"actchain": False}, {"actchain": []},
                  {"actchain": {"dry_run": 0}}, {"actchain": {"do_gameplay": "False"}},
                  {"actchain": {"claim_festival": 1}}, {"actchain": {"claim_passes": None}},
                  {"mail": []})
        for value in values:
            with self.subTest(value=value), patch.object(TF, "make_r") as reader:
                with self.assertRaises(ValueError):
                    DR.run_daily_flow(Mock(), params=value)
                reader.assert_not_called()

    def test_profile_rejects_invalid_chain_switches_before_overriding_them(self):
        for field in ("dry_run", "do_gameplay", "claim_festival", "claim_passes"):
            with self.subTest(field=field), self.assertRaises(ValueError):
                DR.simple_daily_profile({"actchain": {field: "False"}})

    def test_multi_runner_does_not_sanitize_invalid_settings_before_validation(self):
        for value in (False, [], "", 0, 1):
            with self.subTest(value=value), self.assertRaises(ValueError):
                MI.MultiRunner(accounts(), ["mail"], params=value, daily_mode=True)
        for value in ("False", 1, 0):
            with self.subTest(mode=value), self.assertRaises(ValueError):
                MI.MultiRunner(accounts(), ["mail"], daily_mode=value)


class DailyProfileGuiSafetyTests(unittest.TestCase):
    setUpClass = classmethod(MAIN.MainDailyTests.setUpClass.__func__)
    setUp = MAIN.MainDailyTests.setUp
    cleanup_window = MAIN.MainDailyTests.cleanup_window
    connect_fixture = MAIN.MainDailyTests.connect_fixture

    def test_main_daily_bad_profile_is_reported_without_worker_or_session_close(self):
        self.connect_fixture()
        for value in (False, {"tower": {"max_buy": True}}, {"actchain": []}):
            self.window.params = value
            with self.subTest(value=value), patch.object(self.window, "_start_worker") as start:
                self.window.on_simple_daily()
                start.assert_not_called()
                self.assertIn("设置无效", self.window.lb_daily.text())
                self.assertEqual(self.window.daily_progress.property("outcome"), "error")
                self.bot.close.assert_not_called()
                self.assertIs(self.window.params, value)

    def test_batch_daily_bad_profile_preserves_connected_session_and_never_logs_in(self):
        import offline_login3 as OL
        self.connect_fixture()
        for value in (False, {"dispatch": {"refresh_max": True}}, {"actchain": []}):
            self.window.params = value
            with self.subTest(value=value), patch.object(OL, "OfflineLogin") as login, \
                    patch.object(MI.MultiWorker, "start") as start:
                self.window.btn_daily_batch.click()
                start.assert_not_called()
                login.assert_not_called()
                self.bot.close.assert_not_called()
                self.assertIs(self.window.bot, self.bot)
                self.assertIn("设置无效", self.window.lb_daily.text())
                self.assertEqual(self.window.daily_progress.property("outcome"), "error")
                self.assertFalse(self.window._multi_active)


if __name__ == "__main__":
    unittest.main()
