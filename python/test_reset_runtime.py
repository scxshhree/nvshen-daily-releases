"""Read-only cycle catalogs; two-day gameplay is covered by its entry tests."""

from copy import deepcopy
import json
from pathlib import Path
import unittest
import sys
from collections import Counter
from unittest.mock import patch

import reset_catalog as RC
import reset_runtime as R
import task_feature as TF
import task_runner as TR
from task_registry import task_result_kind, task_result_summary, TaskResult
from test_daily_gift import GiftSession
from test_shop_queries import shop_fixture


class ResetSession(GiftSession):
    def __init__(self):
        super().__init__()
        self.cli.codec = self.codec
        self.clock = 100000
        self.cli.now = lambda: self.clock
        self.values = {cmd: shop_fixture(self.codec.recv[str(cmd)]) for cmd in R.READS}
        self.values[11320]["result"] = 1

    def send(self, command, values=None, **kwargs):
        if command not in R.READS or values:
            raise AssertionError("Only known empty-body read commands are permitted")
        self.calls.append((command, values or {}))
        self.on_send(command)
        return deepcopy(self.values[command])


def item(command=None, name="Fixture", module="fixture"):
    return {"system": name, "module": module, "cmds": [] if command is None else [command]}


class ResetTests(unittest.TestCase):
    def test_captured_main_full_codec_roundtrip_and_same_engine_readonly_replay(self):
        root = Path(__file__).resolve().parents[1]
        receipt = json.loads((root / "reports/python-reset-queries-main14-first-20261028.json").read_text(encoding="utf-8"))
        game = ResetSession()
        for phase in receipt["phases"]:
            for row in phase["verification"][1:]:
                cmd, value = row["cmd"], row["reply"]
                encoded = game.codec.enc_fields(game.codec.recv[str(cmd)], value)
                self.assertEqual(game.codec.decode(cmd, encoded), value)
                game.values[cmd] = value
        for kind in R.KINDS:
            result = self.run_reset(game, kind)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.done, 0)
        self.assertTrue(all(cmd in R.READS and body == {} for cmd, body in game.calls))

    def evidence(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        import reset_query_evidence
        return reset_query_evidence

    def test_independent_evidence_checks_all_query_counts_and_blocks_movement(self):
        game = ResetSession()
        result = self.run_reset(game, rows=[item(11320)])
        phase = {"ok": True, "done": 0, "verification": result.replies}
        observations = {"11320": {"reply": game.values[11320], "observedAt": game.clock}}
        verify = self.evidence().confirmed
        self.assertTrue(verify([phase], observations, Counter({11320: 2}), game.codec))
        self.assertFalse(verify([phase], observations, Counter({11320: 3}), game.codec))
        self.assertFalse(verify([phase], observations, Counter({11320: 2, 28600: 1}), game.codec))
        corrupt = deepcopy(observations)
        corrupt["11320"]["reply"]["count"] += 1
        self.assertFalse(verify([phase], corrupt, Counter({11320: 2}), game.codec))

    def test_countdown_evidence_only_allows_real_elapsed_decrease_not_epoch_or_new_state(self):
        game = ResetSession()
        before = deepcopy(game.values[29620])
        before["end_time"] = 100
        match = self.evidence().match
        self.assertTrue(match(game.codec, 29620, before, dict(before, end_time=95), 5))
        self.assertFalse(match(game.codec, 29620, before, dict(before, end_time=101), 5))
        self.assertFalse(match(game.codec, 29620, before, dict(before, end_time=80), 5))
        self.assertFalse(match(game.codec, 29620, before, dict(before, activity=1), 5))
        guild = deepcopy(game.values[21300])
        guild.update(ref_time=200, buff_end_time=100)
        self.assertTrue(match(game.codec, 21300, guild, dict(guild, ref_time=195, buff_end_time=95), 5))
        self.assertFalse(match(game.codec, 21300, guild, dict(guild, buff_end_time=101), 5))
        arena = deepcopy(game.values[24900])
        arena.update(state_time=100, end_time=1793203200)
        self.assertFalse(match(game.codec, 24900, arena, dict(arena, end_time=1793203199), 5))

    def run_reset(self, session, kind="daily", rows=None, stop=None):
        with patch.object(TF, "make_r", return_value=session):
            if rows is None:
                return R.run_reset(session, kind, stop=stop, log=lambda _: None)
            with patch.object(R.Path, "read_text", return_value=json.dumps({kind: rows})):
                return R.run_reset(session, kind, stop=stop, log=lambda _: None)

    def test_every_real_category_only_queries_whitelisted_empty_body_protocols(self):
        for kind in R.KINDS:
            game = ResetSession()
            result = self.run_reset(game, kind)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.done, 0)
            self.assertTrue(game.calls)
            self.assertEqual(len(game.calls), len({cmd for cmd, _ in game.calls}))
            self.assertTrue(all(cmd in R.READS and values == {} for cmd, values in game.calls))
            self.assertEqual(task_result_kind(R.KINDS[kind], result), "queried")
            self.assertFalse(result.replies[0]["liveResetTransitionVerified"])

    def test_two_day_query_catalog_omits_retired_plane_reference(self):
        game = ResetSession()
        result = self.run_reset(game, "two_day")
        self.assertTrue(result.ok)
        self.assertEqual(game.calls, [(20600, {}), (28602, {})])
        self.assertFalse(any(row["module"] == "planes" for row in result.replies[0]["systems"]))
        corrected = next(row for row in result.replies[0]["systems"] if row["module"] == "planesafk")
        self.assertEqual(corrected["system"], "星際開拓")
        self.assertEqual(corrected["queries"], [28602])

    def test_duplicate_tower_catalog_entries_share_one_fresh_query(self):
        game = ResetSession()
        result = self.run_reset(game, rows=[item(11320, "Count"), item(11320, "Sweeps")])
        self.assertTrue(result.ok)
        self.assertEqual(game.calls, [(11320, {})])
        self.assertEqual(result.replies[0]["confirmedQueries"], 1)
        self.assertTrue(all(row["status"] == "query-confirmed" for row in result.replies[0]["systems"]))

    def test_weekly_ladder_checks_both_personal_and_open_state(self):
        game = ResetSession()
        result = self.run_reset(game, "weekly")
        self.assertTrue(result.ok)
        self.assertEqual(game.calls[:2], [(24300, {}), (24312, {})])

    def test_reference_only_is_explicit_and_never_claims_a_query_or_action(self):
        game = ResetSession()
        result = self.run_reset(game, rows=[item(name="Reference")])
        self.assertTrue(result.ok and result.skipped)
        self.assertEqual((result.done, game.calls), (0, []))
        self.assertEqual(result.replies[0]["referenceSystems"], ["Reference"])
        self.assertEqual(task_result_kind("reset_daily", result), "skipped")

    def test_empty_valid_category_differs_from_missing_or_corrupt_catalog(self):
        game = ResetSession()
        self.assertTrue(self.run_reset(game, rows=[]).ok)
        for text in ("{}", "{", "null", '{"daily": null}'):
            with patch.object(R.Path, "read_text", return_value=text):
                result = R.run_reset(game, "daily")
            self.assertFalse(result.ok, text)
        self.assertEqual(game.calls, [])

    def test_missing_catalog_file_fails_without_any_requests(self):
        game = ResetSession()
        with patch.object(R.Path, "read_text", side_effect=FileNotFoundError):
            result = self.run_reset(game)
        self.assertFalse(result.ok)
        self.assertEqual(game.calls, [])

    def test_unknown_category_fails_before_queries(self):
        game = ResetSession()
        self.assertFalse(self.run_reset(game, "unknown").ok)
        self.assertEqual(game.calls, [])

    def test_malformed_catalog_and_unsafe_commands_fail_before_any_io(self):
        for row in (item(13317), item(28600), item(0), item(True),
                    dict(item(11320), cmds="11320"), dict(item(11320), system=""),
                    dict(item(11320), cmds=[11320, 11320])):
            game = ResetSession()
            result = self.run_reset(game, rows=[item(11320, "Valid first"), row])
            self.assertFalse(result.ok, row)
            self.assertEqual(game.calls, [])

    def test_duplicate_system_names_fail_before_queries(self):
        game = ResetSession()
        result = self.run_reset(game, rows=[item(11320), item(24300)])
        self.assertFalse(result.ok)
        self.assertEqual(game.calls, [])

    def test_missing_reply_is_not_successful_empty_or_closed(self):
        game = ResetSession()
        game.values[11320] = None
        result = self.run_reset(game, rows=[item(11320)])
        self.assertFalse(result.ok or result.idle)
        self.assertEqual(result.replies[0]["confirmedQueries"], 0)
        self.assertEqual(game.calls, [(11320, {})])

    def test_malformed_wrong_types_and_zero_anomaly_metadata_are_failures(self):
        for reply in ({}, {"result": True}, {"_trailing": 0}):
            game = ResetSession()
            game.values[11320] = reply
            result = self.run_reset(game, rows=[item(11320)])
            self.assertFalse(result.ok)

    def test_refused_tower_and_unknown_ladder_status_are_not_confirmed(self):
        for cmd, field, bad in ((11320, "result", 0), (24312, "code", 2)):
            game = ResetSession()
            game.values[cmd][field] = bad
            self.assertFalse(self.run_reset(game, rows=[item(cmd)]).ok)

    def test_ladder_closed_zero_is_still_a_confirmed_read_not_an_open_event(self):
        game = ResetSession()
        result = self.run_reset(game, rows=[item(24312)])
        self.assertTrue(result.ok)
        self.assertEqual(result.replies[1]["reply"]["code"], 0)
        self.assertEqual(result.done, 0)

    def test_partial_failure_retains_only_confirmed_queries_and_never_retries(self):
        game = ResetSession()
        game.values[24300] = None
        result = self.run_reset(game, rows=[item(11320, "A"), item(24300, "B"), item(20200, "C")])
        self.assertFalse(result.ok)
        self.assertEqual(result.replies[0]["confirmedQueries"], 1)
        self.assertEqual([row["confirmed"] for row in result.replies[1:]], [True, False])
        self.assertEqual(game.calls, [(11320, {}), (24300, {})])

    def test_stop_before_start_performs_no_io(self):
        game = ResetSession()
        self.assertFalse(self.run_reset(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])

    def test_client_socket_role_transport_day_or_stop_change_stops_without_next_query(self):
        for fault in ("client", "socket", "role", "transport", "day", "stop"):
            game = ResetSession()
            stopped = [False]
            def change(cmd):
                if fault == "client":
                    game.bot.cli = object()
                elif fault == "socket":
                    game.cli.sock = object()
                elif fault == "role":
                    game.bot.role["rid"] += 1
                elif fault == "transport":
                    game.cli._transport_err = "fixture"
                elif fault == "day":
                    game.clock += 86400
                else:
                    stopped[0] = True
            game.on_send = change
            result = self.run_reset(game, rows=[item(11320, "A"), item(24300, "B")], stop=lambda: stopped[0])
            self.assertFalse(result.ok, fault)
            self.assertEqual(len(game.calls), 1)
            self.assertEqual(result.replies[0]["confirmedQueries"], 0)

    def test_real_registry_keys_defaults_and_query_classification_are_preserved(self):
        tasks = TR.build_tasks()
        for key in R.KINDS.values():
            self.assertIn(key, tasks)
            self.assertFalse(tasks[key].default)
        value = TaskResult(True, 0, replies=[{"kind": "reset-query", "confirmedQueries": 1}])
        self.assertEqual(task_result_summary({"reset_daily": value}),
                         "完成 0 / 就绪 0\n跳过 0 / 失败 0\n未执行 0 / 查询 1")
        self.assertEqual(task_result_kind("reset_daily", TaskResult(False, 0, replies=value.replies)), "failed")

    def test_full_replies_remain_in_evidence_not_first_six_scalar_fields(self):
        game = ResetSession()
        game.values[11320]["award_list"] = [{"id": 1, "status": 0}]
        result = self.run_reset(game, rows=[item(11320)])
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[1]["reply"]["award_list"], [{"id": 1, "status": 0}])


class ResetGuiTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_actual_worker_reports_queries_without_mutating_settings(self):
        self.connect_fixture()
        game = ResetSession()
        choices, settings, results = self.window.checked_keys(), deepcopy(self.window.params), []
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(
                [key for key in R.KINDS.values() if key != "reset_2day"], action="run"))
            self.spin(lambda: len(results) == 1)
        self.assertTrue(all(value.ok and value.done == 0 for value in results[0].values()))
        self.assertIn("完成 0", self.window.lb_info.text())
        self.assertIn("查询 5", self.window.lb_info.text())
        self.assertTrue(all(self.window.tb_stats.item(row, 1).text() == "已查询" for row in range(5)))
        self.assertEqual(self.window.checked_keys(), choices)
        self.assertEqual(self.window.params, settings)
        self.assertTrue(self.window.btn_start.isEnabled())
