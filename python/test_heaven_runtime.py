"""Ruins free-only operations, typed native replies and registered GUI regressions."""

from copy import deepcopy
from datetime import datetime
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import battlepass_runtime as P
import heaven_runtime as H
import task_config as TC
import task_feature as TF
import task_runner as TR
from test_quick_battle_runtime import QuickGame


class HeavenGame(QuickGame):
    def __init__(self, awards=1, free=1, count=2):
        super().__init__()
        self.clock = 100000
        self.cli.now = lambda: self.clock
        self.cli.frames = []
        self.current = {"count": count, "buy_count": 0, "max_dun_id": 10010,
                        "chapter_info": [{"id": 1, "all_star": 30, "is_finish": 1,
                                         "award_info": [{"id": i, "flag": awards} for i in (1, 2, 3)]}]}
        self.detail = {"id": 1, "all_star": 30, "dun_info": [
            {"id": i, "state": 2, "star": 3,
             "star_info": [{"star_id": n, "flag": 1} for n in (1, 2, 3)]} for i in range(1, 11)]}
        self.prayer = {"recruit_list": [
            {"group_id": i, "free_times": free, "reset_time": 200000, "baodi_count": 50,
             "lucky_holy_eqm": [], "all_award_count": 39, "do_awards": [],
             "day_count": 0, "is_open": 1} for i in (1, 2)]}
        self.override = lambda command, value: value
        self.shared_free = False

    def assets(self, **kwargs):
        return {"red_gold": 0, **super().assets(**kwargs)}

    def send(self, command, values=None, **kwargs):
        values = dict(values or {})
        self.calls.append((command, deepcopy(values)))
        wire = self.codec.enc_fields(self.codec.send[str(command)], values)
        parsed, used = self.codec.dec_fields(self.codec.send[str(command)], wire)
        assert parsed == values and used == len(wire)
        self.on_send(command)
        if command == 25200:
            reply = self.current
        elif command == 25201:
            reply = self.detail
        elif command == 25219:
            reply = self.prayer
        elif command == 10500:
            reply = self.bag()
        elif command == 25215:
            chapter = next(row for row in self.current["chapter_info"] if row["id"] == values["id"])
            if self.update:
                next(row for row in chapter["award_info"] if row["id"] == values["award_id"])["flag"] = 2
            reply = {"code": 1, "msg": "", "id": values["id"], "award_info": chapter["award_info"]}
            self.post()
        elif command == 25231:
            if self.update:
                self.prayer = P.expected_after(command, self.prayer, values)
            reply = {"flag": 1, "msg": ""}
            self.post()
        elif command == 25217:
            group = next(row for row in self.prayer["recruit_list"] if row["group_id"] == values["group_id"])
            assert values["times"] == 1 and values["recruit_type"] == 1 and group["free_times"] > 0
            if self.update:
                group["free_times"] -= 1
                group["all_award_count"] += 1
                group["baodi_count"] -= 1
                if self.shared_free:
                    for page in self.prayer["recruit_list"]:
                        page.update(free_times=0, reset_time=((self.clock + 28800) // 86400 + 1) * 86400 - 28800)
            reply = dict(values, rewards=[{"id": 100, "base_id": 81101, "num": 1}])
            self.post()
        elif command == 25208:
            assert values == {"id": self.detail["id"], "order_id": 10} and self.current["count"] > 0
            if self.update:
                self.current["count"] -= 1
            reply = {"code": 1, "msg": "", "count": self.current["count"]}
            self.post()
        else:
            raise AssertionError("Forbidden purchase, new battle, formation save or unknown protocol")
        reply = deepcopy(self.override(command, reply))
        self.cli.frames.append((command, deepcopy(reply)))
        return reply


class HeavenTests(unittest.TestCase):
    def run_task(self, game, options=None, stop=None, key="heaven"):
        with patch.object(TF, "make_r", return_value=game):
            return TR.build_tasks()[key].run(game.bot, {
                "params": {key: options}, "log": lambda _: None, "stop": stop})

    def writes(self, game):
        return [(code, values) for code, values in game.calls if code in (25215, 25217, 25231, 25208)]

    def test_chapter_actual_ids_free_draw_no_code_progress_and_two_sweeps(self):
        game = HeavenGame()
        result = self.run_task(game, {"sweep": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 9)
        summary = result.replies[0]
        self.assertEqual([summary[k] for k in ("claims", "draws", "progressClaims", "sweeps")], [3, 2, 2, 2])
        self.assertEqual([v for c, v in self.writes(game) if c == 25215],
                         [{"id": 1, "award_id": i} for i in (1, 2, 3)])
        for row in result.replies[1:]:
            wire = game.codec.enc_fields(game.codec.recv[str(row["cmd"])], row["reply"])
            self.assertEqual(game.codec.decode(row["cmd"], wire), row["reply"])
        self.assertTrue(self.run_task(game, {"sweep": True}).idle)
        self.assertEqual(len(self.writes(game)), 9)

    def test_alias_reuses_engine_and_explicit_claim_switches(self):
        game = HeavenGame()
        result = self.run_task(game, {"claim_award": False, "claim_progress": False,
                                      "free_draw": False}, key="heavenruins")
        self.assertTrue(result.idle, result.detail)
        self.assertEqual(self.writes(game), [])
        self.assertEqual(result.replies[0]["remainingChapters"], 3)
        self.assertFalse(TR.build_tasks()["heavenruins"].default)

    def test_shared_free_cooldown_prefers_advanced_group_and_does_not_send_second_draw(self):
        game = HeavenGame(awards=2)
        game.shared_free = True
        for row in game.prayer["recruit_list"]:
            row["reset_time"] = 0
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.replies[0]["draws"], 1)
        self.assertEqual([value["group_id"] for cmd, value in self.writes(game) if cmd == 25217], [2])
        self.assertEqual(result.replies[0]["progressClaims"], 1)
        self.assertTrue(self.run_task(game).idle)

    def test_actual_shared_cooldown_failure_is_preserved_and_transition_matches_exactly(self):
        root = Path(__file__).resolve().parents[1] / "reports"
        receipt = json.loads((root / "python-heaven-main14-first-20261028.json").read_text(encoding="utf-8"))
        self.assertFalse(receipt["passed"])
        row = next(row for row in receipt["phases"][0]["verification"] if row.get("cmd") == 25217)
        self.assertFalse(row["confirmed"])
        now = int(datetime.fromisoformat(receipt["generatedAt"]).timestamp())
        self.assertTrue(H.confirmed_draw(row["before"], row["after"], 1, now))
        self.assertEqual(row["beforeTokens"], row["afterTokens"])
        self.assertEqual(row["afterAssets"]["holy_eqm_coin"] - row["beforeAssets"]["holy_eqm_coin"], 3)
        for fault in ("midnight", "other-progress", "paid-count", "other-wish", "other-countdown"):
            bad = deepcopy(row["after"])
            if fault == "midnight":
                bad["recruit_list"][0]["reset_time"] += 1
            elif fault == "other-progress":
                bad["recruit_list"][1]["all_award_count"] += 1
            elif fault == "paid-count":
                bad["recruit_list"][0]["day_count"] += 1
            elif fault == "other-wish":
                bad["recruit_list"][1]["lucky_holy_eqm"] = []
            else:
                bad["recruit_list"][1]["baodi_count"] += 1
            self.assertFalse(H.confirmed_draw(row["before"], bad, 1, now), fault)

    def test_two_channel_real_preview_packet_roundtrip_and_engine_replay(self):
        root = Path(__file__).resolve().parents[1] / "reports"
        for stem, key in (("main14", "heaven"), ("h365", "heavenruins")):
            receipt = json.loads((root / f"python-heaven-{stem}-preview-20261028.json").read_text(encoding="utf-8"))
            self.assertTrue(receipt["passed"])
            game = HeavenGame()
            game.current = receipt["statesAfter"][key]
            game.prayer = receipt["heavenPrayerAfter"]
            result = self.run_task(game, {"dry_run": True}, key=key)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(self.writes(game), [])
            for row in result.replies[1:]:
                wire = game.codec.enc_fields(game.codec.recv[str(row["cmd"])], row["reply"])
                self.assertEqual(game.codec.decode(row["cmd"], wire), row["reply"])

    def test_malformed_prayer_and_detail_states_never_authorize_writes(self):
        for cmd, bad in ((25219, None), (25219, {"recruit_list": []}),
                         (25201, None), (25201, {"id": 1, "all_star": 1, "dun_info": []})):
            game = HeavenGame(awards=2, free=0)
            if cmd == 25219 and bad == {"recruit_list": []}:
                bad = deepcopy(game.prayer)
                bad["recruit_list"] *= 2
            game.override = lambda code, reply: bad if code == cmd else reply
            self.assertFalse(self.run_task(game, {"sweep": True}).ok)
            self.assertEqual(self.writes(game), [])

    def test_zero_budgets_do_not_expand_and_are_independent(self):
        for options, expected in (({"max_claim": 0, "max_draw": 0, "max_sweep": 0, "sweep": True}, 0),
                                  ({"max_claim": 0, "max_draw": 1}, 1),
                                  ({"max_draw": 0, "max_claim": 1}, 1),
                                  ({"max_claim": 0, "max_draw": 0, "max_sweep": 1, "sweep": True}, 1)):
            game = HeavenGame()
            result = self.run_task(game, options)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.done, expected)
            self.assertEqual(len(self.writes(game)), expected)

    def test_preview_queries_only_even_with_manual_actions_selected(self):
        game = HeavenGame()
        result = self.run_task(game, {"dry_run": True, "buy_count": True, "do_challenge": True, "sweep": True})
        self.assertTrue(result.ok, result.detail)
        self.assertTrue(result.skipped)
        self.assertEqual(game.calls, [(25200, {}), (25219, {})])
        self.assertEqual(game.assets_calls, 0)

    def test_invalid_options_and_manual_actions_fail_before_io(self):
        for options in ([], False, {"buy_count": True}, {"do_challenge": True},
                        {"dry_run": "false"}, {"free_draw": 1}, {"max_claim": True},
                        {"max_claim": -1}, {"max_claim": 201}, {"max_draw": 7},
                        {"max_sweep": 21}, {"max_draw": "2"}):
            game = HeavenGame()
            self.assertFalse(self.run_task(game, options).ok, options)
            self.assertEqual(game.calls, [])

    def test_missing_invalid_or_duplicate_base_is_not_successful_idle(self):
        base = HeavenGame().current
        bad = deepcopy(base)
        bad["chapter_info"][0]["award_info"][0]["flag"] = 3
        for value in (None, {}, dict(base, count=True), dict(base, count=5),
                      dict(base, max_dun_id=999), dict(base, chapter_info=base["chapter_info"] * 2), bad,
                      dict(base, _trailing=0)):
            game = HeavenGame()
            game.override = lambda cmd, reply: value if cmd == 25200 else reply
            self.assertFalse(self.run_task(game).ok, value)
            self.assertEqual(self.writes(game), [])

    def test_chapter_ack_without_fresh_transition_is_not_success_or_retried(self):
        game = HeavenGame()
        game.update = False
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(self.writes(game)), 1)

    def test_wrong_or_missing_chapter_ack_stops_once(self):
        for value in (None, {}, {"code": True, "msg": "", "id": 1, "award_info": []},
                      {"code": 0, "msg": "", "id": 1, "award_info": []},
                      {"code": 1, "msg": "", "id": 2, "award_info": []}):
            game = HeavenGame()
            game.override = lambda cmd, reply: value if cmd == 25215 else reply
            self.assertFalse(self.run_task(game).ok)
            self.assertEqual(len(self.writes(game)), 1)

    def test_ineligible_or_no_free_group_never_uses_tokens_or_diamonds(self):
        game = HeavenGame(awards=2, free=0, count=0)
        self.assertTrue(self.run_task(game).idle)
        self.assertEqual(self.writes(game), [])
        game = HeavenGame(awards=2)
        for row in game.prayer["recruit_list"]:
            row["is_open"] = 0
        self.assertTrue(self.run_task(game).idle)
        self.assertEqual(self.writes(game), [])

    def test_draw_requires_matching_typed_rewards_and_no_code_field(self):
        for fault in ("missing", "empty", "paid", "wrong", "code"):
            game = HeavenGame(awards=2)
            def override(cmd, reply):
                if cmd != 25217:
                    return reply
                if fault == "missing":
                    return None
                if fault == "empty":
                    return dict(reply, rewards=[])
                if fault == "paid":
                    return dict(reply, recruit_type=3)
                if fault == "wrong":
                    return dict(reply, group_id=1)
                return dict(reply, code=1)
            game.override = override
            result = self.run_task(game)
            self.assertFalse(result.ok, fault)
            self.assertEqual(len(self.writes(game)), 1)

    def test_draw_requires_free_counter_and_progress_and_unchanged_paid_counters(self):
        for fault in ("ack-only", "gold", "redgold", "coin", "token", "day", "progress", "wish"):
            game = HeavenGame(awards=2)
            if fault == "ack-only":
                game.update = False
            def post():
                row = game.prayer["recruit_list"][1]
                if fault in ("gold", "redgold", "coin"):
                    game.asset_reply = dict(game.assets(refresh=True))
                    key = {"gold": "gold", "redgold": "red_gold", "coin": "coin"}[fault]
                    game.asset_reply[key] -= 1
                elif fault == "token":
                    bag = game.bag()
                    rowbag = {field["name"]: ([] if field["type"] == "array" else 0)
                              for field in game.codec.recv["10500"][2]["fields"]}
                    rowbag.update(id=1, base_id=17210, quantity=1)
                    bag["item_list"] = [rowbag]
                    game.bag = lambda: bag
                elif fault == "day":
                    row["day_count"] += 1
                elif fault == "progress":
                    row["all_award_count"] -= 1
                elif fault == "wish":
                    row["lucky_holy_eqm"] = [{"pos": 1, "lucky_holy_eqm": 1}]
            game.post = post
            result = self.run_task(game)
            self.assertFalse(result.ok, fault)
            self.assertEqual(result.done, 0)
            self.assertEqual(len(self.writes(game)), 1)

    def test_no_three_star_stage_is_pending_not_a_new_battle(self):
        game = HeavenGame(awards=0, free=0)
        game.current["chapter_info"][0]["all_star"] = 0
        result = self.run_task(game, {"sweep": True})
        self.assertFalse(result.ok)
        self.assertEqual(self.writes(game), [])
        self.assertEqual(game.current["count"], 2)

    def test_highest_native_chapter_is_not_truncated_to_first_six_or_eight(self):
        game = HeavenGame(awards=2, free=0)
        game.current.update(max_dun_id=10480)
        game.current["chapter_info"][0]["id"] = 48
        game.detail["id"] = 48
        result = self.run_task(game, {"sweep": True})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.writes(game), [(25208, {"id": 48, "order_id": 10})] * 2)

    def test_sweep_uses_detail_and_rejects_ack_only_or_changing_stars(self):
        for fault in ("ack-only", "detail", "count"):
            game = HeavenGame(awards=2, free=0)
            if fault == "ack-only":
                game.update = False
            elif fault == "detail":
                game.post = lambda: game.detail.update(id=2)
            else:
                game.post = lambda: game.current.update(buy_count=1)
            result = self.run_task(game, {"sweep": True})
            self.assertFalse(result.ok, fault)
            self.assertEqual(len(self.writes(game)), 1)

    def test_progress_rewards_reuse_existing_cycle_reset_rules(self):
        game = HeavenGame(awards=2, free=0, count=0)
        game.prayer["recruit_list"] = [game.prayer["recruit_list"][0]]
        game.prayer["recruit_list"][0]["all_award_count"] = 200
        result = self.run_task(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, len(P.load_rules()["prayer"][1]))
        self.assertEqual(game.prayer["recruit_list"][0]["all_award_count"], 0)
        self.assertEqual(game.prayer["recruit_list"][0]["do_awards"], [])

    def test_stop_session_transport_and_day_change_never_send_followup(self):
        for fault in ("stop", "socket", "role", "client", "transport", "day"):
            game = HeavenGame()
            stopped = [False]
            def post():
                if fault == "stop":
                    stopped[0] = True
                elif fault == "socket":
                    game.cli.sock = object()
                elif fault == "role":
                    game.bot.role["rid"] = 2
                elif fault == "client":
                    game.bot.cli = object()
                elif fault == "transport":
                    game.cli._transport_err = "fixture"
                else:
                    game.clock += 86400
            game.post = post
            result = self.run_task(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok, fault)
            self.assertEqual(game.calls[-1][0], 25215)
        game = HeavenGame()
        self.assertFalse(self.run_task(game, stop=lambda: True).ok)
        self.assertEqual(game.calls, [])

    def test_stale_preflight_refuses_chapter_claim_and_free_draw(self):
        for free in (False, True):
            game = HeavenGame(awards=2 if free else 1)
            def change(cmd):
                if free and cmd == 25219 and sum(code == cmd for code, _ in game.calls) == 2:
                    game.prayer["recruit_list"][0]["free_times"] = 0
                elif not free and cmd == 25200 and len(game.calls) == 2:
                    game.current["count"] -= 1
            game.on_send = change
            self.assertFalse(self.run_task(game).ok)
            self.assertEqual(self.writes(game), [])

    def test_unknown_after_partial_work_preserves_confirmed_count_and_never_replays(self):
        game = HeavenGame()
        game.override = lambda cmd, reply: None if cmd == 25215 and (
            sum(code == cmd for code, _ in game.calls) == 2) else reply
        result = self.run_task(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(len(self.writes(game)), 2)

    def test_native_export_packaging_and_saved_settings_preserved(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from export_heaven_data import build_config
        import build_exe as B
        import build_release as BR
        name = "heaven_cfg.json"
        self.assertEqual(build_config(), json.loads(Path(__file__).with_name(name).read_text(encoding="utf-8")))
        rules = H.load_rules()
        self.assertEqual(len(rules["chapters"]), 48)
        self.assertEqual(sum(len(row["stages"]) for row in rules["chapters"].values()), 480)
        self.assertEqual(rules["groups"]["1"]["tokens"], [17210])
        self.assertIn("heaven_runtime", B.HIDDEN)
        self.assertIn("heaven_runtime.py", BR.RUNTIME)
        for inventory in (B.RELEASE_DATA_FILES, BR.DATA, BR.SPLIT_CORE_DATA):
            self.assertIn(name, inventory)
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "params.json"
            saved = {key: {"dry_run": True, "max_sweep": 0, "max_draw": 0}
                     for key in ("heaven", "heavenruins")}
            path.write_text(json.dumps(saved), encoding="utf-8")
            before = path.read_bytes()
            with patch.object(TC, "PARAMS_FILE", str(path)):
                values = TC.load_params()
                for key in saved:
                    for field, value in saved[key].items():
                        self.assertEqual(values[key][field], value)
            self.assertEqual(path.read_bytes(), before)

    def test_wire_guard_free_only_bounds_duplicate_and_original_session(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from heaven_evidence import HeavenGuard
        for command, values, query in (
                (25215, {"id": 1, "award_id": 1}, 25200),
                (25217, {"group_id": 1, "times": 1, "recruit_type": 1}, 25219),
                (25208, {"id": 1, "order_id": 10}, 25200)):
            game = HeavenGame()
            game.send(query)
            game.send(25201, {"id": 1})
            body = game.codec.enc_fields(game.codec.send[str(command)], values)
            guard = HeavenGuard(True, 50)
            guard.check(game.cli, command, body)
            with self.assertRaises(PermissionError):
                guard.check(game.cli, command, body)
            with self.assertRaises(PermissionError):
                HeavenGuard(False).check(game.cli, command, body)
        game = HeavenGame(free=0)
        game.send(25219)
        values = {"group_id": 1, "times": 1, "recruit_type": 1}
        body = game.codec.enc_fields(game.codec.send["25217"], values)
        with self.assertRaises(PermissionError):
            HeavenGuard(True).check(game.cli, 25217, body)
        game = HeavenGame()
        game.send(25219)
        for values in ({"group_id": 1, "times": 10, "recruit_type": 1},
                       {"group_id": 1, "times": 1, "recruit_type": 4},
                       {"group_id": 1, "times": 1, "recruit_type": 3}):
            body = game.codec.enc_fields(game.codec.send["25217"], values)
            with self.assertRaises(PermissionError):
                HeavenGuard(True).check(game.cli, 25217, body)
        for code in (25205, 25207, 25211, 25230):
            with self.assertRaises(PermissionError):
                HeavenGuard(True).check(game.cli, code, b"")
        game = HeavenGame()
        game.send(25200)
        values = {"id": 1, "award_id": 1}
        body = game.codec.enc_fields(game.codec.send["25215"], values)
        with self.assertRaises(PermissionError):
            HeavenGuard(True, 0).check(game.cli, 25215, body)

    def test_real_two_sweep_receipt_transitions_and_independent_rejection(self):
        root = Path(__file__).resolve().parents[1]
        sys.path.insert(0, str(root / "tools"))
        from collections import Counter
        from heaven_evidence import HeavenGuard, identity, report_confirmed
        receipt = json.loads((root / "reports/python-heaven-main14-after-shared-fix-20261028.json").read_text(encoding="utf-8"))
        phase = receipt["phases"][0]
        game = HeavenGame()
        guard = HeavenGuard(True, 50)
        guard.sent = {identity(row["cmd"], row["vals"], row["before"])
                      for row in phase["verification"] if row.get("cmd") in (25208, 25215, 25217, 25231)}
        def confirmed(value):
            return report_confirmed(game.codec, value, receipt["statesAfter"]["heaven"],
                                    receipt["heavenPrayerAfter"], receipt["heavenDetailsAfter"],
                                    receipt["heavenAssetsAfter"], Counter(
                                        {int(key): count for key, count in receipt["wireCounts"].items()}), guard)
        self.assertTrue(receipt["passed"])
        self.assertTrue(confirmed(phase))
        bad = deepcopy(phase)
        next(row for row in bad["verification"] if row.get("cmd") == 25208)["after"]["buy_count"] += 1
        self.assertFalse(confirmed(bad))
        bad = deepcopy(phase)
        next(row for row in bad["verification"] if row.get("cmd") == 25208)["confirmed"] = False
        self.assertFalse(confirmed(bad))


class HeavenMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_actual_registered_gui_worker_confirms_and_preserves_settings(self):
        game = HeavenGame()
        game.bot, self.bot.cli = self.bot, game.cli
        self.connect_fixture()
        selection, settings, results = self.window.checked_keys(), deepcopy(self.window.params), []
        options = deepcopy(settings)
        options["heaven"] = {"sweep": True}
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        with patch.object(TF, "make_r", return_value=game):
            self.assertTrue(self.window._start_worker(["heaven"], action="run", params=options))
            self.spin(lambda: len(results) == 1)
        self.assertTrue(results[0]["heaven"].ok, results[0]["heaven"].detail)
        self.assertEqual(results[0]["heaven"].done, 9)
        self.assertEqual(self.window.checked_keys(), selection)
        self.assertEqual(self.window.params, settings)
        self.assertTrue(self.window.btn_start.isEnabled())
