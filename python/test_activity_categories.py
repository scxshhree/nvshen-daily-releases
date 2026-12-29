"""Cycle-scoped ordinary activities, shared reward routing and duplicate-scan regression."""

from copy import deepcopy
import hashlib
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import activity_cadence as AC
import activity_categories_runtime as C
import activity_hub as AH
import task_feature as TF
import task_runner as TR
from test_detail_runtime import DetailSession, aim


class CategoryGame(DetailSession):
    def __init__(self, ready=True):
        super().__init__()
        self.clock = 100000
        self.client.now = lambda: self.clock
        self.claimed = set() if ready else set(range(1, 6))
        self.events = [dict(self.event, bid=i, title="Fixture " + str(i)) for i in range(1, 6)]
        self.ends = {i: 0 if i == 4 else self.clock + 10000 for i in range(1, 6)}
        self.data = {"per_bid": {str(i): {"period_days": period}
                                for i, period in enumerate((7, 14, 1, 0, -1), 1)}}
        self.reader.assets = lambda **kwargs: {"lev": 100, "gold": 1000, "coin": 1000, "activity": 120}
        send = self.reader.send
        self.reader.send = lambda command, values=None, **kwargs: send(
            command, values, secs=0.002, quiet=0)
        self.ack = {"code": 1, "msg": ""}
        self.override = lambda command, value: value
        self.post = lambda: None

    def route(self, command, values):
        self.after_send(command)
        if command == 16601:
            reply = {"holiday_list": deepcopy(self.events)}
        elif command == 16602:
            reply = {"holiday_list": [{"bid": row["bid"], "can_get_num": int(row["bid"] not in self.claimed)}
                                      for row in self.events]}
        elif command == 16605:
            reply = {"status": [{"bid": row["bid"], "code": 1, "end_time": self.ends[row["bid"]]}
                                 for row in values["bid_list"]]}
        elif command == 16603:
            reply = aim(values["bid"], state=2 if values["bid"] in self.claimed else 1)
        elif command == 16604:
            assert values["bid"] not in self.claimed
            if self.update:
                self.claimed.add(values["bid"])
            self.post()
            reply = self.ack
        else:
            raise AssertionError("No purchase, draw, fight or unrelated command allowed")
        value = deepcopy(self.override(command, reply))
        return [] if command == 16603 and value is None else value


class CategoryTests(unittest.TestCase):
    def test_historical_receive_only_reuse_rejects_new_manual_result_semantics(self):
        import sys
        root = Path(__file__).resolve().parents[1]
        sys.path.insert(0, str(root / "tools"))
        from category_pump_compat import source_matches
        receipt = json.loads((root / "reports/python-activity-categories-completed-roster-00-20261028.json").read_text(encoding="utf-8"))
        self.assertFalse(source_matches("activity_categories_runtime.py",
                                        receipt["sourceHashes"]["activity_categories_runtime.py"]))
        self.assertFalse(source_matches("activity_categories_runtime.py", "0" * 64))
        self.assertFalse(source_matches("task_runner.py", "0" * 64))

    def test_category_pump_waits_for_expected_reply_not_resource_pushes(self):
        game = CategoryGame()
        records, observed = [], {}
        reader = C._PinnedClaimSession(game.reader, None, "fixture").reader
        client = C._LoggedCategoryClient(reader, records)
        client.send(16604, {"bid": 1, "aim": 7, "arg": 0})

        def pump(**kwargs):
            observed.update(kwargs)
            self.assertFalse(kwargs["until"](10302))
            self.assertTrue(kwargs["until"](16604))
            return [(10302, {}), (16604, {"code": 1, "msg": ""})]

        with patch.object(game.client, "pump", side_effect=pump):
            frames = client.pump(seconds=6)
        self.assertEqual(observed["seconds"], 6)
        self.assertEqual(frames[-1][0], 16604)
        self.assertEqual(records[-1]["reply"], {"code": 1, "msg": ""})
        self.assertEqual(len(records), 1)

    def run_category(self, game, key="act_weekly", options=None, stop=None, extra=None):
        ctx = {"params": {key: options if options is not None else {"dry_run": False}},
               "log": lambda _: None, "stop": stop}
        ctx.update(extra or {})
        with patch.object(TF, "make_r", return_value=game.reader), \
                patch.object(AC, "load", return_value=game.data), patch.object(TF.time, "sleep"):
            return TR.build_tasks()[key].run(game.bot, ctx)

    def writes(self, game):
        return [(code, values) for code, values in game.client.sent if code == 16604]

    def test_every_category_scopes_details_and_independently_confirms_own_reward(self):
        for index, (kind, (key, _)) in enumerate(C.KINDS.items(), 1):
            game = CategoryGame()
            result = self.run_category(game, key)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.done, 1)
            self.assertEqual(result.replies[0]["selectedBids"], [index])
            self.assertEqual(self.writes(game), [(16604, {"bid": index, "aim": 7, "arg": 0})])
            self.assertTrue(all(values["bid"] == index for code, values in game.client.sent if code == 16603))
            self.assertTrue(self.run_category(game, key).idle)
            self.assertEqual(len(self.writes(game)), 1)

    def test_disabled_and_preview_use_real_scoped_details_without_writes(self):
        for options in ({"dry_run": True}, {"do": False}, {}):
            game = CategoryGame()
            result = self.run_category(game, options=options)
            self.assertTrue(result.ok, result.detail)
            self.assertTrue(result.skipped)
            self.assertEqual(result.replies[0]["selectedBids"], [1])
            self.assertEqual(self.writes(game), [])

    def test_empty_category_is_distinct_from_missing_catalog(self):
        game = CategoryGame()
        game.events = game.events[1:]
        result = self.run_category(game)
        self.assertTrue(result.idle, result.detail)
        self.assertEqual(self.writes(game), [])
        self.assertFalse(any(code == 16603 for code, _ in game.client.sent))

    def test_missing_corrupt_and_duplicate_catalogs_are_failures_not_empty_success(self):
        for fault in ("missing", "duplicate", "badfield"):
            game = CategoryGame()
            def override(cmd, reply):
                if cmd != 16601:
                    return reply
                if fault == "missing":
                    return None
                if fault == "duplicate":
                    return {"holiday_list": reply["holiday_list"] * 2}
                reply["holiday_list"][0]["camp_id"] = True
                return reply
            game.override = override
            result = self.run_category(game)
            self.assertFalse(result.ok, fault)
            self.assertEqual(self.writes(game), [])

    def test_missing_partial_duplicate_or_unknown_ends_never_guess_permanent(self):
        for fault in ("missing", "partial", "duplicate", "wrong"):
            game = CategoryGame()
            def override(cmd, reply):
                if cmd != 16605:
                    return reply
                if fault == "missing":
                    return None
                if fault == "partial":
                    reply["status"].pop()
                elif fault == "duplicate":
                    reply["status"] *= 2
                else:
                    reply["status"][0]["bid"] = 99
                return reply
            game.override = override
            self.assertFalse(self.run_category(game).ok, fault)
            self.assertEqual(self.writes(game), [])

    def test_overview_summary_missing_or_bad_count_is_not_no_rewards(self):
        for value in (None, {}, {"holiday_list": [{"bid": 1, "can_get_num": True}]}):
            game = CategoryGame()
            game.override = lambda cmd, reply: value if cmd == 16602 else reply
            self.assertFalse(self.run_category(game).ok)
            self.assertEqual(self.writes(game), [])

    def test_catalog_batch_or_page_change_before_router_stops_old_scope(self):
        for field, new in (("camp_id", 9), ("panel_type", 8), ("cli_type", 99)):
            game = CategoryGame()
            count = [0]
            def override(cmd, reply):
                if cmd == 16601:
                    count[0] += 1
                    if count[0] == 2:
                        reply["holiday_list"][0][field] = new
                return reply
            game.override = override
            self.assertFalse(self.run_category(game).ok, field)
            self.assertEqual(self.writes(game), [])
            self.assertFalse(any(code == 16603 for code, _ in game.client.sent))

    def test_missing_or_wrong_detail_does_not_turn_into_successful_idle(self):
        for value in (None, {}, aim(2)):
            game = CategoryGame()
            game.override = lambda cmd, reply: value if cmd == 16603 else reply
            result = self.run_category(game)
            self.assertFalse(result.ok, value)
            self.assertFalse(result.idle)
            self.assertEqual(self.writes(game), [])

    def test_one_missing_category_detail_retries_only_that_read_and_then_claims_once(self):
        game = CategoryGame()
        seen = [0]
        def override(command, reply):
            if command == 16603:
                seen[0] += 1
                if seen[0] == 1:
                    return None
            return reply
        game.override = override
        result = self.run_category(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(len(self.writes(game)), 1)
        self.assertEqual(seen[0], 3)
        reads = result.replies[0]["requests"]
        self.assertEqual(sum(row["cmd"] == 16603 and row["reply"] is None for row in reads), 1)

    def test_two_missing_details_stop_after_two_reads_without_any_mutation(self):
        game = CategoryGame()
        game.override = lambda command, reply: None if command == 16603 else reply
        result = self.run_category(game)
        self.assertFalse(result.ok)
        self.assertEqual(sum(code == 16603 for code, _ in game.client.sent), 2)
        self.assertEqual(self.writes(game), [])

    def test_rejected_unknown_boolean_and_ack_only_rewards_stop_without_replay(self):
        for value in (None, {}, {"code": 0}, {"code": True}, {"code": 1, "_trailing": 0}):
            game = CategoryGame()
            game.override = lambda cmd, reply: value if cmd == 16604 else reply
            result = self.run_category(game)
            self.assertFalse(result.ok, value)
            self.assertEqual(len(self.writes(game)), 1)
        game = CategoryGame()
        game.update = False
        result = self.run_category(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 0)
        self.assertEqual(len(self.writes(game)), 1)

    def test_no_legacy_activity_handler_or_whole_catalog_plan_is_called(self):
        game = CategoryGame()
        with patch.object(AH, "plan", side_effect=AssertionError("Duplicate full scan")), \
                patch.object(AH, "run_plan", side_effect=AssertionError("Unconfirmed legacy handlers")):
            self.assertTrue(self.run_category(game).ok)

    def test_existing_user_actclaim_scope_cannot_redirect_the_category(self):
        game = CategoryGame()
        with patch.object(TF, "make_r", return_value=game.reader), \
                patch.object(AC, "load", return_value=game.data):
            result = TR.build_tasks()["act_weekly"].run(game.bot, {
                "params": {"act_weekly": {"dry_run": False},
                           "actclaim": {"bids": [2], "dry_run": True}}, "log": lambda _: None})
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(self.writes(game)[0][1]["bid"], 1)

    def test_stop_socket_role_transport_day_or_activity_expiry_stops_followup(self):
        for fault in ("stop", "socket", "role", "transport", "day", "expiry"):
            game = CategoryGame()
            stopped = [False]
            def post():
                if fault == "stop":
                    stopped[0] = True
                elif fault == "socket":
                    game.client.sock = object()
                elif fault == "role":
                    game.bot.role["rid"] += 1
                elif fault == "transport":
                    game.client._transport_err = "fixture"
                elif fault == "day":
                    game.clock += 86400
                else:
                    game.clock = game.ends[1]
            game.post = post
            result = self.run_category(game, stop=lambda: stopped[0])
            self.assertFalse(result.ok, fault)
            self.assertEqual(game.client.sent[-1][0], 16604)

    def test_invalid_boolean_params_and_pre_stop_send_nothing(self):
        for options in ([], False, {"dry_run": "false"}, {"do": 1}):
            game = CategoryGame()
            self.assertFalse(self.run_category(game, options=options).ok, options)
            self.assertEqual(game.client.sent, [])
        game = CategoryGame()
        self.assertFalse(self.run_category(game, stop=lambda: True).ok)
        self.assertEqual(game.client.sent, [])

    def test_unknown_after_one_confirmed_reward_keeps_partial_count(self):
        game = CategoryGame()
        game.events[1]["bid"] = 6
        game.ends[6] = game.ends[1]
        game.data["per_bid"]["6"] = {"period_days": 7}
        game.override = lambda cmd, reply: None if cmd == 16604 and (
            sum(code == cmd for code, _ in game.client.sent) == 2) else reply
        result = self.run_category(game)
        self.assertFalse(result.ok)
        self.assertEqual(result.done, 1)
        self.assertEqual(result.replies[0]["confirmed"], 1)
        self.assertEqual(len(self.writes(game)), 2)

    def test_five_categories_reduce_detail_scans_from_25_to_5_without_skipping_any(self):
        counts = []
        for legacy in (True, False):
            game = CategoryGame(ready=False)
            with patch.object(TF, "make_r", return_value=game.reader), \
                    patch.object(AC, "load", return_value=game.data), patch.object(AH.time, "sleep"):
                for kind, (key, title) in C.KINDS.items():
                    task = TF._legacy_mk_activity_kind(kind, key, title, "") if legacy else TR.build_tasks()[key]
                    result = task.run(game.bot, {"params": {key: {"dry_run": True}}, "log": lambda _: None})
                    self.assertTrue(result.ok, result.detail)
            counts.append(sum(code == 16603 for code, _ in game.client.sent))
            self.assertEqual({values["bid"] for code, values in game.client.sent if code == 16603}, set(range(1, 6)))
            self.assertEqual(self.writes(game), [])
        self.assertEqual(counts, [25, 5])

    def test_native_manifest_and_no_saved_params_or_task_key_changes(self):
        import build_exe as B
        import build_release as BR
        self.assertIn("activity_categories_runtime", B.HIDDEN)
        self.assertIn("activity_categories_runtime.py", BR.RUNTIME)
        self.assertEqual(len(TR.build_tasks()), 96)
        self.assertNotIn("heroexpedit", TR.build_tasks())
        self.assertTrue(all(not TR.build_tasks()[key].default for key, _ in C.KINDS.values()))

    def test_specialized_router_receives_only_selected_scope_and_propagates_failure(self):
        import activity_shop_rewards as AS
        from task_registry import TaskResult
        game = CategoryGame()
        game.events[0].update(bid=993109, cli_type=551)
        game.ends[993109] = game.ends[1]
        game.data["per_bid"]["993109"] = {"period_days": 7}
        with patch.object(AS, "run_honor", return_value=TaskResult(False, 0, "Fixture native failure")) as handler:
            result = self.run_category(game)
        self.assertFalse(result.ok)
        self.assertEqual(handler.call_count, 1)
        self.assertEqual(result.replies[0]["selectedBids"], [993109])
        self.assertIn("Fixture native failure", result.detail)
        self.assertEqual(self.writes(game), [])

    def test_victory_privilege_uses_native_already_earned_rewards_not_generic_detail(self):
        game = CategoryGame()
        game.events[0].update(bid=993108, cli_type=550)
        game.ends[993108] = game.ends[1]
        game.data["per_bid"]["993108"] = {"period_days": 7}
        native = {"gift_id": 1, "end_time": 0, "charge_id": 100,
                  "reward_list": [{"reward_id": 1, "state": 1,
                                   "item_list": [{"item_bid": 10001, "item_num": 2}]}]}
        route = game.route
        def handler(cmd, values):
            if cmd == 29396:
                return deepcopy(native)
            if cmd == 29397:
                native["reward_list"][0]["state"] = 2
                return {"code": 1, "msg": ""}
            return route(cmd, values)
        game.client.handler = handler
        result = self.run_category(game)
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual([cmd for cmd, _ in game.client.sent if cmd in (16603, 16604, 29396, 29397)],
                         [29396, 29397, 29396])

    def test_monday_closed_personal_icon_is_confirmed_without_querying_inactive_page(self):
        for active in (False, True):
            game = CategoryGame()
            game.events[0].update(bid=993107, cli_type=621)
            game.ends[993107] = 0
            game.data["per_bid"]["993107"] = {"period_days": 7}
            route = game.route
            def handler(cmd, values):
                if cmd == 10924:
                    return {"act_list": [{"id": 621, "status": 1, "int_args": [], "ext_args": []}]
                            if active else []}
                if cmd == 30116:
                    return {"end_time": 1000, "reward_list": [
                        {"state": 0, "item_list": []} for _ in range(3)]}
                return route(cmd, values)
            game.client.handler = handler
            result = self.run_category(game)
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(sum(cmd == 30116 for cmd, _ in game.client.sent), int(active))
            self.assertFalse(any(cmd == 30117 for cmd, _ in game.client.sent))

    def test_missing_personal_icon_query_is_not_inactive_success(self):
        game = CategoryGame()
        game.events[0].update(bid=993107, cli_type=621)
        game.ends[993107] = 0
        game.data["per_bid"]["993107"] = {"period_days": 7}
        route = game.route
        game.client.handler = lambda cmd, values: None if cmd == 10924 else route(cmd, values)
        result = self.run_category(game)
        self.assertFalse(result.ok)
        self.assertFalse(any(cmd in (30116, 30117) for cmd, _ in game.client.sent))

    def test_captured_wire_guard_blocks_before_send_failure_and_accepts_correlated_real_requests(self):
        import sys
        root = Path(__file__).resolve().parents[1]
        sys.path.insert(0, str(root / "tools"))
        from activity_categories_evidence import CategoryGuard
        receipt = json.loads((root / "reports/python-activity-categories-main14-earned-20261028.json").read_text(encoding="utf-8"))
        self.assertFalse(receipt["passed"])
        self.assertEqual(receipt["wireCounts"].get("16604", 0), 0)
        self.assertEqual(receipt["wireCounts"].get("30417", 0), 0)
        self.assertEqual(receipt["blockedCommands"], [16604, 30417])
        game = CategoryGame()
        guard = CategoryGuard(True)
        for phase in receipt["phases"][:2]:
            game.client.frames = []
            for row in phase["verification"][0]["requests"]:
                command, values = row["cmd"], row["vals"]
                if command in (16604, 30417):
                    body = game.client.codec.enc_fields(game.client.codec.send[str(command)], values)
                    guard.check(game.client, command, body)
                    with self.assertRaises(PermissionError):
                        guard.check(game.client, command, body)
                else:
                    if command in (30400, 30401, 30416):
                        body = game.client.codec.enc_fields(game.client.codec.send[str(command)], values)
                        guard.observe(game.client, command, body)
                    game.client.frames.append((command, row["reply"]))
        self.assertEqual(len(guard.sent), 2)

    def test_two_unsafe_setup_or_purchase_paths_are_never_guard_authorized(self):
        import sys
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
        from activity_categories_evidence import CategoryGuard
        game = CategoryGame()
        for command in (29202, 29203, 29302, 29303, 21016, 30301, 30802):
            with self.assertRaises((PermissionError, KeyError, ValueError)):
                CategoryGuard(True).check(game.client, command, b"")

    def test_historical_category_replay_with_new_native_route_fixtures(self):
        from datetime import datetime
        receipt = json.loads((Path(__file__).resolve().parents[1] /
                             "reports/python-activity-categories-main14-preview-20261028.json").read_text(encoding="utf-8"))
        self.assertTrue(receipt["passed"])
        for phase in receipt["phases"]:
            summary = phase["verification"][0]
            game = CategoryGame()
            game.clock = int(datetime.fromisoformat(receipt["generatedAt"]).timestamp())
            game.events = summary["activities"]
            game.ends = {int(key): row["end_time"] for key, row in summary["ends"].items()}
            game.data = AC.load()
            replies = {(row["cmd"], json.dumps(row["vals"], sort_keys=True)): row["reply"]
                       for row in summary["requests"]}
            original = game.route
            def handler(command, values):
                if command in (16601, 16602, 16605):
                    return original(command, values)
                # The old capture predates native entry routing. These new
                # replies are local fixtures, not additions to the live receipt.
                if command in (30300, 29363):
                    from test_native_activity_routes import NativeGame
                    local = NativeGame(values["bid"])
                    value = deepcopy(local.state)
                    if command == 30300:
                        event = next(row for row in game.events if row["bid"] == values["bid"])
                        value.update(camp_id=event["camp_id"], start_time=game.clock - 1,
                                     end_time=game.clock + 1000)
                    return value
                if command == 30111:
                    return {"end_time": 1000, "cnt": 0, "list": []}
                return deepcopy(replies[(command, json.dumps(values, sort_keys=True))])
            game.client.handler = handler
            result = self.run_category(game, key=C.KINDS[summary["category"]][0],
                                       options={"dry_run": True})
            self.assertTrue(result.ok, result.detail)
            self.assertEqual(result.replies[0]["selectedBids"], summary["selectedBids"])
            self.assertEqual(self.writes(game), [])

    def test_real_h365_festival_and_free_star_rewards_use_existing_fresh_state_guards(self):
        import sys
        root = Path(__file__).resolve().parents[1]
        sys.path.insert(0, str(root / "tools"))
        from activity_categories_evidence import CategoryGuard
        receipt = json.loads((root / "reports/python-activity-categories-roster-01-20261028.json").read_text(encoding="utf-8"))
        self.assertFalse(receipt["passed"])
        self.assertEqual(receipt["blockedCommands"], [24812, 30402])
        self.assertEqual(receipt["wireCounts"].get("24812", 0), 0)
        self.assertEqual(receipt["wireCounts"].get("30402", 0), 0)
        for phase, target in zip(receipt["phases"][:2], (24812, 30402)):
            game = CategoryGame()
            guard = CategoryGuard(True)
            game.client.frames = []
            for row in phase["verification"][0]["requests"]:
                command, values = row["cmd"], row["vals"]
                if command == target:
                    wire = game.client.codec.enc_fields(game.client.codec.send[str(command)], values)
                    guard.check(game.client, command, wire)
                    with self.assertRaises(PermissionError):
                        guard.check(game.client, command, wire)
                    break
                if command in (30400, 30401, 30416):
                    guard.observe(game.client, command, game.client.codec.enc_fields(
                        game.client.codec.send[str(command)], values))
                game.client.frames.append((command, row["reply"]))
            self.assertEqual(len(guard.sent), 1)

    def test_historical_read_retry_compatibility_rejects_new_transport_pinning(self):
        import sys
        root = Path(__file__).resolve().parents[1]
        sys.path.insert(0, str(root / "tools"))
        from verify_category_historical_claims import old_router_matches
        receipt = json.loads((root / "reports/python-activity-categories-main14-earned-guardfixed-20261028.json").read_text(encoding="utf-8"))
        self.assertFalse(old_router_matches(receipt["sourceHashes"]["task_runner.py"]))
        self.assertFalse(old_router_matches("0" * 64))

    def test_resumed_roster_reuses_only_verified_manual_pending_and_exact_summary_fallback_driver(self):
        import sys
        root = Path(__file__).resolve().parents[1]
        sys.path.insert(0, str(root / "tools"))
        from run_activity_categories_roster import driver_matches, manual_pending_only
        good = json.loads((root / "reports/python-activity-categories-completed-roster-00-20261028.json").read_text(encoding="utf-8"))
        unknown = json.loads((root / "reports/python-activity-categories-completed-roster-04-20261028.json").read_text(encoding="utf-8"))
        driver = root / "tools/run_login_rewards_session.py"
        data = driver.read_bytes()
        self.assertTrue(driver_matches(driver, hashlib.sha256(data).hexdigest()))
        fallback = data.replace(b'.get("activities", [])', b'["activities"]', 1)
        self.assertTrue(driver_matches(driver, hashlib.sha256(fallback).hexdigest()))
        self.assertFalse(driver_matches(driver, good["driverSha256"]))
        self.assertFalse(driver_matches(driver, "0" * 64))
        self.assertTrue(manual_pending_only(good))
        self.assertFalse(manual_pending_only(unknown))
        self.assertFalse(manual_pending_only({"phases": []}))
        audit = json.loads((root / "reports/python-activity-categories-main16-accepted-resolved-20261028.json").read_text(encoding="utf-8"))
        self.assertTrue(audit["passed"])
        self.assertEqual(audit["resolvedAcceptedUnknown"], 1)
        self.assertEqual(audit["newMutations"], 0)
        self.assertTrue(audit["originalReceiptRemainsFailed"])
        final = json.loads((root / "reports/python-activity-categories-main16-accepted-resolved-final-20261028.json").read_text(encoding="utf-8"))
        self.assertTrue(final["passed"])
        self.assertEqual(final["independentlyConfirmedHistorical"], 6)


class CategoryMainTests(unittest.TestCase):
    from test_main_daily_entry import MainDailyTests as _Base
    setUpClass = classmethod(_Base.setUpClass.__func__)
    setUp = _Base.setUp
    cleanup_window = _Base.cleanup_window
    spin = _Base.spin
    event = _Base.event
    connect_fixture = _Base.connect_fixture

    def test_real_gui_worker_uses_scoped_router_and_keeps_settings_and_selections(self):
        game = CategoryGame()
        game.bot = self.bot
        game.reader.bot = self.bot
        self.bot.cli = game.client
        self.connect_fixture()
        choices, settings, results = self.window.checked_keys(), deepcopy(self.window.params), []
        options = deepcopy(settings)
        options["act_weekly"] = {"dry_run": False, "do": True}
        self.window.task_batch_finished.connect(lambda mode, values: results.append(values))
        with patch.object(TF, "make_r", return_value=game.reader), \
                patch.object(AC, "load", return_value=game.data):
            self.assertTrue(self.window._start_worker(["act_weekly"], action="run", params=options))
            self.spin(lambda: len(results) == 1)
        result = results[0]["act_weekly"]
        self.assertTrue(result.ok, result.detail)
        self.assertEqual(result.done, 1)
        self.assertEqual(self.window.checked_keys(), choices)
        self.assertEqual(self.window.params, settings)
        self.assertTrue(self.window.btn_start.isEnabled())
